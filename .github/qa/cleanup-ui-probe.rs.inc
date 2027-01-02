// Scratch-only actual App/Win32 cache cleanup smoke, never included in release.
#[cfg(windows)]
mod cleanup_ui_probe{
 use super::*;
 use std::{io::{Read,Write},path::{Path,PathBuf},time::Instant};
 use sha2::{Digest,Sha256};
 #[link(name="user32")]extern "system"{fn SendMessageW(w:H,m:u32,wp:usize,lp:isize)->isize;fn IsWindow(w:H)->i32;fn IsWindowVisible(w:H)->i32;fn IsWindowEnabled(w:H)->i32;}
 type Stamp=(u64,u64,u32,String);
 fn stamp(p:&Path)->Result<Stamp,String>{
  let mut f=std::fs::File::open(p).map_err(|e|e.to_string())?;let m=f.metadata().map_err(|e|e.to_string())?;let t=m.modified().map_err(|e|e.to_string())?.duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?;let mut h=Sha256::new();let mut b=[0;65536];loop{let n=f.read(&mut b).map_err(|e|e.to_string())?;if n==0{break}h.update(&b[..n]);}Ok((m.len(),t.as_secs(),t.subsec_nanos(),format!("{:x}",h.finalize())))
 }
 fn launch()->u64{crate::settings_preview_worker::qa_child_launches()}
 fn pid()->u32{crate::settings_preview_worker::qa_child_last()}
 pub(super) struct Probe{
  dir:PathBuf,csv:std::fs::File,scenario:String,clock:Instant,changed:Instant,last:Instant,stage:u8,hwnd:H,
  want_mode:u8,pref_before:Option<Vec<u8>>,black:Option<(PathBuf,Stamp)>,expect_after:Option<Settings>,launch_before:u64,active_devon:u32,
 }
 impl Probe{
  pub(super) fn new()->Result<Self,String>{
   let dir=PathBuf::from(std::env::var_os("CHASEPAW_QA_CLEANUP_DIR").ok_or("isolated cleanup fixture absent")?);
   let scenario=std::env::var("CHASEPAW_QA_CLEANUP_SCENARIO").map_err(|e|e.to_string())?;
   let want_mode=match scenario.as_str(){"full"=>1,"demand"=>2,"restart"=>0,_=>return Err("QA cleanup scenario invalid".into())};
   let mut csv=std::fs::File::create(dir.join("native.csv")).map_err(|e|e.to_string())?;
   writeln!(csv,"t_s,pid,phase,mode,coat,bake_state,bake_done,bake_total,child_launches,child_pid,live_bake_workers,demand_threads,pending_demand,index_ready,demand_frames,locked,cleanup_state,removed_files,removed_bytes,failed_files,overview_full_files,overview_full_bytes,overview_demand_files,overview_demand_bytes,overview_failed,settings_open,app_frames,parent_full_stage").map_err(|e|e.to_string())?;
   let now=Instant::now();Ok(Self{dir,csv,scenario,clock:now,changed:now,last:now,stage:0,hwnd:std::ptr::null_mut(),want_mode,pref_before:None,black:None,expect_after:None,launch_before:0,active_devon:0})
  }
  fn mark(&mut self){self.changed=Instant::now();}
  fn row(&mut self,a:&App,phase:&str)->Result<(),String>{
   use modern_settings::CacheCleanupUi as U;
   let d=a.pet.disk_cache_stats();let(_,live,_)=a.pet.qa_cleanup_pool();
   let (state,n,bytes,failed)=match &a.cache_ui.cleanup{U::Idle=>("idle",0,0,0),U::Running=>("running",0,0,0),U::Done(r)=>("done",r.removed_files,r.removed_bytes,r.failed_files),U::Failed(_)=>("failed",0,0,0)};
   let o=a.cache_ui.overview.as_ref().and_then(|x|x.as_ref().ok()).copied().unwrap_or_default();
   let v=[format!("{:.3}",self.clock.elapsed().as_secs_f64()),std::process::id().to_string(),phase.into(),a.settings.cache_mode().to_string(),a.settings.coat.to_string(),a.bake.state.to_string(),a.bake.done.to_string(),a.bake.total.to_string(),launch().to_string(),pid().to_string(),live.to_string(),a.pet.qa_cleanup_demand_threads().to_string(),d.pending.to_string(),d.index_ready.to_string(),if d.mode==2{d.frames.to_string()}else{"0".into()},a.disk_cleanup_locked().to_string(),state.into(),n.to_string(),bytes.to_string(),failed.to_string(),o.full_files.to_string(),o.full_bytes.to_string(),o.demand_files.to_string(),o.demand_bytes.to_string(),o.failed_entries.to_string(),a.dialog.as_ref().is_some_and(|w|w.is_open()).to_string(),a.total.to_string(),crate::cache::qa_child_counts()[0].to_string()];
   writeln!(self.csv,"{}",v.join(",")).map_err(|e|e.to_string())?;self.csv.flush().map_err(|e|e.to_string())?;
   if crate::cache::qa_child_counts()[0]!=0{return Err("unexpected parent full-bake stage".into())}Ok(())
  }
  fn open(&mut self,a:&mut App)->Result<(),String>{
   a.open_dialog();let d=a.dialog.as_ref().filter(|d|d.is_modern()&&d.is_open()).ok_or("real settings HWND absent")?;self.hwnd=d.hwnd().0;Ok(())
  }
  fn click(&self,a:&App,id:i32)->Result<(),String>{
   let d=a.dialog.as_ref().filter(|d|d.is_open()&&d.is_modern()).ok_or("settings not open")?;
   let h=d.control_for_test(id).0;
   if h.is_null()||unsafe{IsWindowVisible(h)}==0||unsafe{IsWindowEnabled(h)}==0{return Err(format!("native visible enabled button missing: {id}"))}
   unsafe{SendMessageW(h,0xf5,0,0);}Ok(())
  }
  fn overview_nonempty(&self,a:&App)->bool{
   a.cache_ui.overview.as_ref().and_then(|v|v.as_ref().ok()).is_some_and(|v|v.full_files>=6&&v.demand_files>=2&&v.failed_entries>=2)
  }
  fn overview_empty(&self,a:&App)->bool{
   a.cache_ui.overview.as_ref().and_then(|v|v.as_ref().ok()).is_some_and(|v|v.full_files==0&&v.full_bytes==0&&v.demand_files==0&&v.demand_bytes==0&&v.failed_entries>=2)
  }
  fn unloaded(&self,a:&App)->bool{a.settings.cache_mode()==0&&pid()==0&&a.pet.qa_cleanup_pool().1==0&&a.pet.qa_cleanup_demand_threads()==0&&!a.disk_cleanup_locked()}
  fn after_assert(&self,a:&App)->Result<(),String>{
   if !self.unloaded(a){return Err("cleanup still has active cache mode or writer".into())}
   let expected=self.expect_after.as_ref().ok_or("expected mode0 settings missing")?;
   let saved=Settings::load().map_err(|e|e.to_string())?;
   if &a.settings!=expected||&saved!=expected{return Err("mode0 not durably committed or unrelated settings changed".into())}
   if let Some((p,_))=&self.black{if p.exists(){return Err("authentic black cache persisted after confirmed clear".into())}}
   Ok(())
  }
  fn reopen_perf(&mut self,a:&mut App)->Result<(),String>{self.open(a)?;self.click(a,modern_settings::TAB_FIRST+3)}
  fn close(&mut self)->Result<(),String>{if unsafe{host::PostMessageW(self.hwnd,0x10,0,0)}==0{return Err("WM_CLOSE failed".into())}self.mark();Ok(())}
  pub(super) fn tick(&mut self,a:&mut App)->Result<(),String>{
   use modern_settings::CacheCleanupUi as U;
   let t=self.changed.elapsed().as_secs_f64();
   if self.last.elapsed().as_secs_f64()>=0.5{self.row(a,"sample")?;self.last=Instant::now();}
   if a.settings.updates||a.settings.cursor_theme||a.settings.auto_quiet||a.paused{return Err("isolated fixture drift".into())}
   if t>350.{return Err(format!("cleanup timeout at stage {}",self.stage))}
   if self.scenario=="restart"{
    if !self.unloaded(a)||launch()!=0{return Err("real restart did not retain live mode0 or spawned cache writer".into())}
    match self.stage{
     0 if t>=5.=>{self.reopen_perf(a)?;self.mark();self.stage=1;}
     1 if self.overview_empty(a)=>{self.row(a,"restart_mode0_no_cache_writer")?;self.close()?;self.stage=2;}
     2 if !a.dialog.as_ref().is_some_and(|d|d.is_open())=>{self.row(a,"restart_finished")?;a.quit=true;}
     _=>{}
    }return Ok(())
   }
   match self.stage{
    0=>{
     if a.settings.cache_mode()!=self.want_mode{return Err("QA initial cache mode drift".into())}
     let d=a.pet.disk_cache_stats();
     let ready=if self.want_mode==1{a.bake.state==2&&a.bake.coat==0&&d.index_ready&&pid()==0&&launch()==1}else{d.mode==2&&d.index_ready&&d.frames>0&&a.pet.qa_cleanup_demand_threads()==1};
     if ready{
      if self.want_mode==1{let p=crate::cache::qa_child_path(0,a.bake.scale)?;self.black=Some((p.clone(),stamp(&p)?));}
      self.row(a,"initial_active_cache")?;self.reopen_perf(a)?;self.mark();self.stage=1;
     }else if a.bake.state==3{return Err("initial full bake failed".into())}
    }
    1 if self.overview_nonempty(a)=>{
     self.pref_before=Some(std::fs::read(crate::config::preference_path().map_err(|e|e.to_string())?).map_err(|e|e.to_string())?);
     self.row(a,"cancel_request")?;self.click(a,modern_settings::CLEAR_CACHE_ID)?;self.mark();self.stage=2;
    }
    2 if self.dir.join("cancel-confirmed.txt").exists()=>{
     if a.settings.cache_mode()!=self.want_mode||a.disk_cleanup_locked()||!matches!(&a.cache_ui.cleanup,U::Idle){return Err("Cancel altered cache mode or triggered cleanup".into())}
     if self.pref_before.as_ref()!=Some(&std::fs::read(crate::config::preference_path().map_err(|e|e.to_string())?).map_err(|e|e.to_string())?){return Err("Cancel changed saved preferences bytes".into())}
     if let Some((p,s))=&self.black{if &stamp(p)?!=s{return Err("Cancel changed black cache body".into())}}
     self.row(a,"cancel_no_change")?;
     if self.want_mode==1{self.click(a,modern_settings::TAB_FIRST)?;self.click(a,modern_settings::CARD_FIRST+13)?;self.mark();self.stage=3;}
     else{self.mark();self.stage=4;}
    }
    3 if a.settings.coat==13&&a.bake.coat==13&&a.bake.state==1&&a.pet.qa_cleanup_pool().1>0&&pid()!=0&&launch()==2=>{
     self.active_devon=pid();self.click(a,modern_settings::TAB_FIRST+3)?;self.mark();self.stage=4;
    }
    4=>{
     if self.want_mode==1&&(pid()!=self.active_devon||a.bake.state!=1){return Err("Devon was not active when clear requested".into())}
     if self.want_mode==2&&a.pet.qa_cleanup_demand_threads()!=1{return Err("demand actor not active when clear requested".into())}
     let mut live=a.settings;live.set_cache_mode(0);self.expect_after=Some(live);self.launch_before=launch();self.row(a,"confirm_request_active_writer")?;
     self.click(a,modern_settings::CLEAR_CACHE_ID)?;self.mark();self.stage=5;
    }
    5=>{
     if let U::Failed(e)=&a.cache_ui.cleanup{return Err(format!("cleanup App error: {e}"))}
     if let U::Done(report)=&a.cache_ui.cleanup{
      if !self.dir.join("confirm-confirmed.txt").exists(){return Ok(())}
      if report.removed_files<9||report.removed_bytes==0||report.failed_files<2{return Err(format!("unexpected cleanup scope report {report:?}"))}
      self.after_assert(a)?;
      if launch()!=self.launch_before{return Err("cold worker relaunched during cleanup".into())}
      if self.overview_empty(a){self.row(a,"done_zero_owned_cache_bytes")?;self.close()?;self.stage=6;}
     }
    }
    6 if !a.dialog.as_ref().is_some_and(|d|d.is_open())&&unsafe{IsWindow(self.hwnd)}==0=>{self.row(a,"closed_after_cleanup")?;self.mark();self.stage=7;}
    6 if t>15.=>return Err("settings failed to close".into()),
    7 if t>=120.=>{
     self.after_assert(a)?;if launch()!=self.launch_before{return Err("cache writer relaunched after 120s".into())}
     self.row(a,"after_120s_no_cache_revival")?;self.reopen_perf(a)?;self.mark();self.stage=8;
    }
    8 if self.overview_empty(a)=>{self.after_assert(a)?;self.row(a,"reopened_zero_owned_cache_bytes")?;self.close()?;self.stage=9;}
    9 if !a.dialog.as_ref().is_some_and(|d|d.is_open())=>{self.row(a,"cleanup_finished")?;a.quit=true;}
    _=>{}
   }Ok(())
  }
 }
}

