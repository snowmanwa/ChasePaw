// QA only; ordinary App run loop. Never ship this instrumented binary.
#[cfg(windows)]
mod qa_scroll_app {
 use super::*;
 use std::{io::Write,mem::{self,size_of},path::PathBuf,time::{Instant,SystemTime,UNIX_EPOCH}};
 #[repr(C)]struct Counters{cb:u32,faults:u32,peak_ws:usize,ws:usize,peak_paged:usize,paged:usize,peak_nonpaged:usize,nonpaged:usize,pagefile:usize,peak_pagefile:usize,private:usize}
 #[repr(C)]#[derive(Default)]struct FT{lo:u32,hi:u32}
 impl FT{fn ticks(&self)->u64{u64::from(self.lo)|(u64::from(self.hi)<<32)}}
 #[link(name="psapi")]extern "system"{fn GetProcessMemoryInfo(h:H,c:*mut Counters,n:u32)->i32;}
 #[link(name="kernel32")]extern "system"{fn GetCurrentProcess()->H;fn GetProcessTimes(p:H,c:*mut FT,e:*mut FT,k:*mut FT,u:*mut FT)->i32;}
 #[link(name="user32")]extern "system"{fn GetGuiResources(p:H,flags:u32)->u32;fn PostMessageW(w:H,m:u32,a:usize,b:isize)->i32;fn IsWindow(w:H)->i32;}
 fn stats()->Result<[u64;7],String>{unsafe{
  let h=GetCurrentProcess();let mut p:Counters=mem::zeroed();p.cb=size_of::<Counters>()as u32;let n=p.cb;
  let(mut c,mut e,mut k,mut u)=(FT::default(),FT::default(),FT::default(),FT::default());
  if GetProcessMemoryInfo(h,&mut p,n)==0||GetProcessTimes(h,&mut c,&mut e,&mut k,&mut u)==0{return Err("QA process counters unavailable".into())}
  Ok([k.ticks().saturating_add(u.ticks()),p.private as u64,p.ws as u64,p.peak_pagefile as u64,p.peak_ws as u64,u64::from(GetGuiResources(h,0)),u64::from(GetGuiResources(h,1))])
 }}
 pub(super) struct Probe{
  dir:PathBuf,file:std::fs::File,trace:std::fs::File,stage:u8,mark:Instant,start:Instant,next_sample:f64,full:bool,steps:usize,hwnd:usize
 }
 impl Probe{
  pub(super) fn new()->Result<Self,String>{
   let dir=PathBuf::from(std::env::var_os("CHASEPAW_SCROLL_QA_OUT").ok_or("missing QA path")?);
   let mode=std::env::var("CHASEPAW_SCROLL_IDLE_MODE").map_err(|_|"missing mode")?;
   let full=match mode.as_str(){"realtime"=>false,"full"=>true,_=>return Err("bad idle mode".into())};
   std::fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
   let mut file=std::fs::File::create(dir.join("phase.csv")).map_err(|e|e.to_string())?;
   writeln!(file,"pid,unix_ms,elapsed_us,phase,edge,phase_us,cpu_100ns,private_bytes,working_set,peak_commit,peak_working_set,gdi,user,settings_open,settings_hwnd_alive,bake_state,layout_dpi,actual_dpi,backdrop,scroll,scroll_max,offset_px,anchors,refresh_hz").map_err(|e|e.to_string())?;
   let mut trace=std::fs::File::create(dir.join("idle-timer-paint.csv")).map_err(|e|e.to_string())?;
   writeln!(trace,"phase,events,scroll_timer4,preview_timer3,main_paint,panel_paint,child_paint").map_err(|e|e.to_string())?;
   let now=Instant::now();Ok(Self{dir,file,trace,stage:0,mark:now,start:now,next_sample:1.,full,steps:0,hwnd:0})
  }
  pub(super) fn release_mouse_on_qa_error(&mut self,_a:&App){} // no physical or keyboard input injection
  fn row(&mut self,a:&App,phase:&str,edge:&str)->Result<(),String>{
   let s=stats()?;let ms=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|"system clock before epoch")?.as_millis();
   let v=a.dialog.as_ref().filter(|d|d.is_open()).map(|d|d.qa_scroll_view()).transpose()?;
   let open=v.is_some();let alive=self.hwnd!=0&&unsafe{IsWindow(self.hwnd as H)}!=0;
   let (dpi,actual,backdrop,scroll,max,px,anchors)=v.map_or((0,0,false,0,0,i32::MIN,0),|v|(v.dpi,v.actual_dpi,v.glass,v.scroll,v.max,v.offset_px,v.anchors));
   writeln!(self.file,"{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",std::process::id(),ms,self.start.elapsed().as_micros(),phase,edge,self.mark.elapsed().as_micros(),s[0],s[1],s[2],s[3],s[4],s[5],s[6],open,alive,a.bake.state,dpi,actual,backdrop,scroll,max,px,anchors,a.display_hz).map_err(|e|e.to_string())?;
   self.file.flush().map_err(|e|e.to_string())?;Ok(())
  }
  fn begin(&mut self,a:&App,phase:&str,stage:u8)->Result<(),String>{
   self.stage=stage;self.mark=Instant::now();self.next_sample=1.;
   self.row(a,phase,"begin")
  }
  fn periodic(&mut self,a:&App,phase:&str,seconds:f64)->Result<bool,String>{
   let t=self.mark.elapsed().as_secs_f64();
   if t>=seconds {self.row(a,phase,"end")?;return Ok(true)}
   if t>=self.next_sample{self.row(a,phase,"sample")?;self.next_sample=t.floor()+1.;}
   Ok(false)
  }
  fn trace_finish(&mut self,phase:&str)->Result<usize,String>{
   let c=modern_settings::qa_idle_end();
   writeln!(self.trace,"{phase},{},{},{},{},{},{}",c[0],c[1],c[2],c[3],c[4],c[5]).map_err(|e|e.to_string())?;
   self.trace.flush().map_err(|e|e.to_string())?;Ok(c[1]as usize)
  }
  fn wheel(a:&App,delta:i32)->Result<(),String>{
   let v=a.dialog.as_ref().ok_or("dialog missing")?.qa_scroll_view()?;
   if unsafe{PostMessageW(v.panel as H,0x020a,((delta as i16 as u16 as u32)<<16)as usize,v.xy)}==0{return Err("actual queued WM_MOUSEWHEEL rejected".into())}Ok(())
  }
  pub(super) fn tick(&mut self,a:&mut App)->Result<(),String>{
   let elapsed=self.mark.elapsed().as_secs_f64();
   match self.stage{
    0=>{
     if a.settings.baked!=self.full||a.settings.cache_on_demand||a.settings.cursor_theme||a.settings.updates||a.settings.auto_quiet||a.settings.sounds||a.settings.coat!=0||a.settings.size!=78{return Err("isolated fixture mismatch".into())}
     if self.full&&a.bake.state==3{return Err("full cache bake failed".into())}
     if elapsed>240.{return Err("cache ready timed out".into())}
     if !self.full||a.bake.state==2 {self.mark=Instant::now();self.stage=1;}
    }
    1 if elapsed>=10.=>{self.begin(a,"closed_pre",2)?;}
    2=>{if self.periodic(a,"closed_pre",20.)?{
     a.open_dialog();let d=a.dialog.as_mut().filter(|d|d.is_modern()&&d.is_open()).ok_or("normal app did not open real settings HWND")?;
     self.hwnd=d.hwnd().0 as usize;
     modern_settings::qa_scroll_set_motion(1);
     d.qa_scroll_select(1,false,false,true)?;d.qa_scroll_pointer_role(0)?;
     let v=d.qa_scroll_view()?;if v.scroll!=0||v.max<384||v.anchors==0{return Err("Pointer scroll fixture unavailable".into())}
     self.mark=Instant::now();self.stage=3;
    }}
    3 if elapsed>=5.=>{modern_settings::qa_idle_begin();self.begin(a,"open_pre",4)?;}
    4=>{if self.periodic(a,"open_pre",20.)?{
     self.trace_finish("open_pre")?;
     modern_settings::qa_idle_begin();
     self.steps=0;self.begin(a,"scroll_active",5)?;
    }}
    5=>{
     // One real queued wheel input per 100ms, 8 down + 8 up. Do not
     // synthesize intermediate positions or force a paint.
     if self.steps<16&&elapsed>=self.steps as f64*0.1{
      Self::wheel(a,if self.steps<8{-120}else{120})?;self.steps+=1;
     }
     if self.steps==16&&elapsed>=2.1{
      let v=a.dialog.as_ref().ok_or("dialog missing")?.qa_scroll_view()?;
      if v.scroll!=0||v.scrollbar_pos!=0||v.layout_errors!=0{return Err("idle fixture scroll endpoint incorrect".into())}
      self.row(a,"scroll_active","end")?;self.trace_finish("scroll_active")?;
      modern_settings::qa_idle_begin();self.begin(a,"open_post",6)?;
     }
    }
    6=>{if self.periodic(a,"open_post",20.)?{
     self.trace_finish("open_post")?;
     Self::wheel(a,-120)?;self.mark=Instant::now();self.stage=7;
    }}
    7 if elapsed>=0.045=>{
     let v=a.dialog.as_ref().ok_or("settings vanished before close")?.qa_scroll_view()?;
     std::fs::write(self.dir.join("close-offset.txt"),format!("offset={} anim_expected={} actual_dpi={} layout_dpi={} backdrop={}\n",v.scroll,modern_settings::QA_SCROLL_HAS_ANIMATION,v.actual_dpi,v.dpi,v.glass)).map_err(|e|e.to_string())?;
     if unsafe{PostMessageW(self.hwnd as H,0x10,0,0)}==0{return Err("actual WM_CLOSE failed".into())}
     self.stage=8;self.mark=Instant::now();
    }
    8=>{
     if !a.dialog.as_ref().is_some_and(|d|d.is_open())&&unsafe{IsWindow(self.hwnd as H)}==0{
      modern_settings::qa_idle_begin();self.begin(a,"closed_post",60)?;
     }else if elapsed>=10.{return Err("settings HWND remained after real WM_CLOSE".into())}
    }
    60=>{if self.periodic(a,"closed_post",60.)?{self.trace_finish("closed_post")?;self.stage=61;a.quit=true;}}
    _=>{}
   }Ok(())
  }
 }
}
