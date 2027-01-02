// QA-only read observer, attached to the real App::run and real Settings loaded by product.
#[cfg(windows)]
mod qa_core_config_probe{
 use super::{App,Settings};
 use std::{fs::{self,File},io::Write,path::PathBuf,time::Instant};
 pub(super) struct Probe { path:PathBuf,last:Option<Settings>,trace:File,seq:u64,started:Instant }
 impl Probe {
  pub(super) fn new()->Result<Option<Self>,String>{
   let Some(path)=std::env::var_os("CHASEPAW_QA_CORE_OBSERVE")else{return Ok(None)};
   let path=PathBuf::from(path);
   if !path.is_dir(){return Err("QA state directory must already exist".into())}
   let mut trace=File::create(path.join("core-state.csv")).map_err(|e|e.to_string())?;
   writeln!(trace,"seq,elapsed_ms,pid,control_hwnd,coat,size,opacity,pointer,cache_mode,theme,snapshot").map_err(|e|e.to_string())?;
   trace.flush().map_err(|e|e.to_string())?;
   Ok(Some(Self{path,last:None,trace,seq:0,started:Instant::now()}))
  }
  pub(super) fn record_if_changed(&mut self,app:&App)->Result<(),String>{
   let live=app.settings;
   if self.last==Some(live){return Ok(())}
   self.seq+=1;
   let filename=format!("settings-{:04}.txt",self.seq);
   // Actual Settings originally loaded/applied by real App, serialized only for observation.
   fs::write(self.path.join(&filename),live.serialize()).map_err(|e|e.to_string())?;
   writeln!(self.trace,"{},{:.3},{},{},{},{},{},{},{},{},{}",self.seq,self.started.elapsed().as_secs_f64()*1000.,std::process::id(),app.host.control as usize,live.coat,live.size,live.opacity,live.pointer as u8,live.cache_mode(),live.cursor_theme,filename).map_err(|e|e.to_string())?;
   self.trace.flush().map_err(|e|e.to_string())?;
   self.last=Some(live);
   Ok(())
  }
 }
}

