//! Stage 3 only: asynchronous, selected-animal HQ preview controller.
//! The independent Slint UI owns only the current image and at most one
//! short-lived request thread. Native D2D and CatPack execute in the isolated
//! same-executable child, not the Slint GUI process or desktop pet process.
#![cfg(windows)]
use crate::{SettingsWindow,native_preview_worker::{self,Request,Frame}};
use raw_window_handle::{HasWindowHandle,RawWindowHandle};
use slint::{ComponentHandle,Image,Rgba8Pixel,SharedPixelBuffer,Timer,TimerMode};
use std::{cell::RefCell,rc::Rc,sync::{Arc,atomic::{AtomicBool,AtomicU32,Ordering}},thread::{self,JoinHandle},time::{Duration,Instant}};
const DEBOUNCE:Duration=Duration::from_millis(80);
const FAST:Duration=Duration::from_millis(25);
const IDLE:Duration=Duration::from_millis(250);
#[link(name="user32")]
extern "system"{fn IsIconic(hwnd:*mut core::ffi::c_void)->i32;fn IsWindowVisible(hwnd:*mut core::ffi::c_void)->i32;fn GetDpiForWindow(hwnd:*mut core::ffi::c_void)->u32;}

/// Real monitor DPI is distinct from the Slint renderer scale override.
pub(crate) fn actual_hwnd(ui:&SettingsWindow)->Option<*mut core::ffi::c_void>{
 if !ui.window().is_visible(){return None}
 let persistent=ui.window().window_handle();let raw=persistent.window_handle().ok()?.as_raw();
 match raw{RawWindowHandle::Win32(w)=>Some(w.hwnd.get() as *mut _),_=>None}
}
fn visible(ui:&SettingsWindow)->bool{actual_hwnd(ui).is_some_and(|h|unsafe{IsIconic(h)==0&&IsWindowVisible(h)!=0})}
pub fn actual_dpi(ui:&SettingsWindow)->u32{actual_hwnd(ui).map_or(0,|h|unsafe{GetDpiForWindow(h)})}

