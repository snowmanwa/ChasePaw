# Run only in a fresh temporary checkout. Fail closed if product source anchors changed.
$ErrorActionPreference='Stop'
function Replace-Once([string]$s,[string]$old,[string]$new){
 $old=$old.Replace("`r`n","`n");$new=$new.Replace("`r`n","`n")
 if(([regex]::Matches($s,[regex]::Escape($old))).Count -ne 1){throw "QA instrumentation anchor mismatch: $old"}
 return $s.Replace($old,$new)
}
$sources=@{}
foreach($file in 'app','cache','pet'){$sources[$file]=[IO.File]::ReadAllText((Resolve-Path "src/$file.rs")).Replace("`r`n","`n")}
if(Test-Path src/cache_bake_worker.rs){
 $sources['cache_bake_worker']=[IO.File]::ReadAllText((Resolve-Path src/cache_bake_worker.rs)).Replace("`r`n","`n")
 $sources['cache_bake_worker']=Replace-Once $sources['cache_bake_worker'] 'let mut process=crate::settings_preview_worker::launch_cold_bake(map.handle.0,file.as_raw_handle())?;' 'let mut process=crate::settings_preview_worker::launch_cold_bake(map.handle.0,file.as_raw_handle())?;super::QA_COAT_COLD.fetch_add(1,Ordering::Relaxed);'
 $sources['cache']=Replace-Once $sources['cache'] 'let f=if let Some(s)=self.transient_session.as_mut(){Rc::new(s.render(id,scale)?)}else{' 'QA_COAT_RASTER.fetch_add(1,Ordering::Relaxed);let f=if let Some(s)=self.transient_session.as_mut(){Rc::new(s.render(id,scale)?)}else{'
}else{
 $sources['cache']=Replace-Once $sources['cache'] 's.chosen.store(n,Ordering::Release);}' 's.chosen.store(n,Ordering::Release);QA_COAT_COLD.fetch_add(1,Ordering::Relaxed);}'
 $sources['cache']=Replace-Once $sources['cache'] 'let f=if let Some(s)=self.transient_session.as_mut(){Rc::new(s.render(id,t.value())?)}else{' 'QA_COAT_RASTER.fetch_add(1,Ordering::Relaxed);let f=if let Some(s)=self.transient_session.as_mut(){Rc::new(s.render(id,t.value())?)}else{'
}
$sources['cache']=Replace-Once $sources['cache'] 'self.disk=Some(d);self.drop_session();warm=true;' 'QA_COAT_INDEX.fetch_add(1,Ordering::Relaxed);self.disk=Some(d);self.drop_session();warm=true;'
$sources['cache']=Replace-Once $sources['cache'] 'let start=Instant::now();
  let d=std::panic::catch_unwind' 'QA_COAT_COORD.fetch_add(1,Ordering::Relaxed);let start=Instant::now();
  let d=std::panic::catch_unwind'
$sources['cache']=Replace-Once $sources['cache'] 'decode(&data[24..],r).map(Some)' 'decode(&data[24..],r).map(|f|{QA_COAT_DECODE.fetch_add(1,Ordering::Relaxed);Some(f)})'
$sources['cache']=Replace-Once $sources['cache'] 'if let Some(f)=self.mem.get(key){if self.on_demand' 'if let Some(f)=self.mem.get(key){QA_COAT_LRU.fetch_add(1,Ordering::Relaxed);if self.on_demand'
$sources['pet']=Replace-Once $sources['pet'] 'pub fn diagnostic_cache(&self)->(usize,usize){self.cache.diagnostic_cache()}' 'pub fn diagnostic_cache(&self)->(usize,usize){self.cache.diagnostic_cache()}
 pub fn qa_coat_pool(&self)->(usize,usize,u64){self.cache.diagnostic_bake_pool()}
 pub fn qa_coat_resources(&self)->(bool,bool,bool){self.cache.diagnostic_resources()}
 pub fn qa_devon_disk(&self)->Option<std::path::PathBuf>{self.cache.qa_devon_disk()}'
