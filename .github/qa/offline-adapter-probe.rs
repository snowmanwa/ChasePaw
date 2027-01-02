//! Scratch-only independent config adapter client. Build WITHOUT --test so actual Windows mutex gate is used.
#[path="config_bridge.rs"] mod config_bridge;
use config_bridge::{OfflineConfig,ConfigError,ConfigSource,Settings,PointerMode,RateMode};
use std::{fs,path::{Path,PathBuf}};
fn root()->PathBuf{PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("isolated LOCALAPPDATA"))}
fn path()->PathBuf{root().join("CatCursorPure/preferences.txt")}
fn exact(path:&Path)->(Vec<u8>,std::time::SystemTime){
 (fs::read(path).unwrap(),fs::metadata(path).unwrap().modified().unwrap())
}
fn check_unchanged(path:&Path,old:&(Vec<u8>,std::time::SystemTime)){assert_eq!(&exact(path),old,"file bytes and mtime changed")}
fn clean_temp(){let p=root().join("CatCursorPure");if p.is_dir(){assert!(fs::read_dir(p).unwrap().all(|e|!e.unwrap().file_name().to_string_lossy().starts_with(".preferences-settings-")),"temporary save file leaked");}}
fn cfg()->OfflineConfig{OfflineConfig::load().expect("actual normal OfflineConfig::load")}
fn expected(c:&OfflineConfig,out:&Path){
 let raw=fs::read_to_string(path()).unwrap();
 assert_eq!(Settings::parse(&raw),c.settings(),"exact old Settings parser did not match offline state");
 fs::write(out.join("expected-core.txt"),c.settings().serialize()).unwrap();
 fs::write(out.join("actual-prefs.txt"),raw).unwrap();
 clean_temp();
}
fn busy(out:&Path){
 let mut c=cfg();let old=exact(&path());let initial=c.settings();
 let why=c.can_write().expect_err("actual gate must block writes");
 assert!(matches!(&why,ConfigError::Busy(_)|ConfigError::Io(_)));
 assert!(c.apply_live(3,47).is_err());let mut d=initial;d.sounds=!d.sounds;assert!(c.apply_preferences(d).is_err());
 assert_eq!(c.settings(),initial);check_unchanged(&path(),&old);clean_temp();
 fs::write(out.join("busy-reason.txt"),why.to_string()).unwrap();
}
fn normal(out:&Path){
 let before=exact(&path());
 let mut c=cfg();assert_eq!(c.source(),ConfigSource::Current);let initial=c.settings();
 assert_eq!((initial.coat,initial.size,initial.opacity,initial.pointer),(0,78,100,PointerMode::System));
 assert!(!initial.cursor_theme&&!initial.pause_hotkey&&!initial.updates);
 c.can_write().unwrap();check_unchanged(&path(),&before);
 c.apply_live(2,78).unwrap();check_unchanged(&path(),&before);
 c.apply_live(1,1).unwrap();c.apply_live(2,55).unwrap();c.apply_live(3,47).unwrap();c.apply_live(4,2).unwrap();
 let mut draft=initial;draft.coat=14;draft.size=116;draft.opacity=99;draft.pointer=PointerMode::Laser;draft.cursor_theme=true;
 draft.sounds=false;draft.auto_quiet=false;draft.rate=RateMode::Fps30;draft.updates=false;draft.english=true;draft.shapes=false;draft.enhanced_interaction=true;draft.set_cache_mode(0);
 c.apply_preferences(draft).unwrap();let s=c.settings();
 assert_eq!((s.coat,s.size,s.opacity,s.pointer),(1,55,47,PointerMode::SystemDot));
 assert!(!s.cursor_theme&&!s.updates&&!s.sounds&&!s.auto_quiet&&s.english&&!s.shapes&&s.enhanced_interaction&&s.cache_mode()==0);
 assert_eq!(s.rate,RateMode::Fps30);assert!(!s.pause_hotkey);
 let raw=fs::read_to_string(path()).unwrap();
 assert!(raw.starts_with('\u{feff}'));assert!(raw.contains("future_token=keep_中文\r\nfuture_token=again\r\nunknown-bare\r\n"));
 assert!(raw.contains("chasepaw_cursor_theme=1 chasepaw_cursor_theme=1\r\n"));
 assert!(raw.contains("chasepaw_pause_hotkey=1 chasepaw_pause_hotkey=1\r\n"));
 let mut d=s;d.set_cache_mode(2);c.apply_preferences(d).unwrap();assert_eq!(c.settings().cache_mode(),2);assert!(!c.settings().baked&&c.settings().cache_on_demand);
 d=c.settings();d.set_cache_mode(1);c.apply_preferences(d).unwrap();assert!(c.settings().baked&&!c.settings().cache_on_demand);
 d=c.settings();d.set_cache_mode(0);c.apply_preferences(d).unwrap();assert!(!c.settings().baked&&!c.settings().cache_on_demand);
 // No core will start until final safe mode0/SystemDot and disabled cursor_theme/network.
 expected(&c,out);
}
fn conflict(out:&Path){
 let mut a=cfg();let mut b=cfg();let mut bytes=fs::read(&path()).unwrap();
 bytes.extend_from_slice(b"external_future=retain\n");fs::write(path(),&bytes).unwrap();let last=exact(&path());
 assert!(matches!(a.apply_live(2,116),Err(ConfigError::Conflict)));
 assert!(matches!(b.apply_live(3,27),Err(ConfigError::Conflict)));check_unchanged(&path(),&last);
 a.reload().unwrap();a.apply_live(2,116).unwrap();
 let last=exact(&path());
 assert!(matches!(b.apply_live(3,27),Err(ConfigError::Conflict)));check_unchanged(&path(),&last);
 b.reload().unwrap();b.apply_live(3,27).unwrap();
 assert!(fs::read_to_string(path()).unwrap().contains("external_future=retain"));
 expected(&b,out);
}
fn legacy(out:&Path,source:ConfigSource){
 let root=root();let mut c=cfg();assert_eq!(c.source(),source);
 let mut legacies=vec![];
 for name in ["CatCursorRust","CatCursor"]{let p=root.join(name).join("preferences.txt");if p.exists(){legacies.push((p.clone(),exact(&p)));}}
 assert!(!path().exists());
 let s=c.settings();assert!(!s.cursor_theme&&!s.pause_hotkey&&!s.pawprints);
 assert_eq!(s.pointer,PointerMode::System);assert_eq!(s.cache_mode(),1);
 assert_eq!(s.rate,RateMode::Fps60);
 assert_eq!(s.updates,source==ConfigSource::LegacyRust);
 c.apply_live(2,116).unwrap();assert_eq!(c.source(),ConfigSource::Current);
 assert!(fs::read_to_string(path()).unwrap().contains("future_legacy=preserve"));
 for (p,old) in &legacies {check_unchanged(p,old);}
 expected(&c,out);
}
fn write_blocked(out:&Path){
 let mut c=cfg();let old=exact(&path());let s=c.settings();
 let e=c.apply_live(2,116).expect_err("Windows write denial fixture unexpectedly succeeded");
 assert_eq!(c.settings(),s);check_unchanged(&path(),&old);clean_temp();
 fs::write(out.join("blocked-error.txt"),e.to_string()).unwrap();
}
fn invalid(out:&Path){
 let e=match OfflineConfig::load(){Ok(_)=>panic!("input unexpectedly accepted"),Err(e)=>e};
 fs::write(out.join("invalid-error.txt"),e.to_string()).unwrap();
}
fn resets(out:&Path,theme:bool){
 let mut c=cfg();let old=exact(&path());let s=c.settings();assert_eq!(s.cursor_theme,theme);
 if theme{
  let e=c.reset_defaults().expect_err("offline opted-in theme reset must not pretend to recover actual cursors");
  assert!(matches!(&e,ConfigError::Busy(_)));
  assert_eq!(c.settings(),s);check_unchanged(&path(),&old);clean_temp();
  fs::write(out.join("reset-blocked.txt"),e.to_string()).unwrap();
 }else{
  assert_eq!(c.reset_defaults().unwrap(),Settings::default());assert!(fs::read_to_string(path()).unwrap().contains("future_reset=retain"));
  expected(&c,out);
 }
}
fn orphan_during_edit(out:&Path){
 let mut c=cfg();c.can_write().unwrap();let old=exact(&path());
 let j=root().join("CatCursorPure/cursor-theme-recovery-v2.bin");
 assert!(!j.exists());fs::write(&j,b"QA-only orphan sentinel; not a real recovery record").unwrap();let marker=exact(&j);
 assert!(matches!(c.apply_live(2,116),Err(ConfigError::Busy(_))));
 check_unchanged(&path(),&old);check_unchanged(&j,&marker);clean_temp();
 fs::remove_file(&j).unwrap();c.apply_live(2,116).unwrap();
 expected(&c,out);
}
fn no_op(){
 let old=exact(&path());let mut c=cfg();
 let s=c.settings();c.apply_preferences(s).unwrap();check_unchanged(&path(),&old);clean_temp();
}
fn main(){
 assert_eq!(std::env::var("GITHUB_ACTIONS").ok().as_deref(),Some("true"),"disposable hosted QA only");
 let mut args=std::env::args_os().skip(1);let scenario=args.next().expect("scenario").into_string().unwrap();let out=PathBuf::from(args.next().expect("evidence dir"));
 assert!(out.is_dir());
 match scenario.as_str(){
  "busy"=>busy(&out),"normal"=>normal(&out),"conflict"=>conflict(&out),
  "legacy-rust"=>legacy(&out,ConfigSource::LegacyRust),"legacy-upstream"=>legacy(&out,ConfigSource::LegacyUpstream),
  "write-blocked"=>write_blocked(&out),"invalid"=>invalid(&out),"no-op"=>no_op(),
  "reset-safe"=>resets(&out,false),"reset-blocked"=>resets(&out,true),"orphan-during-edit"=>orphan_during_edit(&out),_=>panic!("unknown scenario")
 }
 fs::write(out.join("result.txt"),format!("PASS {scenario} using real non-test OfflineConfig API, no native service shim")).unwrap();
}

