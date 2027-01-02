// QA-only, appended to scratch app.rs. Runs inside the ordinary product App event loop.
#[cfg(windows)]
mod qa_scroll_app {
 use super::*;
 use crate::modern_settings::QaScrollView;
 use std::{mem::{self,size_of},path::PathBuf,thread,time::Instant};
 #[repr(C)]struct Counters{cb:u32,faults:u32,peak_ws:usize,ws:usize,peak_paged:usize,paged:usize,peak_nonpaged:usize,nonpaged:usize,pagefile:usize,peak_pagefile:usize,private:usize}
 #[repr(C)]#[derive(Default)]struct FT{lo:u32,hi:u32}
 impl FT{fn ticks(&self)->u64{u64::from(self.lo)|(u64::from(self.hi)<<32)}}
 #[link(name="psapi")]extern "system"{fn GetProcessMemoryInfo(h:H,c:*mut Counters,n:u32)->i32;}
 #[link(name="kernel32")]extern "system"{fn GetCurrentProcess()->H;fn GetProcessTimes(p:H,c:*mut FT,e:*mut FT,k:*mut FT,u:*mut FT)->i32;}
 #[link(name="user32")]extern "system"{fn GetGuiResources(p:H,flags:u32)->u32;fn PostMessageW(w:H,m:u32,a:usize,b:isize)->i32;}
 #[link(name="dwmapi")]extern "system"{fn DwmGetWindowAttribute(w:H,a:u32,v:*mut i32,n:u32)->i32;}
 fn stats()->Result<[u64;5],String>{unsafe{
  let h=GetCurrentProcess();let mut p:Counters=mem::zeroed();p.cb=size_of::<Counters>()as u32;let n=p.cb;
  let(mut c,mut e,mut k,mut u)=(FT::default(),FT::default(),FT::default(),FT::default());
  if GetProcessMemoryInfo(h,&mut p,n)==0||GetProcessTimes(h,&mut c,&mut e,&mut k,&mut u)==0{return Err("QA process counters unavailable".into())}
  Ok([k.ticks().saturating_add(u.ticks()),p.private as u64,p.ws as u64,u64::from(GetGuiResources(h,0)),u64::from(GetGuiResources(h,1))])
 }}
 #[derive(Clone,Copy)]struct Case{tab:usize,dark:bool,opaque:bool,dpi:Option<u32>,test:&'static str,anim:i8,preview:i8}
 #[derive(Clone,Copy)]struct Queued{t:u64,delta:i32,ok:bool}
 fn micros(t:Instant)->u64{t.elapsed().as_micros()as u64}
 fn injector(v:QaScrollView,origin:Instant,steps:Vec<i32>,period_us:u64)->thread::JoinHandle<Vec<Queued>>{
  // Only HWND address/coordinates cross threads. Never synchronously force paint.
  thread::spawn(move||{let start=Instant::now();let mut out=Vec::with_capacity(steps.len());for (i,delta) in steps.into_iter().enumerate(){
   let wait=(start+Duration::from_micros(i as u64*period_us)).saturating_duration_since(Instant::now());if !wait.is_zero(){thread::sleep(wait);}
   let t=micros(origin);let ok=unsafe{PostMessageW(v.panel as H,0x020a,(u32::from(delta as i16 as u16)<<16)as usize,v.xy)!=0};out.push(Queued{t,delta,ok});
  }out})
 }
 pub(super) struct Probe{dir:PathBuf,csv:std::fs::File,cases:Vec<Case>,index:usize,phase:u8,mark:Instant,origin:Instant,initial:Option<QaScrollView>,pre:[u64;5],sender:Option<thread::JoinHandle<Vec<Queued>>>,focus_steps:usize,focus_moves:usize,last_focus:usize,focus_bad:usize,actual:u32,mouse:Option<modern_settings::QaMouseRequest>,mouse_stationary:bool}
 impl Probe{
  pub(super) fn new()->Result<Self,String>{
   let dir=PathBuf::from(std::env::var_os("CHASEPAW_SCROLL_QA_OUT").ok_or("missing QA output path")?);std::fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
   let mut csv=std::fs::File::create(dir.join("cases.csv")).map_err(|e|e.to_string())?;
   writeln!(csv,"case,tab,scenario,dark,forced_opaque,dpi_kind,layout_dpi,actual_dpi,eligible,backdrop_start,backdrop_active,high_contrast,dwm_hr,dwm_attr38,viewport_w,viewport_h,refresh_hz,scroll_max,scroll_start,scroll_end,offset_start_px,offset_end_px,anchors_start,anchors_end,system_motion,anim_override,preview_role,scrollbar_pos_start,scrollbar_pos_end,layout_errors,wall_us,cpu_100ns_pre,cpu_100ns_post,private_pre,private_post,ws_pre,ws_post,gdi_pre,gdi_post,user_pre,user_post").map_err(|e|e.to_string())?;
   let mut cases=Vec::new();for opaque in [false,true]{for dark in [false,true]{for tab in 0..3{cases.push(Case{tab,dark,opaque,dpi:None,test:"steady",anim:1,preview:-1});}}}
   for tab in 0..3{for test in ["tiny","quarter"]{cases.push(Case{tab,dark:false,opaque:false,dpi:None,test,anim:1,preview:-1});}}
   for tab in 0..3{for test in ["single","reverse"]{cases.push(Case{tab,dark:false,opaque:false,dpi:None,test,anim:1,preview:-1});}}
   for tab in 0..3{cases.push(Case{tab,dark:false,opaque:false,dpi:None,test:"mixed",anim:1,preview:-1});}
   for tab in 0..3{for test in ["paced100","paced50"]{cases.push(Case{tab,dark:false,opaque:false,dpi:None,test,anim:1,preview:-1});}}
   for preview in [2,3]{cases.push(Case{tab:1,dark:false,opaque:false,dpi:None,test:"paced100",anim:1,preview});}
   // Exercise actual disabled-motion branch using a test-local override only.
   for tab in 0..3{cases.push(Case{tab,dark:false,opaque:true,dpi:None,test:"single",anim:0,preview:-1});}
   for dpi in [96,144,168,192]{for tab in 0..3{cases.push(Case{tab,dark:dpi%48!=0,opaque:true,dpi:Some(dpi),test:"tiny",anim:1,preview:-1});}}
   // Synthetic 175% geometry/timing only, actual OS DPI independently recorded.
   for tab in 0..3{for test in ["single","reverse"]{cases.push(Case{tab,dark:false,opaque:true,dpi:Some(168),test,anim:1,preview:-1});}}
   // Supplementary text-only top viewport. These two are intentionally
   // CPU paint / logical endpoint diagnostics, not visible-HWND path gates.
   for dpi in [None,Some(168)]{cases.push(Case{tab:2,dark:false,opaque:true,dpi,test:"top_text",anim:1,preview:-1});}
   let now=Instant::now();Ok(Self{dir,csv,cases,index:0,phase:0,mark:now,origin:now,initial:None,pre:[0;5],sender:None,focus_steps:0,focus_moves:0,last_focus:0,focus_bad:0,actual:96,mouse:None,mouse_stationary:false})
  }
  pub(super) fn release_mouse_on_qa_error(&mut self,a:&App){
   if let Some(m)=self.mouse.take(){if let Some(d)=a.dialog.as_ref(){let _=d.qa_scroll_pointer_mouse_up();d.qa_scroll_pointer_mouse_restore(m);}}
  }
  fn fail(&self,s:&str)->Result<(),String>{let _=std::fs::write(self.dir.join("failure.txt"),s);Err(s.into())}
  fn finish(&mut self,c:Case,v0:QaScrollView,v:QaScrollView,posts:&[Queued],events:&[modern_settings::QaScrollEvent],after:[u64;5],w:H,hz:u32,wall:u64)->Result<(),String>{
   let mut dwm=-1;let hr=unsafe{DwmGetWindowAttribute(w,38,&mut dwm,4)};
   let name=["Appearance","Pointer","Interaction"][c.tab];let mode=if c.dpi.is_some(){"synthetic"}else{"actual"};
   let prefix=format!("{:02}",self.index);
   let mut q=std::fs::File::create(self.dir.join(format!("{prefix}-queued.csv"))).map_err(|e|e.to_string())?;
   writeln!(q,"sequence,enqueue_us,delta,posted").map_err(|e|e.to_string())?;for (i,x) in posts.iter().enumerate(){writeln!(q,"{i},{},{},{}",x.t,x.delta,x.ok).map_err(|e|e.to_string())?}
   let mut f=std::fs::File::create(self.dir.join(format!("{prefix}-events.csv"))).map_err(|e|e.to_string())?;
   writeln!(f,"kind,message,hwnd,start_us,end_us,dirty_bounding_px,client_px,wheel_delta,scroll_after,offset_px,anchors,timer_id").map_err(|e|e.to_string())?;
   for e in events{writeln!(f,"{},{},{},{},{},{},{},{},{},{},{},{}",e.kind,e.msg,e.hwnd,e.start_us,e.end_us,e.rect_px,e.client_px,e.delta,e.scroll,e.offset_px,e.anchors,e.timer_id).map_err(|e|e.to_string())?}
   let row=vec![self.index.to_string(),name.into(),c.test.into(),v.dark.to_string(),c.opaque.to_string(),mode.into(),v.dpi.to_string(),v.actual_dpi.to_string(),v.eligible.to_string(),v0.glass.to_string(),v.glass.to_string(),v.high_contrast.to_string(),hr.to_string(),dwm.to_string(),v.width.to_string(),v.height.to_string(),hz.to_string(),v.max.to_string(),v0.scroll.to_string(),v.scroll.to_string(),v0.offset_px.to_string(),v.offset_px.to_string(),v0.anchors.to_string(),v.anchors.to_string(),v.system_motion.to_string(),c.anim.to_string(),c.preview.to_string(),v0.scrollbar_pos.to_string(),v.scrollbar_pos.to_string(),(v.layout_errors+v0.layout_errors).to_string(),wall.to_string()];
   let mut row=row;for i in 0..5{row.push(self.pre[i].to_string());row.push(after[i].to_string());}writeln!(self.csv,"{}",row.join(",")).map_err(|e|e.to_string())?;self.csv.flush().map_err(|e|e.to_string())?;Ok(())
  }
  pub(super) fn tick(&mut self,a:&mut App)->Result<(),String>{
   let elapsed=self.mark.elapsed().as_secs_f64();
   if self.phase==0{if a.settings.baked||a.settings.cache_on_demand||a.settings.cursor_theme||a.settings.updates||a.settings.auto_quiet||a.settings.sounds{return self.fail("isolated fixture mismatch");}if elapsed>=4.{a.open_dialog();if !a.dialog.as_ref().is_some_and(|d|d.is_open()&&d.is_modern()){return self.fail("normal app did not open real modern settings HWND");}self.actual=a.dialog.as_ref().unwrap().qa_scroll_view()?.actual_dpi;self.phase=1;}return Ok(())}
   let hz=a.display_hz;
   let Some(dialog)=a.dialog.as_mut()else{return self.fail("settings unexpectedly closed")};
   let w=dialog.hwnd().0;
   match self.phase{
    1=>{if self.index>=self.cases.len(){modern_settings::qa_scroll_set_motion(1);dialog.qa_scroll_synthetic_dpi(self.actual)?;dialog.qa_scroll_select(1,false,true,true)?;self.phase=20;self.mark=Instant::now();return Ok(())}
     let c=self.cases[self.index];modern_settings::qa_scroll_set_motion(c.anim);if let Some(dpi)=c.dpi{dialog.qa_scroll_synthetic_dpi(dpi)?;}else if dialog.qa_scroll_view()?.dpi!=self.actual{dialog.qa_scroll_synthetic_dpi(self.actual)?;}dialog.qa_scroll_select(c.tab,c.dark,c.opaque,self.index==0)?;if c.tab==2&&c.test!="top_text"{dialog.qa_scroll_seek_interaction()?;}if c.tab==1{dialog.qa_scroll_pointer_role(c.preview.max(0)as usize)?;}self.mark=Instant::now();self.phase=2;}
    2 if elapsed>=0.6=>{
     let c=self.cases[self.index];let v=dialog.qa_scroll_view()?;let before=stats()?;self.pre=before;
     if v.max<=0||matches!(c.test,"single"|"reverse"|"mixed"|"paced100"|"paced50")&&v.max<48{self.finish(c,v,v,&[],&[],before,w,hz,0)?;self.index+=1;self.phase=1;return Ok(())}
     let (steps,period)=match c.test{
      "steady"=>{let n=(v.max/48).clamp(1,8)as usize;let repeats=(180/(n*2)).max(1);let delta=if v.max<48{-((v.max*120/48).max(3))}else{-120};let mut s=Vec::new();for _ in 0..repeats{s.extend(std::iter::repeat(delta).take(n));s.extend(std::iter::repeat(-delta).take(n));}(s,16_667)},
      "paced100"|"paced50"=>{let n=(v.max/48).clamp(1,4)as usize;let repeats=(24/(n*2)).max(1);let mut s=Vec::new();for _ in 0..repeats{s.extend(std::iter::repeat(-120).take(n));s.extend(std::iter::repeat(120).take(n));}(s,if c.test=="paced100"{100_000}else{50_000})},
      "tiny"=>(vec![-1;120],3_000),"quarter"=>(vec![-30;4],16_667),"single"|"top_text"=>(vec![-120],16_667),"reverse"=>(vec![-120,120],60_000),"mixed"=>(vec![-120,30,90],60_000),_=>return self.fail("bad scroll QA case"),
     };
     self.origin=Instant::now();modern_settings::qa_scroll_begin(self.origin);self.initial=Some(v);self.sender=Some(injector(v,self.origin,steps,period));self.mark=Instant::now();self.phase=3;}
    3=>{if self.sender.as_ref().is_some_and(|s|s.is_finished()){self.mark=Instant::now();self.phase=4;}else if elapsed>20.{return self.fail("wheel producer timed out");}}
    4 if elapsed>=0.4=>{let c=self.cases[self.index];let posts=self.sender.take().unwrap().join().map_err(|_|"wheel producer panicked")?;let events=modern_settings::qa_scroll_end();let v=dialog.qa_scroll_view()?;let after=stats()?;let v0=self.initial.take().unwrap();
     self.finish(c,v0,v,&posts,&events,after,w,hz,micros(self.origin))?;self.index+=1;self.phase=1;self.mark=Instant::now();}
    // Interruption paths: normal queued wheel plus real WM_VSCROLL/WM_SIZE/
    // BM_CLICK; wait past easing deadline to detect rebound from stale timers.
    20 if elapsed>=0.15=>{
     let v=dialog.qa_scroll_view()?;unsafe{PostMessageW(v.panel as H,0x020a,((-120i16)as u16 as usize)<<16,v.xy);}
     self.phase=21;self.mark=Instant::now();}
    21 if elapsed>=0.045=>{let v=dialog.qa_scroll_view()?;std::fs::write(self.dir.join("scrollbar-before.txt"),format!("scroll={}\n",v.scroll)).map_err(|e|e.to_string())?;dialog.qa_scroll_command(7)?;self.phase=22;self.mark=Instant::now();}
    22 if elapsed>=0.4=>{let v=dialog.qa_scroll_view()?;if v.scroll!=v.max||v.scrollbar_pos!=v.scroll||v.layout_errors!=0{return self.fail("scrollbar bottom interrupted easing incorrectly")}
     std::fs::write(self.dir.join("scrollbar.txt"),format!("bottom={} max={} layout_errors={}\n",v.scroll,v.max,v.layout_errors)).map_err(|e|e.to_string())?;
     dialog.qa_scroll_command(6)?;dialog.qa_scroll_switch_tab(2)?;dialog.qa_scroll_command(6)?;dialog.qa_scroll_switch_tab(1)?;
     let v=dialog.qa_scroll_view()?;if v.scroll!=0{return self.fail("scrollbar top / tab restoration incorrect")}
     unsafe{PostMessageW(v.panel as H,0x020a,((-120i16)as u16 as usize)<<16,v.xy);}self.phase=23;self.mark=Instant::now();}
    23 if elapsed>=0.045=>{let v=dialog.qa_scroll_view()?;std::fs::write(self.dir.join("tab-before.txt"),format!("scroll={}\n",v.scroll)).map_err(|e|e.to_string())?;dialog.qa_scroll_switch_tab(2)?;self.phase=24;self.mark=Instant::now();}
    24 if elapsed>=0.4=>{let v=dialog.qa_scroll_view()?;if v.scroll!=0||v.layout_errors!=0{return self.fail("pending easing leaked into another tab")}
     std::fs::write(self.dir.join("tab.txt"),format!("other_page_offset={} layout_errors={}\n",v.scroll,v.layout_errors)).map_err(|e|e.to_string())?;
     dialog.qa_scroll_switch_tab(1)?;dialog.qa_scroll_command(6)?;let v=dialog.qa_scroll_view()?;
     unsafe{PostMessageW(v.panel as H,0x020a,((-120i16)as u16 as usize)<<16,v.xy);}self.phase=25;self.mark=Instant::now();}
    25 if elapsed>=0.045=>{let v=dialog.qa_scroll_view()?;std::fs::write(self.dir.join("resize-before.txt"),format!("scroll={} viewport={}x{}\n",v.scroll,v.width,v.height)).map_err(|e|e.to_string())?;dialog.qa_scroll_resize()?;self.phase=26;self.mark=Instant::now();}
    26 if elapsed>=0.4=>{let v=dialog.qa_scroll_view()?;if v.scroll<0||v.scroll>v.max||v.layout_errors!=0{return self.fail("resize during easing invalidated geometry")}
     std::fs::write(self.dir.join("resize.txt"),format!("offset={} max={} viewport={}x{} layout_errors={}\n",v.scroll,v.max,v.width,v.height,v.layout_errors)).map_err(|e|e.to_string())?;
     dialog.qa_scroll_select(1,false,true,true)?;let v=dialog.qa_scroll_view()?;unsafe{PostMessageW(v.panel as H,0x020a,((-120i16)as u16 as usize)<<16,v.xy);}self.phase=27;self.mark=Instant::now();}
    27 if elapsed>=0.045=>{let v=dialog.qa_scroll_view()?;self.last_focus=v.focus;std::fs::write(self.dir.join("focus-during-before.txt"),format!("scroll={} focus={}\n",v.scroll,v.focus)).map_err(|e|e.to_string())?;
     if v.focus!=0{unsafe{PostMessageW(v.focus as H,0x100,9,1);PostMessageW(v.focus as H,0x101,9,0xc0000001u32 as isize);}}self.phase=28;self.mark=Instant::now();}
    28 if elapsed>=0.4=>{let v=dialog.qa_scroll_view()?;if v.focus_panel&&!v.focus_visible{return self.fail("focused native child left outside viewport during scrolling")}
     std::fs::write(self.dir.join("focus-during-after.txt"),format!("focus={} moved={} panel={} visible={}\n",v.focus,v.focus!=self.last_focus,v.focus_panel,v.focus_visible)).map_err(|e|e.to_string())?;
     self.last_focus=0;dialog.qa_scroll_select(1,false,true,true)?;dialog.qa_scroll_pointer_role(0)?;let v=dialog.qa_scroll_view()?;
     unsafe{PostMessageW(v.panel as H,0x020a,((-120i16)as u16 as usize)<<16,v.xy);}self.phase=29;self.mark=Instant::now();}
    29 if elapsed>=0.045=>{
     if !modern_settings::QA_SCROLL_HAS_ANIMATION{
      // Baseline is already at its final offset; not an in-flight press.
      dialog.qa_scroll_pointer_role(1)?;
      std::fs::write(self.dir.join("mouse-after.txt"),"BASELINE_NO_EASING; native BM_CLICK selected role; no actual held mouse claim").map_err(|e|e.to_string())?;
      dialog.qa_scroll_pointer_role(0)?;dialog.qa_scroll_select(1,false,true,true)?;self.phase=10;self.mark=Instant::now();
     }else{match dialog.qa_scroll_pointer_mouse_down(){
      Ok(q)=>{self.mouse=Some(q);self.phase=30;self.mark=Instant::now();}
      Err(e)=>{std::fs::write(self.dir.join("mouse-after.txt"),format!("UNVERIFIED_HOSTED_OS_INPUT: {e}")).map_err(|e|e.to_string())?;
       dialog.qa_scroll_select(1,false,true,true)?;self.phase=10;self.mark=Instant::now();}
     }}}
    30 if elapsed>=0.3=>{
     let m=self.mouse.ok_or("missing pointer input request")?;let v=dialog.qa_scroll_view()?;
     if let Some(p)=dialog.qa_scroll_pointer_mouse_trace(){
      self.mouse_stationary=p.hwnd==m.hwnd&&p.pressed&&p.captured&&v.scroll==p.scroll&&dialog.qa_scroll_mouse_bounds(m.hwnd)?==p.rect;
      std::fs::write(self.dir.join("mouse-before.txt"),format!("scroll={} hwnd={} pressed={} captured={} rect={:?}\n",p.scroll,p.hwnd,p.pressed,p.captured,p.rect)).map_err(|e|e.to_string())?;
     }else{self.mouse_stationary=false;}
     if let Err(e)=dialog.qa_scroll_pointer_mouse_up(){
      dialog.qa_scroll_pointer_mouse_restore(m);self.mouse=None;
      std::fs::write(self.dir.join("mouse-after.txt"),format!("UNVERIFIED_HOSTED_OS_INPUT: {e}")).map_err(|e|e.to_string())?;
      dialog.qa_scroll_select(1,false,true,true)?;self.phase=10;self.mark=Instant::now();
     }else{self.phase=31;self.mark=Instant::now();}
    }
    31 if elapsed>=0.3=>{
     let m=self.mouse.take().ok_or("missing pointer input release")?;let v=dialog.qa_scroll_view()?;
     let trace=dialog.qa_scroll_pointer_mouse_trace();
     let selected=dialog.qa_scroll_pointer_role_selected(m.role);
     let post_stable=trace.is_some_and(|p|v.scroll==p.scroll&&dialog.qa_scroll_mouse_bounds(m.hwnd).ok()==Some(p.rect));
     std::fs::write(self.dir.join("mouse-after.txt"),format!("{} scroll={} same_card_selected={} role={} pre_release_stationary={} post_release_stationary={} observed_down={}\n",if trace.is_none(){"UNVERIFIED_HOSTED_OS_INPUT"}else if selected&&self.mouse_stationary&&post_stable{"PASS_OS_ROUTED_MOUSE"}else{"FAIL_HELD_CARD"},v.scroll,selected,m.role,self.mouse_stationary,post_stable,trace.is_some())).map_err(|e|e.to_string())?;
     dialog.qa_scroll_pointer_mouse_restore(m);
     dialog.qa_scroll_pointer_role(0)?;dialog.qa_scroll_select(1,false,true,true)?;self.phase=10;self.mark=Instant::now();
    }
    10 if elapsed>=0.15=>{let v=dialog.qa_scroll_view()?;if self.last_focus!=0&&v.focus!=self.last_focus{self.focus_moves+=1;}if v.focus_panel&&!v.focus_visible{self.focus_bad+=1;}self.last_focus=v.focus;
     if self.focus_steps>=40||v.focus==0{let result=format!("queued_tab_steps={} focus_moves={} focus_outside_view={} status={}\n",self.focus_steps,self.focus_moves,self.focus_bad,if self.focus_moves==0{"UNVERIFIED"}else if self.focus_bad!=0{"FAIL"}else{"PASS_HWND_FOCUS"});
      std::fs::write(self.dir.join("focus.txt"),result).map_err(|e|e.to_string())?;self.phase=11;self.mark=Instant::now();}
     else{unsafe{PostMessageW(v.focus as H,0x100,9,1);PostMessageW(v.focus as H,0x101,9,0xc0000001u32 as isize);}self.focus_steps+=1;self.mark=Instant::now();}}
    11=>{dialog.qa_scroll_select(0,false,true,true)?;let h=dialog.qa_scroll_focus_control(modern_settings::OPACITY_ID)?;let old=dialog.qa_scroll_read_control(modern_settings::OPACITY_ID,0x400)?;
     std::fs::write(self.dir.join("trackbar-before.txt"),format!("focus={};position={old}\n",h!=0)).map_err(|e|e.to_string())?;
     if h!=0{unsafe{PostMessageW(h as H,0x100,0x27,1);PostMessageW(h as H,0x101,0x27,0xc0000001u32 as isize);}}self.phase=12;self.mark=Instant::now();}
    12 if elapsed>=0.3=>{let value=dialog.qa_scroll_read_control(modern_settings::OPACITY_ID,0x400)?;std::fs::write(self.dir.join("trackbar-after.txt"),format!("position={value}\n")).map_err(|e|e.to_string())?;
     let h=dialog.qa_scroll_focus_control(modern_settings::LANGUAGE_ID)?;if h!=0{unsafe{PostMessageW(h as H,0x100,0x73,1);PostMessageW(h as H,0x101,0x73,0xc0000001u32 as isize);}}
     std::fs::write(self.dir.join("combo-focus.txt"),format!("focus={}\n",h!=0)).map_err(|e|e.to_string())?;self.phase=13;self.mark=Instant::now();}
    13 if elapsed>=0.3=>{let dropped=dialog.qa_scroll_read_control(modern_settings::LANGUAGE_ID,0x157)?;std::fs::write(self.dir.join("combo-open.txt"),format!("dropped={dropped}\n")).map_err(|e|e.to_string())?;
     let h=dialog.qa_scroll_focus_control(modern_settings::LANGUAGE_ID)?;if h!=0{unsafe{PostMessageW(h as H,0x100,0x1b,1);PostMessageW(h as H,0x101,0x1b,0xc0000001u32 as isize);}}self.phase=14;self.mark=Instant::now();}
    14 if elapsed>=0.3=>{let dropped=dialog.qa_scroll_read_control(modern_settings::LANGUAGE_ID,0x157)?;std::fs::write(self.dir.join("combo-closed.txt"),format!("dropped={dropped}\n")).map_err(|e|e.to_string())?;a.quit=true;}
    _=>{}
   }Ok(())
  }
 }
}
