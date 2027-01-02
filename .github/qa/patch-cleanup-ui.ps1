# Scratch-only instrumentation, actual App/run and live worker state.
$ErrorActionPreference='Stop'
function Replace-Once([string]$s,[string]$a,[string]$b){
 $a=$a.Replace("`r`n","`n");$b=$b.Replace("`r`n","`n")
 if(([regex]::Matches($s,[regex]::Escape($a))).Count -ne 1){throw "Cleanup QA source anchor mismatch: $a"}
 return $s.Replace($a,$b)
}
$sources=@{}
foreach($file in 'app','cache','pet','settings_preview_worker','cache_demand'){$sources[$file]=[IO.File]::ReadAllText((Resolve-Path "src/$file.rs")).Replace("`r`n","`n")}
$sources['settings_preview_worker']=Replace-Once $sources['settings_preview_worker'] 'pub(crate) struct ColdBakeProcess{inner:WorkerProcess,terminal:bool}' 'pub(crate) struct ColdBakeProcess{inner:WorkerProcess,terminal:bool,qa_pid:u32}'
$sources['settings_preview_worker']=Replace-Once $sources['settings_preview_worker'] 'Ok(ColdBakeProcess{inner:WorkerProcess{job:Some(job),process,#[cfg(test)]pid:pi.pid},terminal:false})' 'QA_CHILD_LAUNCHES.fetch_add(1,std::sync::atomic::Ordering::SeqCst);QA_CHILD_LAST.store(pi.pid,std::sync::atomic::Ordering::SeqCst);qa_child_event("launch",pi.pid,0);
  Ok(ColdBakeProcess{inner:WorkerProcess{job:Some(job),process,#[cfg(test)]pid:pi.pid},terminal:false,qa_pid:pi.pid})'
$sources['settings_preview_worker']=Replace-Once $sources['settings_preview_worker'] '    Ok(Some(code))
   },
   _=>Err(win("wait for cold bake process").0),' '    QA_CHILD_LAST.store(0,std::sync::atomic::Ordering::SeqCst);qa_child_event("exit",self.qa_pid,code);Ok(Some(code))
   },
   _=>Err(win("wait for cold bake process").0),'
$sources['settings_preview_worker']=Replace-Once $sources['settings_preview_worker'] '   COLD_BAKE_REAP_FAULT.store(true,std::sync::atomic::Ordering::Release);
   return Err(e.0)
  }
  Ok(())
 }
}
impl Drop for ColdBakeProcess' '   COLD_BAKE_REAP_FAULT.store(true,std::sync::atomic::Ordering::Release);qa_child_event("reap_failed",self.qa_pid,1);
   return Err(e.0)
  }
  QA_CHILD_LAST.store(0,std::sync::atomic::Ordering::SeqCst);qa_child_event("cancel_reaped",self.qa_pid,0);Ok(())
 }
}
impl Drop for ColdBakeProcess'
$sources['cache']=Replace-Once $sources['cache'] 'fn render_stage(s:&Shared,j:Job,f:File)->Result<(),String>{' 'fn render_stage(s:&Shared,j:Job,f:File)->Result<(),String>{
 if std::env::args().nth(1).as_deref()!=Some("--cache-bake-worker"){QA_PARENT_RENDER_STAGE.fetch_add(1,Ordering::Relaxed);}'
