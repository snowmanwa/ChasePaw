//! Native Rust application entry point, UI-thread state, event dispatch and timing.
//! Native Rust runtime; original numerical rig and native Direct2D renderer.
use crate::{config::{Settings,PointerMode,RateMode,COAT_ZH,COAT_EN,COAT_COUNT},desktop_policy::{self,QUIET_POLL},cursor::{self,Cursor,Dot,Single,ThemeRecoveryState,StartupRecovery,RestoreChoice},pet::{Pet,BakeStatus},audio_native::Volume,host::{self,Event,H},input::{InputState,InputAction,InputEffects,InputEvent},input_context::{ContextTracker,ContextOptions,DragContext},pump::{Scheduler,Wake,drain_messages},settings_ui::SettingAction,modern_settings::{self,SettingsWindow as SettingsDialog,ThemeOp,ThemeOutcome,ThemeStatus}};
use std::{ptr::null_mut,time::Duration,io::Write};
use windows::Win32::Foundation::{HWND,HINSTANCE,WPARAM,LPARAM,HANDLE};
#[link(name="ole32")] extern "system"{fn CoInitializeEx(res:H,flags:u32)->i32;fn CoUninitialize();}
struct Com;impl Com{fn new()->Result<Self,String>{let h=unsafe{CoInitializeEx(null_mut(),2)};if h<0{Err(format!("COM initialization failed: 0x{:08x}",h as u32))}else{Ok(Self)}}}impl Drop for Com{fn drop(&mut self){unsafe{CoUninitialize();}}}
use crate::installation::startup_state;
#[link(name="user32")] extern "system"{fn GetSystemMetrics(index:i32)->i32;fn GetDoubleClickTime()->u32;}
fn primary_swap()->bool{unsafe{GetSystemMetrics(23)!=0}}
fn double_click_seconds()->f64{f64::from(unsafe{GetDoubleClickTime()})/1000.}
#[derive(Clone,Copy,PartialEq,Eq)] enum Mode{Normal,Bench,Baked,Idle,Sleep,Fps30,Auto}
impl Mode{fn benchmark(self)->bool{self!=Self::Normal}}
#[derive(Default)] struct SleepProbe{sleep_first:Option<f64>,wake_trigger:Option<f64>,wake_first_ms:Option<f64>,last_wake_done:Option<f64>,wake_max_ms:f64,deep_samples:u64,deep_cache_max_bytes:usize,deep_cache_max_entries:usize}
impl SleepProbe{
 fn frame(&mut self,done:f64,start:f64,deep:bool,cache:(usize,usize)){
  if deep&&self.wake_trigger.is_none(){self.sleep_first.get_or_insert(done-start);self.deep_samples+=1;self.deep_cache_max_bytes=self.deep_cache_max_bytes.max(cache.0);self.deep_cache_max_entries=self.deep_cache_max_entries.max(cache.1);}
  if let Some(trigger)=self.wake_trigger{self.wake_first_ms.get_or_insert((done-trigger)*1000.);if let Some(prev)=self.last_wake_done.replace(done){self.wake_max_ms=self.wake_max_ms.max((done-prev)*1000.);}}
 }
}
// Slider input may post many WM_APP events per drag. Native appearance
// follows every event, but durable preferences need only the latest value.
const OPACITY_SAVE_DELAY:f64=0.15;
#[derive(Default)]
struct SaveDebounce{deadline:Option<f64>,failed:bool}
impl SaveDebounce{
 fn defer(&mut self,now:f64){self.deadline=Some(now+OPACITY_SAVE_DELAY);}
 fn due(&self,now:f64)->bool{self.deadline.is_some_and(|d|now>=d)}
 fn take(&mut self)->bool{self.deadline.take().is_some()}
 fn complete(&mut self,saved:bool){self.deadline=None;self.failed=!saved;}
 fn cap_wait(&self,now:f64,wait:Option<Duration>)->Option<Duration>{match self.deadline{Some(d)=>{let until=Duration::from_secs_f64((d-now).max(0.001));Some(wait.map_or(until,|w|w.min(until)))},None=>wait}}
}
// Theme is independent of the three established pointer modes. A normal
// System-pointer drag changes only the pet/ball action, not the selected
// system cursor scheme. Temporarily restoring and reinstalling all 17
// cursors on the mouse edges stalls the real-time render thread.
fn wants_cursor_theme(settings:&Settings,inactive:bool)->bool{
 settings.cursor_theme&&settings.pointer==PointerMode::System&&!inactive
}
fn drag_needs_pointer_reapply(settings:&Settings,inactive:bool)->bool{
 // The old Laser/SystemDot drag contract remains intact. Pause/quiet/exit
 // and all explicit scheme/recovery/display events retain their own paths.
 !wants_cursor_theme(settings,inactive)
}
fn theme_journal_pending(state:ThemeRecoveryState)->bool{!matches!(state,ThemeRecoveryState::Off)}
fn appearance_action(a:SettingAction)->bool{matches!(a,SettingAction::Coat(_)|SettingAction::Size(_)|SettingAction::Opacity(_)|SettingAction::Pointer(_))}
fn cap_timeout(wait:Option<Duration>,pending:Option<Duration>)->Option<Duration>{match (wait,pending){(Some(a),Some(b))=>Some(a.min(b)),(Some(a),None)|(None,Some(a))=>Some(a),(None,None)=>None}}
fn fade_maintenance_deadline(render:Option<f64>,fade:Option<f64>)->Option<f64>{if fade.zip(render).is_some_and(|(d,r)|r<=d+0.008){None}else{fade}}
// Keep only frequently used shortcuts in the tray; detailed settings remain in SettingsWindow.
fn tray_items(settings:&Settings,paused:bool,startup:bool)->Vec<(usize,String,bool)>{
 let tr=|zh:&str,en:&str|if settings.english{en.to_owned()}else{zh.to_owned()};
 vec![(1,tr("设置…","Settings…"),false),
 (2,if paused{tr("恢复","Resume")}else{tr("暂停","Pause")},false),
 (0,String::new(),false),
 (44,tr("全屏/游戏自动静默","Auto-Quiet in Fullscreen/Games"),settings.auto_quiet),
 (45,tr("使用本地烘焙数据（低 CPU）","Use Local Baked Frames (Low CPU)"),settings.baked),
 (0,String::new(),false),
 (54,tr("检查更新…","Check for updates…"),false),
 (host::MENU_INFO_ID,format!("{} v{}",tr("当前版本","Current version"),crate::updates::INSTALLED_VERSION),false),
 (6,tr("开机静默自启","Launch at login"),startup),
 (0,String::new(),false),
 (8,tr("退出","Exit"),false)]
}
#[cfg(test)]
#[test]
fn tray_shortcuts_and_native_menu_contract(){
 for english in [false,true]{for on in [false,true]{
  let mut s=Settings::default();s.english=english;s.auto_quiet=on;s.baked=!on;
  let items=tray_items(&s,on,on);
  assert_eq!(items.iter().map(|x|x.0).collect::<Vec<_>>(),vec![1,2,0,44,45,0,54,host::MENU_INFO_ID,6,0,8]);
  assert_eq!(items[1].1,if on{if english{"Resume"}else{"恢复"}}else if english{"Pause"}else{"暂停"});
  assert_eq!((items[3].2,items[4].2,items[8].2),(on,!on,on));
  assert!(items[7].1.ends_with(concat!("v",env!("CARGO_PKG_VERSION"))));
  host::test_native_menu(&items);
 }}
}
struct App{
 // Field drop order keeps every native resource alive until its owner is released.
 dialog:Option<SettingsDialog>,update_checker:crate::updates::Checker,update_ui:crate::update_ui::Controller,volume:Option<Volume>,pet:Pet,dot:Dot,cursor:Cursor,scheduler:Scheduler,extras:crate::fun_native::NativeExtras,host:host::Host,
 settings:Settings,save_debounce:SaveDebounce,fun_planner:crate::fun_features::Planner,fun_screen:Option<crate::motion::Screen>,
 theme_session_locked:bool,theme_desktop_wait:bool,theme_blocked:bool,theme_ack_pending:bool,theme_setup_ok:Option<bool>,theme_error:Option<String>,
 cache_ui:modern_settings::CacheUi,next_cache_poll:f64,next_cache_overview:f64,force_cache_overview:bool,manual_update_deferred:bool,last_bake_error:Option<String>,
 input:InputState,input_context:ContextTracker,input_screen:Option<crate::motion::Screen>,input_swapped:bool,input_double_seconds:f64,mode:Mode,asset_init_ms:f64,paused:bool,quiet:bool,last_quiet_check:f64,rate_monitor:usize,display_hz:u32,auto_pacer:desktop_policy::AutoPacer,frame_timing:desktop_policy::FrameTiming,dirty:bool,quit:bool,sleeping:bool,sleep_reclaim_at:Option<f64>,start:f64,last:f64,next:f64,next_probe:f64,last_repair:f64,last_tip:f64,last_ui_status:f64,measured_fps:Option<f64>,next_bake_poll:f64,bake:BakeStatus,frames:u64,total:u64,worst:f64,shortest:f64,sleep_frames:u64,rest_observed:bool,intervals:Vec<f64>,bench_drag:bool,bench_rolled:bool,sleep_probe:SleepProbe,
}
impl App{
 fn new(mode:Mode,recovery:StartupRecovery)->Result<Self,String>{
  let benchmark=mode.benchmark();let host=host::Host::new(benchmark)?;let mut pet=Pet::new(host.cat,host.yarn)?;let mut settings=if benchmark{Settings::default()}else{Settings::load().unwrap_or_else(|_|{let mut s=Settings::default();s.updates=false;s})};
  if benchmark{settings.pointer=PointerMode::System;settings.sounds=false;settings.updates=false;settings.baked=mode==Mode::Baked;settings.rate=if mode==Mode::Fps30{RateMode::Fps30}else if mode==Mode::Auto{RateMode::Auto}else{RateMode::Fps60};settings.auto_quiet=false;settings.advanced_text_avoidance=false;settings.contextual_drag=false;}
  // Abnormal shutdown recovery was verified before resource/host startup.
  // Never reinstall it in this session even if saving the OFF choice fails.
  if recovery.recovered_interrupted{settings.cursor_theme=false;}
  let mut extras=crate::fun_native::NativeExtras::new(host.control);
  let native_errors=if benchmark{vec![]}else{extras.reconcile(&mut settings,&[host.cat,host.yarn])};
  if !native_errors.is_empty(){host::message(&format!("{}\n{}",if settings.english{"Some optional features could not be enabled."}else{"部分新增可选功能未能启用。"},native_errors.join("\n")));}
  pet.config(&settings)?;let dot=Dot::new(host.dot)?;let scheduler=Scheduler::new().map_err(|e|e.to_string())?;
  let volume=if benchmark{None}else{Volume::new(host.control)};pet.set_audible(volume.as_ref().map_or(false,|v|v.audible()));let t=host::now();let update_checker=crate::updates::Checker::new(host.control as usize,!benchmark&&settings.updates);let mut app=Self{dialog:None,update_checker,update_ui:crate::update_ui::Controller::new(),volume,pet,dot,cursor:Cursor::with_recovery(recovery.state),scheduler,extras,host,settings,save_debounce:SaveDebounce::default(),fun_planner:crate::fun_features::Planner::default(),fun_screen:None,
   theme_session_locked:false,theme_desktop_wait:false,theme_blocked:theme_journal_pending(recovery.state),
   theme_ack_pending:recovery.recovered_interrupted,theme_setup_ok:None,theme_error:recovery.detail,
   cache_ui:modern_settings::CacheUi::default(),next_cache_poll:t,next_cache_overview:t,force_cache_overview:false,manual_update_deferred:false,last_bake_error:None,
   input:InputState::default(),input_context:ContextTracker::default(),input_screen:None,input_swapped:false,input_double_seconds:0.5,mode,asset_init_ms:0.,paused:false,quiet:false,last_quiet_check:-10.,rate_monitor:0,display_hz:60,auto_pacer:desktop_policy::AutoPacer::default(),frame_timing:desktop_policy::FrameTiming::default(),dirty:true,quit:false,sleeping:false,sleep_reclaim_at:None,start:t,last:t-1./60.,next:t,next_probe:t,last_repair:t,last_tip:t,last_ui_status:t-2.,measured_fps:None,next_bake_poll:t,bake:BakeStatus::default(),frames:0,total:0,worst:0.,shortest:f64::INFINITY,sleep_frames:0,rest_observed:false,intervals:Vec::new(),bench_drag:false,bench_rolled:false,sleep_probe:SleepProbe::default()};
  if app.theme_ack_pending&&!benchmark{app.cursor.set_startup_ack_needed(true);app.persist_settings(settings.updates);}else if !native_errors.is_empty()&&!benchmark{app.persist_settings(settings.updates);}
  app.input.set_enhanced(settings.enhanced_interaction);if settings.enhanced_interaction||settings.contextual_drag{app.input_swapped=primary_swap();app.input_double_seconds=double_click_seconds();}
   app.refresh_rate(true);if !benchmark{host::listen(true)?;app.update_auto_quiet(t,true);if !app.quiet{app.apply_pointer(false);app.tooltip("ready");}}Ok(app)
 }
 fn tr<'a>(&self,zh:&'a str,en:&'a str)->&'a str{if self.settings.english{en}else{zh}}
 fn tooltip(&mut self,state:&str){let coat=if self.settings.english{COAT_EN}else{COAT_ZH}[usize::from(self.settings.coat.min((COAT_COUNT-1) as u8))];self.host.tooltip(&format!("ChasePaw {} · {coat} · {state}",env!("CARGO_PKG_VERSION")));}
 fn hint(&self)->String{if self.quiet{return if self.paused{self.tr("全屏静默；退出后保持手动暂停。","Fullscreen quiet; manual pause remains after leaving.")}else{self.tr("全屏/游戏自动静默中","Auto-quiet in fullscreen/game")}.into()}if self.settings.cache_mode()==2{if let Some(e)=self.pet.bake_error(){return format!("{}: {e}",self.tr("即时缓存失败，使用实时渲染","On-demand cache error; using live rendering"));}}match self.bake.state{1=>format!("{} {}/{} ({}%)",self.tr("本地烘焙","Local baking"),self.bake.done,self.bake.total,if self.bake.total>0{100*self.bake.done/self.bake.total}else{0}),2=>self.tr("本地缓存已就绪","Local cache ready").into(),3=>{let label=self.tr("烘焙失败，使用实时渲染","Baking failed; using live rendering");self.pet.bake_error().map(|e|format!("{label}: {e}")).unwrap_or_else(||label.into())},_=>String::new()}}
 fn refresh_dialog(&mut self){if self.dialog.is_some(){let hint=self.hint();let startup=startup_state();let fps=if self.inactive()||self.sleeping{None}else{self.measured_fps};let elapsed=host::now()-self.start;let theme=self.theme_status();let timing=self.frame_timing_snapshot();let disk=self.pet.disk_cache_stats();if let Some(d)=self.dialog.as_mut(){d.refresh(&self.settings,self.paused,startup,&hint);d.set_save_failed(self.save_debounce.failed);d.set_cursor_theme_status(theme);d.set_status(fps,elapsed,self.quiet);d.set_frame_timing(timing);d.set_disk_cache_status(disk.mode,disk.index_ready,disk.frames,disk.bytes,disk.pending);d.set_cache_ui(&self.cache_ui);}}}
 fn open_dialog(&mut self){if let Some(d)=self.dialog.as_ref().filter(|d|d.is_open()){d.focus();return}let hint=self.hint();match SettingsDialog::open(HINSTANCE(self.host.instance),HWND(self.host.control),&self.settings,self.paused,startup_state(),&hint){Ok(d)=>{self.dialog=Some(d);self.refresh_dialog();},Err(e)=>host::message(&format!("Settings: {e}"))}}
 fn theme_status(&self)->ThemeStatus{
  match self.cursor.theme_recovery_state(){
   ThemeRecoveryState::Conflict=>ThemeStatus::Conflict,
   ThemeRecoveryState::Failed=>ThemeStatus::RecoveryFailed,
   ThemeRecoveryState::Active{..} if !self.settings.cursor_theme||self.theme_blocked=>ThemeStatus::RecoveryFailed,
   ThemeRecoveryState::Active{..} if self.theme_session_locked||self.theme_desktop_wait=>ThemeStatus::Suspended,
   ThemeRecoveryState::Active{..}=>ThemeStatus::Active,
   ThemeRecoveryState::Off if self.theme_ack_pending&&self.theme_blocked=>ThemeStatus::RecoveryFailed,
   ThemeRecoveryState::Off if self.theme_setup_ok==Some(false)=>ThemeStatus::Unavailable,
   ThemeRecoveryState::Off if self.theme_blocked=>ThemeStatus::ActivationFailed,
   ThemeRecoveryState::Off if self.settings.cursor_theme=>ThemeStatus::Suspended,
   ThemeRecoveryState::Off=>ThemeStatus::Off,
  }
 }
 fn mark_theme_failure(&mut self,detail:String){self.theme_blocked=true;self.theme_error=Some(detail);self.dot.hide();}
 fn report_theme_failure(&self){
  if self.theme_setup_ok==Some(false)&&!self.theme_ack_pending&&!theme_journal_pending(self.cursor.theme_recovery_state()){
   host::message(self.tr("此安装的卸载器尚不支持安全恢复。请使用新版 Setup 覆盖安装后再启用 ChasePaw 指针主题。","This installation cannot safely restore pointers during uninstall. Install the new Setup over your existing copy before enabling the ChasePaw pointer theme."));
  }else{
   let detail=self.theme_error.as_deref().unwrap_or(self.tr("指针恢复未得到确认。请先在设置中恢复系统指针。","Pointer recovery has not been verified. Restore system pointers in Settings first."));
   host::message(&format!("{} {}",self.tr("指针主题操作未完成。","Pointer theme operation not completed."),detail));
  }
 }
 fn check_theme_installation(&mut self,refresh:bool)->bool{
  if !refresh{if let Some(ok)=self.theme_setup_ok{return ok;}}
  let check=std::env::current_exe().map_err(|_|"Could not find current executable".to_owned()).and_then(|p|crate::installation::cursor_theme_available(&p));
  self.theme_setup_ok=Some(check.is_ok());if let Err(e)=check{self.theme_error=Some(e);return false;}true
 }
 fn finish_theme_ack(&mut self){
  if !self.theme_ack_pending||self.settings.cursor_theme{return;}
  // Only called after OFF has actually been persisted.
  match self.cursor.ack_recovery(){Ok(())=>self.theme_ack_pending=false,Err(e)=>self.mark_theme_failure(e)}
 }
 fn restore_runtime_theme(&mut self)->bool{
  match self.cursor.theme_recovery_state(){
   ThemeRecoveryState::Off=>return true,
   ThemeRecoveryState::Conflict|ThemeRecoveryState::Failed=>{self.dot.hide();return false;},
   ThemeRecoveryState::Active{..}=>{}
  }
  if !cursor::interactive_default_desktop(){self.theme_desktop_wait=true;self.dot.hide();return false;}
  match self.cursor.restore(){
   Ok(()) if !theme_journal_pending(self.cursor.theme_recovery_state())=>true,
   Ok(())=>{self.mark_theme_failure(self.tr("指针方案或会话需确认恢复。","The pointer scheme or session needs recovery confirmation.").to_owned());false},
   Err(e)=>{self.mark_theme_failure(e);false},
  }
 }
 fn recover_after_desktop_wait(&mut self)->bool{
  self.theme_desktop_wait=false;
  match self.cursor.theme_recovery_state(){
   ThemeRecoveryState::Off=>true,
   ThemeRecoveryState::Conflict=>false,
   ThemeRecoveryState::Active{..}=>self.restore_runtime_theme(),
   ThemeRecoveryState::Failed=>{
    // Retry recovery once when the safe desktop returns, never silently
    // restart a failed theme installation.
    if let Err(e)=self.cursor.retry_theme_recovery(){self.mark_theme_failure(e);return false;}
    if theme_journal_pending(self.cursor.theme_recovery_state()){self.theme_blocked=true;return false;}
    self.theme_blocked=true;
    if self.cursor.startup_ack_needed(){
     self.settings.cursor_theme=false;self.theme_ack_pending=true;self.persist_settings(self.settings.updates);
     if !self.theme_ack_pending{self.theme_blocked=false;self.theme_error=None;}
    }
    false
   }
  }
 }
 fn check_theme_desktop(&mut self){
  if self.mode.benchmark()||self.theme_session_locked{return;}
  let interested=wants_cursor_theme(&self.settings,self.inactive())||theme_journal_pending(self.cursor.theme_recovery_state());
  if !interested{return;}
  // Share the existing low-rate maintenance/repair; no new timer.
  if !cursor::interactive_default_desktop(){
   if !self.theme_desktop_wait{self.theme_desktop_wait=true;self.refresh_dialog();}
  }else if self.theme_desktop_wait{let _=self.apply_pointer(false);self.refresh_dialog();}
 }
 fn theme_session_event(&mut self,locked:bool,resume_follows:bool){
  self.theme_session_locked=locked;
  let interested=self.settings.cursor_theme||theme_journal_pending(self.cursor.theme_recovery_state());
  if !interested{return;}
  self.theme_desktop_wait=true;
  if locked{
   // A lock notification may precede the actual switch. Restore only if
   // Default input desktop is still verifiably safe.
   if matches!(self.cursor.theme_recovery_state(),ThemeRecoveryState::Active{..})&&cursor::interactive_default_desktop(){let _=self.restore_runtime_theme();}
  }else if !resume_follows{let _=self.apply_pointer(false);}
  self.refresh_dialog();
 }
 fn theme_scheme_changed(&mut self){
  if !matches!(self.cursor.theme_recovery_state(),ThemeRecoveryState::Active{..}){return;}
  if self.theme_session_locked||!cursor::interactive_default_desktop(){self.theme_desktop_wait=true;self.sync_theme_status();return;}
  match self.cursor.check_theme_scheme(){
   Ok(()) if self.cursor.theme_recovery_state()==ThemeRecoveryState::Conflict=>{
    self.mark_theme_failure(self.tr("指针方案或会话需确认恢复。当前方案已保留。","The pointer scheme or session needs recovery confirmation. The current scheme was preserved.").to_owned());
   },
   Err(e)=>self.mark_theme_failure(e),
   _=>{}
  }
  self.sync_theme_status();
 }
 fn sync_theme_status(&mut self){if self.dialog.is_some(){let status=self.theme_status();if let Some(d)=self.dialog.as_mut(){d.set_cursor_theme_status(status);}}}
 fn apply_pointer(&mut self,force:bool)->bool{
  let result=self.apply_pointer_inner(force);self.sync_theme_status();result
 }
 fn apply_pointer_inner(&mut self,force:bool)->bool{
  if self.mode.benchmark(){return true}
  let wants_theme=wants_cursor_theme(&self.settings,self.inactive());
  let theme_pending=theme_journal_pending(self.cursor.theme_recovery_state());
  if wants_theme||theme_pending{
   if self.theme_session_locked||!cursor::interactive_default_desktop(){
    self.theme_desktop_wait=true;self.dot.hide();
    // Do not commit an alternate mode over a still-installed theme.
    return !matches!(self.cursor.theme_recovery_state(),ThemeRecoveryState::Conflict|ThemeRecoveryState::Failed)
       &&(!theme_pending||self.settings.pointer==PointerMode::System);
   }
   if self.theme_desktop_wait&&!self.recover_after_desktop_wait(){return false;}
   if matches!(self.cursor.theme_recovery_state(),ThemeRecoveryState::Conflict|ThemeRecoveryState::Failed){
    self.theme_blocked=true;self.dot.hide();return false;
   }
   if wants_theme{
    self.dot.hide();
    if self.theme_blocked||self.theme_ack_pending||!self.check_theme_installation(false){return false;}
    match self.cursor.apply_theme(true,force){
     Ok(()) if matches!(self.cursor.theme_recovery_state(),ThemeRecoveryState::Active{animated_roles} if animated_roles==((1<<2)|(1<<3)))=>return true,
     Ok(())=>{let _=self.restore_runtime_theme();self.mark_theme_failure("Incomplete theme installation; no successful activation".into());return false;},
     Err(e)=>{self.mark_theme_failure(e);return false;},
    }
   }
   if !self.restore_runtime_theme(){return false;}
  }
  // Exact prior behavior for the established three modes.
  let laser=!self.inactive()&&!self.input.dragging&&self.settings.pointer==PointerMode::Laser;
  if laser&&self.theme_ack_pending{self.dot.hide();return false;}
  let mut success=true;
  if let Err(e)=self.cursor.apply(laser,self.settings.shapes,force){self.settings.pointer=PointerMode::System;let _=self.cursor.restore();host::message(&format!("Pointer unchanged or restored. {e}"));success=false;}
  if self.inactive()||self.input.dragging||self.settings.pointer!=PointerMode::SystemDot{self.dot.hide()}
  success
 }
 fn choose_conflict_resolution(&self,owner:HWND)->Option<RestoreChoice>{
  let title=host::wide(self.tr("需要确认 Windows 指针恢复","Confirm Windows pointer recovery"));
  let text=host::wide(self.tr(
   "当前 Windows 指针方案或会话不能与启用前的备份自动确认一致。为避免覆盖你的设置，请选择：\n\n是：恢复启用前的指针方案\n否：保留当前 Windows 方案\n取消：不更改方案",
   "The saved pointer scheme and the current Windows scheme or session cannot be reconciled automatically. Choose:\n\nYes: restore the pre-theme scheme\nNo: keep the current Windows scheme\nCancel: make no change"));
  // MB_YESNOCANCEL | MB_ICONWARNING | MB_DEFBUTTON3. Cancel is default.
  match unsafe{host::MessageBoxW(owner.0,text.as_ptr(),title.as_ptr(),0x3|0x30|0x200)}{
   6=>Some(RestoreChoice::RestoreOriginal),7=>Some(RestoreChoice::KeepCurrent),_=>None
  }
 }
 fn enable_theme(&mut self,owner:HWND)->ThemeOutcome{
  if theme_journal_pending(self.cursor.theme_recovery_state())||self.settings.cursor_theme{
   if self.theme_status()==ThemeStatus::Active||self.theme_status()==ThemeStatus::Suspended{return ThemeOutcome::Succeeded;}
   self.report_theme_failure();return ThemeOutcome::Failed;
  }
  if self.theme_ack_pending{
   self.persist_settings(self.settings.updates);
   if self.theme_ack_pending{self.report_theme_failure();return ThemeOutcome::Failed;}
  }
  if !self.check_theme_installation(true){self.report_theme_failure();return ThemeOutcome::Failed;}
  if !modern_settings::confirm_cursor_theme(owner,self.settings.english,self.settings.pointer){return ThemeOutcome::Cancelled;}
  let old=self.settings;
  self.theme_blocked=false;self.theme_error=None;self.settings.cursor_theme=true;
  // Non-System modes and paused/quiet states save consent as suspended.
  if wants_cursor_theme(&self.settings,self.inactive())&&!self.apply_pointer(false){
   self.settings=old;self.report_theme_failure();return ThemeOutcome::Failed;
  }
  self.persist_settings(old.updates);ThemeOutcome::Succeeded
 }
 fn disable_or_recover_theme(&mut self,owner:HWND,recover:bool)->ThemeOutcome{
  let old=self.settings;
  if theme_journal_pending(self.cursor.theme_recovery_state()){
   if self.theme_session_locked||!cursor::interactive_default_desktop(){
    self.theme_error=Some(self.tr("当前输入桌面不安全，不能验证恢复。请返回正常 Windows 桌面后重试。","The input desktop is not safe for recovery. Return to the normal Windows desktop and retry.").into());
    self.report_theme_failure();return ThemeOutcome::Failed;
   }
   let automatic=self.cursor.restore_theme_for_user();
   if self.cursor.theme_recovery_state()==ThemeRecoveryState::Conflict{
    let Some(choice)=self.choose_conflict_resolution(owner)else{return ThemeOutcome::Cancelled};
    if let Err(e)=self.cursor.resolve_theme_recovery(choice){self.mark_theme_failure(e);self.report_theme_failure();return ThemeOutcome::Failed;}
   }else if let Err(e)=automatic{self.mark_theme_failure(e);self.report_theme_failure();return ThemeOutcome::Failed;}
   if theme_journal_pending(self.cursor.theme_recovery_state()){
    self.mark_theme_failure("Pointer restoration is not verified".into());self.report_theme_failure();return ThemeOutcome::Failed;
   }
   self.theme_ack_pending=true;
  }
  if recover{
   if self.theme_session_locked||!cursor::interactive_default_desktop(){
    self.theme_error=Some(self.tr("当前输入桌面不安全，不能验证恢复。请返回正常 Windows 桌面后重试。","The input desktop is not safe for recovery. Return to the normal Windows desktop and retry.").into());
    self.report_theme_failure();return ThemeOutcome::Failed;
   }
   // Restore button is explicit; a plain Disable does not change legacy mode.
   if let Err(e)=self.cursor.restore(){self.mark_theme_failure(e);self.report_theme_failure();return ThemeOutcome::Failed;}
   if theme_journal_pending(self.cursor.theme_recovery_state()){
    self.mark_theme_failure("Pointer restoration is not verified".into());self.report_theme_failure();return ThemeOutcome::Failed;
   }
   self.dot.hide();self.settings.pointer=PointerMode::System;
  }
  self.settings.cursor_theme=false;self.theme_blocked=false;self.theme_error=None;
  self.theme_ack_pending|=self.cursor.startup_ack_needed();
  self.persist_settings(old.updates);ThemeOutcome::Succeeded
 }
 fn handle_theme_request(&mut self,op:ThemeOp,serial:u32){
  if self.mode.benchmark(){return;}
  let owner=match self.dialog.as_ref().filter(|d|d.is_open()&&d.accepts_cursor_theme_request(serial,op)){
   Some(d)=>d.hwnd(),None=>return,
  };
  let outcome=match op{
   ThemeOp::Enable=>self.enable_theme(owner),
   ThemeOp::Disable=>self.disable_or_recover_theme(owner,false),
   ThemeOp::Recover=>self.disable_or_recover_theme(owner,true),
  };
  let status=self.theme_status();
  if let Some(d)=self.dialog.as_mut(){d.ack_cursor_theme(serial,&self.settings,outcome,status);}
  self.dirty=true;self.refresh_status();
 }
 fn inactive(&self)->bool{self.paused||self.quiet}
 fn disk_cleanup_locked(&self)->bool{self.cache_ui.cleanup.running()||self.pet.disk_cache_cleanup_active()}
 fn publish_cache_ui(&mut self){
  if let Some(d)=self.dialog.as_mut(){d.set_cache_ui(&self.cache_ui);}
 }
 fn cache_overview_visible(&self)->bool{self.dialog.as_ref().is_some_and(|d|d.cache_overview_visible())}
 fn ack_disk_cleanup(&mut self,serial:u32,mode:Option<u8>){
  if let Some(d)=self.dialog.as_mut(){d.ack_disk_cleanup_request(serial,mode,&self.cache_ui);}
 }
 fn handle_disk_cleanup_request(&mut self,serial:u32){
  if self.mode.benchmark(){return;}
  let owner=match self.dialog.as_ref().filter(|d|d.is_open()&&d.accepts_disk_cleanup_request(serial)){
   Some(d)=>d.hwnd(),None=>return,
  };
  if self.disk_cleanup_locked(){self.ack_disk_cleanup(serial,None);return}
  // No dialog/state borrow or cache mutation during the native modal prompt.
  if !modern_settings::confirm_disk_cleanup(owner,self.settings.english){
   self.ack_disk_cleanup(serial,None);return
  }
  if !self.dialog.as_ref().is_some_and(|d|d.is_open()&&d.accepts_disk_cleanup_request(serial)){return}
  // Commit live mode before doing anything irreversible. Use the previous
  // committed settings, not an unrelated draft. Even an already-live session
  // must persist mode 0; an old saved baked mode must not start on next launch.
  let old=self.settings;let mut live=old;live.set_cache_mode(0);
  if let Err(e)=self.pet.config(&live){
   self.cache_ui.cleanup=modern_settings::CacheCleanupUi::Failed(e);
   self.ack_disk_cleanup(serial,None);return
  }
  self.settings=live;
  self.persist_settings(old.updates);
  if self.save_debounce.failed{
   // No deletion has begun. Restore the previous runtime mode if possible.
   // If native rollback also fails, report the actual live mode, not success.
   let rolled_back=self.pet.config(&old).is_ok();if rolled_back{self.settings=old;}
   self.cache_ui.cleanup=modern_settings::CacheCleanupUi::Failed(if rolled_back{
    self.tr("实时模式保存失败，未删除任何缓存；已恢复原运行模式。请重试保存。","Could not save live mode. No files deleted; original runtime mode restored. Retry saving.").into()
   }else{
    self.tr("实时模式仅本次生效，保存/回退失败，未删除缓存。请重试。","Live mode is active for this session only; save/rollback failed. No files deleted. Retry.").into()
   });
   self.ack_disk_cleanup(serial,if rolled_back{None}else{Some(0)});
   self.refresh_status();return
  }
  self.bake=BakeStatus::default();self.next_bake_poll=host::now();self.reset_adaptive_timing();self.dirty=true;
  match self.pet.begin_disk_cache_cleanup(){
   Ok(())=>{
    self.cache_ui.cleanup=modern_settings::CacheCleanupUi::Running;
    // Backend drops any concurrent read-only overview request on cleanup.
    self.cache_ui.overview_pending=false;
    self.cache_ui.overview=None;
    self.force_cache_overview=false;
   },
   Err(e)=>{self.cache_ui.cleanup=modern_settings::CacheCleanupUi::Failed(e);self.force_cache_overview=true;},
  }
  self.next_cache_poll=host::now();self.next_cache_overview=self.next_cache_poll;
  self.ack_disk_cleanup(serial,Some(0));self.refresh_status();
 }
 // UI snapshots never enumerate directories. Actor requests/polls are bounded
 // and this wake disappears after completion when Settings is closed.
 fn service_cache_tasks(&mut self,t:f64){
  if t<self.next_cache_poll{return}
  self.next_cache_poll=t+0.25;
  let locked=self.disk_cleanup_locked();
  let mut changed=false;
  if self.cache_ui.overview_pending{
   if let Some(result)=self.pet.poll_disk_cache_overview(){
    self.cache_ui.overview_pending=false;
    if !locked{self.cache_ui.overview=Some(result);}
    changed=true;
   }
  }
  if locked{
   if let Some(result)=self.pet.poll_disk_cache_cleanup(){
    self.cache_ui.cleanup=match result{Ok(report)=>modern_settings::CacheCleanupUi::Done(report),Err(e)=>modern_settings::CacheCleanupUi::Failed(e)};
    self.cache_ui.overview=None;self.cache_ui.overview_pending=false;
    self.force_cache_overview=true;self.next_cache_overview=t;changed=true;
   }
  }
  if !self.disk_cleanup_locked()&&!self.cache_ui.overview_pending&&
     (self.force_cache_overview||self.cache_overview_visible()&&t>=self.next_cache_overview){
   self.force_cache_overview=false;self.next_cache_overview=t+5.;
   match self.pet.request_disk_cache_overview(){
    Ok(())=>self.cache_ui.overview_pending=true,
    Err(e)=>self.cache_ui.overview=Some(Err(e)),
   }
   changed=true;
  }
  if changed{self.publish_cache_ui();}
  if locked&&!self.disk_cleanup_locked(){if self.manual_update_deferred{self.check_update_manual();}self.poll_update();}
 }
 fn cache_task_deadline(&self)->Option<f64>{
  if self.disk_cleanup_locked()||self.cache_ui.overview_pending||self.force_cache_overview{Some(self.next_cache_poll)}
  else if self.cache_overview_visible(){Some(self.next_cache_overview.max(self.next_cache_poll))}
  else{None}
 }

