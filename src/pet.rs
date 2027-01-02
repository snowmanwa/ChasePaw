//! Pure Rust pet assembly: procedural frames, native GDI DIB presentation, motion and audio.
//! No C++ handle, C ABI renderer, prebuilt sprite binary, or embedded JavaScript.
use crate::{audio_native::AudioPlayer,cache::FrameCache,config::Settings,host::{self,H,Point},motion::{Motion,Screen,Draw,SoundCue,TightFollow,MotionFrames,SettledFrame,ReuseSettled},render::{Frame,dib_extent},text_fade::{TextFade,CursorTextRole,sample_cursor_role},input_context::ScreenRect};
pub use crate::cache::BakeStatus;
use std::{mem::size_of,ptr::{null_mut,copy_nonoverlapping},rc::Rc};
#[derive(Default,Clone,Copy)] pub struct PetState{pub x:i32,pub y:i32,pub drag:i32,pub dpi:f64}
#[repr(C)] #[derive(Default)] struct Rect{left:i32,top:i32,right:i32,bottom:i32}
#[repr(C)] struct MonitorInfo{size:u32,monitor:Rect,work:Rect,flags:u32}
#[repr(C)] struct BitmapHeader{size:u32,w:i32,h:i32,planes:u16,bpp:u16,compression:u32,image_size:u32,xppm:i32,yppm:i32,used:u32,important:u32}
#[repr(C)] struct BitmapInfo{header:BitmapHeader,color:u32}
#[repr(C)] struct Size{w:i32,h:i32}
#[repr(C)] struct Blend{op:u8,flags:u8,alpha:u8,format:u8}
#[link(name="user32")] extern "system"{
 fn MonitorFromPoint(p:Point,flags:u32)->H;
 fn GetMonitorInfoW(m:H,info:*mut MonitorInfo)->i32;
 fn GetSystemMetrics(i:i32)->i32;
 fn UpdateLayeredWindow(w:H,dc:H,p:*const Point,size:*const Size,src_dc:H,src:*const Point,key:u32,blend:*const Blend,flags:u32)->i32;
 fn SetWindowPos(w:H,after:H,x:i32,y:i32,width:i32,height:i32,flags:u32)->i32;
 #[cfg(test)] fn GetWindowRect(w:H,r:*mut Rect)->i32;
}
#[link(name="shcore")] extern "system"{fn GetDpiForMonitor(m:H,kind:i32,x:*mut u32,y:*mut u32)->i32;}
#[link(name="gdi32")] extern "system"{
 fn CreateCompatibleDC(dc:H)->H;fn DeleteDC(dc:H)->i32;fn SelectObject(dc:H,o:H)->H;fn DeleteObject(o:H)->i32;
 fn CreateDIBSection(dc:H,info:*const BitmapInfo,usage:u32,bits:*mut H,section:H,offset:u32)->H;
}
#[derive(Default,Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct PresentStats{pub full:u64,pub moved:u64,pub unchanged:u64,pub move_fallback:u64}
impl PresentStats{fn combined(self,other:Self)->Self{Self{full:self.full.saturating_add(other.full),moved:self.moved.saturating_add(other.moved),unchanged:self.unchanged.saturating_add(other.unchanged),move_fallback:self.move_fallback.saturating_add(other.move_fallback)}}}
struct Layer{hwnd:H,dc:H,bitmap:H,old:H,bits:H,width:u32,height:u32,bitmap_scale:Option<u64>,frame:Option<(u32,u64,u32,u32,i32,i32)>,shown:bool,last:Option<(i32,i32,u8)>,base_alpha:Option<u8>,shown_crop:Option<(u32,u32)>,present:PresentStats,#[cfg(test)] allocations:u64,#[cfg(test)] force_full_for_test:bool,#[cfg(test)] force_move_failure:bool}
impl Layer{
 fn new(hwnd:H)->Result<Self,String>{let dc=unsafe{CreateCompatibleDC(null_mut())};if dc.is_null(){return Err(host::err("pet DC"))}Ok(Self{hwnd,dc,bitmap:null_mut(),old:null_mut(),bits:null_mut(),width:0,height:0,bitmap_scale:None,frame:None,shown:false,last:None,base_alpha:None,shown_crop:None,present:PresentStats::default(),#[cfg(test)] allocations:0,#[cfg(test)] force_full_for_test:false,#[cfg(test)] force_move_failure:false})}
 fn clear_bitmap(&mut self){unsafe{if !self.old.is_null(){SelectObject(self.dc,self.old);}if !self.bitmap.is_null(){DeleteObject(self.bitmap);}}self.old=null_mut();self.bitmap=null_mut();self.bits=null_mut();self.width=0;self.height=0;self.bitmap_scale=None;self.frame=None;self.last=None;self.base_alpha=None;self.shown_crop=None;}
 fn bitmap(&mut self,width:u32,height:u32,scale:u64,exact:bool)->Result<(),String>{
  let previous=(self.bitmap_scale==Some(scale)&&!self.bits.is_null()).then_some((self.width,self.height));
  let (cw,ch)=dib_extent((width,height),previous,exact).ok_or("invalid pet frame dimensions")?;
  if previous==Some((cw,ch)){return Ok(())}
  self.clear_bitmap();
  let info=BitmapInfo{header:BitmapHeader{size:size_of::<BitmapHeader>() as u32,w:cw as i32,h:-(ch as i32),planes:1,bpp:32,compression:0,image_size:0,xppm:0,yppm:0,used:0,important:0},color:0};
  unsafe{self.bitmap=CreateDIBSection(null_mut(),&info,0,&mut self.bits,null_mut(),0);if self.bitmap.is_null()||self.bits.is_null(){self.clear_bitmap();return Err(host::err("pet DIB"))}let old=SelectObject(self.dc,self.bitmap);if old.is_null()||old as isize==-1{self.clear_bitmap();return Err(host::err("pet SelectObject"))}self.old=old;}
  self.width=cw;self.height=ch;self.bitmap_scale=Some(scale);
  #[cfg(test)] {self.allocations+=1;}
  Ok(())
 }
 fn show(&mut self,d:&Draw,exact:bool)->Result<(),String>{self.show_impl::<false>(d,exact,d.alpha)}
 fn show_alpha(&mut self,d:&Draw,exact:bool,alpha:u8)->Result<(),String>{self.show_impl::<true>(d,exact,alpha)}
 // Const tracking specializes the ordinary path: no fade multiplication,
 // bookkeeping or optional metadata writes when interactions are off.
 fn show_impl<const TRACK:bool>(&mut self,d:&Draw,exact:bool,alpha:u8)->Result<(),String>{let f=&d.frame;let needed=(f.width as usize).checked_mul(f.height as usize).and_then(|v|v.checked_mul(4)).ok_or("pet frame overflow")?;if f.pixels.len()!=needed||!d.x.is_finite()||!d.y.is_finite(){return Err("bad pet frame".into())}
  self.bitmap(f.width,f.height,d.scale.to_bits(),exact)?;let key=(d.id,d.scale.to_bits(),f.width,f.height,f.x,f.y);let changed=d.transient||self.frame!=Some(key);
  if changed{
    // A top-down 32-bit DIB's row pitch is its allocated width × 4.
    // Only the visible crop is submitted; ULW psize below is never the
    // capacity. Padding is outside the actual layered window rectangle.
    let row=f.width as usize*4;let pitch=self.width as usize*4;
    unsafe{if row==pitch{copy_nonoverlapping(f.pixels.as_ptr(),self.bits.cast::<u8>(),needed);}else{for y in 0..f.height as usize{copy_nonoverlapping(f.pixels.as_ptr().add(y*row),self.bits.cast::<u8>().add(y*pitch),row);}}}
    self.frame=if d.transient{None}else{Some(key)};
   }
  let dst=((d.x.round() as i32).saturating_add(f.x),(d.y.round() as i32).saturating_add(f.y),alpha);if TRACK{self.base_alpha=Some(d.alpha);self.shown_crop=Some((f.width,f.height));}
  // Existing visible layered-window pixels and identical crop/alpha: a pure
  // translation is not a new image. Avoid asking the compositor to import the
  // same DIB merely for position. Any uncertainty, hide/reset, transient
  // pose, alpha/crop/scale change or failed move still uses the full ULW path.
  if !changed&&self.shown&&host::is_visible(self.hwnd){
   if self.last==Some(dst){self.present.unchanged=self.present.unchanged.saturating_add(1);return Ok(())}
   if !self.bitmap.is_null()&&!self.bits.is_null()&&self.last.is_some_and(|(_,_,a)|a==alpha)&&self.position_only_enabled(){
    if self.move_existing(dst.0,dst.1){
     self.last=Some(dst);self.present.moved=self.present.moved.saturating_add(1);return Ok(())
    }
    self.present.move_fallback=self.present.move_fallback.saturating_add(1);
   }
  }
  let pos=Point{x:dst.0,y:dst.1};let size=Size{w:f.width as i32,h:f.height as i32};let src=Point::default();let blend=Blend{op:0,flags:0,alpha,format:1};
  if unsafe{UpdateLayeredWindow(self.hwnd,null_mut(),&pos,&size,self.dc,&src,0,&blend,2)}==0{return Err(host::err("pet layered update"))}
  self.present.full=self.present.full.saturating_add(1);if !self.shown||!host::is_visible(self.hwnd){unsafe{host::ShowWindow(self.hwnd,4);}}self.shown=true;self.last=Some(dst);Ok(())
 }
 fn position_only_enabled(&self)->bool{
  #[cfg(test)] if self.force_full_for_test{return false;}
  true
 }
 fn move_existing(&mut self,x:i32,y:i32)->bool{
  #[cfg(test)] if self.force_move_failure{return false;}
  // SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER.
  unsafe{SetWindowPos(self.hwnd,null_mut(),x,y,0,0,0x0001|0x0004|0x0010|0x0200)!=0}
 }
 // Re-submit the existing crop/DIB and original base alpha only. No Motion, cache,
 // raster decode, allocation or pixel copy is involved in a text-only transition.
 fn recompose(&mut self,fade:&TextFade)->Result<(),String>{
  let (Some((x,y,last)),Some(base),Some((w,h)))=(self.last,self.base_alpha,self.shown_crop)else{return Ok(())};
  let alpha=fade.alpha(base);if alpha==last||!self.shown||self.bits.is_null()||!host::is_visible(self.hwnd){return Ok(())}
  let pos=Point{x,y};let size=Size{w:w as i32,h:h as i32};let src=Point::default();let blend=Blend{op:0,flags:0,alpha,format:1};
  if unsafe{UpdateLayeredWindow(self.hwnd,null_mut(),&pos,&size,self.dc,&src,0,&blend,2)}==0{return Err(host::err("pet layered alpha update"))}self.present.full=self.present.full.saturating_add(1);self.last=Some((x,y,alpha));Ok(())
 }
 fn forget_fade(&mut self){self.base_alpha=None;self.shown_crop=None;}
 fn hide(&mut self){if self.shown{unsafe{host::ShowWindow(self.hwnd,0);}}self.shown=false;self.last=None;if self.base_alpha.is_some(){self.forget_fade();}}
 fn reset(&mut self){self.frame=None;self.last=None;self.base_alpha=None;self.shown_crop=None;}
}
impl Drop for Layer{fn drop(&mut self){self.hide();self.clear_bitmap();unsafe{DeleteDC(self.dc);}}}
pub(crate) fn outer_wall_side(p:(i32,i32),sc:Screen)->Option<i8>{if p.0<sc.left||p.0>=sc.right||p.1<sc.top||p.1>=sc.bottom{return None}let d0=f64::from(p.0-sc.left);let d1=f64::from(sc.right-1-p.0);let (d,side,x)=if d0<=d1{(d0,-1,sc.left.saturating_sub(1))}else{(d1,1,sc.right)};if d>22.*sc.dpi{return None}if unsafe{MonitorFromPoint(Point{x,y:p.1},0)}.is_null(){Some(side)}else{None}}
pub(crate) fn screen(p:(i32,i32))->Screen{unsafe{let monitor=MonitorFromPoint(Point{x:p.0,y:p.1},2);let mut info=MonitorInfo{size:size_of::<MonitorInfo>() as u32,monitor:Rect::default(),work:Rect::default(),flags:0};let (left,top,right,bottom)=if !monitor.is_null()&&GetMonitorInfoW(monitor,&mut info)!=0{(info.monitor.left,info.monitor.top,info.monitor.right,info.monitor.bottom)}else{(0,0,GetSystemMetrics(0).max(1),GetSystemMetrics(1).max(1))};let(mut x,mut y)=(96u32,96u32);let dpi=if !monitor.is_null()&&GetDpiForMonitor(monitor,0,&mut x,&mut y)>=0{f64::from(x)/96.}else{1.};Screen{key:monitor as usize,left,top,right,bottom,dpi}}}
impl MotionFrames for FrameCache{
 fn frame(&mut self,id:u32,scale:f64)->Result<Rc<Frame>,String>{FrameCache::frame(self,id,scale)}
 fn gait_pose(&mut self,id:u32,scale:f64)->Result<[f64;70],String>{FrameCache::gait_pose(self,id,scale)}
 fn smoothed_frame(&mut self,id:u32,pose:&[f64;70],scale:f64)->Result<Rc<Frame>,String>{FrameCache::smoothed_frame(self,id,pose,scale)}
 fn natural_fun_pose(&mut self,base:&[f64;70],coat:u8,path:&crate::motion::FunTrajectory,u:f64)->Result<[f64;70],String>{crate::fun_pose::pose_with_trajectory(base,coat,path,u)}
 fn end_transition(&mut self){self.end_gait_transition();}
}
pub struct Pet{motion:Motion,cache:FrameCache,audio:AudioPlayer,cat:Layer,yarn:Layer,settings:Settings,audible:bool,settled:Option<SettledFrame>,settled_reused:bool,fade:TextFade,fade_deadline:Option<f64>,last_role_sample:Option<f64>,fade_suspended_no_dib:bool,fun_frame:Option<crate::fun_features::FunFrame>}
impl Pet{
 pub fn new(cat:H,yarn:H)->Result<Self,String>{Ok(Self{motion:Motion::default(),cache:FrameCache::new(),audio:AudioPlayer::new(),cat:Layer::new(cat)?,yarn:Layer::new(yarn)?,settings:Settings::default(),audible:false,settled:None,settled_reused:false,fade:TextFade::default(),fade_deadline:None,last_role_sample:None,fade_suspended_no_dib:false,fun_frame:None})}
 /// Pure presentation change. Next scheduled render applies the new alpha;
 /// neither the active animation nor exact frame/bake identities depend on it.
 pub fn set_opacity_live(&mut self,opacity:u8)->Result<(),String>{
  if !(10..=100).contains(&opacity){return Err("invalid pet opacity".into())}
  self.settings.opacity=opacity;Ok(())
 }
 pub fn config(&mut self,s:&Settings)->Result<(),String>{
  if s.coat>=15||!matches!(s.size,55|78|116)||!(10..=100).contains(&s.opacity){return Err("invalid pet settings".into())}
  let old=self.settings;if old==*s{return Ok(())}
  let target_changed=old.coat!=s.coat||old.size!=s.size;
  let motion_changed=old.coat!=s.coat||old.tight_options()!=s.tight_options();
  if old.enhanced_interaction!=s.enhanced_interaction||old.advanced_text_avoidance!=s.advanced_text_avoidance{
   if !(s.enhanced_interaction||s.advanced_text_avoidance)||old.advanced_text_avoidance!=s.advanced_text_avoidance{self.clear_text(host::now())?;}else{self.fade.reset();self.fade_deadline=None;self.last_role_sample=None;self.fade_suspended_no_dib=false;}
  }
  if old.enhanced_interaction!=s.enhanced_interaction{self.motion.set_enhanced(s.enhanced_interaction);}
  if target_changed&&s.enhanced_interaction{self.motion.reset_enhanced();}
  if target_changed&&(s.enhanced_interaction||s.advanced_text_avoidance){self.fade.reset();self.fade_deadline=None;self.last_role_sample=None;self.fade_suspended_no_dib=false;}
  // Cancel stale work immediately, including settings edits while paused.
  // The next active render requests the real exact DPI/size target. Inactive
  // edits do not create a stale worker for the previous display or animal.
  if target_changed{
   self.settled=None;self.cache.reset_target_resources();self.cache.set_sleep_cache(false);
   self.cat.reset();self.yarn.reset();
  }
  if motion_changed{self.motion.configure(s.coat,TightFollow{enabled:s.tight_follow_enabled(),sit:s.tight_sit,prone:s.tight_prone,wake:s.tight_wake,rest:s.tight_rest,dizzy:s.tight_dizzy,board:s.tight_board});}
  if old.fun_actions!=s.fun_actions{self.motion.set_fun_actions(s.fun_actions);}
  if target_changed{self.motion.cancel_fun_action();self.fun_frame=None;}
  if !s.cat_wand||target_changed{self.motion.set_lure_target(None);}
  self.cache.set_baked(s.baked);
  self.cache.set_on_demand(s.cache_on_demand&&!s.baked);
  if target_changed&&s.baked{self.cache.defer_cold_bake();}
  self.settings=*s;
  if old.sounds&&!s.sounds{self.stop()}
  Ok(())
 }
 fn cue(&mut self,s:SoundCue){if s.stop_happy{self.audio.stop_happy();}if s.start_happy&&self.settings.sounds&&self.audible{self.audio.turn(self.settings.coat,2.6);}}
 pub fn render(&mut self,p:(i32,i32),t:f64,dt:f64)->Result<f64,String>{let target=screen(p);let anchor=self.motion.placement_screen_point(p,t,self.settings.size,target);let sc=if target.contains(anchor){target}else{screen(anchor)};if self.settings.baked||self.settings.cache_on_demand{self.cache.set_target(self.settings.coat,sc.scale(self.settings.size));}let settings=self.settings;let cache=&mut self.cache;let step=self.motion.tick_with_screens(p,t,dt,sc,target,settings.coat,settings.size,settings.opacity,settings.sounds&&self.audible,&mut ReuseSettled{supply:&mut *cache,settled:self.settled.as_ref()})?;self.settled_reused=self.settled.as_ref().is_some_and(|s|s.same_draw(&step.cat));self.settled=if step.period==0.&&step.yarn.is_none(){SettledFrame::from_draw(&step.cat)}else{None};cache.set_sleep_cache(self.motion.deep_sleep());self.cue(step.cues);self.prepare_fade_for_draw(step.period);self.present_cat(&step.cat,step.period==0.)?;self.motion.confirm_presented();if settings.pawprints{self.fun_frame=Some(crate::fun_features::FunFrame{id:step.cat.id,scale:step.cat.scale,x:step.cat.x,y:step.cat.y,transient:step.cat.transient});}else{self.fun_frame=None;}if let Some(yarn)=step.yarn{let was_hidden=!self.yarn.shown;if (settings.enhanced_interaction||settings.advanced_text_avoidance)&&!self.fade_suspended_no_dib{self.yarn.show_alpha(&yarn,false,self.fade.alpha(yarn.alpha))?;}else{self.yarn.show(&yarn,false)?;}if was_hidden{unsafe{SetWindowPos(self.cat.hwnd,-1isize as H,0,0,0,0,0x1|0x2|0x10|0x200);}}}else{self.yarn.hide();}Ok(step.period)}
 // Legacy zero-period sleep may deliberately discard an oversized frame
 // and DIB. Present undecayed user alpha BEFORE release; if the backing
 // pixels are no longer available, a stationary text role must not dim it.
 fn prepare_fade_for_draw(&mut self,period:f64){
  if !self.settings.enhanced_interaction&&!self.settings.advanced_text_avoidance{return}
  self.fade_suspended_no_dib=period==0.&&self.settled.is_none();
  if self.fade_suspended_no_dib{self.fade.reset();self.fade_deadline=None;self.last_role_sample=None;self.cat.forget_fade();self.yarn.forget_fade();}
 }
 fn present_cat(&mut self,d:&Draw,exact:bool)->Result<(),String>{if (self.settings.enhanced_interaction||self.settings.advanced_text_avoidance)&&!self.fade_suspended_no_dib{self.cat.show_alpha(d,exact,self.fade.alpha(d.alpha))}else{self.cat.show(d,exact)}}
 pub(crate) fn set_orbit_blocked(&mut self,blocked:bool,t:f64){self.motion.set_orbit_blocked(blocked,t);}
 pub(crate) fn cancel_orbit(&mut self,t:f64){self.motion.cancel_orbit(t);}
 pub(crate) fn next_fade_deadline(&self)->Option<f64>{self.fade_deadline}
 pub(crate) fn observe_text(&mut self,t:f64,present:bool)->Result<(),String>{self.observe_text_with(t,present,None)}
 /// Only the optional local context adapter supplies a role here. Otherwise
 /// the original I-beam-only Win32 sampler and cadence are preserved.
 pub(crate) fn observe_text_context(&mut self,t:f64,present:bool,role:CursorTextRole)->Result<(),String>{self.observe_text_with(t,present,Some(role))}
 fn observe_text_with(&mut self,t:f64,present:bool,role:Option<CursorTextRole>)->Result<(),String>{
  if !(self.settings.enhanced_interaction||self.settings.advanced_text_avoidance)||self.fade_suspended_no_dib{return Ok(())}
  // Do not poll a stable, fully visible normal pointer at render frequency.
  // Confirmations/ramps use their fresh deadlines; stable dimmed text keeps
  // quicker restoration sampling without caching system cursor handles.
  let sample_gap=if self.fade_deadline.is_none()&&self.fade.factor_byte()==255{1./16.}else{1./30.};
  if !self.fade_deadline.is_some_and(|d|t>=d)&&self.last_role_sample.is_some_and(|last|t>=last&&t-last<sample_gap){return Ok(())}self.last_role_sample=Some(t);
  // Only an actual visible standard I-beam role; other cursors are safe no-ops.
  let changed=self.fade.update(true,role.unwrap_or_else(sample_cursor_role),t);self.fade_deadline=self.fade.next_deadline(t);
  if changed&&present{self.cat.recompose(&self.fade)?;self.yarn.recompose(&self.fade)?;}Ok(())
 }
 pub(crate) fn clear_text(&mut self,t:f64)->Result<(),String>{let changed=self.fade.update(false,CursorTextRole::Unavailable,t);self.fade_deadline=None;self.last_role_sample=None;self.fade_suspended_no_dib=false;if changed{self.cat.recompose(&self.fade)?;self.yarn.recompose(&self.fade)?;}self.cat.forget_fade();self.yarn.forget_fade();Ok(())}
 pub fn set_cap_hz(&mut self,hz:u32){self.motion.set_cap_hz(hz);}
 pub fn screen_key(&self)->Option<usize>{self.motion.screen_key()}
 pub fn play(&mut self,action:i32,t:f64){if let Some(cue)=self.motion.trigger(action,t){self.cue(cue);}}
 pub fn drag(&mut self,d:bool,t:f64){self.motion.set_drag(d,t);}
 pub(crate) fn set_contextual_drag(&mut self,reach:bool){self.motion.set_contextual_drag(reach);}
 #[cfg(test)]pub(crate) fn contextual_reach_for_test(&self)->bool{self.motion.contextual_reach_for_test()}
 /// Geometry of only our displayed layers; no foreign window contents are inspected.
 pub(crate) fn visible_context_bounds(&self)->Option<ScreenRect>{
  fn bounds(layer:&Layer)->Option<ScreenRect>{if !layer.shown{return None;}let(x,y,_)=layer.last?;let(w,h)=layer.shown_crop?;Some(ScreenRect{left:x,top:y,right:x.saturating_add(w as i32),bottom:y.saturating_add(h as i32)})}
  match(bounds(&self.cat),bounds(&self.yarn)){(Some(a),Some(b))=>Some(ScreenRect{left:a.left.min(b.left),top:a.top.min(b.top),right:a.right.max(b.right),bottom:a.bottom.max(b.bottom)}),(Some(r),None)|(None,Some(r))=>Some(r),_=>None}
 }
 pub fn reset(&mut self){self.fun_frame=None;self.motion.cancel_fun_action();self.motion.set_lure_target(None);self.fade.reset();self.fade_deadline=None;self.last_role_sample=None;self.fade_suspended_no_dib=false;self.settled=None;self.cache.set_sleep_cache(false);self.cache.end_gait_transition();self.motion.reset_screen();self.cat.reset();self.yarn.hide();self.yarn.reset();}
 // Retain exactly the displayed immutable legacy sleep frame and its DIB
 // within a 1 MiB combined cap; discard the rest of the realtime LRU.
 pub fn settle_static_sleep(&mut self)->bool{self.cache.end_gait_transition();self.cache.clear();if self.settled.is_none(){self.cat.clear_bitmap();}self.yarn.clear_bitmap();!self.settled_reused}
 pub fn clear(&mut self){self.settled=None;self.cache.end_gait_transition();self.cache.clear();self.cat.clear_bitmap();self.yarn.clear_bitmap();}
 pub fn release_render_resources(&mut self){self.cache.end_gait_transition();self.cache.release_native();}
 pub fn hide(&mut self){self.fun_frame=None;self.motion.cancel_fun_action();self.motion.set_lure_target(None);self.fade.reset();self.fade_deadline=None;self.last_role_sample=None;self.fade_suspended_no_dib=false;self.cat.hide();self.yarn.hide();}
 pub fn stop(&mut self){self.audio.reset_device();self.motion.stop_happy();}
 pub fn cancel_bake(&mut self){self.cache.cancel();}
 pub fn poll_bake(&mut self)->BakeStatus{self.cache.poll()}
 pub fn bake_delay_remaining(&self)->Option<std::time::Duration>{self.cache.bake_delay_remaining()}
 pub fn rest_observed(&self)->bool{self.motion.rest_observed()}
 pub fn deep_sleep(&self)->bool{self.motion.deep_sleep()}
 pub fn diagnostic_cache(&self)->(usize,usize){self.cache.diagnostic_cache()}
 pub(crate) fn diagnostic_present(&self)->PresentStats{self.cat.present.combined(self.yarn.present)}
 pub fn disk_cache_stats(&self)->crate::cache::DiskCacheStats{self.cache.disk_cache_stats()}
 pub fn request_disk_cache_overview(&mut self)->Result<(),String>{self.cache.request_disk_cache_overview()}
 pub fn poll_disk_cache_overview(&mut self)->Option<Result<crate::cache::CacheOverview,String>>{self.cache.poll_disk_cache_overview()}
 pub fn begin_disk_cache_cleanup(&mut self)->Result<(),String>{self.cache.begin_disk_cache_cleanup()}
 pub fn poll_disk_cache_cleanup(&mut self)->Option<Result<crate::cache::CleanupReport,String>>{self.cache.poll_disk_cache_cleanup()}
 pub fn disk_cache_cleanup_active(&self)->bool{self.cache.disk_cache_cleanup_active()}
 pub fn bake_error(&self)->Option<String>{self.cache.bake_error()}

 pub fn fun_frame(&self)->Option<crate::fun_features::FunFrame>{self.fun_frame}
 pub(crate) fn world_anchor(&self)->Option<(f64,f64)>{self.motion.world_anchor()}
 pub(crate) fn request_fun_action_at(&mut self,a:crate::fun_pose::Action,t:f64,p:(i32,i32))->bool{self.motion.request_fun_action_at(a,t,p)}
 pub(crate) fn request_wall_action_at(&mut self,t:f64,p:(i32,i32),side:i8)->bool{self.motion.request_wall_action_at(t,p,side)}
 pub(crate) fn cancel_fun_action(&mut self){self.motion.cancel_fun_action();}
 pub(crate) fn fun_text_safe(&self)->bool{self.fade.factor_byte()==255&&matches!(sample_cursor_role(),CursorTextRole::Other)}
 pub(crate) fn set_lure_target(&mut self,p:Option<(f64,f64)>){self.motion.set_lure_target(p);}
 pub fn state(&self)->PetState{PetState{x:self.motion.last.0,y:self.motion.last.1,drag:self.motion.drag as i32,dpi:self.motion.dpi}}
 pub fn set_audible(&mut self,value:bool){if self.audible&&!value{self.stop();}self.audible=value;}
 pub fn preview_sound(&mut self,coat:u8,t:f64){if coat<15&&self.settings.sounds&&self.audible{self.audio.call(coat,true,t,true);}}
 pub fn trim_audio(&mut self){self.audio.trim_idle();}
 pub fn reset_audio_device(&mut self){self.audio.reset_device();self.motion.stop_happy();}
 pub fn volume(&mut self,up:bool,audible:bool,t:f64){self.set_audible(audible);if self.motion.drag{return}self.play(14,t);if self.settings.sounds&&self.audible{self.audio.call(self.settings.coat,up,t,audible);}}
}
impl Drop for Pet{fn drop(&mut self){self.cache.cancel();self.stop();self.hide();}}

#[cfg(test)]
mod dib_native_tests{
 use super::*;
 use crate::render::{self,Clip,RenderSession,DIB_SLACK_BYTES};
 use sha2::{Digest,Sha256};
 use std::io::Write;
 fn actual_visible_sha(layer:&Layer,d:&Draw)->String{
  let f=&d.frame;let row=f.width as usize*4;let pitch=layer.width as usize*4;
  assert!(layer.width>=f.width&&layer.height>=f.height);
  let mut rect=Rect::default();assert_ne!(unsafe{GetWindowRect(layer.hwnd,&mut rect)},0);
  let x=(d.x.round()as i32).saturating_add(f.x);let y=(d.y.round()as i32).saturating_add(f.y);
  assert_eq!((rect.left,rect.top,rect.right,rect.bottom),(x,y,x+f.width as i32,y+f.height as i32));
  assert_eq!(layer.last,Some((x,y,d.alpha)));
  let mut h=Sha256::new();
  // Hash actual native window rect, original crop, submitted source alpha
  // and the exact visible source BGRA (not inaccessible compositor pixels).
  for i in [rect.left,rect.top,rect.right,rect.bottom,f.x,f.y,f.width as i32,f.height as i32]{h.update(i.to_le_bytes());}
  h.update([layer.last.unwrap().2]);
  for j in 0..f.height as usize{
   let actual=unsafe{std::slice::from_raw_parts(layer.bits.cast::<u8>().add(j*pitch),row)};
   assert!(actual==&f.pixels[j*row..(j+1)*row],"visible BGRA stride/copy mismatch row {j}");
   h.update(actual);
  }
  format!("{:x}",h.finalize())
 }
 #[test]
 fn native_position_only_exact_crop_alpha_hidden_transient_and_failure(){
  let _pack=crate::initialize_asset_runtime().unwrap();
  let host=host::Host::new(true).unwrap();
  let mut reference=Layer::new(host.cat).unwrap();reference.force_full_for_test=true;
  let mut candidate=Layer::new(host.yarn).unwrap();
  let mut session=RenderSession::new().unwrap();
  let mut samples=0usize;
  let mut digest=Sha256::new();
  // Exercise actual official-pack silhouettes including odd sizes, five
  // native DPI factors, several species; no generated replacement assets.
  for coat in [0,7,14]{for size in [55u16,78,116]{for dpi in [1.,1.25,1.5,1.75,2.]{
   let scale=dpi*f64::from(size)/200.;
   let id=render::sprite_id(coat,Clip::Sit,-0.7853981633974483,0.27);
   let f=Rc::new(session.render(id,scale).unwrap());
   let mut d=Draw{id,scale,frame:f,x:310.25,y:290.75,alpha:177,transient:false};
   reference.show(&d,false).unwrap();candidate.show(&d,false).unwrap();let alloc=candidate.allocations;
   for i in 1..=6{
    d.x=310.25+f64::from(i*3);d.y=290.75-f64::from(i*2);
    let moves=candidate.present.moved;let full=candidate.present.full;
    reference.show(&d,false).unwrap();candidate.show(&d,false).unwrap();
    assert_eq!(candidate.present.moved,moves+1);assert_eq!(candidate.present.full,full);
    assert_eq!(candidate.allocations,alloc);
    let a=actual_visible_sha(&reference,&d);let b=actual_visible_sha(&candidate,&d);
    assert_eq!(a,b,"native position/source mismatch coat={coat} size={size} dpi={dpi} move={i}");
    digest.update(a.as_bytes());samples+=1;
   }
   let unchanged=candidate.present.unchanged;candidate.show(&d,false).unwrap();
   assert_eq!(candidate.present.unchanged,unchanged+1);
   d.alpha=95;d.x+=2.;let full=candidate.present.full;
   reference.show(&d,false).unwrap();candidate.show(&d,false).unwrap();assert_eq!(candidate.present.full,full+1);
   assert_eq!(actual_visible_sha(&reference,&d),actual_visible_sha(&candidate,&d));
  }}}
  let mut d=Draw{id:91,scale:0.39,frame:Rc::new(Frame::from_pixels(5,7,-2,-3,vec![20;5*7*4]).unwrap()),x:340.,y:290.,alpha:132,transient:false};
  reference.show(&d,true).unwrap();candidate.show(&d,true).unwrap();
  let mut full=candidate.present.full;
  d.frame=Rc::new(Frame::from_pixels(5,7,-1,-3,vec![20;5*7*4]).unwrap());
  reference.show(&d,true).unwrap();candidate.show(&d,true).unwrap();full+=1;assert_eq!(candidate.present.full,full);
  assert_eq!(actual_visible_sha(&reference,&d),actual_visible_sha(&candidate,&d));
  d.transient=true;d.x+=11.;reference.show(&d,true).unwrap();candidate.show(&d,true).unwrap();full+=1;assert_eq!(candidate.present.full,full);
  assert_eq!(actual_visible_sha(&reference,&d),actual_visible_sha(&candidate,&d));
  d.transient=false;reference.show(&d,true).unwrap();candidate.show(&d,true).unwrap();full+=1;assert_eq!(candidate.present.full,full);
  // Simulate failed native move; the successful path above uses actual SetWindowPos.
  candidate.force_move_failure=true;let failures=candidate.present.move_fallback;d.y+=9.;
  reference.show(&d,true).unwrap();candidate.show(&d,true).unwrap();full+=1;
  assert_eq!(candidate.present.full,full);assert_eq!(candidate.present.move_fallback,failures+1);
  assert_eq!(actual_visible_sha(&reference,&d),actual_visible_sha(&candidate,&d));candidate.force_move_failure=false;
  reference.hide();candidate.hide();d.x+=9.;reference.show(&d,true).unwrap();candidate.show(&d,true).unwrap();full+=1;assert_eq!(candidate.present.full,full);
  assert_eq!(actual_visible_sha(&reference,&d),actual_visible_sha(&candidate,&d));
  d.scale=0.40;reference.show(&d,true).unwrap();candidate.show(&d,true).unwrap();full+=1;assert_eq!(candidate.present.full,full);
  assert_eq!(actual_visible_sha(&reference,&d),actual_visible_sha(&candidate,&d));
  assert_eq!(samples,270);assert_eq!(candidate.present.moved,samples as u64);assert_eq!(reference.present.moved,0);
  assert!(reference.present.full>candidate.present.full);
  println!("POSITION_NATIVE_PROOF samples={samples} sha={:x} baseline={:?} candidate={:?}",digest.finalize(),reference.present,candidate.present);
 }
 #[test]
 fn native_text_fade_recomposes_retained_crop_without_render_or_allocation(){
  let host=host::Host::new(true).unwrap();let mut layer=Layer::new(host.cat).unwrap();
  let mut d=Draw{id:1,scale:0.39,frame:Rc::new(Frame::from_pixels(5,7,-2,-3,vec![10;5*7*4]).unwrap()),x:311.5,y:275.5,alpha:177,transient:false};
  let mut fade=TextFade::default();layer.show(&d,true).unwrap();assert!(layer.base_alpha.is_none()&&layer.shown_crop.is_none(),"classic presentation tracks fade metadata");layer.show_alpha(&d,true,d.alpha).unwrap();let ptr=layer.bits;let alloc=layer.allocations;
  let baseline=actual_visible_sha(&layer,&d);
  for i in 0..=30{fade.update(true,CursorTextRole::Text,i as f64/60.);}
  assert!(fade.factor_byte()<255);layer.recompose(&fade).unwrap();
  let original=d.alpha;d.alpha=fade.alpha(original);let dimmed=actual_visible_sha(&layer,&d);
  assert_ne!(baseline,dimmed);assert_eq!(layer.base_alpha,Some(original));
  for _ in 0..3{layer.recompose(&fade).unwrap();assert_eq!(dimmed,actual_visible_sha(&layer,&d));}
  // Live user opacity remains the unmodified base; the automatic factor is
  // recomputed from it, never from the already-composed ULW opacity.
  d.alpha=91;layer.show_alpha(&d,true,fade.alpha(d.alpha)).unwrap();assert_eq!(layer.base_alpha,Some(91));d.alpha=fade.alpha(91);assert_ne!(dimmed,actual_visible_sha(&layer,&d));
  fade.update(false,CursorTextRole::Unavailable,0.6);layer.recompose(&fade).unwrap();d.alpha=91;let _=actual_visible_sha(&layer,&d);
  assert_eq!(layer.allocations,alloc);assert_eq!(layer.bits,ptr);
  layer.hide();layer.recompose(&fade).unwrap();assert!(!layer.shown);assert!(layer.last.is_none());
 }
 #[test]
 fn native_advanced_candidate_context_presents_and_restores_same_dib(){
  let host=host::Host::new(true).unwrap();let mut pet=Pet::new(host.cat,host.yarn).unwrap();
  let mut s=Settings::default();s.advanced_text_avoidance=true;s.enhanced_interaction=false;pet.config(&s).unwrap();
  let d=Draw{id:17,scale:0.78,frame:Rc::new(Frame::from_pixels(40,32,-20,-16,vec![12;40*32*4]).unwrap()),x:400.,y:380.,alpha:177,transient:false};
  pet.prepare_fade_for_draw(1./60.);pet.present_cat(&d,true).unwrap();
  let bounds=pet.visible_context_bounds().expect("visible crop metadata");
  assert_eq!((bounds.left,bounds.top,bounds.right,bounds.bottom),(380,364,420,396));
  let ptr=pet.cat.bits;let alloc=pet.cat.allocations;
  for frame in 0..=80{pet.observe_text_context(frame as f64/120.,true,CursorTextRole::CandidateOverlap).unwrap();}
  assert_eq!(pet.fade.factor_byte(),30);assert_eq!(pet.cat.last.unwrap().2,pet.fade.alpha(177));assert_eq!(pet.cat.base_alpha,Some(177));
  // Turning off this independent option, without enhanced text mode, must
  // restore the original alpha on the real native DIB immediately.
  s.advanced_text_avoidance=false;pet.config(&s).unwrap();assert_eq!(pet.cat.last.unwrap().2,177);
  assert_eq!(pet.cat.bits,ptr);assert_eq!(pet.cat.allocations,alloc);
  println!("NATIVE_CANDIDATE_PRESENTATION alpha 30/255, original alpha restored, same native DIB and allocation count");
 }
 #[test]
 fn native_oversized_static_sleep_restores_original_alpha_before_dib_reclaim(){
  let host=host::Host::new(true).unwrap();let mut pet=Pet::new(host.cat,host.yarn).unwrap();
  pet.settings.enhanced_interaction=true;
  let d=Draw{id:7,scale:1.16,frame:Rc::new(Frame::from_pixels(480,480,-240,-240,vec![32;480*480*4]).unwrap()),x:400.,y:380.,alpha:137,transient:false};
  assert!(SettledFrame::from_draw(&d).is_none(),"fixture must exceed the unchanged 1 MiB combined budget");
  for i in 0..=30{pet.fade.update(true,CursorTextRole::Text,i as f64/60.);}
  assert!(pet.fade.factor_byte()<255);
  pet.present_cat(&d,true).unwrap();assert_eq!(pet.cat.last.unwrap().2,pet.fade.alpha(d.alpha));assert_ne!(pet.cat.last.unwrap().2,d.alpha);
  // The real render path calls this before drawing a zero-period sleep
  // with no retained SettledFrame. Its subsequent release must not leave
  // stale dimming in a native window for which we no longer own a DIB.
  pet.prepare_fade_for_draw(0.);assert!(pet.fade_suspended_no_dib);assert_eq!(pet.fade.factor_byte(),255);
  pet.present_cat(&d,true).unwrap();assert_eq!(pet.cat.last.unwrap().2,d.alpha);assert!(pet.cat.base_alpha.is_none());
  pet.settle_static_sleep();assert!(pet.cat.bitmap.is_null());assert!(pet.cat.last.is_none());
  pet.observe_text(1.,true).unwrap();assert!(pet.next_fade_deadline().is_none());assert_eq!(pet.fade.factor_byte(),255);
  pet.prepare_fade_for_draw(1./60.);assert!(!pet.fade_suspended_no_dib);
 }
 #[test]
 fn native_bounded_dib_matches_exact_window_and_stride(){
  let pack=crate::initialize_asset_runtime().unwrap();let host=host::Host::new(true).unwrap();
  let mut old=Layer::new(host.cat).unwrap();let mut new=Layer::new(host.yarn).unwrap();let mut session=RenderSession::new().unwrap();
  let mut proof=std::env::var_os("CHASEPAW_DIB_PROOF").map(|p|std::io::BufWriter::new(std::fs::File::create(p).unwrap()));
  if let Some(f)=proof.as_mut(){writeln!(f,"size,dpi,scale_bits,clip,id,crop_x,crop_y,width,height,dst_x,dst_y,alpha,baseline_sha256,candidate_sha256,baseline_allocations,candidate_allocations").unwrap();}
  let mut samples=0usize;
  // 48 is a renderer diagnostic scale; the existing UI still offers 55/78/116.
  for size in [48u16,55,78,116]{for dpi in [1.,1.25,1.5,1.75,2.]{
   let scale=dpi*f64::from(size)/200.;let prior=(old.allocations,new.allocations);
   for (clip,n) in [(Clip::Walk,24u32),(Clip::Run,20u32)]{for i in 0..n{
    let id=render::sprite_id(0,clip,-0.7853981633974483,f64::from(i)/f64::from(n));
    let frame=Rc::new(session.render(id,scale).unwrap());
    let alpha=[26u8,158,255][i as usize%3];
    let d=Draw{id,scale,frame,x:320.25+f64::from(i%7),y:300.75+f64::from(i%5),alpha,transient:false};
    old.show(&d,true).unwrap();new.show(&d,false).unwrap();
    assert_eq!((old.width,old.height),(d.frame.width,d.frame.height));
    let slack=(u64::from(new.width)*u64::from(new.height)-u64::from(d.frame.width)*u64::from(d.frame.height))*4;
    assert!(slack<=DIB_SLACK_BYTES,"allocated padding over budget");
    let a=actual_visible_sha(&old,&d);let b=actual_visible_sha(&new,&d);
    assert_eq!(a,b,"size {size} dpi {dpi} {clip:?} id {id:08x}");
    if let Some(f)=proof.as_mut(){let (x,y,alpha)=new.last.unwrap();writeln!(f,"{size},{dpi},{:016x},{clip:?},{id:08x},{},{},{},{},{x},{y},{alpha},{a},{b},{},{}",scale.to_bits(),d.frame.x,d.frame.y,d.frame.width,d.frame.height,old.allocations,new.allocations).unwrap();}
    samples+=1;
   }}
   assert!(new.allocations-prior.1<old.allocations-prior.0,"no capacity reuse size {size} dpi {dpi}");
  }}
  // Actual legacy static sleep frame: precise size preserves the existing
  // 1 MiB settled frame + DIB budget, and pure position/alpha changes reuse it.
  let scale=0.39;let id=render::sprite_id(2,Clip::Sleep,-0.7853981633974483,0.);let frame=Rc::new(session.render(id,scale).unwrap());
  let mut d=Draw{id,scale,frame,x:321.25,y:303.75,alpha:255,transient:false};
  old.show(&d,true).unwrap();new.show(&d,true).unwrap();assert_eq!((new.width,new.height),(d.frame.width,d.frame.height));
  assert_eq!(actual_visible_sha(&old,&d),actual_visible_sha(&new,&d));
  assert!(SettledFrame::from_draw(&d).is_some());
  let count=new.allocations;
  for i in 0..8{d.x=321.25+f64::from(i%2);d.alpha=158+i as u8;old.show(&d,true).unwrap();new.show(&d,true).unwrap();assert_eq!(actual_visible_sha(&old,&d),actual_visible_sha(&new,&d));}
  assert_eq!(count,new.allocations,"static alpha/position changed backing DIB");
  assert!(new.allocations<old.allocations);
  println!("native layered crop/position/alpha & visible BGRA SHA exact: {samples} gait samples, 20 size/DPI-scale combinations; exact old allocations {}, bounded candidate allocations {}; 9 static sleep checks",old.allocations,new.allocations);
  new.clear_bitmap();assert!(new.bitmap.is_null()&&new.bits.is_null()&&new.bitmap_scale.is_none()&&new.frame.is_none()&&new.last.is_none());drop(pack);
 }
}