$sources['cache']=Replace-Once $sources['cache'] 'let f=if let Some(s)=self.transient_session.as_mut(){Rc::new(s.render(id,scale)?)}else{' 'QA_FOREGROUND_RENDER.fetch_add(1,Ordering::Relaxed);let f=if let Some(s)=self.transient_session.as_mut(){Rc::new(s.render(id,scale)?)}else{'
$sources['cache']=Replace-Once $sources['cache'] 'decode(&data[24..],r).map(Some)' 'decode(&data[24..],r).map(|f|{QA_FRAME_DECODE.fetch_add(1,Ordering::Relaxed);Some(f)})'
$sources['app']=Replace-Once $sources['app'] 'fn run(&mut self,mut update_health:Option<&str>)->Result<(),String>{
  loop{' 'fn run(&mut self,mut update_health:Option<&str>)->Result<(),String>{
  let mut qa=cleanup_ui_probe::Probe::new()?;
  loop{
   if let Err(e)=qa.tick(self){let _=std::env::var_os("CHASEPAW_QA_CLEANUP_DIR").map(|p|std::fs::write(std::path::PathBuf::from(p).join("failure.txt"),&e));return Err(e)}if self.quit{break}'
$sources['pet']=Replace-Once $sources['pet'] 'pub fn diagnostic_cache(&self)->(usize,usize){self.cache.diagnostic_cache()}' 'pub fn diagnostic_cache(&self)->(usize,usize){self.cache.diagnostic_cache()}
 pub fn qa_cleanup_pool(&self)->(usize,usize,u64){self.cache.diagnostic_bake_pool()}
 pub fn qa_cleanup_demand_threads(&self)->usize{self.cache.qa_cleanup_demand_threads()}'
$sources['cache_demand']=Replace-Once $sources['cache_demand'] 'fn worker(c:Arc<Control>,root:PathBuf,rx:Receiver<Command>,tx:SyncSender<Ready>){' 'fn worker(c:Arc<Control>,root:PathBuf,rx:Receiver<Command>,tx:SyncSender<Ready>){
 let _qa_thread=QaDemandThread::new();'
$sources['settings_preview_worker'] += '
static QA_CHILD_LAUNCHES:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
static QA_CHILD_LAST:std::sync::atomic::AtomicU32=std::sync::atomic::AtomicU32::new(0);
pub(crate) fn qa_child_launches()->u64{QA_CHILD_LAUNCHES.load(std::sync::atomic::Ordering::SeqCst)}
pub(crate) fn qa_child_last()->u32{QA_CHILD_LAST.load(std::sync::atomic::Ordering::SeqCst)}
fn qa_child_event(kind:&str,pid:u32,code:u32){
 use std::io::Write;
 let Some(p)=std::env::var_os("CHASEPAW_QA_CHILD_EVENTS")else{return};
 let ms=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d|d.as_millis()).unwrap_or(0);
 if let Ok(mut file)=std::fs::OpenOptions::new().create(true).append(true).open(p){let _=writeln!(file,"{ms},{kind},{},{pid},{code}",std::process::id());let _=file.flush();}
}
'
$sources['cache'] += '
static QA_PARENT_RENDER_STAGE:AtomicU64=AtomicU64::new(0);
static QA_FOREGROUND_RENDER:AtomicU64=AtomicU64::new(0);
static QA_FRAME_DECODE:AtomicU64=AtomicU64::new(0);
pub(crate) fn qa_child_counts()->[u64;3]{[QA_PARENT_RENDER_STAGE.load(Ordering::Relaxed),QA_FOREGROUND_RENDER.load(Ordering::Relaxed),QA_FRAME_DECODE.load(Ordering::Relaxed)]}
pub(crate) fn qa_child_path(coat:u8,scale:f64)->Result<PathBuf,String>{
 let t=Target::new(coat,scale).ok_or("QA invalid exact cache target")?;
 Ok(root_dir().ok_or("QA isolated root unavailable")?.join(t.file()))
}
impl FrameCache{pub(crate) fn qa_child_disk(&self)->Option<PathBuf>{self.disk.as_ref().map(|d|d.path.clone())}}

impl FrameCache{pub(crate) fn qa_cleanup_demand_threads(&self)->usize{cache_demand::qa_cleanup_threads()}}
'
$sources['cache_demand'] += '
static QA_DEMAND_THREADS:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
struct QaDemandThread;
impl QaDemandThread{fn new()->Self{QA_DEMAND_THREADS.fetch_add(1,std::sync::atomic::Ordering::SeqCst);Self}}
impl Drop for QaDemandThread{fn drop(&mut self){QA_DEMAND_THREADS.fetch_sub(1,std::sync::atomic::Ordering::SeqCst);}}
pub(super) fn qa_cleanup_threads()->usize{QA_DEMAND_THREADS.load(std::sync::atomic::Ordering::SeqCst)}
'
$sources['app'] += "`n"+[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'cleanup-ui-probe.rs.inc'))
foreach($file in $sources.Keys){[IO.File]::WriteAllText((Resolve-Path "src/$file.rs"),$sources[$file])}

