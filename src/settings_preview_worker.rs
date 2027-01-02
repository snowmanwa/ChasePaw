//! Isolate settings-thumbnail D2D/pack initialization from the long-lived pet.
//!
//! No alternate artwork or renderer: the short-lived copy of this same EXE
//! calls settings_preview::new_thumbnails and exits. The only IPC is a fixed
//! anonymous pagefile mapping inherited through an explicit handle list.
//! The parent waits once, then verifies the complete output; no file paths,
//! stdout parser, arbitrary requested size, persistent thread or polling.
//! An atomic Windows 10+ job-list process attribute protects parent-crash,
//! timeout, and all failure paths. Closing the last job handle kills its
//! worker; the job has an active-process limit of one.
use sha2::{Digest, Sha256};
use std::{ffi::c_void, fmt, io, mem::{size_of, zeroed}, os::windows::ffi::OsStrExt,
    path::{Path, PathBuf}, ptr::{null, null_mut, NonNull}, slice};

pub(crate) const ARG: &str = "--settings-preview-worker";
const COUNT: usize = 15;
const SIDE: usize = 160;
const STRIDE: usize = SIDE * 4;
const FRAME_BYTES: usize = SIDE * STRIDE;
const PAYLOAD: usize = COUNT * FRAME_BYTES;
const HEADER: usize = 64;
const TOTAL: usize = HEADER + PAYLOAD;
const MAGIC: &[u8; 8] = b"CPV13TM1";
const VERSION: u32 = 1;
const PENDING: u32 = 0;
const DONE: u32 = 1;
const TIMEOUT_MS: u32 = 25_000;
const REAP_MS: u32 = 5_000;
const EXIT_BAD_ARGS: i32 = 2;
const EXIT_BAD_MAPPING: i32 = 3;
const EXIT_BAD_REQUEST: i32 = 4;
const EXIT_ASSET: i32 = 5;
const EXIT_RENDER: i32 = 6;
const EXIT_BAD_PIXELS: i32 = 7;
const EXIT_PANIC: i32 = 8;
const EXIT_CANCELLED: u32 = 0x4350544d;
type H = *mut c_void;
const INVALID: H = -1isize as H;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 258;
const PAGE_READWRITE: u32 = 4;
const FILE_MAP_WRITE_READ: u32 = 0x6;
const DUPLICATE_SAME_ACCESS: u32 = 2;
const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_SUSPENDED: u32 = 4;
const PROC_THREAD_ATTRIBUTE_HANDLE_LIST: usize = 0x0002_0002;
// ProcThreadAttributeJobList=13, INPUT bit set. Supported Windows 10+.
const PROC_THREAD_ATTRIBUTE_JOB_LIST: usize = 0x0002_000d;
const JOB_OBJECT_LIMIT_ACTIVE_PROCESS: u32 = 0x0000_0008;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;

