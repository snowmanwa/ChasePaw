//! Optional, exact on-demand frame cache. Never opens/decodes/writes files on the
//! UI thread. Valid complete and demand records are retained until explicit user cleanup.
//! Inspect only bounded exact keys for the active coat and scale; old namespaces remain read-only.
use super::{Frame,Record,Target,encode,decode,lower_bake_priority,STAGING_SEQ,StagingGuard,ioerr};
use super::cache_codec::{Xpress,DEMAND_RAW_MAX as RAW_MAX,DEMAND_ENCODED_MAX as ENCODED_MAX};
use crate::{cache_identity,m2::embedded::EMBEDDED_PACK_SHA256};
use std::collections::{HashMap,HashSet};
use std::fs::{self,File,OpenOptions};
use std::io::{Read,Write};
use std::path::{Path,PathBuf};
use std::sync::{Arc,Mutex,mpsc::{self,SyncSender,Receiver,TrySendError,TryRecvError},atomic::{AtomicU64,AtomicUsize,AtomicBool,Ordering}};
use std::thread;
use std::time::{SystemTime,Duration,Instant};

const MAGIC:&[u8;8]=b"CCOD0002";
const LEGACY_MAGIC:&[u8;8]=b"CCOD0001";
const HEADER:usize=128;
const PNG:u32=1;
const XPRESS:u32=2;
// This switch is set only on the basis of the independent native experiment.
// If Windows compression is unavailable or fails, retain exact PNG fallback.
const USE_XPRESS:bool=true; // measured on Windows x64 and ARM64: 720 exact frames each; 21.79% fewer bytes, 29–34% faster decode
// RAM metadata bound, not a disk retention limit. Validate the active canonical IDs.
const MAX_ACTIVE_KEYS:usize=8192;
const WRITE_BACKOFF:Duration=Duration::from_secs(5);
const ERROR_CHARS:usize=256;
const QUEUE:usize=4;
const READY:usize=4;
const QUEUE_BYTES:usize=1024*1024;
const READY_BYTES:usize=1024*1024;
const WARM:usize=12;
const MAX_DIM:u32=1024;

#[cfg(target_arch="aarch64")] const ARCH:u32=0xaa64;
#[cfg(not(target_arch="aarch64"))] const ARCH:u32=0x8664;
pub(super) fn namespace()->String{format!("frame-demand-v2-{:04x}",ARCH)}
fn legacy_namespace()->String{format!("frame-demand-v1-{}-{:04x}",EMBEDDED_PACK_SHA256,ARCH)}
#[derive(Copy,Clone,Debug,Eq,PartialEq,Hash)]
struct Key{id:u32,scale:u64}
impl Key{
 fn new(id:u32,scale:u64)->Option<Self>{let s=f64::from_bits(scale);if id==u32::MAX||!s.is_finite()||s<=0.||s>20.{None}else{Some(Self{id,scale})}}
 fn name(self)->String{format!("f-{:08x}-{:016x}.ccod",self.id,self.scale)}
 // Ball and BallFlip are procedural shared props with coat bits 0, not black-cat assets.
 fn prop(self)->bool{matches!(self.id>>16,16|17)&&((self.id>>12)&15)==0}
 fn identity(self)->Result<&'static str,String>{
  if self.prop(){Ok(cache_identity::RENDERER_SHA)}else{cache_identity::asset_digest(((self.id>>12)&15)as u8)}
 }
 fn folder(self,root:&Path)->Result<PathBuf,String>{
  Ok(root.join(if self.prop(){format!("props-{:016x}-{}",self.scale,cache_identity::RENDERER_SHA)}else{format!("coat-{}-{:016x}-{}",(self.id>>12)&15,self.scale,self.identity()?)}))
 }
 fn path(self,root:&Path)->Result<PathBuf,String>{Ok(self.folder(root)?.join(self.name()))}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Shape{x:i32,y:i32,w:u32,h:u32}