$sources['app']=Replace-Once $sources['app'] 'fn run(&mut self,mut update_health:Option<&str>)->Result<(),String>{
  loop{' 'fn run(&mut self,mut update_health:Option<&str>)->Result<(),String>{
  let mut qa=devon_repro_probe::Probe::new()?;
  loop{
   if let Err(e)=qa.tick(self){let _=std::env::var_os("CHASEPAW_MICA_QA_CSV").map(|p|std::fs::write(std::path::PathBuf::from(p).with_file_name("failure.txt"),&e));return Err(e)}if self.quit{break}'
$sources['cache'] += '
#[allow(dead_code)] static QA_COAT_COLD:AtomicU64=AtomicU64::new(0);
#[allow(dead_code)] static QA_COAT_INDEX:AtomicU64=AtomicU64::new(0);
#[allow(dead_code)] static QA_COAT_COORD:AtomicU64=AtomicU64::new(0);
#[allow(dead_code)] static QA_COAT_DECODE:AtomicU64=AtomicU64::new(0);
#[allow(dead_code)] static QA_COAT_LRU:AtomicU64=AtomicU64::new(0);
#[allow(dead_code)] static QA_COAT_RASTER:AtomicU64=AtomicU64::new(0);
pub(crate) fn qa_coat_counts()->[u64;6]{[
QA_COAT_COLD.load(Ordering::Relaxed),QA_COAT_INDEX.load(Ordering::Relaxed),QA_COAT_COORD.load(Ordering::Relaxed),QA_COAT_DECODE.load(Ordering::Relaxed),QA_COAT_LRU.load(Ordering::Relaxed),QA_COAT_RASTER.load(Ordering::Relaxed)
]}
'
$sources['cache'] += '
 // Scratch-only valid exact-format fixtures. Never shipped or selected by test pet.
 pub(crate) fn qa_devon_path(coat:u8,scale:f64)->Result<PathBuf,String>{
   let t=Target::new(coat,scale).ok_or("QA invalid target")?;
   Ok(root_dir().ok_or("QA isolated root unavailable")?.join(t.file()))
 }
 fn qa_devon_pixels(w:u32)->Vec<u8>{
   let mut state=0x8f234ad7u32;
   let mut pixels=vec![0u8;(w*w*4)as usize];
   for p in pixels.chunks_exact_mut(4){state^=state<<13;state^=state>>17;state^=state<<5;p[..3].copy_from_slice(&state.to_le_bytes()[..3]);p[3]=255;}pixels
 }
 pub(crate) fn qa_devon_seed_others(scale:f64,bytes_mode:bool)->Result<Vec<PathBuf>,String>{
   if !matches!(std::env::var("CHASEPAW_QA_CAP_FIXTURE").ok().as_deref(),Some("count"|"bytes")){return Err("QA fixture guard absent".into())}
   let root=root_dir().ok_or("QA isolated root unavailable")?;
   let black=qa_devon_path(0,scale)?;
   let mut total=fs::metadata(&black).map_err(ioerr)?.len()+fs::metadata(index_path(&black)).map_err(ioerr)?.len();
   let mut paths=Vec::new();
   for coat in 1..=7u8{
     if bytes_mode&&total>=165*1024*1024{break;}
     if bytes_mode&&paths.len()>=6{return Err("QA byte threshold not reachable under old count limit".into())}
     let t=Target::new(coat,scale).ok_or("QA invalid target")?;
     let ids=frame_ids(coat);if ids.is_empty(){return Err("QA missing actual frame IDs".into())}
     let mut w=if bytes_mode{160u32}else{1u32};
     let (pixels,png)=loop{
       let pixels=qa_devon_pixels(w);let png=encode(&Frame::from_pixels(w,w,0,0,pixels.clone())?)?;
       let projected=HEADER_BYTES+ids.len()as u64*(24+png.len()as u64);
       if !bytes_mode||projected<=96*1024*1024{break(pixels,png);}
       w=w.checked_sub(16).filter(|w|*w>=16).ok_or("QA valid pack size bound")?;
     };
     let path=root.join(t.file());
     let mut f=BufWriter::new(OpenOptions::new().write(true).create_new(true).open(&path).map_err(ioerr)?);
     write_header(&mut f,t,ids.len())?;
     for id in &ids{for v in [*id,0,0,w,w,png.len() as u32]{write_u32(&mut f,v)?}f.write_all(&png).map_err(ioerr)?;}
     f.flush().map_err(ioerr)?;f.get_ref().sync_all().map_err(ioerr)?;drop(f);
     let mut d=inspect(&path,t)?;
     let id=*ids.first().ok_or("QA expected nonempty ID list")?;
     if d.load(id)?.ok_or("QA sample record absent")?.pixels!=pixels{return Err("QA synthetic file decode mismatch".into())}
     save_index(&d,t)?;
     total+=fs::metadata(&path).map_err(ioerr)?.len()+fs::metadata(index_path(&path)).map_err(ioerr)?.len();
     paths.push(path);
   }
   if bytes_mode{
    if total<165*1024*1024||paths.len()+2>8{return Err("QA bytes-only cap fixture invalid".into())}
   }else if paths.len()!=7{return Err("QA count cap fixture invalid".into())}
   Ok(paths)
 }
 impl FrameCache{pub(crate) fn qa_devon_disk(&self)->Option<PathBuf>{self.disk.as_ref().map(|d|d.path.clone())}}
'
$sources['app'] += "`n"+[IO.File]::ReadAllText((Join-Path $PSScriptRoot 'devon-repro-combined.rs.inc'))
foreach($file in $sources.Keys){[IO.File]::WriteAllText((Resolve-Path "src/$file.rs"),$sources[$file])}