#[derive(Debug)]
struct WorkerError(String);
impl fmt::Display for WorkerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Settings thumbnail worker: {}", self.0)
    }
}
impl std::error::Error for WorkerError {}
fn error(stage: &str) -> WorkerError { WorkerError(stage.to_owned()) }
fn win(stage: &str) -> WorkerError {
    WorkerError(format!("{stage}: {}", io::Error::last_os_error()))
}
fn io_error(e: WorkerError) -> io::Error { io::Error::new(io::ErrorKind::Other, e) }
pub(crate) fn is_isolation_error(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|source| source.is::<WorkerError>())
}
type WResult<T> = Result<T, WorkerError>;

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
    fn new()->WResult<Self> {
        let handle=Handle::own(unsafe {CreateFileMappingW(INVALID,null_mut(),PAGE_READWRITE,0,TOTAL as u32,null())},
            "create anonymous pagefile mapping")?;
        let mut view=View::map(&handle)?;
        initialize_header(view.bytes_mut());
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
const fn le(v:u32)->[u8;4] { v.to_le_bytes() }
fn put(b:&mut [u8],off:usize,v:u32) { b[off..off+4].copy_from_slice(&le(v)); }
fn get(b:&[u8],off:usize)->u32 { u32::from_le_bytes(b[off..off+4].try_into().unwrap()) }

fn initialize_header(b:&mut [u8]) {
    debug_assert_eq!(b.len(),TOTAL);
    b[..HEADER].fill(0);
    b[..8].copy_from_slice(MAGIC);put(b,8,VERSION);put(b,12,PENDING);
    put(b,16,COUNT as u32);put(b,20,SIDE as u32);put(b,24,STRIDE as u32);put(b,28,PAYLOAD as u32);
}
fn header_matches(b:&[u8],state:u32)->bool {
    b.len()==TOTAL && &b[..8]==MAGIC && get(b,8)==VERSION && get(b,12)==state
        && get(b,16)==COUNT as u32 && get(b,20)==SIDE as u32
        && get(b,24)==STRIDE as u32 && get(b,28)==PAYLOAD as u32
}
fn valid_request(b:&[u8])->bool { header_matches(b,PENDING) && b[32..HEADER].iter().all(|&n|n==0) }
fn valid_frame(b:&[u8])->bool {
    if b.len()!=FRAME_BYTES{return false}
    let mut visible=false;
    for p in b.chunks_exact(4){
        if p[0]>p[3] || p[1]>p[3] || p[2]>p[3]{return false}
        visible|=p[3]!=0;
    }
    visible
}
fn seal(b:&mut [u8]) {
    let digest=Sha256::digest(&b[HEADER..]);
    b[32..HEADER].copy_from_slice(&digest);
    // Commit the status last. Parent reads only after process termination.
    put(b,12,DONE);
}
fn verify_response(b:&[u8])->WResult<()> {
    if !header_matches(b,DONE){return Err(error("invalid worker response header/length/version/status"))}
    let digest=Sha256::digest(&b[HEADER..]);
    if b[32..HEADER]!=digest[..]{return Err(error("worker thumbnail SHA-256 mismatch"))}
    if !b[HEADER..].chunks_exact(FRAME_BYTES).all(valid_frame){
        return Err(error("invalid, empty or non-premultiplied worker thumbnail"));
    }
    Ok(())
}
fn parse_handle(s:&str)->Option<H> {
    if s.is_empty() || s.len()>2*size_of::<usize>() || !s.as_bytes().iter().all(u8::is_ascii_hexdigit){return None}
    let n=usize::from_str_radix(s,16).ok()?;
    (n!=0 && n!=usize::MAX).then_some(n as H)
}

fn render_into(view:&mut View)->Result<(),i32> {
    if !valid_request(view.bytes()){return Err(EXIT_BAD_REQUEST)}
    // Initialize only the immutable asset runtime needed for the original
    // offscreen renderer. Keep this Arc through all fifteen thumbnails; no
    // config, live pet/host, updater, guard, network, window or cache activity.
    let _asset=crate::initialize_asset_runtime().map_err(|_|EXIT_ASSET)?;
    let images=crate::settings_preview::new_thumbnails().map_err(|_|EXIT_RENDER)?;
    if !images.iter().all(|p|valid_frame(p)){return Err(EXIT_BAD_PIXELS)}
    let b=view.bytes_mut();
    for (dst,src) in b[HEADER..].chunks_exact_mut(FRAME_BYTES).zip(images.iter()){
        dst.copy_from_slice(src);
    }
    seal(b);
    Ok(())
}

/// First argument is intercepted before any updater/guard/normal startup.
pub(crate) fn worker_entry(args:&[String])->i32 {
    if args.len()!=1{return EXIT_BAD_ARGS}
    let Some(h)=parse_handle(&args[0]) else{return EXIT_BAD_ARGS};
    let mut flags=0u32;
    if unsafe{GetHandleInformation(h,&mut flags)}==0{return EXIT_BAD_MAPPING}
    let Ok(handle)=Handle::own(h,"worker mapping argument") else{return EXIT_BAD_MAPPING};
    let Ok(mut view)=View::map(&handle) else{return EXIT_BAD_MAPPING};
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(||render_into(&mut view))){
        Ok(Ok(()))=>0,
        Ok(Err(code))=>code,
        Err(_)=>EXIT_PANIC,
    }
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
    fn set(&mut self,attribute:usize,list:&mut [H])->WResult<()> {
        if unsafe {UpdateProcThreadAttribute(self.raw(),0,attribute,list.as_mut_ptr().cast(),std::mem::size_of_val(list),null_mut(),null_mut())}==0{
            return Err(win(if attribute==PROC_THREAD_ATTRIBUTE_JOB_LIST{"associate worker with kill-on-close job at creation"}else{"restrict worker inherited handles"}));
        }
        Ok(())
    }
}
impl Drop for Attributes {
    fn drop(&mut self){unsafe{DeleteProcThreadAttributeList(self.raw());}}
}

