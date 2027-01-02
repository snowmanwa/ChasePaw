//! Isolated *prototype* HQ selection preview. The UI process owns only one
//! validated image; the same executable dispatches an early no-window child
//! for bounded native rendering. Original production renderer/asset modules
//! are read-only path includes, not copied or initialized by the UI process.
#![cfg(windows)]
use sha2::{Digest,Sha256};
use std::{ffi::c_void,fmt,io,mem::{size_of,zeroed},os::windows::ffi::OsStrExt,
 path::Path,ptr::{null,null_mut,NonNull},slice,sync::atomic::{AtomicBool,AtomicU32,Ordering},time::Instant};
const ARG:&str="--native-preview-worker";
pub const MAX_SIDE:usize=640;
const MIN_SIDE:usize=32;
const HEADER:usize=128;
const TOTAL:usize=HEADER+MAX_SIDE*MAX_SIDE*4;
const MAGIC:&[u8;8]=b"CPSPVW01";
const VERSION:u32=1;const PENDING:u32=0;const DONE:u32=1;
const FORMAT_BGRA_PREMUL:u32=1;
const SIT_FRAME:u32=(3<<16)|9;
const TIMEOUT_MS:u32=10_000;const REAP_MS:u32=1500;
const EXIT_BAD_ARGS:i32=2;const EXIT_BAD_MAPPING:i32=3;const EXIT_BAD_REQUEST:i32=4;const EXIT_RENDER:i32=6;const EXIT_BAD_PIXELS:i32=7;
const EXIT_CANCELLED:u32=0x43505056;
type H=*mut c_void;const INVALID:H=-1isize as H;
const WAIT_OBJECT_0:u32=0;const WAIT_TIMEOUT:u32=258;const PAGE_READWRITE:u32=4;const FILE_MAP_WRITE_READ:u32=0x6;
const DUPLICATE_SAME_ACCESS:u32=2;const EXTENDED_STARTUPINFO_PRESENT:u32=0x0008_0000;const CREATE_NO_WINDOW:u32=0x0800_0000;
const PROC_THREAD_ATTRIBUTE_HANDLE_LIST:usize=0x0002_0002;const PROC_THREAD_ATTRIBUTE_JOB_LIST:usize=0x0002_000d;
const JOB_OBJECT_LIMIT_ACTIVE_PROCESS:u32=8;const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE:u32=0x2000;const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION:i32=9;
#[derive(Debug)]struct WorkerError(String);
impl fmt::Display for WorkerError{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(&self.0)}}
impl std::error::Error for WorkerError{}
fn error(s:&str)->WorkerError{WorkerError(s.into())}
fn win(s:&str)->WorkerError{WorkerError(format!("{s}: {}",io::Error::last_os_error()))}
type WResult<T>=Result<T,WorkerError>;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Request {pub generation:u64,pub coat:u32,pub side:u32}
impl Request{
 pub fn valid(self)->bool{self.generation>0&&self.coat<15&&(MIN_SIDE as u32..=MAX_SIDE as u32).contains(&self.side)}
 fn frame(self)->u32{SIT_FRAME|(self.coat<<12)}
 fn len(self)->usize{self.side as usize*self.side as usize*4}
}
pub struct Frame{pub request:Request,pub bgra:Vec<u8>,pub worker_pid:u32,pub elapsed_ms:u32,pub render_ms:u32,pub fit_ms:u32}
#[repr(C)]
struct Startup {
    size:u32, reserved:*mut u16, desktop:*mut u16, title:*mut u16,
    x:u32, y:u32, xsize:u32, ysize:u32, xchars:u32, ychars:u32, fill:u32,
    flags:u32, show:u16, reserved2:u16, p2:*mut u8, input:H, output:H, err:H,
}
#[repr(C)]
struct StartupEx { start:Startup, attrs:H }
#[repr(C)]
struct ProcessInfo { process:H, thread:H, pid:u32, tid:u32 }
#[repr(C)]
struct BasicLimit {
    process_user:i64, job_user:i64, flags:u32, min_ws:usize, max_ws:usize,
    active_limit:u32, affinity:usize, priority:u32, scheduling:u32,
}
#[repr(C)]
struct IoCounters { read_ops:u64, write_ops:u64, other_ops:u64, read_bytes:u64, write_bytes:u64, other_bytes:u64 }
#[repr(C)]
struct ExtendedLimit {
    basic:BasicLimit, io:IoCounters, process_mem:usize, job_mem:usize,
    peak_process_mem:usize, peak_job_mem:usize,
}
#[cfg(target_pointer_width="64")]
const _: [();144] = [();size_of::<ExtendedLimit>()];