 fn poll_update(&mut self){
  if self.mode.benchmark()||self.disk_cleanup_locked()||self.quiet||self.dialog.as_ref().is_some_and(|d|d.is_open()){return;}
  if let Some(p)=self.update_ui.take_ready(){
   match self.settings.save(){
    Ok(())=>{self.save_debounce.complete(true);self.update_checker.set_enabled(self.settings.updates);self.finish_theme_ack();}
    Err(e)=>{self.save_debounce.complete(false);host::message(&format!("{}: {e}",self.tr("无法保存设置，更新未安装","Settings could not be saved; update not installed")));return;}
   }
   // Do not hand off an EXE replacement with a live or unresolved theme.
   let had_theme=theme_journal_pending(self.cursor.theme_recovery_state());
   if self.theme_ack_pending||(had_theme&&!self.restore_runtime_theme()){
    host::message(self.tr("指针恢复尚未确认，更新未安装。请先恢复系统指针。","Pointer recovery is not verified; update not installed. Restore system pointers first."));return;
   }
   match p.stage.launch(&p.asset.tag,p.asset.size,p.asset.sha256){
    Ok(())=>{self.quit=true;return},
    Err(e)=>{host::message(&format!("{}: {e}",self.tr("无法安装更新，原程序未替换","Update could not be installed; original retained")));if had_theme{let _=self.apply_pointer(false);}}
   }
  }
  if !self.inactive()&&!self.update_ui.busy(){
   if let Some(n)=self.update_checker.take_notice(){self.update_ui.start(self.host.control as usize,self.settings.english,Some(n),false);}
  }
 }
 fn check_update_manual(&mut self){
  if self.mode.benchmark(){return;}if self.disk_cleanup_locked(){self.manual_update_deferred=true;return;}self.manual_update_deferred=false;self.update_ui.start(self.host.control as usize,self.settings.english,None,true);
 }
 fn base_hz(&self)->u32{desktop_policy::effective_hz(self.settings.rate,self.display_hz,self.scheduler.high_resolution())}
 fn hz(&self)->u32{let base=self.base_hz();if self.settings.rate==RateMode::Auto{self.auto_pacer.cap(base)}else{base}}
 fn interval(&self)->f64{1./f64::from(self.hz())}
 fn reset_adaptive_timing(&mut self){let base=self.base_hz();self.auto_pacer.reset(base);self.frame_timing.clear();let hz=self.hz();self.pet.set_cap_hz(hz);}
 fn frame_timing_snapshot(&self)->Option<(f64,f64)>{
  if self.inactive()||self.sleeping{None}else{self.frame_timing.snapshot(host::now())}
 }
 fn refresh_rate(&mut self,force:bool){let key=self.pet.screen_key().filter(|&k|k!=0).unwrap_or_else(||host::cursor_pos().map(desktop_policy::monitor_at).unwrap_or(0));if !force&&key==self.rate_monitor{return;}
  let theme_monitor_changed=!force&&key!=0&&self.rate_monitor!=0&&key!=self.rate_monitor&&wants_cursor_theme(&self.settings,self.inactive());
  let old_hz=self.hz();let old_base=self.base_hz();let old_key=self.rate_monitor;self.rate_monitor=key;self.display_hz=desktop_policy::query_monitor_hz(key);
  let base=self.base_hz();if key!=old_key||base!=old_base{self.auto_pacer.reset(base);self.frame_timing.clear();}else{self.auto_pacer.sync_base(base);}
  let hz=self.hz();self.pet.set_cap_hz(hz);if hz!=old_hz&&!self.sleeping&&!self.inactive(){self.next=self.last+1./f64::from(hz);}
  if theme_monitor_changed{let _=self.apply_pointer(false);}
 }
 fn refresh_status(&mut self){if self.paused{self.tooltip(self.tr("已暂停","Paused"));}else if self.quiet{self.tooltip(self.tr("全屏/游戏静默","Fullscreen quiet"));}else{self.tooltip(self.tr("运行中","Active"));}self.refresh_dialog();}
 // Both inactive states suppress all pet interaction and native cursor replacement.
 fn suspend(&mut self,t:f64){self.fun_planner.reset();self.fun_screen=None;self.extras.clear_decorations();self.reset_adaptive_timing();self.input_context.reset();self.input_screen=None;self.measured_fps=None;self.input.set_paused(true);self.pet.drag(false,t);let _=host::listen(false);self.pet.cancel_bake();self.bake=BakeStatus::default();self.pet.hide();self.dot.hide();self.pet.stop();self.pet.reset();self.pet.clear();self.pet.release_render_resources();self.sleep_reclaim_at=None;self.scheduler.disarm();
  if theme_journal_pending(self.cursor.theme_recovery_state()){let _=self.restore_runtime_theme();}
  else if let Err(e)=self.cursor.restore(){self.quit=true;host::message(&format!("Could not restore the system pointer; exiting safely: {e}"));}
 }
 fn resume_active(&mut self,t:f64){if self.inactive(){return;}if let Err(e)=host::listen(true){self.paused=true;self.suspend(t);host::message(&e);return;}self.input.set_paused(false);self.input_context.reset();self.input_screen=None;self.pet.reset();self.reset_adaptive_timing();if self.settings.enhanced_interaction||self.settings.contextual_drag{self.input_swapped=primary_swap();self.input_double_seconds=double_click_seconds();}self.refresh_rate(true);let hz=self.hz();self.pet.set_cap_hz(hz);self.last=t-self.interval();self.next=t;self.next_probe=t;self.next_bake_poll=t;self.last_tip=t;self.frames=0;self.worst=0.;self.dirty=true;self.sleeping=false;self.sleep_reclaim_at=None;self.refresh_audio(false);self.apply_pointer(false);self.poll_update();}
 fn update_auto_quiet(&mut self,t:f64,force:bool){if self.mode.benchmark(){return;}if !self.quiet&&(self.paused||!self.settings.auto_quiet){return;}if !force&&t-self.last_quiet_check<QUIET_POLL{return;}self.last_quiet_check=t;let fg=desktop_policy::observe_foreground();if let Some(on)=desktop_policy::quiet_transition(self.quiet,self.paused,self.settings.auto_quiet,fg){self.quiet=on;if on{self.suspend(t);}else if !self.paused{self.resume_active(t);}self.refresh_status();}}
 // Preserve the established fail-closed behavior when turning updates on:
 // no network check until the setting has been durably committed.
 fn persist_settings(&mut self,old_updates:bool){
  self.save_debounce.take();
  if self.mode.benchmark(){return;}
  match self.settings.save(){
   Ok(())=>{self.save_debounce.complete(true);self.update_checker.set_enabled(self.settings.updates);self.finish_theme_ack();}
   Err(e)=>{
    self.save_debounce.complete(false);
    if !old_updates&&self.settings.updates{self.settings.updates=false;self.update_checker.set_enabled(false);}
    // A live setting may still be effective. A modern dialog exposes a persistent
    // unsaved warning and explicit retry, rather than blocking each slider event.
    if !self.dialog.as_ref().is_some_and(|d|d.is_open()&&d.is_modern()){
     host::message(&format!("{}: {e}",self.tr("部分设置仅在本次运行生效，保存失败。请打开设置重试。","Some settings are active for this session only. Open Settings to retry saving.")));
    }
   }
  }
  if let Some(d)=self.dialog.as_mut(){d.ack_save(self.save_debounce.failed);}
  self.sync_theme_status();
 }
 fn flush_pending_settings(&mut self){
  if self.save_debounce.take(){let old_updates=self.settings.updates;self.persist_settings(old_updates);}
 }
 fn apply_live(&mut self,a:SettingAction)->bool{
  let old=self.settings;let mut new=old;
  if !a.apply(&mut new){return true;}
  let result=match a{
   SettingAction::Opacity(_)=>self.pet.set_opacity_live(new.opacity),
   SettingAction::Pointer(_)=>Ok(()), // pointer replacement belongs to this App, not the rig
   _=>self.pet.config(&new),
  };
  if let Err(e)=result{
   if !matches!(a,SettingAction::Opacity(_)|SettingAction::Pointer(_)){let _=self.pet.config(&old);}
   host::message(&e);return false;
  }
  self.settings=new;
  if matches!(a,SettingAction::Pointer(_)){
   self.input_context.reset();
   let theme_related=old.cursor_theme||self.theme_ack_pending||theme_journal_pending(self.cursor.theme_recovery_state());
   let applied=self.apply_pointer(false);
   if theme_related&&!applied{
    // A fully rolled-back theme failure does not prevent an explicit
    // switch to ordinary System. An unresolved backup never authorizes
    // publishing another pointer mode as if the change succeeded.
    let system_ok=new.pointer==PointerMode::System&&!theme_journal_pending(self.cursor.theme_recovery_state())&&self.cursor.restore().is_ok();
    if !system_ok{
     self.settings=old;self.dirty=true;
     if !theme_journal_pending(self.cursor.theme_recovery_state())&&old.pointer!=PointerMode::System{
      let _=self.apply_pointer(false);
      // Retain the prior committed selection even if reverting a failed
      // native attempt also failed; actual theme status explains the gap.
      self.settings=old;
     }
     self.report_theme_failure();return false;
    }
    self.theme_blocked=true;self.report_theme_failure();
   }
  }
  if matches!(a,SettingAction::Coat(_)|SettingAction::Size(_)){
   self.fun_planner.reset();self.fun_screen=None;
   self.extras.clear_decorations();
    if self.settings.enhanced_interaction||self.settings.contextual_drag{self.cancel_enhanced_input(host::now());self.input_screen=None;}else{self.input_context.reset();}
   if self.inactive(){self.pet.cancel_bake();}
   self.bake=BakeStatus::default();self.next_bake_poll=host::now();self.reset_adaptive_timing();
  }
  self.dirty=true;
  if matches!(a,SettingAction::Opacity(_)){self.save_debounce.defer(host::now());}
  else{self.persist_settings(old.updates);}
  // Report actual state to the UI, including the recovery-to-System cursor path.
  self.settings==new
 }
 fn apply_settings(&mut self,new:Settings){
  // Both the legacy dialog and tray cache shortcut arrive here, so the App
  // gates every path (including queued Apply requests), not just UI buttons.
  if self.disk_cleanup_locked()&&new.cache_mode()!=0{
   host::message(self.tr("正在清理缓存，暂不能启用磁盘缓存。请等待清理完成。","Cache cleanup is running. Wait for completion before enabling disk caching."));
   self.refresh_status();return
  }
  let old=self.settings;if old==new{if self.save_debounce.failed{self.persist_settings(old.updates);}else{self.flush_pending_settings();}return;}let old_hz=self.hz();self.settings=new;if let Err(e)=self.pet.config(&self.settings){self.settings=old;let _=self.pet.config(&old);host::message(&e);self.refresh_status();return}let native_errors=self.extras.reconcile(&mut self.settings,&[self.host.cat,self.host.yarn]);if !native_errors.is_empty(){let _=self.pet.config(&self.settings);host::message(&format!("{}\n{}",self.tr("部分新增功能未能应用，实际状态已返回。","Some optional features could not be applied; actual state is shown."),native_errors.join("\n")));}
  if old.fun_actions!=self.settings.fun_actions||old.coat!=self.settings.coat||old.size!=self.settings.size{self.fun_planner.reset();self.fun_screen=None;}
  if !self.settings.cat_wand&&!self.settings.pawprints{self.extras.clear_decorations();}
  if !self.settings.sounds{self.pet.stop()}
  if self.inactive(){self.pet.cancel_bake();self.bake=BakeStatus::default();}if old.cache_mode()!=self.settings.cache_mode(){self.bake=BakeStatus::default();self.next_bake_poll=host::now();}if old.rate!=self.settings.rate||old.cache_mode()!=self.settings.cache_mode(){self.reset_adaptive_timing();}let hz=self.hz();self.pet.set_cap_hz(hz);if hz!=old_hz&&!self.sleeping&&!self.inactive(){self.next=self.last+1./f64::from(hz);}if !self.settings.updates{self.update_checker.set_enabled(false);self.update_ui.cancel_auto();}let now=host::now();if old.advanced_text_avoidance!=self.settings.advanced_text_avoidance||old.contextual_drag!=self.settings.contextual_drag{self.input_context.reset();}if old.enhanced_interaction!=self.settings.enhanced_interaction||old.contextual_drag!=self.settings.contextual_drag{self.input.set_enhanced(self.settings.enhanced_interaction);self.input.reset();self.input_context.reset();self.pet.drag(false,now);self.pet.set_orbit_blocked(false,now);self.input_screen=None;if self.settings.enhanced_interaction||self.settings.contextual_drag{self.input_swapped=primary_swap();self.input_double_seconds=double_click_seconds();}}if !self.settings.auto_quiet&&self.quiet{self.quiet=false;if !self.paused{self.resume_active(now);}}else if self.settings.auto_quiet&&!old.auto_quiet{self.update_auto_quiet(now,true);}self.apply_pointer(false);self.persist_settings(old.updates);self.dirty=true;self.refresh_status();}
 fn pause(&mut self){if self.mode.benchmark(){return;}let t=host::now();self.paused=!self.paused;if self.paused{self.suspend(t);}else if !self.quiet{self.update_auto_quiet(t,true);if !self.quiet{self.resume_active(t);}}self.refresh_status();}
 // Enhanced input state owns no OS capture. The real physical button and DPI
 // are sampled only when needed, and any stale hold is cancelled across
 // monitor, system button-policy, pause or pet identity transitions.
 fn apply_pointer_for_drag_change(&mut self){
  // Do not touch the native theme, its durable journal or its guard for
  // input-only changes. An unresolved/suspended theme is not retried by
  // dragging; the existing explicit recovery/desktop paths own that state.
  if drag_needs_pointer_reapply(&self.settings,self.inactive()){let _=self.apply_pointer(false);}
 }
 fn cancel_enhanced_input(&mut self,t:f64){self.input_context.reset();self.input.reset();self.pet.drag(false,t);self.pet.cancel_orbit(t);self.pet.set_orbit_blocked(false,t);self.apply_pointer_for_drag_change();self.dirty=true;}
 fn refresh_button_policy(&mut self,t:f64){if !self.settings.enhanced_interaction&&!self.settings.contextual_drag{return}let swap=primary_swap();if swap!=self.input_swapped{self.input_swapped=swap;self.cancel_enhanced_input(t);}self.input_double_seconds=double_click_seconds();}
 fn input_dpi(&mut self,p:(i32,i32),t:f64)->f64{
  // Monitor geometry is cached until the cursor actually crosses a boundary
  // or WM_DISPLAYCHANGE/resume invalidates it. Avoid querying DPI per packet.
  if self.input_screen.is_none_or(|q|p.0<q.left||p.0>=q.right||p.1<q.top||p.1>=q.bottom){let sc=crate::pet::screen(p);if self.input_screen.is_some_and(|q|q!=sc){if self.settings.enhanced_interaction||self.settings.contextual_drag{self.cancel_enhanced_input(t);}else{self.input_context.reset();}}self.input_screen=Some(sc);}
  self.input_screen.map_or(1.,|q|q.dpi)
 }
 fn context_options(&self)->ContextOptions{
  let dpi=self.input_screen.map_or(self.pet.state().dpi,|s|s.dpi);
  ContextOptions{advanced_text:self.settings.advanced_text_avoidance,contextual_drag:self.settings.contextual_drag,
   theme_active:wants_cursor_theme(&self.settings,self.inactive())||theme_journal_pending(self.cursor.theme_recovery_state()),dpi:if dpi.is_finite()&&dpi>0.{(dpi*96.).round().clamp(48.,768.)as u32}else{96}}
 }
 fn context_press_edge(&mut self,was_held:bool,p:(i32,i32),t:f64){
  if !self.settings.contextual_drag{return}
  if !was_held&&self.input.held{let options=self.context_options();self.input_context.begin(t,p,options);}
  else if !self.input.held&&was_held{self.input_context.finish();}
 }
 fn raw_input(&mut self,e:InputEvent,p:(i32,i32),t:f64){
  if self.settings.fun_actions&&e!=InputEvent::Move{self.fun_planner.reset();self.pet.cancel_fun_action();}
  let context_buttons=self.settings.enhanced_interaction||self.settings.contextual_drag;
  if context_buttons&&e.is_left_or_right_button(){self.refresh_button_policy(t);}
  let dpi=if context_buttons||self.settings.advanced_text_avoidance{self.input_dpi(p,t)}else{1.};
  let held=self.input.held;
  let f=if self.settings.enhanced_interaction{
   if e!=InputEvent::Move{self.pet.cancel_orbit(t);}
   self.input.apply_with_context_buttons(e,t,p,dpi,self.input_double_seconds,self.input_swapped)
  }else if self.settings.contextual_drag{
   self.input.apply_contextual_legacy_buttons(e,t,p,self.input_swapped)
  }else{self.input.apply(e,t,p)};
  self.context_press_edge(held,p,t);self.effects(f,t);
 }
 fn poll_input(&mut self,p:(i32,i32),t:f64,probe:bool){
  if self.settings.advanced_text_avoidance&&!self.settings.enhanced_interaction&&!self.settings.contextual_drag{let _=self.input_dpi(p,t);}
  let held=self.input.held;
  let f=if self.settings.enhanced_interaction{let dpi=self.input_dpi(p,t);let key=if self.input_swapped{2}else{1};self.input.sample_with_context_button_check(p,t,dpi,||(unsafe{host::GetAsyncKeyState(key)})<0)}
   else if self.settings.contextual_drag{let _=self.input_dpi(p,t);let key=if self.input_swapped{2}else{1};self.input.sample_with_button_check(p,||(unsafe{host::GetAsyncKeyState(key)})<0)}
   else if probe{self.input.sample(p,None)}else{self.input.sample_with_button_check(p,||(unsafe{host::GetAsyncKeyState(1)})<0)};
  self.context_press_edge(held,p,t);self.effects(f,t);
 }
 fn effects(&mut self,e:InputEffects,t:f64){self.dirty|=e.dirty;for a in e.actions{match a{InputAction::PawLeft=>self.pet.play(8,t),InputAction::PawRight=>self.pet.play(9,t),InputAction::PawBoth|InputAction::DoubleTap=>self.pet.play(10,t),InputAction::Roll=>self.pet.play(15,t),InputAction::DragStart=>{self.pet.drag(true,t);if self.settings.contextual_drag&&self.input_context.drag_context()!=DragContext::Ball{self.pet.set_contextual_drag(true);}self.apply_pointer_for_drag_change();},InputAction::Drop=>{self.input_context.finish();self.pet.drag(false,t);self.apply_pointer_for_drag_change();}}}if self.settings.enhanced_interaction{self.pet.set_orbit_blocked(self.input.held||self.input.dragging,t);}}
 /// Existing render/maintenance wake only. No extra timer or polling worker.
 /// A delayed, confirmed non-ball signal upgrades a live grip once, without
 /// touching the native cursor theme, input capture or the operation's hotspot.
 fn observe_input_context(&mut self,t:f64,present:bool,p:Option<(i32,i32)>)->Result<(),String>{
  if !self.settings.advanced_text_avoidance&&!self.settings.contextual_drag{
   return if self.settings.enhanced_interaction{self.pet.observe_text(t,present)}else{Ok(())};
  }
  let Some(p)=p else{self.input_context.reset();return if self.settings.advanced_text_avoidance{
   self.pet.observe_text_context(t,present,crate::text_fade::CursorTextRole::Unavailable)
  }else if self.settings.enhanced_interaction{self.pet.observe_text(t,present)}else{Ok(())};};
  // The pointer's monitor may lead the pet across a mixed-DPI boundary.
  // Cache against the actual pointer monitor, not the animation's source.
  if self.settings.advanced_text_avoidance{let _=self.input_dpi(p,t);}
  let options=self.context_options();
  let bounds=if options.advanced_text{self.pet.visible_context_bounds()}else{None};
  let before=self.input_context.drag_context();
  let observation=self.input_context.poll(t,p,self.input.held,options,bounds);
  if options.contextual_drag&&self.input.dragging&&before==DragContext::Ball&&observation.drag!=DragContext::Ball{self.pet.set_contextual_drag(true);}
  if options.advanced_text{self.pet.observe_text_context(t,present,observation.text_role())}
  else if self.settings.enhanced_interaction{self.pet.observe_text(t,present)}else{Ok(())}
 }
 /// Active-render-only optional planner. No new polling thread/timer; the
 /// cursor coordinate used for real click safety is never changed. Only a
 /// genuine outer monitor side may host the wall action.
 fn prepare_fun(&mut self,p:(i32,i32),t:f64){
  if self.mode.benchmark()||(!self.settings.fun_actions&&!self.settings.cat_wand){return}
  let blocked=self.input.held||self.input.dragging||self.theme_session_locked||self.theme_desktop_wait||self.inactive();
  if blocked{self.fun_planner.reset();self.pet.cancel_fun_action();self.pet.set_lure_target(None);return}
  let dpi=self.pet.state().dpi;
  let lure=if self.settings.cat_wand&&self.settings.pointer==PointerMode::System&&!self.settings.cursor_theme&&!theme_journal_pending(self.cursor.theme_recovery_state()){self.extras.lure_target(p,dpi)}else{None};
  self.pet.set_lure_target(lure);
  if !self.settings.fun_actions||!crate::fun_pose::supported(self.settings.coat){return}
  if self.fun_screen.is_none_or(|s|p.0<s.left||p.0>=s.right||p.1<s.top||p.1>=s.bottom){
   let next=crate::pet::screen(p);if self.fun_screen.is_some_and(|s|s.key!=next.key){self.fun_planner.reset();self.pet.cancel_fun_action();}
   self.fun_screen=Some(next);
  }
  let Some(sc)=self.fun_screen else{return};let Some(anchor)=self.pet.world_anchor()else{return};
  let edge=(f64::from(p.0)-f64::from(sc.left)).min(f64::from(sc.right)-1.-f64::from(p.0));
  if let Some(action)=self.fun_planner.propose(t,p,(anchor.0.round()as i32,anchor.1.round()as i32),sc.dpi,edge,false){
   self.fun_planner.consumed(action,t);
   // Probe standard cursor role only on a rare proposed action, not every frame.
   if !self.pet.fun_text_safe(){return}
   if action==crate::fun_pose::Action::WallScratch{
    if let Some(side)=crate::pet::outer_wall_side(p,sc){let _=self.pet.request_wall_action_at(t,p,side);}
   }else{let _=self.pet.request_fun_action_at(action,t,p);}
  }
 }
 fn repair_overlay(&mut self){
  if self.inactive(){return;}self.host.repair();if self.total==0{return}
  let cat_missing=!host::is_visible(self.host.cat);
  let dot_missing=self.settings.pointer==PointerMode::SystemDot&&!self.input.dragging&&!theme_journal_pending(self.cursor.theme_recovery_state())&&!host::is_visible(self.host.dot);
  if cat_missing{self.pet.reset();self.dirty=true;}if dot_missing{self.dot.hide();self.dirty=true;}
 }
 // Repair only failed registrations (not routine audio/volume polling).
 // A real device change or wake also rebuilds a possibly invalidated mixer.
 fn refresh_audio(&mut self,rebind:bool){
  if self.mode.benchmark(){return}
  if let Some(v)=self.volume.as_mut(){if rebind{v.reattach()}else{v.maintain()}}else{self.volume=Volume::new(self.host.control);}
  if rebind{self.pet.reset_audio_device();}
  self.pet.set_audible(self.volume.as_ref().map_or(false,|v|v.audible()));
  self.pet.trim_audio();
 }
 fn event(&mut self,e:Event){match e{
   Event::Quit=>self.quit=true,Event::Pause=>self.pause(),Event::HotkeyPause=>{if self.settings.pause_hotkey&&self.extras.pause_hotkey_registered(){self.pause();}},Event::Menu=>self.menu(),Event::Input(e,p,t)=>{if !self.inactive(){self.raw_input(e,p,t)}},
   Event::ThemeSession{locked,resume_follows}=>{self.input_context.reset();if locked{self.fun_planner.reset();self.fun_screen=None;self.pet.cancel_fun_action();self.extras.clear_decorations();self.pet.set_lure_target(None);}self.theme_session_event(locked,resume_follows)},
   Event::ThemeSchemeChanged=>{self.input_context.reset();self.theme_scheme_changed()},
   Event::Repair=>{self.update_auto_quiet(host::now(),true);self.repair_overlay();self.check_theme_desktop()},Event::Resume|Event::Display=>{self.fun_planner.reset();self.fun_screen=None;self.extras.clear_decorations();if matches!(e,Event::Resume){self.refresh_audio(true);}self.pet.reset();self.input.reset();self.input_context.reset();self.input_screen=None;self.pet.drag(false,host::now());self.pet.set_orbit_blocked(false,host::now());self.reset_adaptive_timing();self.refresh_rate(true);self.update_auto_quiet(host::now(),true);self.dirty=true;self.dot.hide();if !self.inactive(){self.apply_pointer(true);self.host.repair()}},
   Event::TrayRestart=>{self.host.restore_tray();self.refresh_status();self.dirty=true},Event::Volume(up,g)=>{if !self.inactive()&&self.volume.as_ref().is_some_and(|v|v.accepts(g)){let audible=self.volume.as_ref().map_or(false,|v|v.audible());self.pet.volume(up,audible,host::now());self.dirty=true}},Event::Mute(g)=>{if self.volume.as_ref().is_some_and(|v|v.accepts(g)){self.pet.stop();self.pet.set_audible(self.volume.as_ref().map_or(false,|v|v.audible()));}},Event::Device=>self.refresh_audio(true),Event::Bake=>{if !self.inactive(){self.poll_bake()}},
   Event::Update=>self.poll_update(),
   Event::Settings(w,l)=>{
    if w==modern_settings::THEME_REQUEST{if let Some((op,serial))=modern_settings::decode_theme_request(l){self.handle_theme_request(op,serial);}return;}
    if w==modern_settings::CLEAR_CACHE_REQUEST{if let Some(serial)=modern_settings::decode_disk_cleanup_request(l){self.handle_disk_cleanup_request(serial);}return;}
    if w==modern_settings::PREVIEW_SOUND{
     if (0..COAT_COUNT as isize).contains(&l)&&!self.inactive()&&!self.mode.benchmark(){self.refresh_audio(false);self.pet.preview_sound(l as u8,host::now());}return;
    }
    if w==modern_settings::LIVE_MODERN{
     if let Some((action,value,serial))=modern_settings::decode_live(l){
      if let Some(a)=SettingAction::decode(WPARAM(action),LPARAM(value)).filter(|a|appearance_action(*a)){
       let success=self.apply_live(a);
       if let Some(d)=self.dialog.as_mut(){d.ack_live(serial,action,&self.settings,success);}
       // Avoid full UI sync/tray work for every slider step.
       if !matches!(a,SettingAction::Opacity(_)){self.refresh_status();}
      }
     }return;
    }
    if w==modern_settings::RETRY_SAVE&&l==0{if self.save_debounce.failed||self.save_debounce.deadline.is_some(){self.persist_settings(self.settings.updates);}else if let Some(d)=self.dialog.as_mut(){d.ack_save(false);}return;}
     if w==modern_settings::APPLY_MODERN{
     if let Some(draft)=modern_settings::decode_apply(l){
      self.apply_settings(self.settings.with_preferences_from(draft));
      if let Some(d)=self.dialog.as_mut(){d.ack_preferences(&self.settings);}
     }return;
    }
    if let Some(a)=SettingAction::decode(WPARAM(w),LPARAM(l)){
     match a{
      SettingAction::Pause=>self.pause(),
      SettingAction::Startup(on)=>{if let Err(e)=crate::installation::set_startup(on,self.dialog.as_ref().map(|d|d.hwnd()).unwrap_or(HWND(self.host.control)),self.settings.english){host::message(&e)}if let Some(d)=self.dialog.as_mut(){d.ack_startup(startup_state());}self.refresh_dialog()},
      SettingAction::Closed(hwnd)=>{if self.dialog.as_ref().map(|d|d.hwnd())==Some(hwnd){self.flush_pending_settings();self.dialog=None;self.poll_update();}},
      _ if appearance_action(a)=>{self.apply_live(a);self.refresh_status();},
      _=>{let mut new=self.settings;if a.apply(&mut new){self.apply_settings(new)}}
     }
    }
   },
 }}
 fn menu(&mut self){
  let items=tray_items(&self.settings,self.paused,startup_state());
  match self.host.show_menu(&items){
   Some(1)=>self.open_dialog(),Some(2)=>self.pause(),
   Some(6)=>{if let Err(e)=crate::installation::set_startup(!startup_state(),HWND(self.host.control),self.settings.english){host::message(&e)}self.refresh_dialog()},
   Some(54)=>self.check_update_manual(),Some(8)=>self.quit=true,
   Some(id @44..=45)=>{let mut s=self.settings;if id==44{s.auto_quiet=!s.auto_quiet}else{s.set_cache_mode(if s.baked{0}else{1})}self.apply_settings(s)},
   _=>{}
  }
 }
 fn poll_bake(&mut self){let before=self.bake;self.bake=self.pet.poll_bake();let error=if self.settings.cache_mode()!=0{self.pet.bake_error()}else{None};let error_changed=error!=self.last_bake_error;self.last_bake_error=error;if before.state!=self.bake.state||before.done!=self.bake.done||error_changed{if self.bake.state==2{self.dirty=true}if !self.mode.benchmark(){self.refresh_dialog()}}}
 fn benchmark_position(&mut self,t:f64)->(i32,i32){let u=t-self.start;if self.mode==Mode::Idle{return (if u>=18.{760}else{700},600)}if self.mode==Mode::Sleep{return (if self.sleep_probe.wake_trigger.is_some(){760}else{700},600)}let drag=(3.0..6.0).contains(&u);if drag!=self.bench_drag{self.bench_drag=drag;self.pet.drag(drag,t);}if u>=8.&&!self.bench_rolled{self.bench_rolled=true;self.pet.play(15,t)}((700.+350.*(u*4.).sin()) as i32,(600.+210.*(u*6.).sin()) as i32)}
 fn benchmark_finish(&self,t:f64)->Result<(),String>{let mut f=std::fs::File::create("benchmark.txt").map_err(|e|e.to_string())?;let mut intervals=self.intervals.clone();intervals.sort_by(|a,b|a.total_cmp(b));let pct=|q:f64|if intervals.is_empty(){0.}else{intervals[((intervals.len()-1)as f64*q).round()as usize]*1000.};writeln!(f,"seconds {:.4} frames {} fps {:.4} minimum_interval_ms {:.4}\np95_ms {:.4} p99_ms {:.4}\nmax_interval_ms {:.4}\nsleep_frames {}\nrest_observed {}\nbaked_state {} (0 off, 1 baking, 2 ready, 3 failed)\nrate_mode {}\ndisplay_hz {}\ncap_hz {}\nhigh_res_timer {}",t-self.start,self.total,self.total as f64/(t-self.start),self.shortest*1000.,pct(0.95),pct(0.99),pct(1.0),self.sleep_frames,self.rest_observed,self.bake.state,self.settings.rate.key(),self.display_hz,self.hz(),self.scheduler.high_resolution()).map_err(|e|e.to_string())?;writeln!(f,"asset_init_ms {:.4}",self.asset_init_ms).map_err(|e|e.to_string())?;
  let present=self.pet.diagnostic_present();let (down,up)=self.auto_pacer.adjustments();
  writeln!(f,"base_cap_hz {}\nauto_cap_down {}\nauto_cap_up {}\npresent_full {}\npresent_position_only {}\npresent_unchanged {}\npresent_move_fallback {}",self.base_hz(),down,up,present.full,present.moved,present.unchanged,present.move_fallback).map_err(|e|e.to_string())?;
  if let Some((p95,worst))=self.frame_timing_snapshot(){writeln!(f,"active_window_p95_ms {:.4}\nactive_window_worst_ms {:.4}",p95,worst).map_err(|e|e.to_string())?;}
  if self.total==0||self.total as f64/(t-self.start)>f64::from(self.base_hz())+1.||self.mode==Mode::Idle&&(!self.rest_observed||self.pet.state().x!=760){return Err("benchmark invariants failed".into())}if self.mode==Mode::Sleep{let p=&self.sleep_probe;
  writeln!(f,"sleep_observed {}\nsleep_first_s {:.6}\nwake_first_ms {:.6}\nwake_max_interval_ms {:.6}\ndeep_samples {}\ndeep_cache_max_bytes {}\ndeep_cache_max_entries {}",p.sleep_first.is_some(),p.sleep_first.unwrap_or(-1.),p.wake_first_ms.unwrap_or(-1.),p.wake_max_ms,p.deep_samples,p.deep_cache_max_bytes,p.deep_cache_max_entries).map_err(|e|e.to_string())?;
  if p.sleep_first.is_none()||p.wake_first_ms.is_none()||p.deep_samples==0||self.pet.state().x!=760||self.pet.deep_sleep(){return Err("sleep benchmark did not observe deep sleep and wake".into())}
 }Ok(())}
 fn run(&mut self,mut update_health:Option<&str>)->Result<(),String>{
  loop{
   let dialog=self.dialog.as_ref().filter(|d|d.is_open()).map(|d|d.hwnd());if drain_messages(64,dialog){self.quit=true;}self.update_auto_quiet(host::now(),false);for e in host::events(){self.event(e)}if self.quit{break}
   let t=host::now();if self.save_debounce.due(t){self.flush_pending_settings();}self.service_cache_tasks(t);if t-self.last_ui_status>=1.{self.last_ui_status=t;let fps=if self.inactive()||self.sleeping{None}else{self.measured_fps};let elapsed=t-self.start;if self.dialog.is_some(){let timing=self.frame_timing_snapshot();let disk=self.pet.disk_cache_stats();if let Some(d)=self.dialog.as_mut(){d.set_status(fps,elapsed,self.quiet);d.set_frame_timing(timing);d.set_disk_cache_status(disk.mode,disk.index_ready,disk.frames,disk.bytes,disk.pending);d.set_cache_ui(&self.cache_ui);}}}if self.mode.benchmark()&&t-self.start>=(match self.mode{Mode::Idle=>20.,Mode::Sleep=>65.,_=>10.}){return self.benchmark_finish(t)}
   if !self.inactive()&&(t>=self.next_bake_poll||self.pet.bake_delay_remaining().is_some_and(|d|d.is_zero())){self.next_bake_poll=t+0.25;self.poll_bake()}
   if !self.mode.benchmark()&&!self.cursor.alive(){let _=self.cursor.restore();return Err("cursor recovery stopped; application exits safely".into())}
   if !self.inactive(){
    let maintenance_text=t-self.last_repair>=2.;if maintenance_text{self.repair_overlay();self.refresh_rate(true);self.refresh_audio(false);if self.settings.enhanced_interaction||self.settings.contextual_drag{self.refresh_button_policy(t);}self.check_theme_desktop();self.last_repair=t;}
     if self.settings.enhanced_interaction&&self.input.hold_deadline().is_some_and(|d|t>=d){if let Some(p)=host::cursor_pos(){self.poll_input(p,t,false);}else{self.cancel_enhanced_input(t);}}
    if self.sleeping&&self.sleep_reclaim_at.is_some_and(|deadline|t>=deadline){self.pet.release_render_resources();self.sleep_reclaim_at=Some(f64::INFINITY);}
    if self.sleeping&&t>=self.next_probe{self.next_probe=t+1.;if self.mode==Mode::Idle {if t-self.start>=18.{self.dirty=true}}else if !self.mode.benchmark(){if let Some(p)=host::cursor_pos(){if self.input.cursor_changed(p){self.poll_input(p,t,true);}}}}
    if self.mode==Mode::Sleep&&self.sleep_probe.wake_trigger.is_none()&&t-self.start>=60.{self.sleep_probe.wake_trigger=Some(host::now());self.dirty=true;}
    if self.dirty{if self.sleeping{self.reset_adaptive_timing();self.frames=0;self.last_tip=t;self.worst=0.;self.sleeping=false;}self.next=self.next.min(self.last+self.interval());self.dirty=false;}
    let render_now=!self.sleeping&&t>=self.next;
     // A stationary text-role change or fade deadline reuses the retained
     // layered DIB. A regular frame uses the same newly sampled factor once.
     if (self.settings.enhanced_interaction||self.settings.advanced_text_avoidance)&&!render_now&&(maintenance_text||self.pet.next_fade_deadline().is_some_and(|d|t>=d)){
      // Do not submit a second ULW just before the scheduled frame. A nearly
      // due render samples the fresh cursor role and composes it once.
      if self.sleeping||self.next>t+0.008{if self.settings.advanced_text_avoidance||self.settings.contextual_drag{self.observe_input_context(t,true,host::cursor_pos())?;}else{self.pet.observe_text(t,true)?;}}
     }
     if render_now{
     let p=if self.mode.benchmark(){self.benchmark_position(t)}else{host::cursor_pos().unwrap_or_else(||{let p=self.pet.state();(p.x,p.y)})};
     if !self.mode.benchmark(){self.poll_input(p,t,false);if self.settings.advanced_text_avoidance||self.settings.contextual_drag{self.observe_input_context(t,false,Some(p))?;}else if self.settings.enhanced_interaction{self.pet.observe_text(t,false)?;}}
     self.pet.set_audible(self.volume.as_ref().map_or(false,|v|v.audible()));let dt=(t-self.last).clamp(0.001,0.1);let slot=self.next;
     let render_interval=self.interval();let render_base=self.base_hz();let render_monitor=self.rate_monitor;let auto=self.settings.rate==RateMode::Auto;
     if self.mode==Mode::Idle&&(9.0..18.0).contains(&(t-self.start)){self.sleep_frames+=1;self.rest_observed|=self.pet.rest_observed();}
     // Measure actual native work only, never the time spent waiting for the
     // render slot, running unrelated maintenance, or draining UI messages.
     let render_started=host::now();
     if self.settings.cat_wand||(self.settings.fun_actions&&crate::fun_pose::supported(self.settings.coat)){self.prepare_fun(p,t);}
     let period=self.pet.render(p,t,dt)?;
     let mut render_cost=if auto{host::now()-render_started}else{0.};
     if !self.mode.benchmark()&&(self.settings.cat_wand||self.settings.pawprints||self.extras.decorations_active()){
      let blocked=period==0.||self.input.held||self.input.dragging||theme_journal_pending(self.cursor.theme_recovery_state())||self.theme_session_locked;
      let deco_start=host::now();
      let errors=self.extras.tick_decorations(&self.host,&self.settings,p,t,dt,self.pet.state().dpi,blocked,self.pet.fun_frame());
      if auto{render_cost+=host::now()-deco_start;}
      if !errors.is_empty(){for(i,_)in &errors{self.settings.set_fun_option(*i,false);}let _=self.pet.config(&self.settings);self.persist_settings(self.settings.updates);self.refresh_dialog();host::message(&errors.into_iter().map(|(_,e)|e).collect::<Vec<_>>().join("\n"));}
     }
     if self.settings.baked&&self.bake.state==0{self.poll_bake();}if self.mode==Mode::Sleep{self.sleep_probe.frame(host::now(),self.start,self.pet.deep_sleep(),self.pet.diagnostic_cache());}self.refresh_rate(false);
     if !self.mode.benchmark()&&self.settings.pointer==PointerMode::SystemDot&&!self.input.dragging&&!theme_journal_pending(self.cursor.theme_recovery_state()){self.dot.show(p)?}else{self.dot.hide()}
     if self.total>0{let gap=t-self.last;self.shortest=self.shortest.min(gap);self.worst=self.worst.max(gap);if self.mode.benchmark(){self.intervals.push(gap)}}
     // Intentional slower rest/sleep cadence is not evidence of overload.
     // The pose/formulas and raw frames themselves have not changed.
     let active_period=period>0.&&period<=render_interval+1e-9;
     self.frame_timing.note(render_started,active_period);
     let now_after=host::now();let mut deadline_period=period;
     if auto&&render_base==self.base_hz()&&render_monitor==self.rate_monitor{
      let old=self.hz();
      let missed=slot+render_interval<=now_after+0.0005;
      let hz=self.auto_pacer.observe(render_base,render_cost,missed,active_period);
      if hz!=old{self.pet.set_cap_hz(hz);if active_period{deadline_period=1./f64::from(hz);}}
     }
     self.total+=1;self.frames+=1;self.last=t;self.next=desktop_policy::advance_deadline(slot,self.interval(),deadline_period,now_after);self.dirty=false;
     if period==0.{self.measured_fps=None;self.sleeping=true;let reloaded=self.pet.settle_static_sleep();
       // Keep the original 30s reclaim under tiny moves. If size/monitor
       // changes actually recreate a native frame after reclamation,
       // arm a new deadline, without renewing it on subsequent jitter.
       self.sleep_reclaim_at=desktop_policy::settled_reclaim_deadline(self.sleep_reclaim_at,t,reloaded);
       self.next_probe=t+1.;self.scheduler.disarm();if !self.mode.benchmark(){self.tooltip(self.tr("熟睡中","Sleeping"));}}
     else {self.sleep_reclaim_at=None;}
     if period!=0.&&!self.mode.benchmark()&&t-self.last_tip>=2.{self.measured_fps=Some(self.frames as f64/(t-self.last_tip));let tip=if self.bake.state==1{self.hint()}else{format!("{:.1} FPS · {:.0}ms",self.frames as f64/(t-self.last_tip),self.worst*1000.)};self.tooltip(&tip);self.frames=0;self.worst=0.;self.last_tip=t;}
    }
   }
   // Acknowledge a replacement only after the initialized UI has survived
   // a pump/first rendered frame (or valid fullscreen-quiet startup).
   if self.total>0||self.inactive(){if let Some(nonce)=update_health.take(){crate::update_install::signal_health(nonce);}}
    let now=host::now();let extra=self.cursor.guard_handle();let active=!self.inactive();
    let render_deadline=(active&&!self.sleeping).then_some(self.next);
     let enhanced=active&&self.settings.enhanced_interaction;
     let text_active=active&&(self.settings.enhanced_interaction||self.settings.advanced_text_avoidance);
     let fade_deadline=if text_active{fade_maintenance_deadline(render_deadline,self.pet.next_fade_deadline())}else{None};
    let bake_wait=if active{self.pet.bake_delay_remaining()}else{None};
    let deferred=cap_timeout(self.save_debounce.cap_wait(now,None),bake_wait).map(|d|now+d.as_secs_f64());
    // A multi-second static rest can delay neither the fullscreen fallback
    // nor bake handoff/repair. These wakes do not request a rendered frame.
    let maintenance=[
     (!self.mode.benchmark()&&(self.quiet||(!self.paused&&self.settings.auto_quiet))).then_some(self.last_quiet_check+QUIET_POLL),
     (active&&self.settings.baked&&self.bake.state<=1).then_some(self.next_bake_poll),
     active.then_some(self.last_repair+2.),
     (active&&self.sleeping).then_some(self.next_probe),
     if active&&self.sleeping{self.sleep_reclaim_at}else{None},
     self.dialog.as_ref().filter(|d|d.is_open()).map(|_|self.last_ui_status+1.),
     self.cache_task_deadline(),
     (self.mode==Mode::Sleep&&self.sleep_probe.wake_trigger.is_none()).then_some(self.start+60.),
     deferred,
      if enhanced{self.input.hold_deadline()}else{None},
      fade_deadline,
    ];
    // The original eight maintenance entries alone determine classic
    // scheduling. Enhanced-only deadlines cannot alter default wake order.
    let relevant=if enhanced||text_active{&maintenance[..]}else{&maintenance[..maintenance.len()-2]};
    let (render_timer,timeout)=desktop_policy::plan_wait(now,render_deadline,relevant);
    let wake=if render_timer{self.scheduler.wait(timeout,extra.as_slice())}else{self.scheduler.wait_idle(timeout,extra.as_slice())}.map_err(|e|e.to_string())?;
   if matches!(wake,Wake::External(_)){let _=self.cursor.restore();return Err("cursor recovery exited".into())}
  }self.flush_pending_settings();Ok(())
 }
}
impl Drop for App{fn drop(&mut self){self.dialog.take();self.volume.take();let _=host::listen(false);self.pet.cancel_bake();self.pet.stop();self.pet.hide();self.dot.hide();let _=self.cursor.restore();self.update_checker.shutdown();self.flush_pending_settings();}}
pub fn entry()->i32{
 let args:Vec<String>=std::env::args().skip(1).collect();if args.first().map(String::as_str)==Some(crate::cache::BAKE_WORKER_ARG){return crate::cache::bake_worker_entry(&args[1..]);}if args.first().map(String::as_str)==Some(crate::settings_preview_worker::ARG){return crate::settings_preview_worker::worker_entry(&args[1..]);}if let Some(code)=crate::update_install::helper_entry(&args){return code;}let update_health=crate::update_install::health_arg(&args);if args.first().map(String::as_str)==Some("--guard"){return crate::cursor::guard_entry(&args[1..])}if args.len()==1{match args[0].as_str(){"--restore"=>return cursor::restore_for_external(false),"--restore-before-uninstall"=>return cursor::restore_for_external(true),_=>{}}}
 let mode=match args.first().map(String::as_str){Some("--benchmark")=>Mode::Bench,Some("--benchmark-baked"|"--benchmark-30")=>Mode::Baked,Some("--benchmark-idle")=>Mode::Idle,Some("--benchmark-sleep")=>Mode::Sleep,Some("--benchmark-fps30")=>Mode::Fps30,Some("--benchmark-auto")=>Mode::Auto,Some("--cc-update-health") if update_health.is_some()=>Mode::Normal,Some("--startup"|"--elevated")|None=>Mode::Normal,_=>{host::message("Unknown command. Use --benchmark, --benchmark-baked, --benchmark-idle, --benchmark-sleep, --benchmark-fps30, --benchmark-auto, or --restore.");return 2}};
 let run=||->Result<(),String>{
  let handoff=update_health.as_deref().map(crate::update_install::validate_health).transpose()?;
  let reuse=handoff.as_ref().is_some_and(|h|h.reuse_instance);
  crate::update_install::startup_gate(reuse)?;
  let _single=if reuse{Single::join_verified_update()?}else{Single::get(mode.benchmark(),args.first().map(String::as_str)==Some("--elevated")||handoff.is_some())?};
  crate::update_install::startup_gate(reuse)?;
  if !mode.benchmark()&&handoff.is_none()&&crate::update_install::recover_interrupted()?{return Ok(())}
  // Restore/guard commands returned above: those safety paths are independent
  // of even a damaged asset. For the desktop path, fail before creating host
  // windows, mutating the pointer, loading preferences or starting network.
  let recovery=if mode.benchmark(){StartupRecovery{state:ThemeRecoveryState::Off,recovered_interrupted:false,detail:None}}else{cursor::recover_theme_on_startup()?};
  let asset_started=std::time::Instant::now();
  let validated_pack=crate::initialize_asset_runtime()?;
  let asset_init_ms=asset_started.elapsed().as_secs_f64()*1000.;
  let _com=Com::new()?;
  let mut app=App::new(mode,recovery)?;
  // Do not keep a second strong Pack owner throughout the desktop lifetime.
  // A live RenderSession/actual bake holds its own Arc if needed. Warm cache
  // retains only compact metadata after this temporary validation owner drops.
  drop(validated_pack);
  app.asset_init_ms=asset_init_ms;
  if !mode.benchmark()&&update_health.is_none(){let _=std::thread::Builder::new().name("catcursor-update-cleanup".into()).spawn(crate::update_install::cleanup_finished);}
  app.run(update_health.as_deref())
 };
 match std::panic::catch_unwind(run){Ok(Ok(()))=>0,Ok(Err(e))=>{if mode.benchmark(){let _=std::fs::write("benchmark-error.txt",&e);}else if update_health.is_none(){host::message(&e)}1},Err(_)=>{if !mode.benchmark()&&update_health.is_none(){host::message("ChasePaw stopped safely. Cursor recovery is armed when needed.")}1}}
}

