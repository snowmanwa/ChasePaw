//! Actual stage3 SettingsWindow HQ selection lifecycle diagnostic.
//! Direct UI property changes here exercise the same controller; independent
//! scene QA owns native pointer clicks and configuration protocol testing.
#![cfg(windows)]
use crate::{SettingsWindow,native_preview::{self,NativePreviewController}};
use sha2::{Digest,Sha256};
use slint::{ComponentHandle,LogicalSize,Timer,TimerMode};
use std::{cell::RefCell,fs,io::Write,path::PathBuf,rc::Rc,time::{Duration,Instant}};
type H=*mut core::ffi::c_void;
#[link(name="kernel32")]extern "system"{fn OpenProcess(access:u32,inherit:i32,pid:u32)->H;fn WaitForSingleObject(h:H,ms:u32)->u32;fn CloseHandle(h:H)->i32;fn GetLastError()->u32;}
#[link(name="user32")]extern "system"{fn ShowWindow(h:H,cmd:i32)->i32;fn IsIconic(h:H)->i32;fn PostMessageW(h:H,m:u32,a:usize,b:isize)->i32;}
fn live(pid:u32)->bool{if pid==0{return false}unsafe{
 let h=OpenProcess(0x00100000,0,pid);if h.is_null(){return false}
 let waiting=WaitForSingleObject(h,0)==258;CloseHandle(h);waiting
}}
fn exited(pid:u32)->bool{if pid==0{return false}unsafe{
 let h=OpenProcess(0x00100000,0,pid);if h.is_null(){return GetLastError()==87}
 let dead=WaitForSingleObject(h,0)==0;CloseHandle(h);dead
}}
fn image_sha(ui:&SettingsWindow)->Result<String,String>{
 let p=ui.get_native_preview().to_rgba8_premultiplied().ok_or("selected Slint HQ source has no accessible RGBA pixels")?;
 let n=ui.get_native_preview_px()as u32;
 if p.width()!=n||p.height()!=n||p.as_bytes().len()!=n as usize*n as usize*4{return Err("HQ image source dimensions not physical target".into())}
 Ok(format!("{:x}",Sha256::digest(p.as_bytes())))
}
struct Test{
 stage:u8,start:Instant,mark:Instant,generation:i32,count:i32,prior_px:i32,source_sha:String,
 obsolete:u32,minimize_worker:u32,close_worker:u32,hwnd:usize,attempts:u8,log:fs::File,error:Option<String>
}
impl Test{
 fn advance(&mut self,stage:u8){self.stage=stage;self.mark=Instant::now();self.attempts=0;}
 fn ready(ui:&SettingsWindow,coat:i32)->bool{
  let px=(ui.get_preview_side_dip()*ui.window().scale_factor()).round()as i32;
  ui.get_native_preview_ready()&&ui.get_native_preview_coat()==coat&&ui.get_native_preview_px()==px&&ui.get_native_preview_generation()>0
 }
 fn try_launch_alternate(&mut self,ui:&SettingsWindow){
  self.attempts+=1;let t=if ui.get_pet_index()==13{3}else{13};ui.set_pet_index(t);
 }
 fn tick(&mut self,ui:&SettingsWindow,c:&NativePreviewController)->Result<(),String>{
  if self.start.elapsed()>Duration::from_secs(45){return Err(format!("native HQ lifecycle timeout phase{} status {}",self.stage,ui.get_native_preview_status()))}
  let q=c.diagnostics();
  match self.stage{
   0 if Self::ready(ui,0)=>{
    self.generation=ui.get_native_preview_generation();self.count=ui.get_native_preview_render_count();
    self.prior_px=ui.get_native_preview_px();
    self.hwnd=native_preview::actual_hwnd(ui).ok_or("actual SettingsWindow HWND missing")?as usize;
    writeln!(self.log,"first coat0 px={} generation={} child_pid={} exited={} wall_ms={} native_dpi={}",self.prior_px,self.generation,q.last_worker_pid,exited(q.last_worker_pid),q.last_wall_ms,native_preview::actual_dpi(ui)).map_err(|e|e.to_string())?;
    if !exited(q.last_worker_pid){return Err("initial actual HQ child not reaped".into())}
    ui.set_pet_index(13);self.advance(1);
   }
   1=>{
    if q.active_worker_pid>0&&live(q.active_worker_pid){
     self.obsolete=q.active_worker_pid;self.count=ui.get_native_preview_render_count();self.generation=ui.get_native_preview_generation();
     // This is an actual live OS child at the moment of supersession.
     ui.set_pet_index(0);
     self.advance(2);
    }else if Self::ready(ui,ui.get_pet_index()){
     if self.attempts>=3{return Err("could not observe live child before supersession; unverified".into())}
     self.try_launch_alternate(ui);
    }
   }
   2 if self.mark.elapsed()>Duration::from_millis(25)&&ui.get_native_preview_ready()&&ui.get_native_preview_coat()!=0=>return Err("outdated HQ marked ready after selection during actual event loop".into()),
   2 if Self::ready(ui,0)&&ui.get_native_preview_generation()>self.generation=>{
    let ok=q.cancelled>0&&q.last_cancelled_pid==self.obsolete&&exited(self.obsolete)&&q.last_worker_pid!=self.obsolete&&ui.get_native_preview_render_count()==self.count+1;
    writeln!(self.log,"rapid supersession obsolete_live_at_change={} cancelled={} last_cancelled={} exited={} final_pid={} committed={} discarded={}",self.obsolete,q.cancelled,q.last_cancelled_pid,exited(self.obsolete),q.last_worker_pid,q.committed,q.discarded).map_err(|e|e.to_string())?;
    if !ok{return Err("latest generation / actual cancelled child reaping not verified".into())}
    self.count=ui.get_native_preview_render_count();self.source_sha=image_sha(ui)?;
    ui.set_pet_opacity(78.);ui.set_dark_mode(!ui.get_dark_mode());ui.set_applied_english(true);self.advance(3);
   }
   3 if self.mark.elapsed()>Duration::from_millis(550)=>{
    if ui.get_native_preview_render_count()!=self.count||q.active||image_sha(ui)?!=self.source_sha{return Err("opacity/theme/language regenerated or mutated native HQ source".into())}
    if !ui.get_native_preview_status().as_str().starts_with("Native high-res"){return Err("HQ status did not respond to applied English without rendering".into())}
    writeln!(self.log,"opacity/theme/language composition-only stable source_sha={} count={}",self.source_sha,self.count).map_err(|e|e.to_string())?;
    ui.set_applied_english(false);
    ui.set_pet_size(116);self.advance(4);
   }
   4 if Self::ready(ui,0)&&ui.get_native_preview_render_count()==self.count+1=>{
    if ui.get_native_preview_px()==self.prior_px{return Err("size change did not change target physical pixels".into())}
    self.prior_px=ui.get_native_preview_px();self.count=ui.get_native_preview_render_count();
    writeln!(self.log,"size selected physical {}px, gen{}",self.prior_px,ui.get_native_preview_generation()).map_err(|e|e.to_string())?;
    ui.window().set_size(LogicalSize::new(840.,560.));self.advance(5);
   }
   5 if Self::ready(ui,0)&&ui.get_native_preview_render_count()>self.count=>{
    if ui.get_native_preview_px()==self.prior_px{return Err("resize did not change target physical pixels".into())}
    writeln!(self.log,"real window resize final-target exact {} px",ui.get_native_preview_px()).map_err(|e|e.to_string())?;
    ui.set_pet_index(3);self.advance(6);
   }
   6=>{
    if q.active_worker_pid>0&&live(q.active_worker_pid){
     self.minimize_worker=q.active_worker_pid;unsafe{ShowWindow(self.hwnd as H,6);}
     self.advance(7);
    }else if Self::ready(ui,ui.get_pet_index()){
     if self.attempts>=3{return Err("minimize real child unverified".into())}self.try_launch_alternate(ui);
    }
   }
   7 if self.mark.elapsed()>Duration::from_millis(650)&&!q.active=>{
    let minimized=unsafe{IsIconic(self.hwnd as H)}!=0;
    writeln!(self.log,"minimized={} source_released={} worker_live_at_minimize={} exited={}",minimized,!ui.get_native_preview_ready(),self.minimize_worker,exited(self.minimize_worker)).map_err(|e|e.to_string())?;
    if !minimized||ui.get_native_preview_ready()||!exited(self.minimize_worker){return Err("minimized Settings HWND HQ release/actual child exit unverified".into())}
    unsafe{ShowWindow(self.hwnd as H,9);}self.advance(8);
   }
   8 if Self::ready(ui,ui.get_pet_index())=>{
    writeln!(self.log,"restored selected coat{} px{} worker{} exited={}",ui.get_pet_index(),ui.get_native_preview_px(),q.last_worker_pid,exited(q.last_worker_pid)).map_err(|e|e.to_string())?;
    if !exited(q.last_worker_pid){return Err("restored HQ child not reaped".into())}
    ui.set_pet_index(1);self.advance(9);
   }
   9=>{
    if q.active_worker_pid>0&&live(q.active_worker_pid){
     self.close_worker=q.active_worker_pid;
     writeln!(self.log,"posting real WM_CLOSE with live worker PID{}",self.close_worker).map_err(|e|e.to_string())?;
     self.log.flush().map_err(|e|e.to_string())?;
     if unsafe{PostMessageW(self.hwnd as H,0x10,0,0)}==0{return Err("real native close posting failed".into())}
     self.advance(10);
    }else if Self::ready(ui,ui.get_pet_index()){
     if self.attempts>=3{return Err("close real child unverified".into())}self.try_launch_alternate(ui);
    }
   }
   10 if self.mark.elapsed()>Duration::from_secs(5)=>return Err("WM_CLOSE did not end settings loop".into()),
   _=>{}
  }
  self.log.flush().map_err(|e|e.to_string())?;Ok(())
 }
}
pub fn run(dir:PathBuf)->Result<(),Box<dyn std::error::Error>>{
 fs::create_dir_all(&dir)?;
 let ui=SettingsWindow::new()?;
 ui.set_demo_mode(true);ui.set_pet_index(0);ui.set_pet_size(78);ui.window().set_size(LogicalSize::new(1120.,720.));
 let c=Rc::new(native_preview::install_native_preview(&ui));
 let now=Instant::now();let t=Rc::new(RefCell::new(Test{stage:0,start:now,mark:now,generation:0,count:0,prior_px:0,source_sha:String::new(),obsolete:0,minimize_worker:0,close_worker:0,hwnd:0,attempts:0,log:fs::File::create(dir.join("native-hq-lifecycle.txt"))?,error:None}));
 ui.show()?;
 let weak=ui.as_weak();let q=t.clone();let ctr=c.clone();let timer=Timer::default();
 timer.start(TimerMode::Repeated,Duration::from_millis(8),move||{let Some(ui)=weak.upgrade()else{return};let mut q=q.borrow_mut();if let Err(e)=q.tick(&ui,&ctr){q.error=Some(e);let _=slint::quit_event_loop();}});
 slint::run_event_loop()?;drop(timer);ui.hide()?;drop(c);
 let mut t=t.borrow_mut();if let Some(e)=&t.error{fs::write(dir.join("native-hq-lifecycle-failure.txt"),e)?;return Err(e.clone().into())}
 if t.stage!=10{return Err("native Settings HQ lifecycle ended before real WM_CLOSE".into())}
 let pid=t.close_worker;let dead=exited(pid);
 writeln!(t.log,"actual worker PID{} exited after Settings WM_CLOSE/guard release={dead}",pid)?;t.log.flush()?;
 if !dead{return Err("active HQ worker not reaped on actual SettingsWindow close".into())}
 fs::write(dir.join("native-hq-lifecycle-ok.txt"),"Actual stage3 SettingsWindow HQ generation, true superseded child, opacity/theme/language composition only, exact resize, minimize/restore, WM_CLOSE during worker and reap PASS. Direct UI-property stimulus; separate scene probe tests actual clicks.")?;Ok(())
}