#[link(name="kernel32")]
extern "system" {
    fn GetCurrentProcess()->H;
    fn CloseHandle(h:H)->i32;
    fn GetHandleInformation(h:H,flags:*mut u32)->i32;
    fn CreateFileMappingW(file:H, security:H, protect:u32, max_high:u32, max_low:u32, name:*const u16)->H;
    fn MapViewOfFile(mapping:H, access:u32, offset_high:u32, offset_low:u32, length:usize)->H;
    fn UnmapViewOfFile(view:*const c_void)->i32;
    fn DuplicateHandle(src_process:H,src:H,dst_process:H,dst:*mut H,access:u32,inherit:i32,options:u32)->i32;
    fn CreateJobObjectW(security:H,name:*const u16)->H;
    fn SetInformationJobObject(job:H,kind:i32,info:H,len:u32)->i32;
    fn TerminateJobObject(job:H,code:u32)->i32;
    fn InitializeProcThreadAttributeList(list:H,count:u32,flags:u32,size:*mut usize)->i32;
    fn UpdateProcThreadAttribute(list:H,flags:u32,attribute:usize,value:H,size:usize,previous:H,ret:*mut usize)->i32;
    fn DeleteProcThreadAttributeList(list:H);
    fn CreateProcessW(app:*const u16,line:*mut u16,ps:H,ts:H,inherit:i32,flags:u32,env:H,dir:*const u16,start:*mut Startup,info:*mut ProcessInfo)->i32;
    fn WaitForSingleObject(h:H,ms:u32)->u32;
    fn GetExitCodeProcess(h:H,code:*mut u32)->i32;
}

struct Handle(H);
impl Handle {
    fn own(h:H, stage:&str)->WResult<Self> {
        if h.is_null() || h==INVALID { Err(win(stage)) } else { Ok(Self(h)) }
    }
    fn raw(&self)->H { self.0 }
}
impl Drop for Handle {
    fn drop(&mut self) { unsafe { CloseHandle(self.0); } }
}