impl Shape{
 fn from_frame(f:&Frame)->Self{Self{x:f.x,y:f.y,w:f.width,h:f.height}}
 fn raw(self)->Option<usize>{
  if self.w==0||self.h==0||self.w>MAX_DIM||self.h>MAX_DIM||self.x.unsigned_abs()>4096||self.y.unsigned_abs()>4096{return None}
  let n=(self.w as usize).checked_mul(self.h as usize)?.checked_mul(4)?;
  (n<=RAW_MAX).then_some(n)
 }
 fn make(self,pixels:Vec<u8>)->Result<Frame,String>{
  if self.raw()!=Some(pixels.len()){return Err("demand raw length".into())}
  Frame::from_pixels(self.w,self.h,self.x,self.y,pixels)
 }
}
fn u32at(h:&[u8],i:usize)->u32{u32::from_le_bytes(h[i..i+4].try_into().unwrap())}
fn u64at(h:&[u8],i:usize)->u64{u64::from_le_bytes(h[i..i+8].try_into().unwrap())}
fn put32(h:&mut [u8],i:usize,v:u32){h[i..i+4].copy_from_slice(&v.to_le_bytes())}
fn put64(h:&mut [u8],i:usize,v:u64){h[i..i+8].copy_from_slice(&v.to_le_bytes())}
fn crc(x:&[u8])->u32{crc32fast::hash(x)}
fn head(k:Key,s:Shape,raw:&[u8],encoded:&[u8],codec:u32)->Result<[u8;HEADER],String>{
 if s.raw()!=Some(raw.len())||encoded.is_empty()||encoded.len()>ENCODED_MAX||!matches!(codec,PNG|XPRESS){return Err("invalid demand frame".into())}
 let mut h=[0u8;HEADER];h[..8].copy_from_slice(MAGIC);put32(&mut h,8,ARCH);h[12..76].copy_from_slice(k.identity()?.as_bytes());
 put32(&mut h,76,k.id);put64(&mut h,80,k.scale);put32(&mut h,88,s.x as u32);put32(&mut h,92,s.y as u32);put32(&mut h,96,s.w);put32(&mut h,100,s.h);
 for (i,v) in [(104,raw.len()as u32),(108,encoded.len()as u32),(112,codec),(116,crc(raw)),(120,crc(encoded))]{put32(&mut h,i,v)}
 let check=crc(&h[..124]);put32(&mut h,124,check);Ok(h)
}
struct Meta{s:Shape,raw:usize,encoded:usize,codec:u32,raw_crc:u32,encoded_crc:u32}
fn parse_head(h:&[u8;HEADER],k:Key,file_len:u64,legacy:bool)->Result<Meta,String>{
 if legacy&&!cache_identity::legacy_compatible(){return Err("legacy demand renderer/asset incompatible".into())}
 let (magic,digest)=if legacy{(LEGACY_MAGIC,EMBEDDED_PACK_SHA256)}else{(MAGIC,k.identity()?)};
 if &h[..8]!=magic||u32at(h,8)!=ARCH||&h[12..76]!=digest.as_bytes()||u32at(h,76)!=k.id||u64at(h,80)!=k.scale||u32at(h,124)!=crc(&h[..124]){return Err("demand identity/header checksum".into())}
 let s=Shape{x:u32at(h,88)as i32,y:u32at(h,92)as i32,w:u32at(h,96),h:u32at(h,100)};
 let raw=u32at(h,104)as usize;let encoded=u32at(h,108)as usize;let codec=u32at(h,112);
 if s.raw()!=Some(raw)||encoded==0||encoded>ENCODED_MAX||file_len!=(HEADER+encoded)as u64||!matches!(codec,PNG|XPRESS){return Err("demand dimensions/length/codec".into())}
 Ok(Meta{s,raw,encoded,codec,raw_crc:u32at(h,116),encoded_crc:u32at(h,120)})
}
fn safe_file(m:&fs::Metadata)->bool{
 if !m.is_file()||m.file_type().is_symlink(){return false}
 #[cfg(windows)]{use std::os::windows::fs::MetadataExt;if m.file_attributes()&0x400!=0{return false}}
 true
}
fn safe_dir(p:&Path)->Result<(),String>{
 let m=fs::symlink_metadata(p).map_err(ioerr)?;
 if !m.is_dir()||m.file_type().is_symlink(){return Err("demand cache directory is not regular".into())}
 #[cfg(windows)]{use std::os::windows::fs::MetadataExt;if m.file_attributes()&0x400!=0{return Err("demand cache directory is a reparse point".into())}}
 Ok(())
}
fn make_root(p:&Path)->Result<(),String>{
 let parent=p.parent().ok_or("demand root parent")?;
 if !parent.exists(){fs::create_dir_all(parent).map_err(ioerr)?}
 safe_dir(parent)?;
 if !p.exists(){match fs::create_dir(p){Ok(())=>{},Err(e)if e.kind()==std::io::ErrorKind::AlreadyExists=>{},Err(e)=>return Err(ioerr(e))}}
 safe_dir(p)
}
fn open_regular(path:&Path)->Result<File,String>{
 if !safe_file(&fs::symlink_metadata(path).map_err(ioerr)?){return Err("demand cache not regular file".into())}
 let mut o=OpenOptions::new();o.read(true);
 #[cfg(windows)]{use std::os::windows::fs::OpenOptionsExt;o.custom_flags(0x00200000);}// FILE_FLAG_OPEN_REPARSE_POINT
 let f=o.open(path).map_err(ioerr)?;
 if !safe_file(&f.metadata().map_err(ioerr)?){return Err("demand file reparse point".into())}
 Ok(f)
}
fn absent(p:&Path)->bool{matches!(fs::symlink_metadata(p),Err(e) if e.kind()==std::io::ErrorKind::NotFound)}
#[cfg(windows)]
fn publish_new(tmp:&Path,dest:&Path)->Result<(),String>{
 use std::os::windows::ffi::OsStrExt;
 #[link(name="kernel32")]extern "system"{fn MoveFileExW(from:*const u16,to:*const u16,flags:u32)->i32;}
 let a:Vec<_>=tmp.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
 let b:Vec<_>=dest.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
 // WRITE_THROUGH without REPLACE_EXISTING: a racing path is never overwritten.
 if unsafe{MoveFileExW(a.as_ptr(),b.as_ptr(),8)}==0{return Err(ioerr(std::io::Error::last_os_error()))}Ok(())
}
#[cfg(not(windows))]
fn publish_new(tmp:&Path,dest:&Path)->Result<(),String>{fs::hard_link(tmp,dest).map_err(ioerr)?;fs::remove_file(tmp).map_err(ioerr)?;Ok(())}
const CODEC_UNAVAILABLE:&str="XPRESS unavailable for existing demand record";
fn load_file(path:&Path,k:Key,codec:&mut Option<Xpress>,legacy:bool)->Result<Frame,String>{
 let mut f=open_regular(path)?;let size=f.metadata().map_err(ioerr)?.len();
 if !(HEADER as u64+1..=(HEADER+ENCODED_MAX)as u64).contains(&size){return Err("demand record size".into())}
 let mut h=[0u8;HEADER];f.read_exact(&mut h).map_err(ioerr)?;
 let m=parse_head(&h,k,size,legacy)?;
 let mut encoded=vec![0u8;m.encoded];f.read_exact(&mut encoded).map_err(ioerr)?;
 let mut end=[0u8;1];if f.read(&mut end).map_err(ioerr)?!=0||crc(&encoded)!=m.encoded_crc{return Err("demand encoded checksum/trailing data".into())}
 let frame=match m.codec{
  PNG=>decode(&encoded,Record{x:m.s.x,y:m.s.y,w:m.s.w,h:m.s.h,off:0,len:m.encoded as u32})?,
  XPRESS=>{let c=codec.as_mut().ok_or(CODEC_UNAVAILABLE)?;m.s.make(c.decode(&encoded,m.raw)?)?},
  _=>return Err("unknown demand codec".into())
 };
 if Shape::from_frame(&frame)!=m.s||frame.pixels.len()!=m.raw||crc(&frame.pixels)!=m.raw_crc{return Err("demand decoded checksum/geometry".into())}
 Ok(frame)
}
fn encoded_frame(s:Shape,raw:&[u8],codec:&mut Option<Xpress>)->Result<(u32,Vec<u8>),String>{
 if s.raw()!=Some(raw.len()){return Err("demand raw shape".into())}
 if USE_XPRESS{if let Some(c)=codec.as_mut(){if let Ok(v)=c.encode(raw){if !v.is_empty()&&v.len()<=ENCODED_MAX{return Ok((XPRESS,v))}}}}
 let p=encode(&s.make(raw.to_vec())?)?;
 if p.len()>ENCODED_MAX{return Err("demand PNG too large".into())}Ok((PNG,p))
}
fn active(c:&Control,g:u64)->bool{c.generation.load(Ordering::Acquire)==g&&!c.stop.load(Ordering::Acquire)}
struct Permit{counter:Arc<AtomicUsize>,n:usize}
impl Permit{
 fn reserve(counter:&Arc<AtomicUsize>,n:usize,limit:usize)->Option<Self>{
  if n==0||n>limit{return None}let mut old=counter.load(Ordering::Acquire);
  loop{let new=old.checked_add(n)?;if new>limit{return None}
   match counter.compare_exchange_weak(old,new,Ordering::AcqRel,Ordering::Acquire){Ok(_)=>return Some(Self{counter:counter.clone(),n}),Err(v)=>old=v}
  }
 }
}
impl Drop for Permit{fn drop(&mut self){self.counter.fetch_sub(self.n,Ordering::AcqRel);}}
#[derive(Default)]
struct Known{generation:u64,keys:HashSet<Key>,inflight:HashSet<(u64,Key)>}
struct Control{
 generation:AtomicU64,selection:Mutex<Option<Target>>,known:Mutex<Known>,stop:AtomicBool,
 queued_bytes:Arc<AtomicUsize>,ready_bytes:Arc<AtomicUsize>,pending:AtomicUsize,
 disk_bytes:AtomicU64,frames:AtomicUsize,index_ready:AtomicBool,error:Mutex<Option<(u64,String)>>,
}
impl Control{
 fn new()->Self{Self{generation:AtomicU64::new(0),selection:Mutex::new(None),known:Mutex::new(Known::default()),stop:AtomicBool::new(false),queued_bytes:Arc::new(AtomicUsize::new(0)),ready_bytes:Arc::new(AtomicUsize::new(0)),pending:AtomicUsize::new(0),disk_bytes:AtomicU64::new(0),frames:AtomicUsize::new(0),index_ready:AtomicBool::new(false),error:Mutex::new(None)}}
 fn select(&self,t:Option<Target>)->u64{
  let mut selected=self.selection.lock().unwrap_or_else(|e|e.into_inner());*selected=t;
  let g=self.generation.fetch_add(1,Ordering::AcqRel)+1;
  let mut known=self.known.lock().unwrap_or_else(|e|e.into_inner());known.generation=g;known.keys=HashSet::new();
  self.disk_bytes.store(0,Ordering::Release);self.frames.store(0,Ordering::Release);self.index_ready.store(false,Ordering::Release);
  *self.error.lock().unwrap_or_else(|e|e.into_inner())=None;
  // Old in-flight records remain keyed by epoch until their own RAII drop.
  g
 }
 fn snapshot(&self)->(u64,Option<Target>){let s=self.selection.lock().unwrap_or_else(|e|e.into_inner());(self.generation.load(Ordering::Acquire),*s)}
 fn record_error(&self,g:u64,message:&str){
  let mut current=self.error.lock().unwrap_or_else(|e|e.into_inner());
  if active(self,g){*current=Some((g,message.chars().take(ERROR_CHARS).collect()));}
 }
 fn error(&self)->Option<String>{
  let current=self.error.try_lock().ok()?;let(g,e)=current.as_ref()?;
  active(self,*g).then(||e.clone())
 }
 fn mark_known(&self,g:u64,k:Key){
  let mut known=self.known.lock().unwrap_or_else(|e|e.into_inner());
  if known.generation==g&&known.keys.len()<MAX_ACTIVE_KEYS{known.keys.insert(k);}
 }
}
struct Pending{control:Arc<Control>,g:u64,k:Key}
impl Drop for Pending{
 fn drop(&mut self){self.control.known.lock().unwrap_or_else(|e|e.into_inner()).inflight.remove(&(self.g,self.k));self.control.pending.fetch_sub(1,Ordering::AcqRel);}
}
struct Offer{g:u64,k:Key,s:Shape,pixels:Vec<u8>,_bytes:Permit,_pending:Pending}
enum Command{Wake,Offer(Offer)}
struct Ready{g:u64,k:Key,frame:Frame,_bytes:Permit}
struct IndexEntry{bytes:u64,modified:SystemTime,legacy:bool}
struct Index{map:HashMap<Key,IndexEntry>,bytes:u64}
impl Index{
 fn new()->Self{Self{map:HashMap::new(),bytes:0}}
 fn report(&self,c:&Control,g:u64){if active(c,g){c.disk_bytes.store(self.bytes,Ordering::Release);c.frames.store(self.map.len(),Ordering::Release)}}
 fn add(&mut self,k:Key,bytes:u64,modified:SystemTime,legacy:bool){
  if self.map.len()>=MAX_ACTIVE_KEYS&&!self.map.contains_key(&k){return}
  if let Some(old)=self.map.insert(k,IndexEntry{bytes,modified,legacy}){self.bytes=self.bytes.saturating_sub(old.bytes)}
  self.bytes=self.bytes.saturating_add(bytes)
 }
 // Remove RAM metadata only. Even damaged or inaccessible committed paths are
 // never unlinked by an automatic demand-cache operation.
 fn forget(&mut self,k:Key,c:&Control,g:u64){if let Some(e)=self.map.remove(&k){self.bytes=self.bytes.saturating_sub(e.bytes)}self.report(c,g);}
}
fn existing_meta(path:&Path)->Option<fs::Metadata>{
 let m=fs::symlink_metadata(path).ok()?;
 (safe_file(&m)&&(HEADER as u64+1..=(HEADER+ENCODED_MAX)as u64).contains(&m.len())).then_some(m)
}
fn legacy_root(root:&Path)->Option<PathBuf>{
 if !cache_identity::legacy_compatible(){return None}
 let p=root.parent()?.join(legacy_namespace());
 safe_dir(&p).ok()?;Some(p)
}
fn scan(root:&Path,c:&Control,g:u64,target:Target,ids:&HashSet<u32>)->Result<Index,String>{
 if ids.len()>MAX_ACTIVE_KEYS{return Err("unsupported canonical demand key count".into())}
 make_root(root)?;
 let legacy=legacy_root(root);
 let mut ix=Index::new();
 // Point lookups are bounded by the validated active target's canonical IDs,
 // not by historical directory contents. Never enumerate or prune inactive keys.
 let coat_key=Key::new((target.coat as u32)<<12,target.scale).ok_or("invalid active coat key")?;
 let prop_key=Key::new(16<<16,target.scale).ok_or("invalid active prop key")?;
 let coat_folder=coat_key.folder(root)?;let prop_folder=prop_key.folder(root)?;
 let have_coat=safe_dir(&coat_folder).is_ok();let have_prop=safe_dir(&prop_folder).is_ok();
 for &id in ids{
  if !active(c,g){return Err("cancelled".into())}
  let k=Key::new(id,target.scale).ok_or("invalid active demand key")?;
  let (folder,available)=if k.prop(){(&prop_folder,have_prop)}else{(&coat_folder,have_coat)};
  let current=if available{existing_meta(&folder.join(k.name()))}else{None};
  if let Some(m)=current{ix.add(k,m.len(),m.modified().unwrap_or(std::time::UNIX_EPOCH),false);}
  else if let Some(m)=legacy.as_ref().and_then(|p|existing_meta(&p.join(k.name()))){
   ix.add(k,m.len(),m.modified().unwrap_or(std::time::UNIX_EPOCH),true);
  }
 }
 ix.report(c,g);Ok(ix)
}
fn indexed_frame(root:&Path,k:Key,entry:&IndexEntry,codec:&mut Option<Xpress>)->Result<Frame,String>{
 safe_dir(root)?;
 let path=if entry.legacy{legacy_root(root).ok_or("legacy demand namespace unavailable")?.join(k.name())}else{k.path(root)?};
 safe_dir(path.parent().ok_or("demand record parent")?)?;
 load_file(&path,k,codec,entry.legacy)
}
fn write_offer(root:&Path,c:&Control,ix:&mut Index,o:&Offer,codec:&mut Option<Xpress>)->Result<(),String>{
 if !active(c,o.g){return Err("cancelled".into())}
 safe_dir(root)?;
 let folder=o.k.folder(root)?;
 make_root(&folder)?;
 let p=folder.join(o.k.name());
 // Validate good same-key bytes, first in the current namespace. Never
 // overwrite or delete a committed path, even if unexpected/corrupt; the
 // renderer already supplied this frame, and manual cleanup can repair it.
 if !absent(&p){
  match load_file(&p,o.k,codec,false){
   Ok(f) if Shape::from_frame(&f)==o.s&&f.pixels==o.pixels=>{
    if let Some(m)=existing_meta(&p){ix.add(o.k,m.len(),m.modified().unwrap_or(std::time::UNIX_EPOCH),false);ix.report(c,o.g);}
    c.mark_known(o.g,o.k);return Ok(())
   },
   Err(e) if e==CODEC_UNAVAILABLE=>{c.mark_known(o.g,o.k);return Ok(())},
   _=>{ix.forget(o.k,c,o.g);c.mark_known(o.g,o.k);return Err("committed demand record inaccessible or invalid; retained for manual cleanup".into())}
  }
 }
 // Compatible legacy v1 records remain valid and read-only. If unavailable,
 // use a separate v2 record; do not mutate anything in the legacy namespace.
 if let Some(entry)=ix.map.get(&o.k).filter(|e|e.legacy){
  if let Ok(f)=indexed_frame(root,o.k,entry,codec){
   if Shape::from_frame(&f)==o.s&&f.pixels==o.pixels{c.mark_known(o.g,o.k);return Ok(())}
  }
 }
 let (kind,payload)=encoded_frame(o.s,&o.pixels,codec)?;
 let h=head(o.k,o.s,&o.pixels,&payload,kind)?;
 let n=(HEADER+payload.len())as u64;
 if !active(c,o.g){return Err("cancelled".into())}
 let seq=STAGING_SEQ.fetch_add(1,Ordering::Relaxed);
 let tmp=folder.join(format!("demand-stage-{}-{}-{seq}.tmp",std::process::id(),o.g));
 let mut guard=StagingGuard(None);
 let mut f=OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(ioerr)?;guard.0=Some(tmp.clone());
 f.write_all(&h).map_err(ioerr)?;f.write_all(&payload).map_err(ioerr)?;f.flush().map_err(ioerr)?;
 f.sync_all().map_err(ioerr)?;drop(f);
 if !active(c,o.g){return Err("cancelled".into())}
 safe_dir(root)?;safe_dir(&folder)?;
 if !absent(&p){return Err("demand path changed before commit".into())}
 // No disk capacity pruning. Disk-full/I/O errors retain all committed
 // records and render live; a bounded staging guard handles partial writes.
 // Explicit cleanup invalidates the actor and joins before deleting files.
 publish_new(&tmp,&p)?;guard.0=None;
 ix.add(o.k,n,SystemTime::now(),false);ix.report(c,o.g);if active(c,o.g){c.mark_known(o.g,o.k);}Ok(())
}
fn selection_key(t:Target,k:Key,ids:&HashSet<u32>)->bool{k.scale==t.scale&&ids.contains(&k.id)}
fn old_frame(old:&mut Option<super::Disk>,id:u32)->Option<Frame>{
 let d=old.as_mut()?;let r=d.records.get(&id)?;let s=Shape{x:r.x,y:r.y,w:r.w,h:r.h};if s.raw().is_none(){return None}let result=d.load(id);
 match result{Ok(f)=>f,Err(_)=>{*old=None;None}} // never repair/delete an old full pack in demand mode
}
fn warm_read(root:&Path,c:&Control,ix:&mut Index,g:u64,k:Key,codec:&mut Option<Xpress>,old:&mut Option<super::Disk>,tx:&SyncSender<Ready>,prefetched:&mut HashSet<Key>){
 if !active(c,g)||prefetched.contains(&k)||prefetched.len()>=MAX_ACTIVE_KEYS{return}
 // Read at most one bounded record on the worker. A valid old complete
 // v9 pack is optional read-only backing; it is never rewritten here.
 let from_demand=ix.map.contains_key(&k);
 let result=if let Some(entry)=ix.map.get(&k){indexed_frame(root,k,entry,codec)}else{match old_frame(old,k.id){Some(f) if Shape::from_frame(&f).raw()==Some(f.pixels.len())=>Ok(f),_=>return}};
 match result{
  Ok(frame)=>{
   if !active(c,g){return}
   let Some(bytes)=Permit::reserve(&c.ready_bytes,frame.allocated_bytes(),READY_BYTES)else{return};
   match tx.try_send(Ready{g,k,frame,_bytes:bytes}){
    Ok(())=>{prefetched.insert(k);c.mark_known(g,k);},
    Err(TrySendError::Full(_))|Err(TrySendError::Disconnected(_))=>{}
   }
  }
  Err(e) if e==CODEC_UNAVAILABLE=>{prefetched.insert(k);c.mark_known(g,k);},
  Err(e)=>{if from_demand&&active(c,g){ix.forget(k,c,g);prefetched.insert(k);c.record_error(g,&e);}}
 }
}
fn worker(c:Arc<Control>,root:PathBuf,rx:Receiver<Command>,tx:SyncSender<Ready>){
 let mut priority_set=false;
 let mut ix:Option<Index>=None;let mut codec:Option<Xpress>=None;let mut write_retry:Option<Instant>=None;
 let mut epoch=u64::MAX;let mut selected=None;let mut ids=HashSet::<u32>::new();let mut prefetched=HashSet::<Key>::new();let mut old:Option<super::Disk>=None;
 while let Ok(command)=rx.recv(){
  if c.stop.load(Ordering::Acquire){break}
  let (g,t)=c.snapshot();
  if epoch!=g{
   epoch=g;selected=t;ids=HashSet::new();prefetched=HashSet::new();old=None;ix=None;write_retry=None;
   if let Some(target)=t{
    if !priority_set{match lower_bake_priority(){Ok(())=>priority_set=true,Err(e)=>{c.record_error(g,&e);continue}}}
    if USE_XPRESS&&codec.is_none(){codec=Xpress::new().ok();}
    ids.extend(super::frame_ids(target.coat));
    c.index_ready.store(false,Ordering::Release);
    ix=match scan(&root,&c,g,target,&ids){Ok(v)=>Some(v),Err(e)=>{c.record_error(g,&e);None}};
    if active(&c,g){c.index_ready.store(ix.is_some(),Ordering::Release);}
    // Reuse the exact existing full pack without modifying it, including
    // legacy packs without a sidecar. This inspection is background-only.
    if active(&c,g){if let Some(parent)=root.parent(){
     let dir=parent.join(super::cache_namespace());
     let existing=super::open_complete_pack(&dir,target);
     if active(&c,g){old=existing.ok();}
    }}
    if let Some(index)=ix.as_mut(){
     // Most recently written exact frames for the selected scale/coat.
     // Collect only a bounded prefetch list, never a second pixel store.
     // Fixed WARM-sized metadata list, ordered by file modification time.
     let mut warm=Vec::with_capacity(WARM+1);
     for (&k,e) in &index.map{warm.push((e.modified,k));warm.sort_unstable_by_key(|(mtime,_)|std::cmp::Reverse(*mtime));if warm.len()>WARM{warm.pop();}}
     if warm.len()<WARM&&old.is_some(){for id in super::frame_ids(target.coat).into_iter().take(WARM){
      let k=Key{id,scale:target.scale};if !warm.iter().any(|(_,x)|*x==k){warm.push((std::time::UNIX_EPOCH,k));}if warm.len()>=WARM{break}
     }}
     for (_,k) in warm{
      if !active(&c,g){break}
      warm_read(&root,&c,index,g,k,&mut codec,&mut old,&tx,&mut prefetched);
     }
    }
   }else{
    // Explicit disable, pause, or quiet selection: release background
    // compressor/decompressor, index and accepted-id allocations. No
    // periodic wake or polling; a later active generation rescans lazily.
    ix=None;codec=None;ids=HashSet::new();prefetched=HashSet::new();
    c.index_ready.store(false,Ordering::Release);
   }
  }
  if let Command::Offer(o)=command{
   if active(&c,o.g)&&o.g==epoch&&selected.is_some_and(|t|selection_key(t,o.k,&ids)){
    if let (Some(index),Some(target))=(ix.as_mut(),selected){
     let _=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
      let mut reused=false;
      if let Some(f)=old_frame(&mut old,o.k.id){
       if Shape::from_frame(&f)==o.s&&f.pixels==o.pixels{c.mark_known(o.g,o.k);reused=true}
       else{old=None;} // exact old-pack mismatch: leave it untouched and use live pixels
      }
      let written=if reused{true}else if write_retry.is_some_and(|t|Instant::now()<t){false}else{
        match write_offer(&root,&c,index,&o,&mut codec){Ok(())=>{write_retry=None;true},Err(e)=>{c.record_error(o.g,&e);write_retry=Some(Instant::now()+WRITE_BACKOFF);false}}
       };
       if written{
       // Exact-key neighbour prefetch only; choosing what to prefetch does
       // not change the actual requested ID or animation/direction precision.
       for offset in 1..=2{if let Some(id)=o.k.id.checked_add(offset){if let Some(k)=Key::new(id,o.k.scale){
        if k.id>>16==o.k.id>>16&&selection_key(target,k,&ids){warm_read(&root,&c,index,epoch,k,&mut codec,&mut old,&tx,&mut prefetched);}
       }}}
      }
     }));
    }
   }
  }
 }
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub(super) struct Stats{pub index_ready:bool,pub frames:u32,pub bytes:u64,pub pending:u32}
struct Actor{control:Arc<Control>,tx:SyncSender<Command>,rx:Receiver<Ready>,handle:Option<thread::JoinHandle<()>>}
impl Actor{
 fn new(root:PathBuf)->Option<Self>{
  let control=Arc::new(Control::new());let actor=control.clone();
  let (tx,rx)=mpsc::sync_channel(QUEUE);let (out,ready)=mpsc::sync_channel(READY);
  let handle=thread::Builder::new().name("chasepaw-demand-cache".into()).spawn(move||worker(actor,root,rx,out)).ok()?;
  Some(Self{control,tx,rx:ready,handle:Some(handle)})
 }
 fn select(&self,t:Option<Target>){self.control.select(t);let _=self.tx.try_send(Command::Wake);}
 fn take_shutdown_handle(&mut self)->Option<thread::JoinHandle<()>>{
  self.control.stop.store(true,Ordering::Release);self.control.select(None);let _=self.tx.try_send(Command::Wake);self.handle.take()
 }
}
impl Drop for Actor{
 fn drop(&mut self){
  // App destruction joins; explicit cleanup takes the handle for a separate
  // cleanup thread. Normal target changes only invalidate the generation.
  if let Some(h)=self.take_shutdown_handle(){let _=h.join();}
 }
}
pub(super) struct DemandCache{actor:Option<Actor>,selection:Option<Target>,startup_error:Option<String>}
impl DemandCache{
 pub fn new()->Self{Self{actor:None,selection:None,startup_error:None}}
 pub fn activate(&mut self,t:Target,root:Option<PathBuf>){
  if self.selection==Some(t){return}
  self.selection=Some(t);self.startup_error=None;
  if self.actor.is_none(){if let Some(root)=root{self.actor=Actor::new(root);if self.actor.is_none(){self.startup_error=Some("could not start demand cache worker".into());}}else{self.startup_error=Some("LOCALAPPDATA unavailable".into());}}
  if let Some(a)=&self.actor{a.select(Some(t));}
 }
 pub fn cancel(&mut self){
  self.startup_error=None;
  if self.selection.take().is_some(){if let Some(a)=&self.actor{a.select(None);while a.rx.try_recv().is_ok(){}}}
 }
 /// Disarm and detach actor. Caller joins this handle before deleting any
 /// cache namespace, with rendering/cache mode disabled until cleanup completes.
 pub fn take_shutdown_handle(&mut self)->Option<thread::JoinHandle<()>>{
  self.selection=None;self.startup_error=None;self.actor.take().and_then(|mut a|a.take_shutdown_handle())
 }
 /// A bounded last failure for the active target. No disk reads or blocking UI lock.
 pub fn error(&self)->Option<String>{self.startup_error.clone().or_else(||self.actor.as_ref()?.control.error())}
 pub fn stats(&self)->Stats{
  self.actor.as_ref().map_or(Stats::default(),|a|Stats{
   index_ready:a.control.index_ready.load(Ordering::Acquire),
   frames:a.control.frames.load(Ordering::Acquire).min(u32::MAX as usize)as u32,
   bytes:a.control.disk_bytes.load(Ordering::Acquire),
   pending:a.control.pending.load(Ordering::Acquire).min(u32::MAX as usize)as u32
  })
 }
 pub fn drain(&self,mut receive:impl FnMut((u32,u64),Frame)){
  let Some(a)=&self.actor else{return};let Some(t)=self.selection else{return};
  let g=a.control.generation.load(Ordering::Acquire);
  for _ in 0..READY{
   match a.rx.try_recv(){
    Ok(r)=>{if r.g==g&&r.k.scale==t.scale{receive((r.k.id,r.k.scale),r.frame)}},
    Err(TryRecvError::Empty)|Err(TryRecvError::Disconnected)=>break
   }
  }
 }
 pub fn offer(&self,id:u32,scale:u64,frame:&Frame){
  let (Some(a),Some(t),Some(k))=(&self.actor,self.selection,Key::new(id,scale))else{return};
  if k.scale!=t.scale{return}
  let s=Shape::from_frame(frame);if s.raw()!=Some(frame.pixels.len()){return}
  let g=a.control.generation.load(Ordering::Acquire);
  // No blocking on a contended worker lock and no cloning when the byte
  // budget or dedup reservation is exhausted.
  let Ok(mut known)=a.control.known.try_lock()else{return};
  if known.generation!=g||known.keys.contains(&k)||known.inflight.contains(&(g,k))||known.inflight.len()>=QUEUE{return}
  let Some(bytes)=Permit::reserve(&a.control.queued_bytes,frame.pixels.len(),QUEUE_BYTES)else{return};
  known.inflight.insert((g,k));a.control.pending.fetch_add(1,Ordering::AcqRel);drop(known);
  let pending=Pending{control:a.control.clone(),g,k};
  let o=Offer{g,k,s,pixels:frame.pixels.clone(),_bytes:bytes,_pending:pending};
  let _=a.tx.try_send(Command::Offer(o));
 }
}