fn create_job()->WResult<Handle> {
    let job=Handle::own(unsafe {CreateJobObjectW(null_mut(),null())},"create anonymous thumbnail job")?;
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
    #[cfg(test)]
    pid:u32,
}
fn launch(exe:&Path,output:&Mapping,suspended:bool)->WResult<WorkerProcess> {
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
    let flags=EXTENDED_STARTUPINFO_PRESENT|CREATE_NO_WINDOW|if suspended{CREATE_SUSPENDED}else{0};
    if unsafe{CreateProcessW(app.as_ptr(),line.as_mut_ptr(),null_mut(),null_mut(),1,flags,null_mut(),null(),&mut start.start,&mut pi)}==0{
        // No child started. Do not weaken the job/handle contract to retry.
        return Err(win("start isolated settings thumbnail process"));
    }
    // Attribute values stay live until this explicit drop, as Win32 requires.
    drop(attrs);drop(inherited);
    let process=Handle::own(pi.process,"created worker process")?;
    let _thread=Handle::own(pi.thread,"created worker thread")?;
    Ok(WorkerProcess{job:Some(job),process,#[cfg(test)] pid:pi.pid})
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
    fn wait(&mut self,timeout_ms:u32)->WResult<()> {
        match unsafe{WaitForSingleObject(self.process.raw(),timeout_ms)}{
            WAIT_OBJECT_0=>{},
            WAIT_TIMEOUT=>{
                self.cancel_and_reap()?;
                return Err(error("thumbnail generation timed out; worker terminated and reaped"));
            },
            _=>{
                let e=win("wait for thumbnail worker");self.cancel_and_reap()?;return Err(e)
            },
        }
        let mut code=0;
        if unsafe{GetExitCodeProcess(self.process.raw(),&mut code)}==0{return Err(win("read terminated worker exit code"))}
        if code!=0{
            let reason=match code as i32{
                EXIT_BAD_ARGS=>"invalid inherited-handle arguments",
                EXIT_BAD_MAPPING=>"cannot map inherited shared memory",
                EXIT_BAD_REQUEST=>"invalid fixed IPC request",
                EXIT_ASSET=>"embedded asset validation failed",
                EXIT_RENDER=>"native thumbnail rendering failed",
                EXIT_BAD_PIXELS=>"invalid rendered pixels",
                EXIT_PANIC=>"native renderer panicked",
                _=>"worker process failed",
            };
            return Err(WorkerError(format!("{reason} (exit code {code})")));
        }
        Ok(())
    }
}

/// Holds the validated mapped pixels until the existing thumbnail DIBs have
/// been copied. No second Vec for the fifteen images in the parent process.
pub(crate) struct WorkerThumbnails { mapping:Mapping }
impl WorkerThumbnails {
    pub(crate) fn iter(&self)->impl Iterator<Item=&[u8]> {
        self.mapping.view.bytes()[HEADER..].chunks_exact(FRAME_BYTES)
    }
}
fn from_worker(exe:&Path,timeout:u32)->WResult<WorkerThumbnails>{
    let mapping=Mapping::new()?;
    let mut worker=launch(exe,&mapping,false)?;
    worker.wait(timeout)?;
    // The worker exited before any response bytes become visible to the UI.
    drop(worker);
    verify_response(mapping.view.bytes())?;
    #[cfg(test)]
    SUCCESSFUL_WORKERS.fetch_add(1,std::sync::atomic::Ordering::SeqCst);
    Ok(WorkerThumbnails{mapping})
}
#[cfg(test)]
static SUCCESSFUL_WORKERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
pub(crate) fn successful_workers_for_test()->usize {
    SUCCESSFUL_WORKERS.load(std::sync::atomic::Ordering::SeqCst)
}
#[cfg(test)]
fn test_exe()->Option<PathBuf> {
    std::env::var_os("CHASEPAW_TEST_THUMBNAIL_WORKER_EXE").map(PathBuf::from)
}
pub(crate) fn new_thumbnails_isolated()->io::Result<WorkerThumbnails>{
    #[cfg(test)]
    {
        // The Cargo test executable has no app::entry worker dispatch.
        // Existing unit tests use the direct renderer as a reference unless
        // QA explicitly provides the exact built *production* EXE. This
        // branch and the override do not exist in release builds.
        if let Some(exe)=test_exe(){return from_worker(&exe,TIMEOUT_MS).map_err(io_error)}
        let mut mapping=Mapping::new().map_err(io_error)?;
        render_into(&mut mapping.view).map_err(|n|io_error(WorkerError(format!("test reference rendering failed: {n}"))))?;
        verify_response(mapping.view.bytes()).map_err(io_error)?;
        return Ok(WorkerThumbnails{mapping});
    }
    #[cfg(not(test))]
    {
        let exe=std::env::current_exe().map_err(|e|io_error(WorkerError(format!("current executable path: {e}"))))?;
        from_worker(&exe,TIMEOUT_MS).map_err(io_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_protocol_rejects_truncation_corruption_empty_and_straight_alpha() {
        let mut bytes=vec![0u8;TOTAL];
        initialize_header(&mut bytes);
        assert!(valid_request(&bytes));
        assert!(!valid_request(&bytes[..TOTAL-1]));
        assert!(verify_response(&bytes).is_err());
        for p in bytes[HEADER..].chunks_exact_mut(FRAME_BYTES){p[3]=255;}
        seal(&mut bytes);verify_response(&bytes).unwrap();
        let valid=bytes.clone();
        for off in [0,8,12,16,20,24,28,32,63,HEADER,TOTAL-1]{
            bytes=valid.clone();bytes[off]^=1;assert!(verify_response(&bytes).is_err(),"corrupt {off}");
        }
        bytes=valid.clone();bytes[HEADER+3]=0;seal(&mut bytes);
        assert!(verify_response(&bytes).is_err(),"empty first image, even with valid digest");
        bytes=valid.clone();bytes[HEADER+4]=255;seal(&mut bytes);
        assert!(verify_response(&bytes).is_err(),"dirty transparent pixel with recomputed digest");
        for a in ["","0","0x01","-1","abc/path","ffffffffffffffffffffffffffffffff"]{assert!(parse_handle(a).is_none())}
        assert!(parse_handle("1a").is_some());
    }

    #[test]
    #[ignore="requires the exact built native release EXE; set CHASEPAW_TEST_THUMBNAIL_WORKER_EXE"]
    fn actual_worker_parity_reaping_and_atomic_job() {
        let exe=test_exe().expect("absolute actual built EXE");
        assert!(exe.is_absolute()&&exe.is_file());
        let t=std::time::Instant::now();
        // Child initializes the real assets, not this parent. Warm-baked
        // process must remain free of a new long-lived Pack ownership.
        assert!(!crate::m2::embedded::embedded_pack_is_loaded());
        let actual=from_worker(&exe,TIMEOUT_MS).expect("owned native worker output");
        assert!(!crate::m2::embedded::embedded_pack_is_loaded());
        println!("thumbnail worker wall_ms {:.3}; mapped_payload {}",t.elapsed().as_secs_f64()*1000.,PAYLOAD);
        let _pack=crate::initialize_asset_runtime().unwrap();
        let reference=crate::settings_preview::new_thumbnails().unwrap();
        for (i,(a,b)) in actual.iter().zip(reference.iter()).enumerate(){
            assert_eq!(a,b.as_slice(),"thumbnail pixels role {i}");
            println!("role {i:02} direct_sha {:x} worker_sha {:x}",Sha256::digest(b),Sha256::digest(a));
        }
        drop(actual);drop(reference);drop(_pack);

        // Exercise the actual release executable with a hostile/missing
        // request. The child fails closed, exits, and never creates a host.
        let mut bad=Mapping::new().unwrap();bad.view.bytes_mut()[0]^=1;
        let mut failed=launch(&exe,&bad,false).unwrap();let pid=failed.pid;
        let e=failed.wait(TIMEOUT_MS).unwrap_err();
        assert!(e.to_string().contains("invalid fixed IPC request"));
        assert_eq!(unsafe{WaitForSingleObject(failed.process.raw(),0)},WAIT_OBJECT_0);
        println!("malformed worker pid {pid} reaped: {e}");
        drop(failed);drop(bad);

        // A genuinely spawned but suspended *actual* worker cannot complete.
        // Production never starts suspended. This deterministic test proves
        // bounded cancellation then process signalling with no test-only
        // worker command or delay shipped to users.
        let mapping=Mapping::new().unwrap();
        let mut blocked=launch(&exe,&mapping,true).unwrap();let pid=blocked.pid;
        assert_eq!(unsafe{WaitForSingleObject(blocked.process.raw(),0)},WAIT_TIMEOUT);
        assert!(blocked.wait(0).unwrap_err().to_string().contains("timed out"));
        assert_eq!(unsafe{WaitForSingleObject(blocked.process.raw(),0)},WAIT_OBJECT_0);
        println!("timeout worker pid {pid} reaped");
        drop(blocked);
        // Last-handle close must terminate its already-associated child,
        // the same kernel primitive used if the long-lived parent dies.
        let mut orphan_test=launch(&exe,&mapping,true).unwrap();let pid=orphan_test.pid;
        assert_eq!(unsafe{WaitForSingleObject(orphan_test.process.raw(),0)},WAIT_TIMEOUT);
        drop(orphan_test.job.take());
        assert_eq!(unsafe{WaitForSingleObject(orphan_test.process.raw(),REAP_MS)},WAIT_OBJECT_0);
        println!("atomic kill-on-close job worker pid {pid} reaped");
    }
}

// Cold bake reuses the exact same kill-on-close/job-list/explicit inheritance
// security contract, but passes two handles and does not block the UI.
static COLD_BAKE_REAP_FAULT:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
pub(crate) fn cold_bake_reaping_failed()->bool{COLD_BAKE_REAP_FAULT.load(std::sync::atomic::Ordering::Acquire)}
pub(crate) struct ColdBakeProcess{inner:WorkerProcess,terminal:bool}
pub(crate) fn launch_cold_bake(mapping:H,staging:H)->Result<ColdBakeProcess,String>{
 fn duplicate(h:H)->WResult<Handle>{unsafe{let p=GetCurrentProcess();let mut out=null_mut();
  if DuplicateHandle(p,h,p,&mut out,0,1,DUPLICATE_SAME_ACCESS)==0{return Err(win("duplicate cold bake handle"))}
  Handle::own(out,"inheritable cold bake handle")
 }}
 fn launch(mapping:H,staging:H)->WResult<ColdBakeProcess>{
  if COLD_BAKE_REAP_FAULT.load(std::sync::atomic::Ordering::Acquire){return Err(error("cold bake isolation disabled after unconfirmed child termination"))}
  let exe=std::env::current_exe().map_err(|e|WorkerError(format!("resolve cold bake executable: {e}")))?;
  if !exe.is_absolute(){return Err(error("cold bake executable is not current absolute image"))}
  let mut app:Vec<u16>=exe.as_os_str().encode_wide().collect();
  if app.contains(&0)||app.contains(&(b'"' as u16)){return Err(error("invalid executable path"))}
  app.push(0);
  let map=duplicate(mapping)?;let file=duplicate(staging)?;let job=create_job()?;
  let mut handles=[map.raw(),file.raw()];let mut jobs=[job.raw()];
  let mut attrs=Attributes::new()?;attrs.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST,&mut handles)?;attrs.set(PROC_THREAD_ATTRIBUTE_JOB_LIST,&mut jobs)?;
  let mut line=vec![b'"' as u16];line.extend_from_slice(&app[..app.len()-1]);
  line.extend(format!("\" {} {:x} {:x}",crate::cache::BAKE_WORKER_ARG,map.raw() as usize,file.raw() as usize).encode_utf16());line.push(0);
  let mut start:StartupEx=unsafe{zeroed()};start.start.size=size_of::<StartupEx>()as u32;start.attrs=attrs.raw();
  let mut pi:ProcessInfo=unsafe{zeroed()};
  if unsafe{CreateProcessW(app.as_ptr(),line.as_mut_ptr(),null_mut(),null_mut(),1,EXTENDED_STARTUPINFO_PRESENT|CREATE_NO_WINDOW,null_mut(),null(),&mut start.start,&mut pi)}==0{
   return Err(win("start isolated cold bake process (job required)"))
  }
  drop(attrs);drop(file);drop(map);
  let process=Handle::own(pi.process,"created cold bake process")?;let _thread=Handle::own(pi.thread,"created cold bake thread")?;
  Ok(ColdBakeProcess{inner:WorkerProcess{job:Some(job),process,#[cfg(test)]pid:pi.pid},terminal:false})
 }
 launch(mapping,staging).map_err(|e|e.0)
}
impl ColdBakeProcess{
 pub(crate) fn poll_exit(&mut self,timeout_ms:u32)->Result<Option<u32>,String>{
  match unsafe{WaitForSingleObject(self.inner.process.raw(),timeout_ms)}{
   WAIT_TIMEOUT=>Ok(None),
   WAIT_OBJECT_0=>{
    self.terminal=true;let mut code=0;
    if unsafe{GetExitCodeProcess(self.inner.process.raw(),&mut code)}==0{return Err(win("read cold bake exit code").0)}
    Ok(Some(code))
   },
   _=>Err(win("wait for cold bake process").0),
  }
 }
 pub(crate) fn cancel(&mut self)->Result<(),String>{
  if self.terminal{return Ok(())}
  self.terminal=true;
  if let Err(e)=self.inner.cancel_and_reap(){
   // Never start another cold job in this parent while an old child might
   // still be alive. The kill-on-close handle has already been released.
   COLD_BAKE_REAP_FAULT.store(true,std::sync::atomic::Ordering::Release);
   return Err(e.0)
  }
  Ok(())
 }
}
impl Drop for ColdBakeProcess{fn drop(&mut self){if let Err(e)=self.cancel(){eprintln!("ChasePaw cold bake reap: {e}");}}}