/// Both processes map exactly TOTAL bytes. Neither view outlives its handle
/// owner in production. Parent accesses only before process creation and
/// after the process is signalled (never races a mutable slice with worker).
struct View { address: NonNull<u8> }
impl View {
    fn map(mapping:&Handle)->WResult<Self> {
        let p=unsafe {MapViewOfFile(mapping.raw(), FILE_MAP_WRITE_READ, 0,0,TOTAL)};
        NonNull::new(p.cast::<u8>()).map(|address| Self{address}).ok_or_else(||win("map fixed shared region"))
    }
    fn bytes(&self)->&[u8] { unsafe {slice::from_raw_parts(self.address.as_ptr(),TOTAL)} }
    fn bytes_mut(&mut self)->&mut [u8] { unsafe {slice::from_raw_parts_mut(self.address.as_ptr(),TOTAL)} }
}
impl Drop for View {
    fn drop(&mut self) { unsafe { UnmapViewOfFile(self.address.as_ptr().cast()); } }
}
struct Mapping {
    // View is unmapped before the mapping handle is closed.
    view:View,
    handle:Handle,
}
impl Mapping {
    fn new(request:Request)->WResult<Self> {
        let handle=Handle::own(unsafe {CreateFileMappingW(INVALID,null_mut(),PAGE_READWRITE,0,TOTAL as u32,null())},
            "create anonymous pagefile mapping")?;
        let mut view=View::map(&handle)?;
        initialize_header(view.bytes_mut(),request);
        Ok(Self{view,handle})
    }
    fn inheritable_copy(&self)->WResult<Handle> {
        // The long-lived parent mapping handle remains non-inheritable.
        // Only this temporary duplicate is present in HANDLE_LIST.
        unsafe {
            let p=GetCurrentProcess();let mut inherited=null_mut();
            if DuplicateHandle(p,self.handle.raw(),p,&mut inherited,0,1,DUPLICATE_SAME_ACCESS)==0{
                return Err(win("duplicate only the output mapping for inheritance"));
            }
            Handle::own(inherited,"inheritable mapping duplicate")
        }
    }
}
fn put(b:&mut[u8],off:usize,v:u32){b[off..off+4].copy_from_slice(&v.to_le_bytes());}
fn get(b:&[u8],off:usize)->u32{u32::from_le_bytes(b[off..off+4].try_into().unwrap())}
fn asset_digest()->[u8;32]{
 let mut out=[0u8;32];let s=crate::m2::embedded::EMBEDDED_PACK_SHA256;
 for(i,b)in out.iter_mut().enumerate(){*b=u8::from_str_radix(&s[2*i..2*i+2],16).expect("pinned asset hash");}
 out
}
fn initialize_header(b:&mut[u8],r:Request){
 b[..HEADER].fill(0);b[..8].copy_from_slice(MAGIC);put(b,8,VERSION);put(b,12,PENDING);
 b[16..24].copy_from_slice(&r.generation.to_le_bytes());
 put(b,24,r.coat);put(b,28,r.frame());put(b,32,r.side);
 put(b,36,r.side*4);put(b,40,r.len()as u32);put(b,44,FORMAT_BGRA_PREMUL);
 b[48..80].copy_from_slice(&asset_digest());
}
fn parse_header(b:&[u8],state:u32)->Option<Request>{
 if b.len()!=TOTAL||&b[..8]!=MAGIC||get(b,8)!=VERSION||get(b,12)!=state||b[48..80]!=asset_digest()||b[120..128]!=[0u8;8]{return None;}
 let r=Request{generation:u64::from_le_bytes(b[16..24].try_into().ok()?),coat:get(b,24),side:get(b,32)};
 if !r.valid()||get(b,28)!=r.frame()||get(b,36)!=r.side*4||get(b,40)!=r.len()as u32||get(b,44)!=FORMAT_BGRA_PREMUL{return None;}
 if state==PENDING&&!b[80..120].iter().all(|&x|x==0){return None;}
 Some(r)
}
fn valid_pixels(b:&[u8],r:Request)->bool{
 b.len()==r.len()&&b.chunks_exact(4).all(|p|p[0]<=p[3]&&p[1]<=p[3]&&p[2]<=p[3])&&b.chunks_exact(4).any(|p|p[3]!=0)
}
fn verify_response(b:&[u8],want:Request)->WResult<&[u8]>{
 if parse_header(b,DONE)!=Some(want){return Err(error("HQ worker generation, pose, dimensions or asset mismatch"))}
 let p=&b[HEADER..HEADER+want.len()];
 if b[80..112]!=Sha256::digest(p)[..]||!valid_pixels(p,want){return Err(error("HQ worker checksum or premultiplied pixel validation failed"))}
 Ok(p)
}
fn parse_handle(s:&str)->Option<H>{
 if s.is_empty()||s.len()>2*size_of::<usize>()||!s.as_bytes().iter().all(u8::is_ascii_hexdigit){return None}
 let n=usize::from_str_radix(s,16).ok()?;(n!=0&&n!=usize::MAX).then_some(n as H)
}
/// Worker mode is checked before even constructing a Slint window/backend.
pub fn dispatch_worker()->Option<i32>{
 let mut a=std::env::args_os().skip(1);if a.next()?.as_os_str()!=std::ffi::OsStr::new(ARG){return None;}
 let Some(s)=a.next().and_then(|s|s.into_string().ok())else{return Some(EXIT_BAD_ARGS)};
 if a.next().is_some(){return Some(EXIT_BAD_ARGS)}
 let Some(h)=parse_handle(&s)else{return Some(EXIT_BAD_ARGS)};
 let mut flags=0u32;if unsafe{GetHandleInformation(h,&mut flags)}==0||flags&1==0{return Some(EXIT_BAD_MAPPING)}
 let Ok(handle)=Handle::own(h,"worker mapping")else{return Some(EXIT_BAD_MAPPING)};
 let Ok(mut view)=View::map(&handle)else{return Some(EXIT_BAD_MAPPING)};
 Some(match render_into(&mut view){Ok(())=>0,Err(code)=>code})
}
fn render_into(view:&mut View)->Result<(),i32>{
 let r=parse_header(view.bytes(),PENDING).ok_or(EXIT_BAD_REQUEST)?;
 let (p,draw_ms,fit_ms)=render_native(r).map_err(|_|EXIT_RENDER)?;
 if !valid_pixels(&p,r){return Err(EXIT_BAD_PIXELS)}
 let b=view.bytes_mut();b[HEADER..HEADER+r.len()].copy_from_slice(&p);
 b[80..112].copy_from_slice(&Sha256::digest(&p));
 put(b,112,draw_ms);put(b,116,fit_ms);put(b,12,DONE);Ok(())
}
fn bbox(p:&[u8],n:usize)->Result<(usize,usize,usize,usize),String>{
 if p.len()!=n*n*4{return Err("native preview surface length".into())}
 let(mut x0,mut y0,mut x1,mut y1)=(n,n,0,0);
 for(y,row)in p.chunks_exact(n*4).enumerate(){for(x,v)in row.chunks_exact(4).enumerate(){if v[3]!=0{x0=x0.min(x);x1=x1.max(x+1);y0=y0.min(y);y1=y1.max(y+1);}}}
 if x1<=x0||y1<=y0||x0<=2||y0<=2||x1+2>=n||y1+2>=n{return Err("empty or clipped native preview".into())}
 Ok((x0,y0,x1,y1))
}
fn sinc(x:f64)->f64{if x.abs()<1e-12{1.}else{let a=std::f64::consts::PI*x;a.sin()/a}}
fn taps(src:usize,dst:usize)->Vec<Vec<(usize,f64)>>{
 let ratio=src as f64/dst as f64;let scale=ratio.max(1.);let support=3.*scale;
 (0..dst).map(|j|{
 let center=(j as f64+0.5)*ratio-0.5;
 let low=((center-support).ceil()as isize).max(0);
 let high=((center+support).floor()as isize).min(src as isize-1);
 let mut ws:Vec<_>=(low..=high).map(|i|{let x=(i as f64-center)/scale;(i as usize,if x.abs()<3.{sinc(x)*sinc(x/3.)}else{0.})}).collect();
 let sum:f64=ws.iter().map(|(_,k)|*k).sum();if sum.abs()>1e-12{for(_,k)in &mut ws{*k/=sum}}ws
 }).collect()
}
fn fit_px(side:usize)->usize{(side*145+80)/160}
fn fit(p:&[u8],n:usize,target:usize)->Result<Vec<u8>,String>{
 let(x0,y0,x1,y1)=bbox(p,n)?;let(w,h)=(x1-x0,y1-y0);let fit=fit_px(target);
 if w.max(h)<fit{return Err("native silhouette undersamples target; do not upscale".into())}
 let scale=fit as f64/(w.max(h)as f64);let dw=(w as f64*scale).round().clamp(1.,fit as f64)as usize;let dh=(h as f64*scale).round().clamp(1.,fit as f64)as usize;
 let xt=taps(w,dw);let yt=taps(h,dh);
 let mut horiz=vec![0f32;h*dw*4];for y in 0..h{for(x,wx)in xt.iter().enumerate(){
 for&(ix,k)in wx{let src=((y0+y)*n+x0+ix)*4;let dst=(y*dw+x)*4;for c in 0..4{horiz[dst+c]+=f32::from(p[src+c])*k as f32;}}
 }}
 let mut out=vec![0u8;target*target*4];let(ox,oy)=((target-dw)/2,(target-dh)/2);
 for(y,wy)in yt.iter().enumerate(){for x in 0..dw{let mut a=[0f32;4];for&(iy,k)in wy{for c in 0..4{a[c]+=horiz[(iy*dw+x)*4+c]*k as f32;}}
 let i=((oy+y)*target+ox+x)*4;let alpha=a[3].round().clamp(0.,255.)as u8;out[i+3]=alpha;
 for c in 0..3{out[i+c]=a[c].round().clamp(0.,f32::from(alpha))as u8;}
 }}Ok(out)
}
fn render_native(r:Request)->Result<(Vec<u8>,u32,u32),String>{
 use windows::Win32::System::Com::{CoInitializeEx,CoUninitialize,COINIT_APARTMENTTHREADED};
 use crate::{d2d::D2dRenderer,draw_sink::DrawSink,rig_render::LiveRig};
 if !r.valid(){return Err("invalid HQ request".into())}
 let hr=unsafe{CoInitializeEx(None,COINIT_APARTMENTTHREADED)};if hr.is_err()&&hr.0 as u32!=0x80010106{return Err(format!("preview COM init failed {hr:?}"))}
 struct ComGuard(bool);impl Drop for ComGuard{fn drop(&mut self){if self.0{unsafe{CoUninitialize()}}}}
 let _com=ComGuard(hr.is_ok());
 let started=Instant::now();let pack=crate::m2::embedded::embedded_pack()?;
 if pack.skins.len()!=15||!pack.skins.iter().enumerate().all(|(i,s)|crate::animals_gen::skin_at(i).is_some_and(|a|a.key==s.key)){return Err("asset registry mismatch".into())}
 crate::clip_index::initialize_runtime(&pack).map_err(|e|e.to_string())?;
 let mut rig=LiveRig::new();let mut canvas=D2dRenderer::new(2048,2048)?;let mut sink=DrawSink::new();
 let first=if r.side<=444{3.0}else{4.5};
 for scale in [first,4.5]{
  let(_,_,_,k)=LiveRig::draw_params(r.frame(),scale)?;
  sink.reset(1024.,1024.,k);rig.commands(r.frame(),scale,&mut sink)?;canvas.render(&sink)?;
  let b=match bbox(canvas.pixels(),2048){Ok(b)=>b,Err(e)=>return Err(e)};
  if (b.2-b.0).max(b.3-b.1)<fit_px(r.side as usize){if scale<4.5{continue}else{return Err("native source insufficient at requested px".into())}}
  let render_ms=started.elapsed().as_millis().min(u32::MAX as u128)as u32;let t=Instant::now();
  let pixels=fit(canvas.pixels(),2048,r.side as usize)?;
  return Ok((pixels,render_ms,t.elapsed().as_millis().min(u32::MAX as u128)as u32));
 }
 Err("native sampling failed".into())
}
struct Attributes { mem:Vec<usize> }
impl Attributes {
    fn new()->WResult<Self> {
        let mut need=0usize;
        unsafe {InitializeProcThreadAttributeList(null_mut(),2,0,&mut need);}
        if need==0{return Err(win("size worker process attribute list"))}
        let count=need.checked_add(size_of::<usize>()-1).ok_or_else(||error("attribute list size overflow"))?/size_of::<usize>();
        let mut mem=vec![0usize;count];
        if unsafe{InitializeProcThreadAttributeList(mem.as_mut_ptr().cast(),2,0,&mut need)}==0{
            return Err(win("initialize worker process attribute list"));
        }
        Ok(Self{mem})
    }
    fn raw(&mut self)->H{self.mem.as_mut_ptr().cast()}
    fn set(&mut self,attribute:usize,list:&mut [H;1])->WResult<()> {
        if unsafe {UpdateProcThreadAttribute(self.raw(),0,attribute,list.as_mut_ptr().cast(),size_of::<H>(),null_mut(),null_mut())}==0{
            return Err(win(if attribute==PROC_THREAD_ATTRIBUTE_JOB_LIST{"associate worker with kill-on-close job at creation"}else{"restrict worker inherited handles"}));
        }
        Ok(())
    }
}
impl Drop for Attributes {
    fn drop(&mut self){unsafe{DeleteProcThreadAttributeList(self.raw());}}
}