#[cfg(test)]
mod persistent_demand_tests{
 use super::*;
 struct Temp(PathBuf);
 impl Temp{fn new()->Self{let p=std::env::temp_dir().join(format!("chasepaw-demand-v2-test-{}-{}",std::process::id(),STAGING_SEQ.fetch_add(1,Ordering::Relaxed)));fs::create_dir(&p).unwrap();Self(p)}}
 impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
 fn fixture(root:&Path,k:Key,legacy:bool)->PathBuf{
  let shape=Shape{x:0,y:0,w:1,h:1};let raw=[1u8,2,3,255];let payload=encode(&shape.make(raw.to_vec()).unwrap()).unwrap();
  let mut header=head(k,shape,&raw,&payload,PNG).unwrap();
  let path=if legacy{
   header[..8].copy_from_slice(LEGACY_MAGIC);header[12..76].copy_from_slice(EMBEDDED_PACK_SHA256.as_bytes());let sum=crc(&header[..124]);put32(&mut header,124,sum);
   root.join(k.name())
  }else{k.path(root).unwrap()};
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  let mut f=File::create(&path).unwrap();f.write_all(&header).unwrap();f.write_all(&payload).unwrap();path
 }
 #[test]fn animal_and_prop_cache_key_identity(){
  let scale=0.39f64.to_bits();
  let a=Key::new(scale_as_id(0),scale).unwrap();let b=Key::new(scale_as_id(1),scale).unwrap();let prop=Key::new(16<<16,scale).unwrap();
  assert_ne!(a.identity().unwrap(),b.identity().unwrap());
  assert_eq!(prop.identity().unwrap(),cache_identity::RENDERER_SHA);
  assert_ne!(a.folder(Path::new("root")).unwrap(),b.folder(Path::new("root")).unwrap());
  assert_ne!(a.folder(Path::new("root")).unwrap(),prop.folder(Path::new("root")).unwrap());
  assert_ne!(prop.folder(Path::new("root")).unwrap(),Key::new(prop.id,0.58f64.to_bits()).unwrap().folder(Path::new("root")).unwrap());
 }
 fn scale_as_id(coat:u8)->u32{(coat as u32)<<12}
 #[test]fn active_index_retains_more_than_legacy_file_limit_and_ignores_inactive_target(){
  let temp=Temp::new();let root=temp.0.join(namespace());
  let target=Target::new(0,0.39).unwrap();let ids:HashSet<_>=super::super::frame_ids(0).into_iter().collect();
  assert!(ids.len()>4096&&ids.len()<=MAX_ACTIVE_KEYS);
  let inactive=fixture(&root,Key::new(scale_as_id(1),0.58f64.to_bits()).unwrap(),false);
  let inactive_bytes=fs::read(&inactive).unwrap();
  let mut keys=ids.iter().copied().collect::<Vec<_>>();keys.sort_unstable();keys.truncate(4100);
  for id in &keys{fixture(&root,Key::new(*id,target.scale).unwrap(),false);}
  let control=Control::new();let g=control.select(Some(target));let ix=scan(&root,&control,g,target,&ids).unwrap();
  assert_eq!(ix.map.len(),4100);assert_eq!(control.frames.load(Ordering::Acquire),4100);
  for id in keys{assert!(Key::new(id,target.scale).unwrap().path(&root).unwrap().is_file());}
  assert_eq!(fs::read(&inactive).unwrap(),inactive_bytes);
  assert!(ix.map.keys().all(|k|k.scale==target.scale&&ids.contains(&k.id)));
 }
 #[test]fn legacy_gate_and_crc_reject_without_removing_records(){
  let temp=Temp::new();let root=temp.0.join(legacy_namespace());
  let k=Key::new(0,0.39f64.to_bits()).unwrap();let path=fixture(&root,k,true);let original=fs::read(&path).unwrap();
  let mut codec=None;let result=load_file(&path,k,&mut codec,true);
  assert_eq!(result.is_ok(),cache_identity::legacy_compatible());assert_eq!(fs::read(&path).unwrap(),original);
  let root=temp.0.join(namespace());let path=fixture(&root,k,false);let mut bytes=fs::read(&path).unwrap();let last=bytes.len()-1;bytes[last]^=1;fs::write(&path,&bytes).unwrap();
  assert!(load_file(&path,k,&mut codec,false).is_err());
  assert_eq!(fs::read(&path).unwrap(),bytes);
 }
 #[test]fn error_status_is_bounded_and_generation_scoped(){
  let control=Control::new();let t=Target::new(0,0.39).unwrap();let g=control.select(Some(t));
  control.record_error(g,&"错误".repeat(400));assert_eq!(control.error().unwrap().chars().count(),ERROR_CHARS);
  let next=control.select(None);assert!(control.error().is_none());control.record_error(g,"stale write");assert!(control.error().is_none());
  control.record_error(next,"active generation");assert_eq!(control.error().as_deref(),Some("active generation"));
 }
 #[cfg(windows)]
 #[test]fn shutdown_handle_joins_before_caller_deletes_cache(){
  let temp=Temp::new();let root=temp.0.join(namespace());let t=Target::new(0,0.39).unwrap();let mut demand=DemandCache::new();
  demand.activate(t,Some(root.clone()));
  let frame=Frame::from_pixels(1,1,0,0,vec![1,2,3,255]).unwrap();
  demand.offer(0,t.scale,&frame);
  let handle=demand.take_shutdown_handle().expect("actor spawned");handle.join().unwrap();
  assert!(demand.actor.is_none()&&demand.selection.is_none());
  if root.is_dir(){fs::remove_dir_all(&root).unwrap();}
  demand.offer(0,t.scale,&frame);assert!(!root.exists());
 }
}
