//! Standalone settings adapter. No cursor, cache, registry, startup, or core messages.
//! Offline commits use the production document grammar and the very same instance
//! existence gate (not mutex ownership). A running core remains sole writer.
//! A session-local gate covers ChasePaw's existing single-instance contract;
//! close any independent instances in other Windows sessions before offline editing.
#[path = "../../../src/config.rs"]
mod production;
pub use production::{Settings, PointerMode, RateMode, COAT_COUNT, COAT_KEYS, COAT_ZH, COAT_EN};

use std::{fmt, fs::{self, File, OpenOptions}, io::{self, Read, Write},
          ops::Range, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};

const LIMIT: usize = 64 * 1024;
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub enum ConfigError {
    Io(io::Error),
    Invalid(&'static str),
    Busy(&'static str),
    Conflict,
    Unsupported,
}
impl From<io::Error> for ConfigError { fn from(v:io::Error)->Self{Self::Io(v)} }
impl fmt::Display for ConfigError {
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result {
        match self{
            Self::Io(e)=>write!(f,"Preferences I/O: {e}"),
            Self::Invalid(s)=>write!(f,"Invalid preferences: {s}"),
            Self::Busy(s)=>write!(f,"Cannot write offline preferences: {s}"),
            Self::Conflict=>write!(f,"Preferences changed on disk. Reload before editing."),
            Self::Unsupported=>write!(f,"Offline writes require the Windows ChasePaw instance gate."),
        }
    }
}
impl std::error::Error for ConfigError {}
type Result<T> = std::result::Result<T,ConfigError>;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ConfigSource { Current, LegacyRust, LegacyUpstream, Defaults }
#[derive(Clone,Debug,PartialEq,Eq)]
struct Document {
    source: ConfigSource, text: String, settings: Settings,
}
fn has_schema(text:&str)->bool {
    // Deliberately identical to production's migration test, including BOM behavior.
    text.split_whitespace().any(|v|v.starts_with("updates_schema="))
}
fn effective(source:ConfigSource,text:&str)->Settings{
    let mut s=Settings::parse(text);
    if matches!(source,ConfigSource::LegacyRust|ConfigSource::LegacyUpstream){
        s.cursor_theme=false;s.disable_extras();
        if s.pointer==PointerMode::Laser{s.pointer=PointerMode::System;}
    }
    // Load is side-effect FREE. Present the original loader's intended effective
    // state, but only persist a migration marker with an explicit offline edit.
    if matches!(source,ConfigSource::Current|ConfigSource::LegacyRust)&&!has_schema(text){
        s.updates=true;
    }
    s
}
fn link_or_reparse(m:&fs::Metadata)->bool{
    if m.file_type().is_symlink(){return true;}
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {return true;}
    }
    false
}
fn checked_dir(path:&Path)->Result<bool>{
    match fs::symlink_metadata(path){
        Ok(m) if m.is_dir()&&!link_or_reparse(&m)=>Ok(true),
        Ok(_)=>Err(ConfigError::Invalid("preferences directory is not a plain directory (reparse point)")),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(false),
        Err(e)=>Err(e.into()),
    }
}
fn checked_file(path:&Path)->Result<bool>{
    match fs::symlink_metadata(path){
        Ok(m) if m.is_file()&&!link_or_reparse(&m)=>Ok(true),
        Ok(_)=>Err(ConfigError::Invalid("preferences path is not a plain file (reparse point)")),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(false),
        Err(e)=>Err(e.into()),
    }
}
// A crash can leave the durable recovery journal after the process and
// Local Recovery mutex vanish. An unrecognised, inaccessible or linked entry
// is not permission to edit the preferences that govern the recovery flow.
fn check_journal_absent(root:&Path)->Result<()>{
    let parent=root.join("CatCursorPure");
    if !checked_dir(&parent)?{return Ok(());}
    match fs::symlink_metadata(parent.join("cursor-theme-recovery-v2.bin")){
        Ok(_)=>Err(ConfigError::Busy("A cursor recovery record exists; use the original ChasePaw recovery flow first.")),
        Err(e)if e.kind()==io::ErrorKind::NotFound=>Ok(()),
        Err(e)=>Err(e.into()),
    }
}
#[cfg(windows)]
fn recovery_known_folder()->Result<PathBuf>{
    // Preferences follow env LOCALAPPDATA; the core's cursor_recovery module
    // intentionally uses FOLDERID_LocalAppData instead. Check both locations
    // without opening/decrypting the journal or accessing the cursor registry.
    use std::{ffi::{c_void,OsString},os::windows::ffi::OsStringExt,ptr::null_mut};
    #[repr(C)]struct Guid{data1:u32,data2:u16,data3:u16,data4:[u8;8]}
    const LOCAL_APPDATA:Guid=Guid{data1:0xf1b32785,data2:0x6fba,data3:0x4fcf,data4:[0x9d,0x55,0x7b,0x8e,0x7f,0x15,0x70,0x91]};
    #[link(name="shell32")]extern "system" {fn SHGetKnownFolderPath(id:*const Guid,flags:u32,token:*mut c_void,path:*mut *mut u16)->i32;}
    #[link(name="ole32")]extern "system" {fn CoTaskMemFree(p:*mut c_void);}
    let mut ptr:*mut u16=null_mut();
    let hr=unsafe{SHGetKnownFolderPath(&LOCAL_APPDATA,0,null_mut(),&mut ptr)};
    if hr<0||ptr.is_null(){
        if !ptr.is_null(){unsafe{CoTaskMemFree(ptr.cast());}}
        return Err(ConfigError::Invalid("cannot verify the actual Windows LocalAppData recovery folder"));
    }
    let mut len=0;
    while len<32768&&unsafe{*ptr.add(len)}!=0{len+=1;}
    let path=if len==32768{None}else{Some(PathBuf::from(OsString::from_wide(unsafe{std::slice::from_raw_parts(ptr,len)})))};
    unsafe{CoTaskMemFree(ptr.cast());}
    let path=path.ok_or(ConfigError::Invalid("invalid Windows LocalAppData recovery path"))?;
    if !path.is_absolute()||!checked_dir(&path)?{
        return Err(ConfigError::Invalid("Windows LocalAppData recovery folder unavailable"));
    }
    // Match the core's refusal to treat reparse-point ancestors as ordinary
    // local recovery paths. We only inspect directory metadata.
    for ancestor in path.ancestors().skip(1){
        if ancestor.as_os_str().is_empty(){continue;}
        if !checked_dir(ancestor)?{return Err(ConfigError::Invalid("recovery path ancestor unavailable"));}
    }
    Ok(path)
}
fn read_at(root:&Path,dir:&str)->Result<Option<String>>{
    let base=root.join(dir);
    if !checked_dir(&base)? {return Ok(None);}
    let path=base.join("preferences.txt");
    if !checked_file(&path)? {return Ok(None);}
    let f=File::open(&path)?;
    let m=f.metadata()?;
    if !m.is_file()||link_or_reparse(&m){return Err(ConfigError::Invalid("unexpected preferences file type"));}
    let mut bytes=Vec::new();
    f.take((LIMIT+1)as u64).read_to_end(&mut bytes)?;
    if bytes.len()>LIMIT{return Err(ConfigError::Invalid("preferences file exceeds 64 KiB"));}
    Ok(Some(String::from_utf8(bytes).map_err(|_|ConfigError::Invalid("preferences are not UTF-8"))?))
}
fn read_document(root:&Path)->Result<Document>{
    for (directory,source) in [("CatCursorPure",ConfigSource::Current),
         ("CatCursorRust",ConfigSource::LegacyRust),("CatCursor",ConfigSource::LegacyUpstream)]{
        if let Some(text)=read_at(root,directory)?{
            return Ok(Document{source,settings:effective(source,&text),text});
        }
    }
    Ok(Document{source:ConfigSource::Defaults,settings:Settings::default(),text:String::new()})
}

// The production reader is whitespace-token based, not a line parser. Track
// original UTF-8 ranges so unrecognised keys, comments/bare tokens, malformed
// unrelated flags, duplicates, whitespace, BOM and CRLF survive precisely.
fn tokens(text:&str)->Vec<Range<usize>>{
    let body=text.trim_start_matches('\u{feff}');
    let prefix=text.len()-body.len();
    let mut out=Vec::new();let mut start=None;
    for(i,c)in body.char_indices(){
        if c.is_whitespace(){
            if let Some(b)=start.take(){out.push(b..prefix+i);}
        }else if start.is_none(){start=Some(prefix+i);}
    }
    if let Some(b)=start{out.push(b..text.len());}
    out
}
fn append_token(text:&mut String,t:&str,newline:&str){
    if text.chars().last().is_some_and(|c|!c.is_whitespace()&&c!='\u{feff}'){text.push_str(newline);}
    text.push_str(t);text.push_str(newline);
}
fn patched_document(old:&Document,new:&Settings)->Result<String>{
    if old.source==ConfigSource::Defaults{return Ok(new.serialize());}
    let force=old.source!=ConfigSource::Current;
    let migration=force||!has_schema(&old.text);
    let newline=if old.text.contains("\r\n") {"\r\n"} else {"\n"};
    let a=old.settings.serialize();let b=new.serialize();
    let prev=a.split_whitespace().collect::<Vec<_>>();
    let next=b.split_whitespace().collect::<Vec<_>>();
    let mut changes=Vec::new();
    // Only the explicitly changed named tokens are canonicalized. Leftovers
    // are byte-for-byte untouched. A legacy migration materialises ALL known
    // values (including forced-off theme/extras) in the NEW canonical file.
    for (index,&token) in next.iter().enumerate().skip(3){
        let Some((key,_))=token.split_once('=')else{continue};
        if force||prev.get(index).copied()!=Some(token)||
            (migration&&matches!(key,"updates"|"updates_schema")){
            changes.push((key,token,false));
        }
    }
    let spans=tokens(&old.text);
    let positional=spans.iter().take(3).take_while(|r|!old.text[r.start..r.end].contains('=')).count();
    let mut edits:Vec<(Range<usize>,String)>=Vec::new();
    let mut required=positional;
    for i in 0..3{
        if force||prev[i]!=next[i]{
            required=required.max(i+1);
            if i<positional{edits.push((spans[i].clone(),next[i].to_owned()));}
        }
    }
    if required>positional{
        let insert=spans.get(positional).map_or(old.text.len(),|r|r.start);
        let mut added=String::new();
        if old.text[..insert].chars().last().is_some_and(|c|!c.is_whitespace()&&c!='\u{feff}'){added.push_str(newline);}
        for &v in &next[positional..required]{added.push_str(v);added.push_str(newline);}
        edits.push((insert..insert,added));
    }
    for span in spans.iter().skip(positional){
        let token=&old.text[span.clone()];
        let Some((key,_))=token.split_once('=')else{continue};
        if let Some((_,value,done))=changes.iter_mut().find(|(k,_,_)|*k==key){
            edits.push((span.clone(),if *done{String::new()}else{(*value).to_owned()}));
            *done=true;
        }
    }
    edits.sort_by_key(|(r,_)|(r.start,r.end));
    let mut out=String::with_capacity(old.text.len()+512);
    let mut pos=0;
    for (r,value) in edits{
        if r.start<pos{return Err(ConfigError::Invalid("overlapping token patch"));}
        out.push_str(&old.text[pos..r.start]);out.push_str(&value);pos=r.end;
    }
    out.push_str(&old.text[pos..]);
    for (_,token,done) in changes{if !done{append_token(&mut out,token,newline);}}
    // A leading BOM may hide a first-position marker from the production
    // migration check, even though parse() sees it. Ensure a real marker is
    // present without rewriting unrelated bytes.
    if migration&&!has_schema(&out){
        let body=out.trim_start_matches('\u{feff}');
        let prefix=out.len()-body.len();
        if prefix>0&&body.starts_with("updates_schema="){out.insert_str(prefix,newline);}
        if !has_schema(&out){append_token(&mut out,"updates_schema=1",newline);}
    }
    if out.len()>LIMIT{return Err(ConfigError::Invalid("updated preferences exceed 64 KiB"));}
    if Settings::parse(&out)!=*new{
        return Err(ConfigError::Invalid("patched document changes other settings; reload or resolve invalid input"));
    }
    Ok(out)
}
fn valid_live(kind:u8,value:i32)->bool{
    match kind{1=>(0..COAT_COUNT as i32).contains(&value),2=>matches!(value,55|78|116),
        3=>(10..=100).contains(&value),4=>(0..=2).contains(&value),_=>false}
}

/// A small explicit offline document session. This is NOT a live connection.
/// Reading never runs production's side-effectful Settings::load migration.
/// UI must describe successful writes as "saved for next ChasePaw launch".
pub struct OfflineConfig{
    root:PathBuf,
    doc:Document,
    #[cfg(test)] isolated:bool,
}
impl OfflineConfig{
    pub fn load()->Result<Self>{
        Self::load_root(&production::appdata_dir()?)
    }
    fn load_root(root:&Path)->Result<Self>{
        if !root.is_absolute(){return Err(ConfigError::Invalid("LOCALAPPDATA is not absolute"));}
        // Resolve the user's appdata root once (normal Windows folder
        // redirection is valid). Never follow app-specific reparse entries.
        let root=fs::canonicalize(root)?;
        if !checked_dir(&root)?{return Err(ConfigError::Invalid("LOCALAPPDATA does not exist"));}
        let doc=read_document(&root)?;
        Ok(Self{root,doc,#[cfg(test)]isolated:false})
    }
    #[cfg(test)]
    pub fn load_isolated(root:&Path)->Result<Self>{
        let mut s=Self::load_root(root)?;s.isolated=true;Ok(s)
    }
    pub fn settings(&self)->Settings{self.doc.settings}
    pub fn source(&self)->ConfigSource{self.doc.source}
    pub fn can_write(&self)->Result<()>{
        let _gate=self.gate()?;Ok(())
    }
    pub fn reload(&mut self)->Result<Settings>{
        self.doc=read_document(&self.root)?;Ok(self.settings())
    }
    pub fn apply_live(&mut self,kind:u8,value:i32)->Result<Settings>{
        if !valid_live(kind,value){return Err(ConfigError::Invalid("invalid live field/value"));}
        let mut new=self.settings();
        match kind {1=>new.coat=value as u8,2=>new.size=value as u16,
            3=>new.opacity=value as u8,4=>new.pointer=PointerMode::from_index(value),_=>unreachable!()}
        self.commit(new)
    }
    /// Reset the persisted preferences in one atomic offline transaction.
    /// A previously opted-in theme requires the real core recovery path;
    /// resetting a disk flag never restores Windows cursor state.
    pub fn reset_defaults(&mut self)->Result<Settings>{
        if self.settings().cursor_theme{
            return Err(ConfigError::Busy("Cursor theme is opted in; use the original core recovery transaction first."));
        }
        self.commit(Settings::default())
    }
    /// Match the modern App's preference merge: stale draft appearance and
    /// cursor theme are never allowed to overwrite the current document.
    pub fn apply_preferences(&mut self,draft:Settings)->Result<Settings>{
        let old=self.settings();
        let new=old.with_preferences_from(draft);
        // Preserve a historical ambiguous pair if untouched; a newly selected
        // cache mode must never introduce simultaneous full and demand modes.
        if new.baked&&new.cache_on_demand&&(new.baked!=old.baked||new.cache_on_demand!=old.cache_on_demand){
            return Err(ConfigError::Invalid("cache mode must be mutually exclusive"));
        }
        self.commit(new)
    }
    fn check_recovery_records(&self)->Result<()>{
        check_journal_absent(&self.root)?;
        #[cfg(windows)]{
            #[cfg(test)] if self.isolated{return Ok(());}
            let actual=recovery_known_folder()?;
            check_journal_absent(&actual)?;
        }
        Ok(())
    }
    fn gate(&self)->Result<Gate>{
        self.check_recovery_records()?;
        #[cfg(test)] if self.isolated{return Ok(Gate::Fixture);}
        let gate=acquire_gate()?;
        self.check_recovery_records()?;
        Ok(gate)
    }
    fn commit(&mut self,new:Settings)->Result<Settings>{
        // A different session or direct unmanaged text editor is outside the
        // existing Local single-instance contract. Detect observed conflicts
        // before commit; do not claim cross-session atomic compare-and-swap.
        let _gate=self.gate()?;
        if read_document(&self.root)?!=self.doc{return Err(ConfigError::Conflict);}
        if new==self.settings(){return Ok(new);}
        let patched=patched_document(&self.doc,&new)?;
        let parent=self.root.join("CatCursorPure");
        if !checked_dir(&parent)? {
            match fs::create_dir(&parent){Ok(())=>(),Err(e)if e.kind()==io::ErrorKind::AlreadyExists=>(),Err(e)=>return Err(e.into())}
            if !checked_dir(&parent)?{return Err(ConfigError::Invalid("cannot create preferences directory"));}
        }
        let dest=parent.join("preferences.txt");
        for _ in 0..16 {
            let n=SEQUENCE.fetch_add(1,Ordering::Relaxed);
            let tmp=parent.join(format!(".preferences-settings-{}-{}.tmp",std::process::id(),n));
            let mut f=match OpenOptions::new().write(true).create_new(true).open(&tmp){
                Ok(f)=>f,Err(e)if e.kind()==io::ErrorKind::AlreadyExists=>continue,Err(e)=>return Err(e.into())
            };
            let result=(||{
                f.write_all(patched.as_bytes())?;f.sync_all()?;drop(f);
                if read_document(&self.root)?!=self.doc{return Err(ConfigError::Conflict);}
                if !checked_dir(&parent)?{return Err(ConfigError::Invalid("preferences directory disappeared"));}
                let _=checked_file(&dest)?;
                self.check_recovery_records()?;
                #[cfg(windows)]{
                    #[cfg(test)] if !self.isolated {check_other_gates()?;}
                    #[cfg(not(test))] check_other_gates()?;
                }
                fs::rename(&tmp,&dest)?;
                Ok::<(),ConfigError>(())
            })();
            if let Err(e)=result{let _=fs::remove_file(&tmp);return Err(e);}
            // Commit point: atomic rename succeeded. Do not fail a second
            // read and misreport the already committed file as "not saved".
            self.doc=Document{source:ConfigSource::Current,text:patched,settings:new};
            return Ok(new);
        }
        Err(ConfigError::Invalid("could not reserve temporary preferences file"))
    }
}

#[cfg(windows)]
mod win_gate{
    use super::{ConfigError,Result};
    use std::{ffi::c_void,ptr::null};
    type H=*mut c_void;
    const INSTANCE:&str="Local\\CatCursor.Windows";
    const OTHER:&[(&str,&str)]=&[
        ("Local\\CatCursorRust.Update.Transaction","ChasePaw is updating."),
        ("Local\\CatCursorRust.Setup.Transaction","ChasePaw Setup is running."),
        ("Local\\CatCursorRust.Recovery.v1","Cursor recovery is still running."),
    ];
    #[link(name="kernel32")]
    extern "system"{
        fn CreateMutexW(sec:*const c_void,owner:i32,name:*const u16)->H;
        fn OpenMutexW(access:u32,inherit:i32,name:*const u16)->H;
        fn CloseHandle(h:H)->i32;fn SetLastError(e:u32);fn GetLastError()->u32;
    }
    pub(super) struct Handle(H);
    impl Drop for Handle{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
    fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
    pub(super) fn check_other()->Result<()>{
        for (name,reason) in OTHER{
            let n=wide(name);
            // Not finding a mutex is the only permission to proceed. Access
            // denied and any other uncertainty must not be treated as absent.
            let (h,e)=unsafe{SetLastError(0);let h=OpenMutexW(0x00100000,0,n.as_ptr());(h,GetLastError())};
            if !h.is_null(){drop(Handle(h));return Err(ConfigError::Busy(reason));}
            if e!=2{return Err(std::io::Error::from_raw_os_error(e as i32).into());}
        }
        Ok(())
    }
    pub(super) fn acquire()->Result<Handle>{
        check_other()?;
        let n=wide(INSTANCE);
        let (h,e)=unsafe{SetLastError(0);let h=CreateMutexW(null(),0,n.as_ptr());(h,GetLastError())};
        if h.is_null(){return Err(std::io::Error::from_raw_os_error(e as i32).into());}
        let h=Handle(h);
        // The product's Single::get checks existence, NOT lock ownership.
        // An existing mutex is busy even when WaitForSingleObject would succeed.
        if e==183{return Err(ConfigError::Busy("ChasePaw is currently running; exit it before editing."));}
        check_other()?;
        Ok(h)
    }
}
enum Gate{
    #[cfg(windows)] Native(win_gate::Handle),
    #[cfg(test)] Fixture,
    #[cfg(all(not(windows),not(test)))] Unavailable,
}
#[cfg(windows)]fn acquire_gate()->Result<Gate>{win_gate::acquire().map(Gate::Native)}
#[cfg(not(windows))]fn acquire_gate()->Result<Gate>{Err(ConfigError::Unsupported)}
#[cfg(windows)]fn check_other_gates()->Result<()>{win_gate::check_other()}

#[cfg(test)]
mod tests{
    use super::*;
    struct Temp(PathBuf);
    impl Temp{fn new()->Self{let root=std::env::temp_dir().join(format!("chasepaw-settings-adapter-{}-{}",std::process::id(),SEQUENCE.fetch_add(1,Ordering::Relaxed)));fs::create_dir(&root).unwrap();Self(root)}
        fn seed(&self,dir:&str,s:&[u8]){let p=self.0.join(dir);fs::create_dir_all(&p).unwrap();fs::write(p.join("preferences.txt"),s).unwrap();}
        fn read(&self,dir:&str)->String{fs::read_to_string(self.0.join(dir).join("preferences.txt")).unwrap()}}
    impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    #[test]fn unknown_duplicate_and_bom_preserved(){
        let t=Temp::new();
        let original="\u{feff}black\r\n78\r\n1\r\nupdates=0\r\nupdates_schema=1\r\npointer=1  unknown=One\r\nchasepaw_cursor_theme=1 chasepaw_cursor_theme=1\r\nchasepaw_pause_hotkey=1 chasepaw_pause_hotkey=1\r\nraw-token\r\n";
        t.seed("CatCursorPure",original.as_bytes());
        let mut b=OfflineConfig::load_isolated(&t.0).unwrap();
        assert_eq!(b.settings().cursor_theme,false);assert_eq!(b.settings().pause_hotkey,false);
        b.apply_live(3,87).unwrap();
        let current=t.read("CatCursorPure");
        assert!(current.starts_with(original));assert!(current.contains("opacity=87"));
        let mut draft=b.settings();draft.pause_hotkey=true;draft.coat=14;draft.pointer=PointerMode::Laser;draft.cursor_theme=true;
        b.apply_preferences(draft).unwrap();
        let after=t.read("CatCursorPure");assert_eq!(after.matches("chasepaw_pause_hotkey=").count(),1);
        assert!(after.contains("unknown=One"));assert!(after.contains("raw-token"));
        assert!(after.contains("chasepaw_cursor_theme=1 chasepaw_cursor_theme=1"));
        assert_eq!(Settings::parse(&after),b.settings());assert_eq!(b.settings().coat,0);assert_eq!(b.settings().pointer,PointerMode::System);assert!(!b.settings().cursor_theme);
    }
    #[test]fn legacy_migration_is_explicit_and_leaves_original(){
        let t=Temp::new();
        let legacy="orange\r\n55\r\n0\r\npointer=0 fps=30 updates=0 chasepaw_cursor_theme=1 chasepaw_pawprints=1 future=token\r\n";
        t.seed("CatCursorRust",legacy.as_bytes());
        let mut b=OfflineConfig::load_isolated(&t.0).unwrap();
        let s=b.settings();assert!(s.updates);assert_eq!(s.pointer,PointerMode::System);assert!(!s.cursor_theme);assert!(!s.pawprints);assert!(s.baked);
        assert!(!t.0.join("CatCursorPure/preferences.txt").exists());
        b.apply_live(2,116).unwrap();
        assert_eq!(t.read("CatCursorRust"),legacy);
        let new=t.read("CatCursorPure");assert!(new.contains("future=token"));assert!(has_schema(&new));assert_eq!(Settings::parse(&new),b.settings());
    }
    #[test]fn partial_positional_and_legacy_rate(){
        let t=Temp::new();t.seed("CatCursorPure",b"\xef\xbb\xbfupdates=0 fps=30 future=1");
        let mut b=OfflineConfig::load_isolated(&t.0).unwrap();
        assert!(b.settings().updates);assert!(b.settings().baked);assert_eq!(b.settings().rate,RateMode::Fps60);
        b.apply_live(2,55).unwrap();
        let mut d=b.settings();d.updates=false;d.set_cache_mode(0);b.apply_preferences(d).unwrap();
        let new=t.read("CatCursorPure");assert!(new.starts_with("\u{feff}black"));assert!(new.contains("future=1"));assert_eq!(Settings::parse(&new),b.settings());assert!(has_schema(&new));
    }
    #[test]fn no_op_and_stale_snapshot_leave_file_intact(){
        let t=Temp::new();let orig="black\n78\n1\nupdates_schema=1\nother=keep\n";t.seed("CatCursorPure",orig.as_bytes());
        let mut b=OfflineConfig::load_isolated(&t.0).unwrap();
        b.apply_live(2,78).unwrap();assert_eq!(t.read("CatCursorPure"),orig);
        let changed=format!("{orig}newer=1\n");t.seed("CatCursorPure",changed.as_bytes());
        assert!(matches!(b.apply_live(2,116),Err(ConfigError::Conflict)));assert_eq!(t.read("CatCursorPure"),changed);
        b.reload().unwrap();b.apply_live(2,116).unwrap();assert!(t.read("CatCursorPure").contains("newer=1"));
    }
    #[test]fn all_preference_keys_roundtrip_with_stale_live_fields(){
        let t=Temp::new();let original=Settings::default().serialize()+"future_feature=keep\r\n";
        t.seed("CatCursorPure",original.as_bytes());let mut b=OfflineConfig::load_isolated(&t.0).unwrap();
        for(k,v)in[(1,14),(2,116),(3,10),(4,2)]{b.apply_live(k,v).unwrap();}
        let live=b.settings();let mut draft=Settings::default();draft.cursor_theme=true;
        draft.shapes=false;draft.sounds=false;draft.updates=false;draft.english=true;draft.rate=RateMode::Fps30;draft.auto_quiet=false;
        let defaults=draft.tight_options();for(i,v)in defaults.into_iter().enumerate(){draft.set_tight_option(i,!v);}
        draft.enhanced_interaction=true;for i in 0..7{draft.set_fun_option(i,true);}draft.set_cache_mode(2);
        let expected=live.with_preferences_from(draft);assert_eq!(b.apply_preferences(draft).unwrap(),expected);
        let new=t.read("CatCursorPure");assert!(new.contains("future_feature=keep\r\n"));assert_eq!(Settings::parse(&new),expected);
        for mode in [1,0,2]{let mut d=b.settings();d.set_cache_mode(mode);assert_eq!(b.apply_preferences(d).unwrap().cache_mode(),mode);}
    }
    #[test]fn leading_bom_schema_does_not_require_duplicate_marker(){
        let t=Temp::new();t.seed("CatCursorPure",b"\xef\xbb\xbfupdates_schema=1\r\nupdates=0\r\nextra_future=ok\r\n");
        let mut b=OfflineConfig::load_isolated(&t.0).unwrap();assert!(b.settings().updates);b.apply_live(3,77).unwrap();
        let now=t.read("CatCursorPure");assert!(has_schema(&now));assert_eq!(now.matches("updates_schema=").count(),1);assert!(now.contains("extra_future=ok\r\n"));assert_eq!(Settings::parse(&now),b.settings());
    }
    #[test]fn orphaned_recovery_record_blocks_all_offline_mutations(){
        let t=Temp::new();let orig="black\n78\n1\nupdates_schema=1\nchasepaw_cursor_theme=0\n";
        t.seed("CatCursorPure",orig.as_bytes());
        let p=t.0.join("CatCursorPure/cursor-theme-recovery-v2.bin");
        let mut b=OfflineConfig::load_isolated(&t.0).unwrap();
        fs::write(&p,b"opaque recovery record fixture").unwrap();
        assert!(!b.settings().cursor_theme);
        assert!(matches!(b.can_write(),Err(ConfigError::Busy(_))));
        assert!(matches!(b.apply_live(1,1),Err(ConfigError::Busy(_))));
        let mut d=b.settings();d.sounds=false;
        assert!(matches!(b.apply_preferences(d),Err(ConfigError::Busy(_))));
        assert!(matches!(b.reset_defaults(),Err(ConfigError::Busy(_))));
        assert_eq!(t.read("CatCursorPure"),orig);assert_eq!(fs::read(&p).unwrap(),b"opaque recovery record fixture");
        fs::remove_file(&p).unwrap();assert_eq!(b.apply_live(1,1).unwrap().coat,1);
    }
    #[test]fn offline_reset_never_disables_opted_in_theme(){
        let t=Temp::new();let original="black\n55\n0\nupdates_schema=1\nchasepaw_cursor_theme=1\nfuture=keep\n";
        t.seed("CatCursorPure",original.as_bytes());let mut b=OfflineConfig::load_isolated(&t.0).unwrap();
        assert!(matches!(b.reset_defaults(),Err(ConfigError::Busy(_))));assert_eq!(t.read("CatCursorPure"),original);
        let off=original.replace("chasepaw_cursor_theme=1","chasepaw_cursor_theme=0");t.seed("CatCursorPure",off.as_bytes());
        b.reload().unwrap();assert_eq!(b.reset_defaults().unwrap(),Settings::default());assert!(t.read("CatCursorPure").contains("future=keep"));
    }
    #[test]fn invalid_preferences_and_value_fail_closed(){
        let t=Temp::new();t.seed("CatCursorPure",&[0xff]);assert!(OfflineConfig::load_isolated(&t.0).is_err());
        t.seed("CatCursorPure",&vec![b'x';LIMIT+1]);assert!(OfflineConfig::load_isolated(&t.0).is_err());
        t.seed("CatCursorPure",b"black\n78\n1\nupdates_schema=1\n");
        let mut b=OfflineConfig::load_isolated(&t.0).unwrap();let old=t.read("CatCursorPure");
        for (k,v)in [(1,15),(2,77),(3,9),(4,3),(5,0)]{assert!(b.apply_live(k,v).is_err());}
        assert_eq!(t.read("CatCursorPure"),old);
    }
    #[cfg(unix)]#[test]fn directory_symlink_is_not_followed(){
        let t=Temp::new();let other=Temp::new();other.seed("CatCursorPure",b"private=keep");
        std::os::unix::fs::symlink(other.0.join("CatCursorPure"),t.0.join("CatCursorPure")).unwrap();
        assert!(OfflineConfig::load_isolated(&t.0).is_err());
    }
}

