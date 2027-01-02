// Scratch-only native black -> Devon -> black reproduction, not product instrumentation.
#[cfg(windows)]
mod devon_repro_probe {
 use super::*;
 use std::{io::{Read,Write},time::Instant,path::{Path,PathBuf},collections::BTreeMap};
 use sha2::{Digest,Sha256};
 #[link(name="user32")]extern "system"{fn SendMessageW(w:H,m:u32,wp:usize,lp:isize)->isize;fn IsWindow(w:H)->i32;fn IsWindowVisible(w:H)->i32;fn GetDpiForWindow(w:H)->u32;}
 type Stamp=(u64,u64,u32,String);
 fn stamp(path:&Path)->Result<Stamp,String>{
   let mut f=std::fs::File::open(path).map_err(|e|e.to_string())?;
   let m=f.metadata().map_err(|e|e.to_string())?;
   let t=m.modified().map_err(|e|e.to_string())?.duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?;
   let mut h=Sha256::new();let mut buf=[0u8;65536];
   loop{let n=f.read(&mut buf).map_err(|e|e.to_string())?;if n==0{break;}h.update(&buf[..n]);}
   Ok((m.len(),t.as_secs(),t.subsec_nanos(),format!("{:x}",h.finalize())))
 }
 pub(super) struct Probe{
   csv:std::fs::File,files:std::fs::File,clock:Instant,changed:Instant,last:Instant,
   stage:u8,old:bool,cap:bool,bytes_cap:bool,scale:f64,hwnd:H,dpi:u32,black:Option<PathBuf>,black_stamp:Option<Stamp>,seeds:BTreeMap<PathBuf,Stamp>,
   before:[u64;6],back_cold:bool,
 }
 impl Probe{
  pub(super) fn new()->Result<Self,String>{
   let path=PathBuf::from(std::env::var_os("CHASEPAW_MICA_QA_CSV").ok_or("QA CSV absent")?);
   let mut csv=std::fs::File::create(&path).map_err(|e|e.to_string())?;
   let mut files=std::fs::File::create(path.with_file_name("pack-stamps.csv")).map_err(|e|e.to_string())?;
   writeln!(csv,"pid,t_s,phase,app_coat,bake_coat,scale_bits,bake_state,bake_done,bake_total,index_ready,disk_bytes,actual_disk_path,chosen_workers,live_workers,worker_elapsed_ms,cold_jobs,fast_index_hits,coordinator_jobs,disk_decodes,lru_hits,ordinary_rasters,settings_hwnd,actual_dpi").map_err(|e|e.to_string())?;
   writeln!(files,"phase,file,exists,bytes,mtime_s,mtime_ns,sha256").map_err(|e|e.to_string())?;
   let now=Instant::now();
   Ok(Self{csv,files,clock:now,changed:now,last:now,stage:0,old:std::env::var("CHASEPAW_QA_LEGACY_REPRO").ok().as_deref()==Some("1"),cap:matches!(std::env::var("CHASEPAW_QA_CAP_FIXTURE").ok().as_deref(),Some("count"|"bytes")),bytes_cap:std::env::var("CHASEPAW_QA_CAP_FIXTURE").ok().as_deref()==Some("bytes"),scale:0.,hwnd:std::ptr::null_mut(),dpi:0,black:None,black_stamp:None,seeds:BTreeMap::new(),before:[0;6],back_cold:false})
  }
  fn mark(&mut self){self.changed=Instant::now();}
  fn row(&mut self,a:&App,phase:&str)->Result<(),String>{
   let d=a.pet.disk_cache_stats();let (chosen,live,ms)=a.pet.qa_coat_pool();
   let c=crate::cache::qa_coat_counts();
   let path=a.pet.qa_devon_disk().map_or(String::new(),|p|p.file_name().map_or(String::new(),|name|name.to_string_lossy().into_owned()));
   let v=[std::process::id().to_string(),format!("{:.3}",self.clock.elapsed().as_secs_f64()),phase.to_owned(),a.settings.coat.to_string(),a.bake.coat.to_string(),format!("{:016x}",a.bake.scale.to_bits()),a.bake.state.to_string(),a.bake.done.to_string(),a.bake.total.to_string(),d.index_ready.to_string(),d.bytes.to_string(),path,chosen.to_string(),live.to_string(),ms.to_string(),c[0].to_string(),c[1].to_string(),c[2].to_string(),c[3].to_string(),c[4].to_string(),c[5].to_string(),a.dialog.as_ref().is_some_and(|d|d.is_open()).to_string(),self.dpi.to_string()];
   writeln!(self.csv,"{}",v.join(",")).map_err(|e|e.to_string())?;self.csv.flush().map_err(|e|e.to_string())
  }
  fn file(&mut self,phase:&str,path:&Path)->Result<Option<Stamp>,String>{
   let name=path.file_name().unwrap().to_string_lossy();
   let s=if path.is_file(){let s=stamp(path)?;writeln!(self.files,"{phase},{name},true,{},{},{},{}",s.0,s.1,s.2,s.3).map_err(|e|e.to_string())?;Some(s)}
   else{writeln!(self.files,"{phase},{name},false,0,0,0,",).map_err(|e|e.to_string())?;None};
   self.files.flush().map_err(|e|e.to_string())?;Ok(s)
  }
  fn verify_kept(&mut self,phase:&str)->Result<(),String>{
   let p=self.black.clone().ok_or("QA black path absent")?;
   let v=self.file(phase,&p)?;
   if v!=self.black_stamp{return Err(format!("original black pack changed or disappeared at {phase}"))}
   let seeds:Vec<_>=self.seeds.iter().map(|(p,s)|(p.clone(),s.clone())).collect();
   for(p,s)in seeds{if self.file(phase,&p)?!=Some(s){return Err(format!("historical key lost or changed {p:?} at {phase}"))}}
   Ok(())
  }
  fn ready(&self,a:&App,dest:u8)->bool{
   let d=a.pet.disk_cache_stats();a.settings.coat==dest&&a.bake.state==2&&a.bake.coat==i32::from(dest)&&a.bake.total>0&&a.bake.done==a.bake.total&&d.mode==1&&d.index_ready&&d.frames==a.bake.total as u32&&d.bytes>0&&a.pet.qa_coat_pool().1==0
  }
  fn same_scale(&self,a:&App)->Result<(),String>{if self.scale.to_bits()!=a.bake.scale.to_bits(){return Err("DPI/physical scale drift: not same key".into())}Ok(())}
  fn click(&mut self,a:&App,dest:u8,phase:&str)->Result<(),String>{
   let d=a.dialog.as_ref().filter(|d|d.is_open()&&d.is_modern()).ok_or("native settings HWND missing")?;
   let h=d.control_for_test(modern_settings::CARD_FIRST+i32::from(dest)).0;
   if h.is_null()||unsafe{IsWindowVisible(h)}==0{return Err(format!("appearance card {dest} is not available"))}
   self.before=crate::cache::qa_coat_counts();self.row(a,phase)?;
   unsafe{SendMessageW(h,0xf5,0,0);} // normal native button -> LIVE_MODERN -> App::apply_live, never bypass.
   self.mark();Ok(())
  }
  fn check_cold(&mut self,a:&App,n:u64,phase:&str)->Result<(),String>{
   self.same_scale(a)?;self.row(a,phase)?;
   if crate::cache::qa_coat_counts()[0]-self.before[0]!=n || (a.pet.qa_coat_pool().0>0)!=(n>0){return Err(format!("actual cold raster count mismatch at {phase}"))}
   Ok(())
  }
  pub(super) fn tick(&mut self,a:&mut App)->Result<(),String>{
   if !a.settings.baked||a.settings.size!=78||a.settings.updates||a.settings.cursor_theme||a.settings.auto_quiet||a.paused{return Err("QA isolated fixture drift".into())}
   let e=self.changed.elapsed().as_secs_f64();
   if self.last.elapsed().as_secs_f64()>=1.{self.row(a,"sample")?;self.last=Instant::now();}
   if matches!(self.stage,0|3|5|7|9)&&(e>480.||a.bake.state==3){return Err(format!("bake failure/timeout stage {} coat {} state {}",self.stage,a.settings.coat,a.bake.state))}
   match self.stage{
    0 if self.ready(a,0)=>{
     self.scale=a.bake.scale;self.row(a,"initial_black_ready")?;
     if crate::cache::qa_coat_counts()[0]!=1{return Err("initial black not exactly one fresh cold job".into())}
     let black=crate::cache::qa_devon_path(0,self.scale)?;
     self.black_stamp=self.file("initial_black_ready",&black)?;
     if self.black_stamp.is_none(){return Err("fresh black expected committed exact file".into())}
     self.black=Some(black.clone());
     if self.cap{
      std::thread::sleep(std::time::Duration::from_secs(1)); // deterministic later file mtime; this is disk-retention QA, not RAM benchmark.
      self.file("initial_black_index",&black.with_extension("ccri"))?.ok_or("black index missing")?;
      let paths=crate::cache::qa_devon_seed_others(self.scale,self.bytes_cap)?;
      for p in paths{
       for f in [p.clone(),p.with_extension("ccri")]{
        let s=self.file(if self.bytes_cap{"seed_valid_others_bytes"}else{"seed_valid_others_count"},&f)?.ok_or("QA seed missing")?;
        if (s.1,s.2)<=(self.black_stamp.as_ref().unwrap().1,self.black_stamp.as_ref().unwrap().2){return Err("QA seed timestamp must be newer than black to deterministically exercise oldest-v9 eviction".into())}
        self.seeds.insert(f,s);
       }
      }
     }
     self.mark();self.stage=1;
    }
    1 if e>=4.=>{a.open_dialog();let d=a.dialog.as_ref().filter(|d|d.is_modern()&&d.is_open()).ok_or("modern settings not created")?;self.hwnd=d.hwnd().0;self.dpi=unsafe{GetDpiForWindow(self.hwnd)};self.mark();self.stage=2;}
    2 if e>=4.=>{let p=crate::cache::qa_devon_path(13,self.scale)?;if p.exists(){return Err("Devon target was not a fresh exact key".into())}self.click(a,13,"click_devon")?;self.stage=3;}
    3 if self.ready(a,13)=>{
     self.check_cold(a,1,"devon_cold_ready")?;
     let p=crate::cache::qa_devon_path(13,self.scale)?;self.file("devon_cold_ready",&p)?.ok_or("Devon pack missing")?;
     let b=self.black.clone().unwrap();
     let kept=self.file("after_devon_publish_black",&b)?.is_some();
     self.back_cold=!kept;
     if self.old&&self.cap&&kept{return Err("old 8-pack/160MiB retention limit did not reproduce black eviction".into())}
     if !self.old{self.verify_kept("after_devon_publish")?;}
     self.mark();self.stage=4;
    }
    4 if e>=3.=>{self.click(a,0,"click_black_return")?;self.stage=5;}
    5 if self.ready(a,0)=>{
     let n=if self.old&&self.back_cold{1}else{0};
     let label=if n==1{"black_return_rebaked"}else{"black_return_warm"};
     self.check_cold(a,n,label)?;
     let b=self.black.clone().unwrap();let now=self.file(label,&b)?.ok_or("returned black exact file missing")?;
     if n==1{let old=self.black_stamp.as_ref().unwrap();if (now.1,now.2)==(old.1,old.2){return Err("rebaked old black retained old mtime unexpectedly".into())}}
     else if Some(now)!=self.black_stamp{return Err("valid warm black pack was rewritten".into())}
     if self.old{self.mark();self.stage=10;}else{self.verify_kept(label)?;self.mark();self.stage=6;}
    }
    6 if e>=3.=>{self.click(a,13,"click_devon_again")?;self.stage=7;}
    7 if self.ready(a,13)=>{
     self.check_cold(a,0,"devon_return_warm")?;self.verify_kept("devon_return_warm")?;
     // Explicit test-only sidecar loss, never product/user directories; black reader is inactive.
     let side=self.black.as_ref().unwrap().with_extension("ccri");
     std::fs::remove_file(&side).map_err(|e|format!("isolated sidecar remove: {e}"))?;
     self.file("qa_removed_black_sidecar",&side)?;
     self.mark();self.stage=8;
    }
    8 if e>=3.=>{self.click(a,0,"click_black_missing_sidecar")?;self.stage=9;}
    9 if self.ready(a,0)=>{
     self.check_cold(a,0,"black_valid_body_reindexed_no_bake")?;
     self.verify_kept("black_valid_body_reindexed_no_bake")?;
     let side=self.black.as_ref().unwrap().with_extension("ccri");
     self.file("black_sidecar_recreated",&side)?.ok_or("valid black body ready without restored index file")?;
     self.mark();self.stage=10;
    }
    10 if e>=3.=>{if unsafe{host::PostMessageW(self.hwnd,0x10,0,0)}==0{return Err("WM_CLOSE failed".into())}self.mark();self.stage=11;}
    11=>{if !a.dialog.as_ref().is_some_and(|d|d.is_open())&&unsafe{IsWindow(self.hwnd)}==0{self.row(a,"closed_finished")?;self.stage=12;a.quit=true;}else if e>15.{return Err("settings did not close".into())}}
    _=>{}
   }Ok(())
  }
 }
}