/// The sole alpha/color bridge. Native input is premultiplied BGRA; do not
/// unpremultiply, premultiply twice, decode PNG, or bake an opaque backdrop.
pub fn frame_image(frame:&Frame)->Result<Image,String>{
 let side=frame.request.side;
 let n=side as usize;
 if frame.bgra.len()!=n*n*4||!frame.bgra.chunks_exact(4).all(|p|p[0]<=p[3]&&p[1]<=p[3]&&p[2]<=p[3]){
  return Err("invalid HQ frame before Slint publication".into())
 }
 let mut pixels=SharedPixelBuffer::<Rgba8Pixel>::new(side,side);
 for(dst,src)in pixels.make_mut_bytes().chunks_exact_mut(4).zip(frame.bgra.chunks_exact(4)){
  dst.copy_from_slice(&[src[2],src[1],src[0],src[3]]);
 }
 Ok(Image::from_rgba8_premultiplied(pixels))
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Key{coat:u32,px:u32}
struct Active{request:Request,cancel:Arc<AtomicBool>,pid:Arc<AtomicU32>,join:JoinHandle<Result<Frame,String>>}
#[derive(Clone,Debug,Default)]
pub struct Diagnostics{
 pub requests:u64,pub launched:u64,pub committed:u64,pub cancelled:u64,pub discarded:u64,pub errors:u64,
 pub active:bool,pub blocked:bool,pub active_worker_pid:u32,pub last_cancelled_pid:u32,pub last_worker_pid:u32,pub last_wall_ms:u32,pub last_render_ms:u32,
 pub last_fit_ms:u32,pub last_error:String,
}
enum PreviewStatus{Generating,Released,Reopen,InvalidSize,Ready(u32),Error(String)}
impl PreviewStatus{
 fn text(&self,english:bool)->String{
  match(self,english){
   (Self::Generating,true)=>"Generating native high-res preview…".into(),
   (Self::Generating,false)=>"正在生成原生高清预览…".into(),
   (Self::Released,true)=>"High-res preview released".into(),
   (Self::Released,false)=>"高清预览已释放".into(),
   (Self::Reopen,true)=>"Reopen Settings to use high-res preview".into(),
   (Self::Reopen,false)=>"高清预览需重新打开设置".into(),
   (Self::InvalidSize,true)=>"Physical size unavailable · Thumbnail".into(),
   (Self::InvalidSize,false)=>"当前物理尺寸不可用 · 显示缩略图".into(),
   (Self::Ready(px),true)=>format!("Native high-res · {px} px"),
   (Self::Ready(px),false)=>format!("原生高清 · {px} px"),
   (Self::Error(detail),true)=>format!("High-res preview unavailable · {detail}"),
   (Self::Error(detail),false)=>format!("高清预览不可用 · {detail}"),
  }
 }
}
struct State{
 desired:Option<Key>,generation:u64,wanted_at:Instant,attempted:bool,active:Option<Active>,
 diagnostics:Diagnostics,was_visible:bool,ready:bool,blocked:bool,status:PreviewStatus
}
impl Default for State{
 fn default()->Self{Self{desired:None,generation:0,wanted_at:Instant::now(),attempted:false,active:None,
 diagnostics:Diagnostics::default(),was_visible:false,ready:false,blocked:false,status:PreviewStatus::Generating}}
}
impl State{
 fn cancel(&mut self){
  if let Some(a)=self.active.as_ref(){if !a.cancel.swap(true,Ordering::AcqRel){self.diagnostics.cancelled+=1;}}
 }
 fn update_status(&self,ui:&SettingsWindow){
  let text=self.status.text(ui.get_applied_english());
  if ui.get_native_preview_status().as_str()!=text.as_str(){ui.set_native_preview_status(text.into())}
 }
 fn set_status(&mut self,ui:&SettingsWindow,status:PreviewStatus){
  self.status=status;self.update_status(ui);
 }
 fn clear_image(&mut self,ui:&SettingsWindow,status:PreviewStatus){
  ui.set_native_preview_ready(false);ui.set_native_preview(Image::default());
  ui.set_native_preview_px(0);ui.set_native_preview_coat(-1);
  self.set_status(ui,status);self.ready=false;
 }
 fn error(&mut self,ui:&SettingsWindow,err:String){
  self.diagnostics.errors+=1;
  if err.contains("could not be confirmed"){self.blocked=true;self.diagnostics.blocked=true}
  self.diagnostics.last_error=err.clone();
  self.clear_image(ui,PreviewStatus::Error(err.chars().take(80).collect::<String>()));
 }
 fn key_and_geometry(ui:&SettingsWindow)->Option<Key>{
  let scale=ui.window().scale_factor();let side=ui.get_preview_side_dip();
  let coat=ui.get_pet_index();
  if !scale.is_finite()||scale<=0.||!side.is_finite()||!(0..15).contains(&coat){return None}
  let px=(side*scale).round();
  if !px.is_finite()||px<32.||px>native_preview_worker::MAX_SIDE as f32{return None}
  let sx=ui.get_preview_absolute_x_dip();let sy=ui.get_preview_absolute_y_dip();
  let x=ui.get_preview_x_dip();let y=ui.get_preview_y_dip();
  if ![sx,sy,x,y].into_iter().all(f32::is_finite){return None}
  // Snap actual absolute origin, not merely the stage-relative origin.
  let x=x+(sx*scale).round()/scale-sx;
  let y=y+(sy*scale).round()/scale-sy;
  let side=px/scale;
  if ui.get_native_preview_side_dip()!=side{ui.set_native_preview_side_dip(side)}
  if ui.get_native_preview_x_dip()!=x{ui.set_native_preview_x_dip(x)}
  if ui.get_native_preview_y_dip()!=y{ui.set_native_preview_y_dip(y)}
  if ui.get_native_preview_scale()!=scale{ui.set_native_preview_scale(scale);ui.invoke_refresh_cursor_art();}
  Some(Key{coat:coat as u32,px:px as u32})
 }
 fn collect(&mut self,ui:&SettingsWindow){
  if !self.active.as_ref().is_some_and(|a|a.join.is_finished()){return}
  let a=self.active.take().expect("completed HQ request");self.diagnostics.active=false;if a.cancel.load(Ordering::Acquire){self.diagnostics.last_cancelled_pid=a.pid.load(Ordering::Acquire);}
  let wanted=self.was_visible&&self.desired.is_some_and(|k|k.coat==a.request.coat&&k.px==a.request.side)&&self.generation==a.request.generation&&!a.cancel.load(Ordering::Acquire);
  let result=match a.join.join(){Ok(r)=>r,Err(_)=>Err("HQ request thread panicked".into())};
  match result{
   Ok(f) if wanted&&f.request==a.request=>{
    let timing=(f.worker_pid,f.elapsed_ms,f.render_ms,f.fit_ms);
    match frame_image(&f){
     Ok(im)=>{
      // Exact key is checked again on the UI thread, after the child exited
      // and returned a checksum-verified physically-sized pixel buffer.
      self.diagnostics.committed+=1;self.diagnostics.last_worker_pid=timing.0;
      self.diagnostics.last_wall_ms=timing.1;self.diagnostics.last_render_ms=timing.2;self.diagnostics.last_fit_ms=timing.3;
      self.diagnostics.last_error.clear();self.ready=true;
      ui.set_native_preview(im);ui.set_native_preview_px(f.request.side as i32);
      ui.set_native_preview_coat(f.request.coat as i32);ui.set_native_preview_generation(f.request.generation as i32);
      ui.set_native_preview_render_count(self.diagnostics.committed.min(i32::MAX as u64)as i32);
      self.set_status(ui,PreviewStatus::Ready(f.request.side));
      ui.set_native_preview_ready(true);
     },Err(e)=>self.error(ui,e)
    }
   }
   Ok(_)=>{self.diagnostics.discarded+=1;}
   Err(e) if e.contains("could not be confirmed")=>self.error(ui,e), // fail closed, no next overlapping worker
   Err(e) if wanted=>self.error(ui,e),
   Err(_)=>{self.diagnostics.discarded+=1;}
  }
 }
 /// Called only on Slint event thread. No render or blocking join here.
 fn refresh(&mut self,ui:&SettingsWindow)->bool{
  self.update_status(ui);
  if !visible(ui){
   if self.was_visible||self.desired.is_some(){self.was_visible=false;self.desired=None;self.attempted=false;self.cancel();
    self.clear_image(ui,PreviewStatus::Released);}
   self.collect(ui);return self.active.is_some();
  }
  self.was_visible=true;
  let wanted=Self::key_and_geometry(ui);
  if wanted!=self.desired{
   self.cancel();self.desired=wanted;self.attempted=false;self.wanted_at=Instant::now();
   self.generation=self.generation.saturating_add(1);
   if self.generation>i32::MAX as u64{self.blocked=true;self.diagnostics.blocked=true}
   self.diagnostics.requests+=1;
   self.clear_image(ui,if self.blocked{PreviewStatus::Reopen}else if wanted.is_some(){PreviewStatus::Generating}else{PreviewStatus::InvalidSize});
  }
  self.collect(ui);
  if self.blocked {return self.active.is_some()}
  if self.active.is_none()&&!self.attempted&&self.wanted_at.elapsed()>=DEBOUNCE{
   if let Some(k)=self.desired{
    self.attempted=true;
    let request=Request{generation:self.generation,coat:k.coat,side:k.px};
    let cancel=Arc::new(AtomicBool::new(false));let token=cancel.clone();
    let pid=Arc::new(AtomicU32::new(0));let observer=pid.clone();
    match thread::Builder::new().name("chasepaw-hq-preview".into()).spawn(move||native_preview_worker::generate_observed(request,&token,&observer)){
     Ok(join)=>{self.diagnostics.launched+=1;self.diagnostics.active=true;self.active=Some(Active{request,cancel,pid,join});}
     Err(e)=>self.error(ui,format!("Could not start preview task: {e}")),
    }
   }
  }
  self.active.is_some()||self.desired.is_some()&&!self.attempted
 }
 fn shutdown(&mut self){
  self.cancel();self.desired=None;self.was_visible=false;
  // UI loop already closed. Bounded wait for the kill-on-close job to reap.
  // If Windows does not confirm exit promptly, release the join handle;
  // process exit closes the exclusive job handle even on abrupt termination.
  if let Some(a)=self.active.take(){
   let now=Instant::now();while !a.join.is_finished()&&now.elapsed()<Duration::from_millis(3500){thread::sleep(Duration::from_millis(15))}
   if a.join.is_finished(){let _=a.join.join();}
  }
  self.diagnostics.active=false;
 }
}
pub struct NativePreviewController{timer:Rc<Timer>,state:Rc<RefCell<State>>,ui:slint::Weak<SettingsWindow>}
impl NativePreviewController{
 pub fn diagnostics(&self)->Diagnostics{
 let s=self.state.borrow();let mut q=s.diagnostics.clone();
 q.active_worker_pid=s.active.as_ref().map_or(0,|a|a.pid.load(Ordering::Acquire));q
 }
}
impl Drop for NativePreviewController{
 fn drop(&mut self){self.timer.stop();let mut state=self.state.borrow_mut();state.shutdown();if let Some(ui)=self.ui.upgrade(){state.clear_image(&ui,PreviewStatus::Released);}}
}
fn tick(weak:&slint::Weak<SettingsWindow>,state:&std::rc::Weak<RefCell<State>>,timer:&std::rc::Weak<Timer>){
 let(Some(ui),Some(state),Some(timer))=(weak.upgrade(),state.upgrade(),timer.upgrade())else{return};
 let fast=match state.try_borrow_mut(){Ok(mut s)=>s.refresh(&ui),Err(_)=>true};
 let interval=if fast{FAST}else{IDLE};if timer.interval()!=interval{timer.set_interval(interval);}
}
pub fn install_native_preview(ui:&SettingsWindow)->NativePreviewController{
 let state=Rc::new(RefCell::new(State::default()));let timer=Rc::new(Timer::default());
 let(uw,sw,tw)=(ui.as_weak(),Rc::downgrade(&state),Rc::downgrade(&timer));
 timer.start(TimerMode::Repeated,FAST,move||tick(&uw,&sw,&tw));
 let(uw,sw,tw)=(ui.as_weak(),Rc::downgrade(&state),Rc::downgrade(&timer));
 ui.on_refresh_native_preview(move||tick(&uw,&sw,&tw));
 NativePreviewController{timer,state,ui:ui.as_weak()}
}
