// Standalone scratch-only UI/child-process QA, never shipped.
#[cfg(windows)]
mod child_lifecycle_probe{
 use super::*;
 use std::{io::{Read,Write},time::{Instant,SystemTime,UNIX_EPOCH},path::{Path,PathBuf}};
 use sha2::{Digest,Sha256};
 #[link(name="user32")]extern "system"{fn SendMessageW(w:H,m:u32,wp:usize,lp:isize)->isize;fn IsWindow(w:H)->i32;fn IsWindowVisible(w:H)->i32;fn GetDpiForWindow(w:H)->u32;}
 type Stamp=(u64,u64,u32,String);
 fn stamp(p:&Path)->Result<Stamp,String>{
  let mut f=std::fs::File::open(p).map_err(|e|e.to_string())?;let m=f.metadata().map_err(|e|e.to_string())?;let t=m.modified().map_err(|e|e.to_string())?.duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?;
  let mut h=Sha256::new();let mut buf=[0u8;65536];loop{let n=f.read(&mut buf).map_err(|e|e.to_string())?;if n==0{break}h.update(&buf[..n]);}
  Ok((m.len(),t.as_secs(),t.subsec_nanos(),format!("{:x}",h.finalize())))
 }
 fn launches()->u64{crate::settings_preview_worker::qa_child_launches()}
 fn childpid()->u32{crate::settings_preview_worker::qa_child_last()}
 fn path(coat:u8,scale:f64)->Result<PathBuf,String>{crate::cache::qa_child_path(coat,scale)}
 pub(super) struct Probe{
  csv:std::fs::File,out:PathBuf,clock:Instant,changed:Instant,last:Instant,scenario:String,stage:u8,scale:f64,hwnd:H,dpi:u32,
  first_pid:u32,launch_before:u64,black:Option<Stamp>,noted:bool,
 }
 impl Probe{
  pub(super) fn new()->Result<Self,String>{
   let out=PathBuf::from(std::env::var_os("CHASEPAW_QA_CHILD_CSV").ok_or("QA child CSV absent")?);
   let scenario=std::env::var("CHASEPAW_QA_CHILD_SCENARIO").map_err(|e|e.to_string())?;
   if !matches!(scenario.as_str(),"normal"|"rapid"|"crash"|"denied"|"parentkill"|"seed"){return Err("QA unknown scenario".into())}
   let mut csv=std::fs::File::create(&out).map_err(|e|e.to_string())?;
   writeln!(csv,"epoch_ms,t_s,pid,scenario,phase,coat,bake_coat,scale_bits,bake_state,done,total,index_ready,disk_bytes,disk_file,chosen,live,worker_elapsed_ms,successful_child_launches,active_child_pid,parent_full_stage_calls,foreground_rasters,disk_decodes,app_frames,sleeping,settings_open,actual_dpi").map_err(|e|e.to_string())?;
   let now=Instant::now();Ok(Self{csv,out,clock:now,changed:now,last:now,scenario,stage:0,scale:0.,hwnd:std::ptr::null_mut(),dpi:0,first_pid:0,launch_before:0,black:None,noted:false})
  }
  fn mark(&mut self){self.changed=Instant::now();}
  fn row(&mut self,a:&App,phase:&str)->Result<(),String>{
   let ms=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?.as_millis();
   let d=a.pet.disk_cache_stats();let(chosen,live,elapsed)=a.pet.qa_child_pool();let c=crate::cache::qa_child_counts();
   let file=a.pet.qa_child_disk().map_or(String::new(),|p|p.file_name().map_or(String::new(),|n|n.to_string_lossy().into_owned()));
   let v=[ms.to_string(),format!("{:.3}",self.clock.elapsed().as_secs_f64()),std::process::id().to_string(),self.scenario.clone(),phase.into(),a.settings.coat.to_string(),a.bake.coat.to_string(),format!("{:016x}",a.bake.scale.to_bits()),a.bake.state.to_string(),a.bake.done.to_string(),a.bake.total.to_string(),d.index_ready.to_string(),d.bytes.to_string(),file,chosen.to_string(),live.to_string(),elapsed.to_string(),launches().to_string(),childpid().to_string(),c[0].to_string(),c[1].to_string(),c[2].to_string(),a.total.to_string(),a.sleeping.to_string(),a.dialog.as_ref().is_some_and(|w|w.is_open()).to_string(),self.dpi.to_string()];
   writeln!(self.csv,"{}",v.join(",")).map_err(|e|e.to_string())?;self.csv.flush().map_err(|e|e.to_string())?;
   if c[0]!=0{return Err("actual parent full-bake render_stage called; isolation failed".into())}Ok(())
  }
  fn ready(&self,a:&App,coat:u8)->bool{
   let d=a.pet.disk_cache_stats();a.settings.coat==coat&&a.bake.coat==i32::from(coat)&&a.bake.state==2&&a.bake.total>0&&a.bake.done==a.bake.total&&d.mode==1&&d.index_ready&&d.frames==a.bake.total as u32&&a.pet.qa_child_pool().1==0&&childpid()==0
  }
  fn actively_baking(&self,a:&App,c:u8)->bool{a.settings.coat==c&&a.bake.state==1&&a.bake.coat==i32::from(c)&&childpid()!=0&&a.pet.qa_child_pool().1>0}
  fn verify_scale(&self,a:&App)->Result<(),String>{if a.bake.scale.to_bits()!=self.scale.to_bits(){return Err("physical key changed during same-size QA".into())}Ok(())}
  fn verify_black(&self)->Result<(),String>{if Some(stamp(&path(0,self.scale)?)?)!=self.black{return Err("exact black pack rewritten or evicted".into())}Ok(())}
  fn open(&mut self,a:&mut App)->Result<(),String>{a.open_dialog();let d=a.dialog.as_ref().filter(|d|d.is_open()&&d.is_modern()).ok_or("modern settings HWND absent")?;self.hwnd=d.hwnd().0;self.dpi=unsafe{GetDpiForWindow(self.hwnd)};self.mark();Ok(())}
  fn click(&mut self,a:&App,c:u8,phase:&str)->Result<(),String>{
   let d=a.dialog.as_ref().filter(|d|d.is_open()&&d.is_modern()).ok_or("settings unavailable")?;
   let h=d.control_for_test(modern_settings::CARD_FIRST+i32::from(c)).0;if h.is_null()||unsafe{IsWindowVisible(h)}==0{return Err("actual appearance card unavailable".into())}
   self.launch_before=launches();self.row(a,phase)?;unsafe{SendMessageW(h,0xf5,0,0);}self.mark();Ok(())
  }
  fn close(&mut self)->Result<(),String>{if unsafe{host::PostMessageW(self.hwnd,0x10,0,0)}==0{return Err("WM_CLOSE failed".into())}self.mark();Ok(())}
  fn closed(&self,a:&App)->bool{!a.dialog.as_ref().is_some_and(|d|d.is_open())&&unsafe{IsWindow(self.hwnd)}==0}
  fn failed(&mut self,a:&App)->Result<(),String>{
   let expected=if self.scenario=="denied"{0}else{1};if launches()!=expected||childpid()!=0||a.pet.qa_child_pool().1!=0||a.bake.state!=3{return Err("wrong fail-closed child state".into())}
   if path(0,a.bake.scale)?.exists(){return Err("failed child published a committed black pack".into())}
   let detail=a.pet.qa_child_error().ok_or("failed bake status lacks error detail")?;
   if self.scenario=="denied"&&!detail.contains("QA injected CreateProcessW access denied"){return Err("injected access denied not reported".into())}
   std::fs::write(self.out.with_file_name("expected-bake-error.txt"),detail).map_err(|e|e.to_string())?;
   self.row(a,"state3_fallback_no_parent_bake")?;self.mark();self.stage=21;Ok(())
  }
  pub(super) fn tick(&mut self,a:&mut App)->Result<(),String>{
   if !a.settings.baked||a.settings.size!=78||a.settings.updates||a.settings.cursor_theme||a.settings.auto_quiet||a.paused{return Err("isolated QA preferences drift".into())}
   let e=self.changed.elapsed().as_secs_f64();
   if self.last.elapsed().as_secs_f64()>=0.5{self.row(a,"sample")?;self.last=Instant::now();}
   if matches!(self.scenario.as_str(),"crash"|"denied"|"parentkill"){
    match self.stage{
     0=>{
      if self.actively_baking(a,0)&&!self.noted{self.noted=true;self.row(a,"active_child_for_external_kill")?;}
      if a.bake.state==3&&self.scenario!="parentkill"{if self.scenario=="crash"&&!self.noted{return Err("child lifetime was not proven before external kill".into())}self.failed(a)?;}
      else if a.bake.state==2{return Err("failure/kill fixture unexpectedly completed bake".into())}
      else if e>120.{return Err("external kill/failure fixture timed out".into())}
     }
     21 if e>=30.=>{let expected=if self.scenario=="denied"{0}else{1};if a.bake.state!=3||launches()!=expected||childpid()!=0||path(0,a.bake.scale)?.exists(){return Err("failure caused retry, stale publication, or fallback full bake".into())}self.row(a,"failure_after_30s_no_retry")?;a.quit=true;}
     _=>{}
    }
    return Ok(())
   }
   if a.bake.state==3||e>900.{return Err(format!("native scenario {} stage {} failed, state {}",self.scenario,self.stage,a.bake.state))}
   if self.scenario=="seed"{
    match self.stage{
     0 if self.ready(a,0)=>{if launches()!=1||a.pet.qa_child_pool().0==0{return Err("authentic black seed did not use exactly one actual child".into())}self.scale=a.bake.scale;self.black=Some(stamp(&path(0,self.scale)?)?);self.row(a,"seed_black_child_exited")?;self.mark();self.stage=1;}
     1 if e>=3.=>{self.verify_black()?;if launches()!=1||childpid()!=0{return Err("seed child not terminal".into())}self.row(a,"seed_black_complete")?;a.quit=true;}
     _=>{}
    }return Ok(())
   }
   if self.scenario=="rapid"{
    if self.stage==3&&launches()>2{return Err("unexpected extra child launch while switching to Orange".into())}
    if matches!(self.stage,2|3|4)&&e>120.{return Err(format!("rapid actual next child/target never reached expected stage {}",self.stage))}
    match self.stage{
     0 if self.ready(a,0)=>{
      if launches()!=0{return Err("rapid fixture black preseed was not warm".into())}
      self.scale=a.bake.scale;self.black=Some(stamp(&path(0,self.scale)?)?);self.row(a,"rapid_initial_black_warm")?;self.open(a)?;self.stage=1;
     }
     1 if e>=3.=>{self.click(a,13,"rapid_click_devon")?;self.stage=2;}
     2 if self.actively_baking(a,13)=>{if launches()!=1{return Err("Devon did not use exactly one actual child".into())}if self.first_pid==0{self.first_pid=childpid();self.row(a,"devon_active_before_cancel")?;self.mark();}else if e>=0.8{self.click(a,1,"rapid_click_orange")?;self.noted=false;self.stage=3;}}
     3 if self.actively_baking(a,1)&&launches()==2&&childpid()!=self.first_pid=>{if !self.noted{self.noted=true;self.row(a,"orange_active_before_cancel")?;self.mark();}else if e>=0.8{self.click(a,0,"rapid_click_black")?;self.stage=4;}}
     4 if self.ready(a,0)=>{
      self.verify_scale(a)?;self.verify_black()?;if launches()!=2||path(13,self.scale)?.exists()||path(1,self.scale)?.exists(){return Err("cancelled cold target published or warm black relaunched".into())}
      self.row(a,"rapid_final_black_warm_no_stale_publication")?;self.close()?;self.stage=5;
     }
     5 if self.closed(a)=>{self.row(a,"rapid_closed")?;self.mark();self.stage=6;}
     5 if e>15.=>return Err("rapid settings did not close".into()),
     6 if e>=30.=>{self.verify_black()?;if childpid()!=0||launches()!=2||path(13,self.scale)?.exists()||path(1,self.scale)?.exists(){return Err("late stale publish or relaunch after rapid cancellation".into())}
      let selected=path(0,self.scale)?;
      let parent=selected.parent().ok_or("QA missing cache root")?;
      let prefix=format!("staging-{}-",std::process::id());
      for item in std::fs::read_dir(parent).map_err(|e|e.to_string())?{
       let item=item.map_err(|e|e.to_string())?;let n=item.file_name();let n=n.to_string_lossy();
       if n.starts_with(&prefix)&&n.ends_with(".tmp"){return Err("cancelled child staging file still exists after 30s".into())}
      }
      self.row(a,"rapid_after_30s_no_stale_publication")?;a.quit=true;}
     _=>{}
    }
    return Ok(())
   }
   match self.stage{
    0 if self.ready(a,0)=>{
     if launches()!=1||a.pet.qa_child_pool().0==0{return Err("initial black cold bake lacks exactly one successful child launch".into())}
     self.scale=a.bake.scale;self.black=Some(stamp(&path(0,self.scale)?)?);self.row(a,"initial_black_ready_child_exited")?;self.mark();self.stage=1;
    }
    1 if e>=120.=>{self.row(a,"black_after_120s_child_exit")?;self.open(a)?;self.stage=2;}
    2 if e>=4.=>{self.click(a,13,"click_devon")?;self.stage=3;}
    3 if self.ready(a,13)=>{
     self.verify_scale(a)?;self.verify_black()?;if launches()-self.launch_before!=1||a.pet.qa_child_pool().0==0{return Err("Devon did not cold bake exactly one child".into())}
     self.row(a,"devon_ready_child_exited")?;self.mark();self.stage=4;
    }
    4 if e>=3.=>{self.close()?;self.stage=5;}
    5 if self.closed(a)=>{self.row(a,"devon_closed_child_exited")?;self.mark();self.stage=6;}
    5 if e>15.=>return Err("settings close failed".into()),
    6 if e>=120.=>{self.row(a,"devon_after_120s_child_exit_closed")?;self.open(a)?;self.stage=7;}
    7 if e>=4.=>{self.click(a,0,"click_black_return")?;self.stage=8;}
    8 if self.ready(a,0)=>{
     self.verify_scale(a)?;self.verify_black()?;if launches()!=self.launch_before||launches()!=2||a.pet.qa_child_pool().0!=0{return Err("warm exact black return launched a cold child".into())}
     self.row(a,"black_return_warm_zero_launch")?;self.close()?;self.stage=9;
    }
    9 if self.closed(a)=>{self.row(a,"normal_finished")?;a.quit=true;}
    9 if e>15.=>return Err("final close failed".into()),
    _=>{}
   }Ok(())
  }
 }
}

