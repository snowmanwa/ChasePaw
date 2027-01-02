//! User-requested disk cache accounting and cleanup; never run on the UI thread.
//! Stream metadata, do not construct a Vec proportional to total persisted files.
use std::{fs,path::{Path,PathBuf},sync::mpsc,thread};
use super::{ioerr,regular,safe_cache_dir};

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct CleanupReport{pub removed_files:u64,pub removed_bytes:u64,pub failed_files:u64}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct CacheOverview{pub full_files:u64,pub full_bytes:u64,pub demand_files:u64,pub demand_bytes:u64,pub failed_entries:u64}

pub(super) struct Task<T>{rx:mpsc::Receiver<Result<T,String>>,handle:Option<thread::JoinHandle<()>>}
impl<T:Send+'static> Task<T>{
 pub fn spawn(name:&str,f:impl FnOnce()->Result<T,String>+Send+'static)->Result<Self,String>{
  let(tx,rx)=mpsc::channel();
  let handle=thread::Builder::new().name(name.into()).spawn(move||{let _=tx.send(f());}).map_err(ioerr)?;
  Ok(Self{rx,handle:Some(handle)})
 }
 pub fn poll(&mut self)->Option<Result<T,String>>{
  let result=match self.rx.try_recv(){Ok(v)=>v,Err(mpsc::TryRecvError::Empty)=>return None,Err(mpsc::TryRecvError::Disconnected)=>Err("cache maintenance worker stopped unexpectedly".into())};
  if let Some(h)=self.handle.take(){if h.join().is_err(){return Some(Err("cache maintenance worker panicked".into()))}}
  Some(result)
 }
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum Kind{Full3,Full6,Full7,Full8,Full9,Full10,Demand1,Demand2}
fn hex(s:&str,n:usize)->bool{s.len()==n&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
fn decimal(s:&str)->bool{!s.is_empty()&&s.bytes().all(|b|b.is_ascii_digit())}
fn coat(s:&str)->bool{s.parse::<u8>().is_ok_and(|v|v<15&&v.to_string()==s)}
fn scale(s:&str)->bool{hex(s,16)&&u64::from_str_radix(s,16).is_ok_and(|v|{let f=f64::from_bits(v);f.is_finite()&&f>0.&&f<=20.})}
fn arch(s:&str)->bool{matches!(s,"8664"|"aa64")}
fn namespace(name:&str)->Option<Kind>{
 // Verified released layouts: v0.2.0 used v3 decimal units; v0.3.0-
 // v0.6.0 used v6, v0.7.0/v0.8.x used exact-bit v7/v8. Unrecognized
 // directories are never assumed to be caches.
 match name{"frame-cache-v3"=>return Some(Kind::Full3),"frame-cache-v6"=>return Some(Kind::Full6),"frame-cache-v7"=>return Some(Kind::Full7),"frame-cache-v8"=>return Some(Kind::Full8),_=>{}}
 if matches!(name,"frame-cache-v10"|"frame-cache-v10-arm64"){return Some(Kind::Full10)}
 if let Some(rest)=name.strip_prefix("frame-cache-v9-"){if hex(rest.strip_suffix("-arm64").unwrap_or(rest),64){return Some(Kind::Full9)}}
 if let Some(rest)=name.strip_prefix("frame-demand-v1-"){
  if let Some((digest,a))=rest.rsplit_once('-'){if hex(digest,64)&&arch(a){return Some(Kind::Demand1)}}
 }
 if let Some(rest)=name.strip_prefix("frame-demand-v2-"){if arch(rest){return Some(Kind::Demand2)}}
 None
}
fn exact_parts(s:&str,n:usize)->bool{s.split('-').count()==n&&s.split('-').all(decimal)}
fn full_stem(stem:&str,kind:Kind)->bool{
 let Some(s)=stem.strip_prefix("cat-")else{return false};
 let mut p=s.split('-');let (Some(c),Some(sc))=(p.next(),p.next())else{return false};
 if !coat(c)||matches!(kind,Kind::Full3|Kind::Full6)&&!c.parse::<u8>().is_ok_and(|v|v<12){return false}
 if kind==Kind::Full3{if !decimal(sc)||!sc.parse::<u32>().is_ok_and(|v|v>0&&v<=200000&&v.to_string()==sc){return false}}else if !scale(sc){return false}
 let extra=p.next();p.next().is_none()&&match kind{Kind::Full3|Kind::Full6|Kind::Full7|Kind::Full8|Kind::Full9=>extra.is_none(),Kind::Full10=>extra.is_some_and(|d|hex(d,64)),_=>false}
}
fn demand_file(name:&str)->bool{
 if let Some(s)=name.strip_prefix("demand-stage-").and_then(|s|s.strip_suffix(".tmp")){return exact_parts(s,3)}
 let Some(s)=name.strip_prefix("f-").and_then(|s|s.strip_suffix(".ccod"))else{return false};
 let Some((id,sc))=s.split_once('-')else{return false};hex(id,8)&&scale(sc)
}
fn allowed_file(kind:Kind,name:&str)->bool{
 if matches!(kind,Kind::Demand1|Kind::Demand2){return demand_file(name)}
 if let Some(s)=name.strip_prefix("staging-").and_then(|s|s.strip_suffix(".tmp")){return exact_parts(s,if matches!(kind,Kind::Full3|Kind::Full6|Kind::Full7){2}else{3})}
 if let Some(stem)=name.strip_suffix(".ccrp"){return full_stem(stem,kind)}
 if let Some(stem)=name.strip_suffix(".ccri"){return matches!(kind,Kind::Full9|Kind::Full10)&&full_stem(stem,kind)}
 if let Some((stem,rest))=name.split_once(".idx-"){return matches!(kind,Kind::Full9|Kind::Full10)&&full_stem(stem,kind)&&rest.strip_suffix(".tmp").is_some_and(|s|exact_parts(s,2))}
 if let Some((stem,rest))=name.split_once(".ccrp.bad-"){return kind==Kind::Full10&&full_stem(stem,kind)&&exact_parts(rest,2)}
 false
}
fn demand_shard(name:&str)->bool{
 if let Some(s)=name.strip_prefix("coat-"){
  let mut p=s.split('-');return matches!((p.next(),p.next(),p.next(),p.next()),(Some(c),Some(sc),Some(d),None)if coat(c)&&scale(sc)&&hex(d,64))
 }
 if let Some((sc,d))=name.strip_prefix("props-").and_then(|s|s.split_once('-')){return scale(sc)&&hex(d,64)}
 false
}
fn belongs_to_shard(folder:&str,name:&str)->bool{
 if name.starts_with("demand-stage-"){return true}
 let Some((id,scale_bits))=name.strip_prefix("f-").and_then(|s|s.strip_suffix(".ccod")).and_then(|s|s.split_once('-'))else{return false};
 let Ok(id)=u32::from_str_radix(id,16)else{return false};
 let kind=id>>16;
 if let Some(s)=folder.strip_prefix("props-"){return matches!(kind,16|17)&&s.split('-').next()==Some(scale_bits)}
 if let Some(s)=folder.strip_prefix("coat-"){
  let mut p=s.split('-');return !matches!(kind,16|17)&&p.next().and_then(|c|c.parse::<u32>().ok())==Some((id>>12)&15)&&p.next()==Some(scale_bits)
 }
 false
}
pub(super) fn base()->Result<PathBuf,String>{
 std::env::var_os("LOCALAPPDATA").filter(|v|!v.is_empty()).map(|p|PathBuf::from(p).join("CatCursorPure")).ok_or("LOCALAPPDATA unavailable".into())
}
#[derive(Default)]
struct Walk{overview:CacheOverview,cleanup:CleanupReport,delete:bool}
impl Walk{
 fn fail(&mut self){self.overview.failed_entries=self.overview.failed_entries.saturating_add(1);self.cleanup.failed_files=self.cleanup.failed_files.saturating_add(1);}
 fn file(&mut self,kind:Kind,path:&Path,m:&fs::Metadata){
  let n=m.len();
  if !matches!(kind,Kind::Demand1|Kind::Demand2){self.overview.full_files=self.overview.full_files.saturating_add(1);self.overview.full_bytes=self.overview.full_bytes.saturating_add(n);}
  else{self.overview.demand_files=self.overview.demand_files.saturating_add(1);self.overview.demand_bytes=self.overview.demand_bytes.saturating_add(n);}
  if self.delete{
   // Never follow a reparse point. The read-only inspection above is repeated
   // immediately before deleting a recognized regular entry.
   if path.parent().is_some_and(|p|safe_cache_dir(p).is_ok())&&fs::symlink_metadata(path).is_ok_and(|v|regular(&v))&&fs::remove_file(path).is_ok(){
    self.cleanup.removed_files=self.cleanup.removed_files.saturating_add(1);self.cleanup.removed_bytes=self.cleanup.removed_bytes.saturating_add(n);
   }else{self.fail();}
  }
 }
 fn dir(&mut self,kind:Kind,path:&Path,shard:Option<&str>){
  if safe_cache_dir(path).is_err(){self.fail();return}
  let Ok(rows)=fs::read_dir(path)else{self.fail();return};
  for row in rows{
   let Ok(row)=row else{self.fail();continue};let Some(name)=row.file_name().to_str().map(str::to_owned)else{self.fail();continue};
   let p=row.path();let Ok(m)=fs::symlink_metadata(&p)else{self.fail();continue};
   if kind==Kind::Demand2&&shard.is_none(){
    if demand_shard(&name)&&m.is_dir()&&safe_cache_dir(&p).is_ok(){self.dir(kind,&p,Some(&name));}
    else{self.fail();}
   }else if regular(&m)&&allowed_file(kind,&name)&&shard.is_none_or(|folder|belongs_to_shard(folder,&name)){self.file(kind,&p,&m);}
   else{self.fail();}
  }
 }
 fn run(mut self,base:&Path)->Result<Self,String>{
  match fs::symlink_metadata(base){Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(self),Err(e)=>return Err(ioerr(e)),Ok(_)=>safe_cache_dir(base)?}
  for e in fs::read_dir(base).map_err(ioerr)?{
   let Ok(e)=e else{self.fail();continue};let Some(name)=e.file_name().to_str().map(str::to_owned)else{continue};
   if let Some(kind)=namespace(&name){self.dir(kind,&e.path(),None);}
  }
  Ok(self)
 }
}
pub(super) fn overview(base:&Path)->Result<CacheOverview,String>{Ok(Walk::default().run(base)?.overview)}
pub(super) fn cleanup(base:&Path)->Result<CleanupReport,String>{Ok(Walk{delete:true,..Walk::default()}.run(base)?.cleanup)}

#[cfg(test)]mod tests{
 use super::*;
 #[test]fn only_cache_schema_files_removed(){
  let root=std::env::temp_dir().join(format!("chasepaw-cleanup-test-{}-{}",std::process::id(),super::super::STAGING_SEQ.fetch_add(1,std::sync::atomic::Ordering::Relaxed)));
  let full=root.join("frame-cache-v10");let scale="3fd8f5c28f5c28f6";let d="a".repeat(64);
  let demand=root.join("frame-demand-v2-8664").join(format!("coat-0-{scale}-{d}"));
  fs::create_dir_all(&full).unwrap();fs::create_dir_all(&demand).unwrap();
  let a=full.join(format!("cat-0-{scale}-{d}.ccrp"));let b=demand.join(format!("f-00000000-{scale}.ccod"));
  fs::write(&a,b"123").unwrap();fs::write(&b,b"12345").unwrap();
  let unknown=full.join("notes.txt");fs::write(&unknown,b"user").unwrap();fs::write(root.join("preferences.txt"),b"keep").unwrap();
  let old=root.join("frame-cache-v3");fs::create_dir(&old).unwrap();fs::write(old.join("cat-0-3900.ccrp"),b"12").unwrap();
  let unknown_version=root.join("frame-cache-v99");fs::create_dir(&unknown_version).unwrap();fs::write(unknown_version.join("cat-0-3900.ccrp"),b"do not touch").unwrap();
  let before=overview(&root).unwrap();assert_eq!((before.full_bytes,before.demand_bytes,before.failed_entries),(5,5,1));
  let report=cleanup(&root).unwrap();assert_eq!((report.removed_files,report.removed_bytes,report.failed_files),(3,10,1));
  assert!(!a.exists()&&!b.exists()&&!old.join("cat-0-3900.ccrp").exists()&&unknown.exists()&&root.join("preferences.txt").exists()&&unknown_version.join("cat-0-3900.ccrp").exists());
  fs::remove_dir_all(root).unwrap();
 }
}