#[cfg(test)] mod live_settings_tests{
 use super::*;
 #[test]fn debounce_latest_value_and_paused_wake_deadline(){
  let mut d=SaveDebounce::default();assert_eq!(d.cap_wait(1.,None),None);
  d.defer(1.);d.defer(1.1);assert!(!d.due(1.16));assert!(d.due(1.26));
  let capped=d.cap_wait(1.15,None).unwrap();assert!((capped.as_secs_f64()-0.1).abs()<1e-9);
  assert_eq!(d.cap_wait(1.15,Some(Duration::from_millis(10))),Some(Duration::from_millis(10)));
  assert!(d.take());assert!(!d.take());assert_eq!(d.cap_wait(2.,None),None);
   d.complete(false);assert!(d.failed);assert!(!d.due(3.));d.defer(3.);assert!(d.failed);assert!(d.due(3.16));d.complete(true);assert!(!d.failed);assert!(!d.due(4.));
 }
 #[test]fn pending_bake_caps_idle_wait_without_changing_quiet_policy(){
  let delay=Some(Duration::from_millis(200));
  assert_eq!(cap_timeout(None,delay),delay);
  assert_eq!(cap_timeout(Some(Duration::from_secs(1)),delay),delay);
  assert_eq!(cap_timeout(Some(Duration::from_millis(10)),delay),Some(Duration::from_millis(10)));
  assert_eq!(cap_timeout(None,None),None);
 }
 #[test]fn fade_deadline_coalesces_only_with_near_render(){
   assert_eq!(fade_maintenance_deadline(None,Some(1.)),Some(1.));
   assert_eq!(fade_maintenance_deadline(Some(1.007),Some(1.)),None);
   assert_eq!(fade_maintenance_deadline(Some(0.9),Some(1.)),None);
   assert_eq!(fade_maintenance_deadline(Some(1.02),Some(1.)),Some(1.));
   assert_eq!(fade_maintenance_deadline(Some(1.02),None),None);
  }
  #[test]fn theme_independent_of_the_old_modes(){
  let mut s=Settings::default();assert!(!s.cursor_theme);
  for enabled in [false,true]{s.cursor_theme=enabled;for pointer in [PointerMode::System,PointerMode::Laser,PointerMode::SystemDot]{s.pointer=pointer;for inactive in [false,true]{let wants=enabled&&pointer==PointerMode::System&&!inactive;assert_eq!(wants_cursor_theme(&s,inactive),wants);assert_eq!(drag_needs_pointer_reapply(&s,inactive),!wants);}}}
  assert!(!theme_journal_pending(ThemeRecoveryState::Off));
  for state in [ThemeRecoveryState::Active{animated_roles:12},ThemeRecoveryState::Conflict,ThemeRecoveryState::Failed]{assert!(theme_journal_pending(state));}
 }
 #[test]
 #[ignore="real shared Windows cursors; isolated native QA with exact production guard only"]
 fn native_theme_drag_keeps_exact_cursors_and_releases_without_transaction(){
   let exe=std::env::var_os("CHASEPAW_NATIVE_CURSOR_THEME_QA_GUARD").map(std::path::PathBuf::from).expect("explicit native production guard");
   assert!(exe.is_absolute()&&exe.is_file(),"missing exact production guard");
   assert!(cursor::interactive_default_desktop(),"UNTESTED_ENVIRONMENT: default input desktop unavailable; did not change cursors");
   assert!(!crate::cursor_recovery::pending().expect("prior recovery"),"QA started with pending cursor journal");
   let original=cursor::qa_signature_snapshot(false).unwrap();
   // Construct the real App/Pet/Host with no production user preferences,
   // network, or audio. The QA fixture explicitly supplies the already
   // verified installer capability; production Setup gating is unchanged.
   // Cache preference is ON. No bake/render is performed in this targeted
   // input/transaction timing test: the user's ON/OFF A/B isolated the cause.
   let mut app=App::new(Mode::Baked,StartupRecovery{state:ThemeRecoveryState::Off,recovered_interrupted:false,detail:None}).unwrap();
   assert!(app.settings.baked&&!app.settings.updates&&!app.settings.sounds);
   app.mode=Mode::Normal;app.settings.cursor_theme=true;app.settings.pointer=PointerMode::System;app.theme_setup_ok=Some(true);
   app.pet.config(&app.settings).unwrap();
   assert!(app.apply_pointer(false));assert_eq!(app.cursor.theme_recovery_state(),ThemeRecoveryState::Active{animated_roles:12});
   let signatures=cursor::qa_signature_snapshot(true).unwrap();
   assert_eq!(signatures.len(),31);
   // Measured native old transaction operations: the former drag-start path
   // restored the scheme, and the former release path called this same full
   // apply_pointer transaction. We time them separately from mouse effects.
   let start=std::time::Instant::now();app.cursor.restore().unwrap();let former_drag_ms=start.elapsed().as_secs_f64()*1000.;
   assert_eq!(cursor::qa_signature_snapshot(false).unwrap(),original);
   let start=std::time::Instant::now();assert!(app.apply_pointer(false));let former_drop_ms=start.elapsed().as_secs_f64()*1000.;
   assert_eq!(cursor::qa_signature_snapshot(true).unwrap(),signatures);
   let preparations=app.cursor.qa_theme_preparations();
   let guard=app.cursor.guard_handle().unwrap().0 as usize;
   let mut drag_ms=Vec::new();let mut drop_ms=Vec::new();
   for enhanced in [false,true]{
    app.settings.enhanced_interaction=enhanced;app.pet.config(&app.settings).unwrap();app.input.set_enhanced(enhanced);
    for cycle in 0..6{
     let t=2.+cycle as f64;
     let down=app.input.apply_with_context_buttons(InputEvent::LeftDown,t,(400,400),1.,0.5,false);
     app.effects(down,t);
     let move_t=t+0.20;
     let e=app.input.sample_with_context((410,404),move_t,1.,Some(true));
     assert!(e.actions.contains(&InputAction::DragStart));
     let start=std::time::Instant::now();app.effects(e,move_t);drag_ms.push(start.elapsed().as_secs_f64()*1000.);
     assert!(app.input.dragging&&app.pet.state().drag==1);
     assert_eq!(app.cursor.theme_recovery_state(),ThemeRecoveryState::Active{animated_roles:12});
     assert_eq!(app.cursor.qa_theme_preparations(),preparations);
     assert_eq!(cursor::qa_signature_snapshot(true).unwrap(),signatures);
     // Synthetic monitor-key change with the same real effective cursor
     // size exercises the unchanged native same-size check during a drag.
     // No physical multi-monitor/DPI change is represented by this fixture.
     if cycle==0{app.rate_monitor=usize::MAX;app.refresh_rate(false);assert_eq!(app.cursor.qa_theme_preparations(),preparations);}
     let e=app.input.apply_with_context_buttons(InputEvent::LeftUp,t+0.40,(410,404),1.,0.5,false);
     assert!(e.actions.contains(&InputAction::Drop));
     let start=std::time::Instant::now();app.effects(e,t+0.40);drop_ms.push(start.elapsed().as_secs_f64()*1000.);
     assert!(!app.input.dragging&&app.pet.state().drag==0);
     assert_eq!(app.cursor.theme_recovery_state(),ThemeRecoveryState::Active{animated_roles:12});
     assert_eq!(app.cursor.qa_theme_preparations(),preparations);
     assert_eq!(cursor::qa_signature_snapshot(true).unwrap(),signatures);
     assert_eq!(app.cursor.guard_handle().unwrap().0 as usize,guard);assert!(app.cursor.alive());
     assert!(crate::cursor_recovery::pending().unwrap());crate::cursor_recovery::verify_unchanged().unwrap();
    }
    // The enhanced-input cancellation path uses the same policy.
    app.cancel_enhanced_input(20.);
    assert_eq!(app.cursor.qa_theme_preparations(),preparations);
    assert_eq!(cursor::qa_signature_snapshot(true).unwrap(),signatures);
   }
   // Suspension still performs the original verified restoration, including
   // all original role pixels/hotspots, and normal Drop leaves no record.
   app.paused=true;app.suspend(21.);
   assert_eq!(app.cursor.theme_recovery_state(),ThemeRecoveryState::Off);
   assert_eq!(cursor::qa_signature_snapshot(false).unwrap(),original);
   assert!(!crate::cursor_recovery::pending().unwrap());
   let peak=drop_ms.iter().copied().fold(0f64,f64::max);
   println!("THEME_DRAG_NATIVE: cached preference ON; actual App input effects 12 start/drop pairs (classic/enhanced); zero theme preparations or restores across edges; 31 exact native signatures, same guard/journal; former native restore_ms={former_drag_ms:.3} reinstall_ms={former_drop_ms:.3}, new start_ms={drag_ms:?} drop_ms={drop_ms:?} max_drop_ms={peak:.3}; pause restored; no bake or physical input injection");
 }
 #[test]
 fn native_contextual_drag_app_input_edges_and_motion_handoff(){
   // Real App/Pet/Host with the production raw-input handler and no actual
   // installed cursor, input injection, network, sound or user prefs. The
   // contextual observation is an explicit fixture (native OS adapters
   // separately test real HCURSOR/candidate windows). Do not call it a
   // physical OLE drag/Excel/IME test.
   let mut app=App::new(Mode::Bench,StartupRecovery{state:ThemeRecoveryState::Off,recovered_interrupted:false,detail:None}).unwrap();
   app.settings.enhanced_interaction=true;app.settings.contextual_drag=true;app.settings.cursor_theme=true;
   app.pet.config(&app.settings).unwrap();app.input.set_enhanced(true);
   let p=(300,300);
   let primary=primary_swap();
   let(down,up)=if primary{(InputEvent::RightDown,InputEvent::RightUp)}else{(InputEvent::LeftDown,InputEvent::LeftUp)};
   for(i,kind)in [DragContext::Ball,DragContext::TextSelection,DragContext::FileDrag,DragContext::Resize,DragContext::Ball].into_iter().enumerate(){
    let t=1.+i as f64;
    app.raw_input(down,p,t);assert!(app.input.held);
    app.input_context.confirm_drag_for_test(kind);
    let dpi=app.input_screen.unwrap().dpi;
    let e=app.input.sample_with_context((p.0+20,p.1),t+0.2,dpi,Some(true));assert!(e.actions.contains(&InputAction::DragStart));
    app.effects(e,t+0.2);
    assert!(app.input.dragging&&app.pet.state().drag==1);
    assert_eq!(app.pet.contextual_reach_for_test(),kind!=DragContext::Ball);
    assert!(app.cursor.guard_handle().is_none(),"context must not create cursor transaction");
    app.raw_input(up,(p.0+20,p.1),t+0.4);
    assert!(!app.input.held&&!app.input.dragging&&app.pet.state().drag==0);
    assert!(!app.pet.contextual_reach_for_test());
    assert_eq!(app.input_context.drag_context(),DragContext::Ball);
   }
   app.raw_input(down,p,7.);app.input_context.confirm_drag_for_test(DragContext::TextSelection);
   app.cancel_enhanced_input(7.1);
   assert!(!app.input.held&&!app.pet.contextual_reach_for_test());
   assert_eq!(app.input_context.drag_context(),DragContext::Ball);
   // Independent advanced text must use the pointer monitor's actual DPI,
   // never the pet's previous animation screen. A synthetic prior monitor
   // mismatch clears only context, not existing legacy physical drag state.
   app.settings.enhanced_interaction=false;app.settings.contextual_drag=false;app.settings.advanced_text_avoidance=true;
   app.input.set_enhanced(false);app.pet.config(&app.settings).unwrap();
   app.input_screen=Some(crate::motion::Screen{key:usize::MAX,left:-9000,top:-9000,right:-8990,bottom:-8990,dpi:8.});
   app.raw_input(InputEvent::LeftDown,p,8.);assert!(app.input.held);
   assert_eq!(app.context_options().dpi,(crate::pet::screen(p).dpi*96.).round().clamp(48.,768.)as u32);
   app.raw_input(InputEvent::LeftUp,p,8.1);assert!(!app.input.held);
   println!("NATIVE_APP_CONTEXT production App raw_input/effects/motion handoff: Ball/Text/File/Resize/Ball and cancel; actual pointer DPI replaces synthetic stale monitor; synthetic context evidence, no OS cursor mutation");
 }
 #[test]fn only_four_appearance_actions(){
  assert!(appearance_action(SettingAction::Coat(0)));assert!(appearance_action(SettingAction::Size(55)));
  assert!(appearance_action(SettingAction::Opacity(50)));assert!(appearance_action(SettingAction::Pointer(PointerMode::System)));
  assert!(!appearance_action(SettingAction::Pause));assert!(!appearance_action(SettingAction::Startup(true)));
  assert!(!appearance_action(SettingAction::Baked(true)));assert!(!appearance_action(SettingAction::Tight(0,true)));
 }
}
