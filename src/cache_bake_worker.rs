//! Cold full-bake native subprocess. Never opens a cache path or installs a pack.
//! Parent owns file naming, generation, validation, publication and retention.
use super::*;
use std::{cell::UnsafeCell,ffi::c_void,mem::size_of,os::windows::io::{AsRawHandle,FromRawHandle},ptr::{null,null_mut,NonNull},sync::atomic::AtomicU32};
type H=*mut c_void;
pub(crate) const ARG:&str="--cache-bake-worker";
const IPC_MAGIC:[u8;8]=*b"CPBK0002";
const PAGE:u32=4096;
const PENDING:u32=0;const RUNNING:u32=1;const DONE:u32=2;const FAILED:u32=3;
const ERR_BYTES:usize=512;
const TICK:Duration=Duration::from_millis(40);
const TIMEOUT:Duration=Duration::from_secs(900);
const STALL:Duration=Duration::from_secs(120);
#[repr(C)]#[derive(Clone,Copy,PartialEq,Eq,Debug)]
struct Request{magic:[u8;8],version:u32,struct_bytes:u32,generation:u64,scale:u64,coat:u32,workers:u32,total:u32,reserved:u32,format:[u8;8],digest:[u8;64],pack:[u8;64]}
#[repr(C)]
struct Control{request:Request,state:AtomicU32,chosen:AtomicU32,live:AtomicU32,done:AtomicU32,error_len:AtomicU32,error:UnsafeCell<[u8;ERR_BYTES]>}
const _:()=assert!(size_of::<Control>()<=PAGE as usize);
impl Request{
 fn new(j:Job)->Result<Self,String>{
  let total=frame_ids(j.target.coat).len();let workers=j.workers.clamp(1,MAX_BAKE_WORKERS).min(total);
  if total==0||total>i32::MAX as usize||workers==0{return Err("empty cold bake request".into())}
  Ok(Self{magic:IPC_MAGIC,version:2,struct_bytes:size_of::<Control>()as u32,generation:j.generation,scale:j.target.scale,coat:j.target.coat.into(),workers:workers as u32,total:total as u32,reserved:0,format:*MAGIC,digest:j.target.digest,pack:EMBEDDED_PACK_SHA256.as_bytes().try_into().map_err(|_|"invalid embedded pack identity")?})
 }
 fn validate_header(self)->Result<(),String>{
  if self.magic!=IPC_MAGIC||self.version!=2||self.format!=*MAGIC||!self.digest.iter().all(|&b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))||self.struct_bytes!=size_of::<Control>()as u32||self.reserved!=0||self.pack.as_slice()!=EMBEDDED_PACK_SHA256.as_bytes()||self.coat>14||self.workers==0||self.workers as usize>MAX_BAKE_WORKERS||self.total==0||self.total>i32::MAX as u32||self.workers>self.total{return Err("invalid cold bake request header".into())}
  let scale=f64::from_bits(self.scale);
  if !scale.is_finite()||scale<=0.||scale>20.{return Err("invalid cold bake target".into())}
  Ok(())
 }
 fn validated_job(self)->Result<Job,String>{
  self.validate_header()?;
  // Child initializes its own locked cache identity before this call.
  let target=Target::new(self.coat as u8,f64::from_bits(self.scale)).ok_or("invalid cold bake target")?;
  if target.digest!=self.digest{return Err("cold bake asset digest mismatch".into())}
  Ok(Job{generation:self.generation,target,workers:self.workers as usize,repair:false,not_before:None})
 }
}
impl Control{
 fn new(request:Request)->Self{Self{request,state:AtomicU32::new(PENDING),chosen:AtomicU32::new(0),live:AtomicU32::new(0),done:AtomicU32::new(0),error_len:AtomicU32::new(0),error:UnsafeCell::new([0;ERR_BYTES])}}
 // Request is immutable after launch. During the child lifetime only aligned
 // AtomicU32 fields are shared; no parent mutable byte slices alias the mapping.
 fn progress(&self,s:&Shared){self.chosen.store(s.chosen.load(Ordering::Acquire)as u32,Ordering::Release);self.live.store(s.live.load(Ordering::Acquire)as u32,Ordering::Release);self.done.store(lock(s).status.done.max(0)as u32,Ordering::Release);}
 // Error payload written once by child, read by parent only after signalled exit.
 fn fail(&self,msg:&str){let bytes=msg.as_bytes();let n=bytes.len().min(ERR_BYTES);unsafe{(&mut *self.error.get())[..n].copy_from_slice(&bytes[..n]);}self.error_len.store(n as u32,Ordering::Release);self.state.store(FAILED,Ordering::Release);}
 fn exited_error(&self)->String{let n=(self.error_len.load(Ordering::Acquire)as usize).min(ERR_BYTES);unsafe{String::from_utf8_lossy(&(&*self.error.get())[..n]).into_owned()}}
}
#[link(name="kernel32")]extern "system"{
 fn CreateFileMappingW(file:H,security:H,protect:u32,max_high:u32,max_low:u32,name:*const u16)->H;
 fn MapViewOfFile(mapping:H,access:u32,offset_high:u32,offset_low:u32,length:usize)->H;
 fn UnmapViewOfFile(view:*const c_void)->i32;
 fn GetHandleInformation(h:H,flags:*mut u32)->i32;
 fn CloseHandle(h:H)->i32;
 fn OpenProcess(access:u32,inherit:i32,pid:u32)->H;
 fn WaitForSingleObject(h:H,ms:u32)->u32;
}
struct Handle(H);
impl Drop for Handle{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
struct View(NonNull<Control>);
impl View{
 fn map(h:&Handle)->Result<Self,String>{let p=unsafe{MapViewOfFile(h.0,0x6,0,0,PAGE as usize)};NonNull::new(p.cast()).map(Self).ok_or_else(||std::io::Error::last_os_error().to_string())}
 fn control(&self)->&Control{unsafe{self.0.as_ref()}}
}
impl Drop for View{fn drop(&mut self){unsafe{UnmapViewOfFile(self.0.as_ptr().cast());}}}
struct Mapping{view:View,handle:Handle}
impl Mapping{
 fn create(req:Request)->Result<Self,String>{
  let m=unsafe{CreateFileMappingW(-1isize as H,null_mut(),4,0,PAGE,null())};
  if m.is_null(){return Err(format!("cold bake IPC: {}",std::io::Error::last_os_error()))}
  let handle=Handle(m);let view=View::map(&handle)?;
  unsafe{view.0.as_ptr().write(Control::new(req));}
  Ok(Self{view,handle})
 }
}
fn parse_handle(s:&str)->Option<H>{if s.is_empty()||s.len()>2*size_of::<usize>()||!s.as_bytes().iter().all(u8::is_ascii_hexdigit){return None}let n=usize::from_str_radix(s,16).ok()?;(n!=0&&n!=usize::MAX).then_some(n as H)}
fn valid_handle(h:H)->bool{let mut f=0;unsafe{GetHandleInformation(h,&mut f)!=0}}
fn child(c:&Control,mut file:File)->Result<(),String>{
 c.request.validate_header()?;
 if c.state.load(Ordering::Acquire)!=PENDING||c.chosen.load(Ordering::Acquire)!=0||c.done.load(Ordering::Acquire)!=0||c.live.load(Ordering::Acquire)!=0||c.error_len.load(Ordering::Acquire)!=0{return Err("invalid pending cold bake IPC state".into())}
 let meta=file.metadata().map_err(ioerr)?;if !meta.is_file()||meta.len()!=0||file.stream_position().map_err(ioerr)?!=0{return Err("invalid nonempty cold bake staging handle".into())}
 // The child never executes normal settings/tray/singleton/guard/updater code.
 let _asset=crate::initialize_asset_runtime()?;
 let j=c.request.validated_job()?;
 if frame_ids(j.target.coat).len()!=c.request.total as usize{return Err("cold bake frame count mismatch".into())}
 let s=Shared{generation:AtomicU64::new(j.generation),signal:Mutex::new(Signal{pending:None,stop:false,status:BakeStatus{state:1,total:c.request.total as i32,done:0,coat:j.target.coat as i32,scale:j.target.value()},ready:None,error:None}),wake:Condvar::new(),chosen:AtomicUsize::new(0),live:AtomicUsize::new(0),elapsed_ms:AtomicU64::new(0),running:AtomicBool::new(true)};
 c.state.store(RUNNING,Ordering::Release);
 let result=thread::scope(|scope|{
  let sr=&s;let h=thread::Builder::new().name("catcursor-isolated-bake".into()).spawn_scoped(scope,move||render_stage(sr,j,file)).map_err(ioerr)?;
  while !h.is_finished(){c.progress(&s);thread::sleep(TICK);}
  h.join().map_err(|_|"cold bake coordinator panicked".to_string())?
 });
 c.progress(&s);result?;
 if c.done.load(Ordering::Acquire)!=c.request.total||c.live.load(Ordering::Acquire)!=0||c.chosen.load(Ordering::Acquire)!=c.request.workers{return Err("incomplete cold bake staging output".into())}
 c.state.store(DONE,Ordering::Release);Ok(())
}
pub(crate) fn worker_entry(args:&[String])->i32{
 if args.len()!=2{return 2}let(Some(m),Some(f))=(parse_handle(&args[0]),parse_handle(&args[1]))else{return 2};
 if m==f||!valid_handle(m)||!valid_handle(f){return 3}
 let mapping=Handle(m);let file=unsafe{File::from_raw_handle(f)};let Ok(view)=View::map(&mapping)else{return 3};let c=view.control();
 // A bad mapping must not cause a write using its advertised offsets.
 if c.request.validate_header().is_err(){return 4}
 match std::panic::catch_unwind(std::panic::AssertUnwindSafe(||child(c,file))){
  Ok(Ok(()))=>0,Ok(Err(e))=>{c.fail(&e);5},Err(_)=>{c.fail("cold bake child panic");6}
 }
}
struct LiveReset<'a>(&'a Shared);
impl Drop for LiveReset<'_>{fn drop(&mut self){if !crate::settings_preview_worker::cold_bake_reaping_failed(){self.0.live.store(0,Ordering::Release);}}}
pub(super) fn render_in_child(s:&Shared,j:Job,file:File)->Result<(),String>{
 if !active(s,j){return Err("cancelled".into())}
 let req=Request::new(j)?;let map=Mapping::create(req)?;let _live_reset=LiveReset(s);
 let mut process=crate::settings_preview_worker::launch_cold_bake(map.handle.0,file.as_raw_handle())?;
 // Parent staging descriptor is not needed while child owns its duplicate.
 drop(file);
 let c=map.view.control();let started=Instant::now();let mut last_change=started;let mut last_done=0;
 loop{
  if !active(s,j){let result=process.cancel();if result.is_ok(){s.live.store(0,Ordering::Release);}result?;return Err("cancelled".into())}
  let exited=match process.poll_exit(TICK.as_millis()as u32){Ok(v)=>v,Err(e)=>{let result=process.cancel();if result.is_ok(){s.live.store(0,Ordering::Release);}result?;return Err(e)}};
  let done=c.done.load(Ordering::Acquire);let live=c.live.load(Ordering::Acquire);let chosen=c.chosen.load(Ordering::Acquire);
  if done>req.total||live>req.workers||chosen>req.workers||done<last_done{
   let result=process.cancel();if result.is_ok(){s.live.store(0,Ordering::Release);}result?;return Err("invalid cold bake progress".into())
  }
  // Generation is checked under the same gate used by cancel/ready. No
  // obsolete progress can overwrite the next request's status.
  {let mut g=lock(s);if active(s,j){s.live.store(live as usize,Ordering::Release);s.chosen.store(chosen as usize,Ordering::Release);g.status.done=done as i32;}}
  if done!=last_done{last_done=done;last_change=Instant::now();}
  if let Some(code)=exited{
   s.live.store(0,Ordering::Release);
   if code!=0||c.state.load(Ordering::Acquire)!=DONE||c.request!=req||done!=req.total||live!=0||chosen!=req.workers{
    return Err(format!("isolated cold bake exit {code}: {}",c.exited_error()))
   }
   // This is not publication. The parent validates canonical records and
   // atomically renames under its original generation gate after this return.
   return Ok(())
  }
  if started.elapsed()>TIMEOUT||last_change.elapsed()>STALL{let result=process.cancel();if result.is_ok(){s.live.store(0,Ordering::Release);}result?;return Err("cold bake child timed out or stopped progressing".into())}
 }
}
// A killed parent cannot run StagingGuard. Only old recognized staging files
// in this cache namespace are eligible, and exclusive delete-on-close refuses
// an open writer. No committed pack, index, or other path is touched.
fn dead_pid(pid:u32)->bool{
 if pid==0||pid==std::process::id(){return false}
 let h=unsafe{OpenProcess(0x0010_0000|0x1000,0,pid)};
 if h.is_null(){return std::io::Error::last_os_error().raw_os_error()==Some(87);}
 let h=Handle(h);unsafe{WaitForSingleObject(h.0,0)==0}
}
pub(super) fn sweep_stale_staging(dir:&Path){
 use std::os::windows::fs::OpenOptionsExt;
 if dir.parent().is_none_or(|p|safe_cache_dir(p).is_err())||safe_cache_dir(dir).is_err(){return}
 let Ok(entries)=fs::read_dir(dir)else{return};
 for item in entries.flatten(){
  let name=item.file_name();let Some(name)=name.to_str()else{continue};
  let Some(rest)=name.strip_prefix("staging-").and_then(|v|v.strip_suffix(".tmp"))else{continue};
  let parts:Vec<_>=rest.split('-').collect();
  if parts.len()!=3||parts.iter().any(|s|s.is_empty()||!s.bytes().all(|b|b.is_ascii_digit())){continue}
  let path=item.path();let Ok(meta)=fs::symlink_metadata(&path)else{continue};
  if !regular(&meta){continue}
  let orphan=parts[0].parse::<u32>().is_ok_and(dead_pid);
  let old=meta.modified().ok().and_then(|t|t.elapsed().ok()).is_some_and(|d|d>=Duration::from_secs(86400));
  if !orphan&&!old{continue}
  // DELETE | READ_ATTRIBUTES; no sharing; DELETE_ON_CLOSE | OPEN_REPARSE_POINT.
  if safe_cache_dir(dir).is_err(){return}
  if let Ok(f)=OpenOptions::new().access_mode(0x0001_0080).share_mode(0).custom_flags(0x0420_0000).open(&path){drop(f);}
 }
}