fn create_job()->WResult<Handle> {
    let job=Handle::own(unsafe {CreateJobObjectW(null_mut(),null())},"create anonymous HQ preview job")?;
    let mut limits:ExtendedLimit=unsafe{zeroed()};
    limits.basic.flags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE|JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
    limits.basic.active_limit=1;
    if unsafe{SetInformationJobObject(job.raw(),JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,(&mut limits as *mut ExtendedLimit).cast(),size_of::<ExtendedLimit>()as u32)}==0{
        return Err(win("set single-process kill-on-close worker job"));
    }
    Ok(job)
}
struct WorkerProcess {
    // Closing the last job handle kills any still-live child, including
    // unwinding/error/parent termination. It is never inherited by the child.
    job:Option<Handle>,
    process:Handle,
    pid:u32,
}
fn launch(exe:&Path,output:&Mapping)->WResult<WorkerProcess> {
    if !exe.is_absolute(){return Err(error("worker executable is not the current absolute image"))}
    let mut app:Vec<u16>=exe.as_os_str().encode_wide().collect();
    if app.contains(&0)||app.contains(&(b'"' as u16)){return Err(error("invalid worker executable path"))}
    app.push(0);
    let inherited=output.inheritable_copy()?;
    let job=create_job()?;
    let mut handles=[inherited.raw()];let mut jobs=[job.raw()];
    let mut attrs=Attributes::new()?;
    attrs.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST,&mut handles)?;
    attrs.set(PROC_THREAD_ATTRIBUTE_JOB_LIST,&mut jobs)?;
    let mut line=vec![b'"' as u16];line.extend_from_slice(&app[..app.len()-1]);
    line.extend(format!("\" {ARG} {:x}",inherited.raw() as usize).encode_utf16());line.push(0);
    let mut start:StartupEx=unsafe{zeroed()};start.start.size=size_of::<StartupEx>()as u32;
    start.attrs=attrs.raw();
    let mut pi:ProcessInfo=unsafe{zeroed()};
    let flags=EXTENDED_STARTUPINFO_PRESENT|CREATE_NO_WINDOW;
    if unsafe{CreateProcessW(app.as_ptr(),line.as_mut_ptr(),null_mut(),null_mut(),1,flags,null_mut(),null(),&mut start.start,&mut pi)}==0{
        // No child started. Do not weaken the job/handle contract to retry.
        return Err(win("start isolated HQ preview process"));
    }
    // Attribute values stay live until this explicit drop, as Win32 requires.
    drop(attrs);drop(inherited);
    let process=Handle::own(pi.process,"created worker process")?;
    let _thread=Handle::own(pi.thread,"created worker thread")?;
    Ok(WorkerProcess{job:Some(job),process,pid:pi.pid})
}
impl WorkerProcess {
    fn cancel_and_reap(&mut self)->WResult<()> {
        if let Some(job)=self.job.as_ref(){unsafe{TerminateJobObject(job.raw(),EXIT_CANCELLED);}}
        if unsafe{WaitForSingleObject(self.process.raw(),REAP_MS)}==WAIT_OBJECT_0{return Ok(())}
        // The explicit cancellation could fail. Closing the last job handle
        // still applies KILL_ON_JOB_CLOSE; wait for process death once more.
        drop(self.job.take());
        if unsafe{WaitForSingleObject(self.process.raw(),REAP_MS)}==WAIT_OBJECT_0{Ok(())}
        else{Err(error("worker cancellation could not be confirmed; kill-on-close job released"))}
    }
    fn wait_cancelable(&mut self,cancel:&AtomicBool)->WResult<()> {
        let t=Instant::now();
        loop{
            if cancel.load(Ordering::Acquire){self.cancel_and_reap()?;return Err(error("HQ preview cancelled and reaped"))}
            match unsafe{WaitForSingleObject(self.process.raw(),20)}{
                WAIT_OBJECT_0=>break,
                WAIT_TIMEOUT=>if t.elapsed().as_millis()>=TIMEOUT_MS as u128{self.cancel_and_reap()?;return Err(error("HQ worker timed out and reaped"))},
                _=>{let e=win("wait HQ preview worker");self.cancel_and_reap()?;return Err(e)}
            }
        }
        let mut code=0;if unsafe{GetExitCodeProcess(self.process.raw(),&mut code)}==0{return Err(win("read HQ worker exit code"))}
        if code!=0{return Err(WorkerError(format!("HQ native preview worker exited {code}")))}Ok(())
    }
}
/// Called only by a short-lived background thread or the isolated test probe.
/// No asset, COM, D2D, Slint, or system settings operations in the UI process.
pub fn generate(r:Request,cancel:&AtomicBool)->Result<Frame,String>{
 generate_observed(r,cancel,&AtomicU32::new(0))
}
/// Native process identity for lifecycle QA; no raw handles escape the thread.
pub fn generate_observed(r:Request,cancel:&AtomicBool,observed_pid:&AtomicU32)->Result<Frame,String>{
 observed_pid.store(0,Ordering::Release);
 if !r.valid(){return Err("invalid HQ selection or physical size".into())}
 if cancel.load(Ordering::Acquire){return Err("HQ preview already cancelled".into())}
 let t=Instant::now();let exe=std::env::current_exe().map_err(|e|e.to_string())?;
 let mapping=Mapping::new(r).map_err(|e|e.to_string())?;
 let mut worker=launch(&exe,&mapping).map_err(|e|e.to_string())?;
 let pid=worker.pid;observed_pid.store(pid,Ordering::Release);worker.wait_cancelable(cancel).map_err(|e|e.to_string())?;
 // Parent reads only after actual process termination. No completed child
 // resources or mapping survive publication; data stays one bounded Vec.
 drop(worker);if cancel.load(Ordering::Acquire){return Err("obsolete HQ result".into())}
 let p=verify_response(mapping.view.bytes(),r).map_err(|e|e.to_string())?.to_vec();
 let b=mapping.view.bytes();Ok(Frame{request:r,bgra:p,worker_pid:pid,elapsed_ms:t.elapsed().as_millis().min(u32::MAX as u128)as u32,render_ms:get(b,112),fit_ms:get(b,116)})
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn hq_protocol_rejects_stale_shape_and_alpha(){
  let r=Request{generation:1,coat:13,side:389};let mut b=vec![0;TOTAL];initialize_header(&mut b,r);assert_eq!(parse_header(&b,PENDING),Some(r));
  assert!(verify_response(&b,r).is_err());assert!(parse_header(&b[..HEADER],PENDING).is_none());
  b[HEADER..HEADER+r.len()].chunks_exact_mut(4).for_each(|p|p[3]=255);
  let sha=Sha256::digest(&b[HEADER..HEADER+r.len()]);b[80..112].copy_from_slice(&sha);put(&mut b,12,DONE);
  assert!(verify_response(&b,r).is_ok());assert!(verify_response(&b,Request{generation:2,..r}).is_err());
  b[HEADER+3]=0;b[HEADER]=1;let sha=Sha256::digest(&b[HEADER..HEADER+r.len()]);b[80..112].copy_from_slice(&sha);assert!(verify_response(&b,r).is_err());
  assert!(!Request{side:641,..r}.valid());assert!(!Request{coat:15,..r}.valid());
 }
}
