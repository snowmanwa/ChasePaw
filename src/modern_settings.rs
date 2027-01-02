//! Native modeless settings window, with real Win32 controls and verified rig-frame thumbnails.
//! No WebView or actual input injection. Cursor theme writes are owned by App's confirmed transaction.
#![allow(non_snake_case)]
use crate::{config::{Settings,PointerMode,RateMode,COAT_ZH,COAT_EN,COAT_COUNT},settings_ui::{SettingsDialog,SETTINGS_MESSAGE}};
use std::{cell::RefCell,ffi::c_void,io,ptr::{null,null_mut},sync::atomic::{AtomicU32,Ordering}};
use windows::Win32::{Foundation::{HINSTANCE,HWND},UI::WindowsAndMessaging::MSG};
use crate::settings_v13_layout::{self as v13,Tab,DipRect,PageLayout,TextKind,DynamicField};
use crate::settings_v13_pointer::{self as pointer_page,PointerPreview};
use crate::settings_v13_sections as sections_page;
use crate::settings_v13_previews::CursorPreviews;
type H=*mut c_void;
const APP:u32=SETTINGS_MESSAGE;
pub const PREVIEW_SOUND:usize=15;pub const APPLY_MODERN:usize=16;pub const LIVE_MODERN:usize=24;pub const RETRY_SAVE:usize=25;
pub const THEME_REQUEST:usize=27;
pub const CLEAR_CACHE_REQUEST:usize=29;
#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub enum CacheCleanupUi{
 #[default] Idle,Running,Done(crate::cache::CleanupReport),Failed(String),
}
impl CacheCleanupUi{pub fn running(&self)->bool{matches!(self,Self::Running)}}
#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub struct CacheUi{
 pub overview:Option<Result<crate::cache::CacheOverview,String>>,
 pub overview_pending:bool,
 pub cleanup:CacheCleanupUi,
}
pub fn decode_disk_cleanup_request(raw:isize)->Option<u32>{
 let serial=u32::try_from(raw).ok()?;(serial>0&&serial<=LIVE_SERIAL_MAX).then_some(serial)
}
// Confirmation belongs to the owner App, outside any WM_COMMAND RefCell borrow.
// Cancel is the default; the wording authorizes a durable cache-mode change,
// not deletion of settings, cursor backups, installations or unrelated files.
pub fn confirm_disk_cleanup(owner:HWND,english:bool)->bool{
 let title=wide(if english{"Clear all local frame caches?"}else{"清理全部本地帧缓存？"});
 let message=wide(if english{
  "Delete ChasePaw frame caches for all pets and sizes in recognized full-bake and on-demand formats, including recognized older versions. Unknown folders, other settings, system pointers and installed files are kept.\n\nBefore deletion ChasePaw will save live rendering as the active mode, stop existing cache writes, and stay in live rendering afterwards. To cache again, explicitly select a cache mode and Apply. Rebuilding can take time. Proceed?"
 }else{
  "将清理 ChasePaw 所有动物、尺寸的已识别完整烘焙和即时帧缓存（含已识别历史版本）。保留未识别目录、其他设置、系统指针和安装文件。\n\n清理前会保存实时渲染模式、停止现有缓存写入，清完后保持实时渲染。如需重新缓存，请手动选择缓存模式并点击应用，重新生成可能需要时间。是否继续？"
 });
 unsafe{MessageBoxW(owner.0,message.as_ptr(),title.as_ptr(),1|0x30|0x100)==1}
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]#[repr(u8)]pub enum ThemeOp{Disable=0,Enable=1,Recover=2}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum ThemeOutcome{Cancelled,Succeeded,Failed}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum ThemeStatus{Off,Active,Suspended,Conflict,RecoveryFailed,Unavailable,ActivationFailed}
impl ThemeStatus{
 pub fn initial(s:&Settings)->Self{if s.cursor_theme{Self::Suspended}else{Self::Off}}
 pub fn label(self,en:bool)->&'static str{match(self,en){
 (Self::Off,false)=>"主题已关闭 · 完整 17 种指针",(Self::Off,true)=>"Theme off · 17 cursor roles",
 (Self::Active,false)=>"主题已生效 · 17 种系统指针",(Self::Active,true)=>"Theme active · 17 system cursor roles",
 (Self::Suspended,false)=>"主题暂挂 · 仅系统指针模式且正常运行时生效",(Self::Suspended,true)=>"Theme suspended · only active in System pointer mode",
 (Self::Conflict,false)=>"指针方案或会话需确认恢复。点击恢复，选择保留或还原。",(Self::Conflict,true)=>"Pointer scheme/session needs recovery confirmation.",
 (Self::RecoveryFailed,false)=>"恢复失败或待确认。请重试恢复，不会自动重新应用主题。",(Self::RecoveryFailed,true)=>"Recovery failed. Retry restore; theme will not reapply.",
 (Self::Unavailable,false)=>"主题暂不可用。请用新版 Setup 覆盖安装后再启用。",(Self::Unavailable,true)=>"Theme unavailable. Install the new Setup before enabling.",
 (Self::ActivationFailed,false)=>"主题未启用，系统指针已保留或恢复。可重试。",(Self::ActivationFailed,true)=>"Theme not enabled. System pointer retained or restored. Retry."}}
 pub fn warning(self)->bool{matches!(self,Self::Conflict|Self::RecoveryFailed|Self::Unavailable|Self::ActivationFailed)}
}
// Theme requests deliberately stay separate from legacy pointer mode and packed Apply.
// A serial is never reused during this process, even across window reopenings.
pub fn encode_theme_request(op:ThemeOp,serial:u32)->Option<isize>{if serial==0||serial>LIVE_SERIAL_MAX{return None}Some(((serial<<2)|op as u32)as isize)}
pub fn decode_theme_request(raw:isize)->Option<(ThemeOp,u32)>{let v=u32::try_from(raw).ok()?;let serial=v>>2;let op=match v&3{0=>ThemeOp::Disable,1=>ThemeOp::Enable,2=>ThemeOp::Recover,_=>return None};if serial==0||serial>LIVE_SERIAL_MAX{return None}Some((op,serial))}
pub(crate) fn next_theme_serial()->Option<u32>{next_live_serial()}
#[derive(Default)]struct ThemeDraft{pending:Option<(u32,ThemeOp)>}
impl ThemeDraft{
 fn refresh(&self,draft:&mut Settings,s:&Settings){if self.pending.is_none(){draft.cursor_theme=s.cursor_theme;}}
 fn ack(&mut self,applied:&mut Settings,draft:&mut Settings,serial:u32,s:&Settings,outcome:ThemeOutcome)->Option<ThemeOutcome>{let (expected,op)=self.pending?;if serial!=expected{return None}self.pending=None;applied.cursor_theme=s.cursor_theme;draft.cursor_theme=s.cursor_theme;applied.pointer=s.pointer;draft.pointer=s.pointer;
  let valid=match op{ThemeOp::Enable=>s.cursor_theme,ThemeOp::Disable=>!s.cursor_theme,ThemeOp::Recover=>!s.cursor_theme&&s.pointer==PointerMode::System};
  Some(if outcome==ThemeOutcome::Succeeded&&!valid{ThemeOutcome::Failed}else{outcome})
 }
}
// App calls this outside WM_COMMAND/RefCell borrows, before any global write.
// A failed or cancelled message box is deliberately never treated as consent.
pub fn confirm_cursor_theme(owner:HWND,english:bool,pointer:PointerMode)->bool{
 let title=wide(if english{"Enable ChasePaw pointer theme?"}else{"启用 ChasePaw 指针主题？"});
 let mut prompt=if english{"This will globally replace all 17 Windows system cursor roles while ChasePaw is active in System pointer mode. Your original cursor scheme is protected by a recovery backup. You can restore the system pointer using Settings.".to_owned()}else{"此功能会在 ChasePaw 正常运行且选用系统指针模式时，全局替换完整 17 种 Windows 系统指针。原指针方案会留有恢复备份。可随时在设置中恢复系统指针。".to_owned()};
 if pointer!=PointerMode::System{prompt.push_str(if english{"\n\nYour current pointer mode will not change; the theme remains suspended until you select System pointer."}else{"\n\n不会改变你当前的指针模式；主题将暂挂，直到你选择系统指针。"});}
 unsafe{MessageBoxW(owner.0,wide(&prompt).as_ptr(),title.as_ptr(),1|0x30|0x100)==1}
}
// Appearance posts carry only bounded scalars, never window pointers. A process-wide
// non-reused serial keeps an old dialog's queued ACK from affecting a new dialog.
const LIVE_SERIAL_MAX:u32=(1<<22)-1;
static LIVE_SERIAL:AtomicU32=AtomicU32::new(1);
fn next_live_serial()->Option<u32>{LIVE_SERIAL.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|v|if v<=LIVE_SERIAL_MAX{Some(v+1)}else{None}).ok()}
fn appearance_value(s:&Settings,w:usize)->Option<isize>{match w{1=>Some(s.coat as isize),2=>Some(s.size as isize),3=>Some(s.opacity as isize),4=>Some(s.pointer as isize),_=>None}}
fn valid_live(w:usize,v:isize)->bool{match w{1=>(0..COAT_COUNT as isize).contains(&v),2=>matches!(v,55|78|116),3=>(10..=100).contains(&v),4=>(0..=2).contains(&v),_=>false}}
fn set_appearance(s:&mut Settings,w:usize,v:isize){if valid_live(w,v){match w{1=>s.coat=v as u8,2=>s.size=v as u16,3=>s.opacity=v as u8,4=>s.pointer=PointerMode::from_index(v as i32),_=>{}}}}
pub fn encode_live(w:usize,v:isize,serial:u32)->Option<isize>{if !valid_live(w,v)||serial==0||serial>LIVE_SERIAL_MAX{return None}Some(((serial<<9)|((v as u32)<<2)|((w-1)as u32))as isize)}
pub fn decode_live(raw:isize)->Option<(usize,isize,u32)>{let q=u32::try_from(raw).ok()?;if q&0x80000000!=0{return None}let w=(q&3)as usize+1;let v=((q>>2)&127)as isize;let serial=q>>9;if serial==0||!valid_live(w,v){return None}Some((w,v,serial))}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]struct PendingLive{serial:u32,value:isize}
#[derive(Default)]struct LiveDraft{pending:[Option<PendingLive>;4]}
impl LiveDraft{
 fn waiting(&self,w:usize)->bool{self.pending.get(w.wrapping_sub(1)).is_some_and(Option::is_some)}
 fn record(&mut self,draft:&mut Settings,w:usize,value:isize,serial:u32){debug_assert!(encode_live(w,value,serial).is_some());self.pending[w-1]=Some(PendingLive{serial,value});set_appearance(draft,w,value);}
 // Only a matching latest ACK may retire its field. Do NOT copy the whole
 // snapshot: other fields can have newer pending posts (and preference drafts).
 fn ack(&mut self,applied:&mut Settings,draft:&mut Settings,serial:u32,w:usize,s:&Settings,success:bool)->Option<bool>{
  let i=w.checked_sub(1)?;let p=*self.pending.get(i)?.as_ref()?;if p.serial!=serial{return None}
  let v=appearance_value(s,w)?;self.pending[i]=None;
  set_appearance(applied,w,v);set_appearance(draft,w,v);
  Some(success&&v==p.value)
 }
}
fn preferences_equal(a:&Settings,b:&Settings)->bool{let mut q=*a;for w in 1..=4{set_appearance(&mut q,w,appearance_value(b,w).unwrap());}q.cursor_theme=b.cursor_theme;q==*b}
fn copy_preferences(dst:&mut Settings,src:&Settings){let live=[dst.coat as isize,dst.size as isize,dst.opacity as isize,dst.pointer as isize];let cursor_theme=dst.cursor_theme;*dst=*src;dst.cursor_theme=cursor_theme;for(w,v)in live.into_iter().enumerate(){set_appearance(dst,w+1,v);}}
fn refresh_draft(draft:&mut Settings,old:&Settings,new:&Settings,live:&LiveDraft,pref_pending:bool){
 // Refresh committed fields individually. An unrelated live update must not
 // replace staged preference edits. While Apply is in flight, even an edit
 // back to the old applied value counts as a new draft until its ACK arrives.
 if !pref_pending{macro_rules! adopt{($($f:ident),+)=>{$(if draft.$f==old.$f{draft.$f=new.$f;})+}}
  adopt!(shapes,sounds,baked,updates,english,rate,auto_quiet,tight_follow,tight_sit,tight_prone,tight_wake,tight_rest,tight_dizzy,tight_board,enhanced_interaction,pause_hotkey,hide_capture,cat_wand,pawprints,fun_actions,advanced_text_avoidance,contextual_drag,cache_on_demand);
 }
 for w in 1..=4{if !live.waiting(w){set_appearance(draft,w,appearance_value(new,w).unwrap());}}
}
// Packed, bounded value only; never a pointer received through WM_APP.
pub fn encode_apply(s:&Settings)->isize{
 let z=match s.size{55=>0,116=>2,_=>1}; let mut v=u64::from(s.coat.min((COAT_COUNT-1) as u8))|(z<<4)|(u64::from(s.opacity.clamp(10,100))<<6)|((s.pointer as u64)<<13);
 for(bit,b)in[(15,s.shapes),(16,s.sounds),(17,s.baked),(18,s.updates),(19,s.english),(22,s.auto_quiet)]{v|=u64::from(b)<<bit}
 // Bit 30 marks the extended, bounded settings payload. Legacy messages
 // retain the existing default values for the new settings.
 for(i,on)in s.tight_options().iter().enumerate(){v|=u64::from(*on)<<(23+i);}
 // Bit 32 is the opt-in interaction flag. All existing payloads decode as disabled;
 // keep bit 31 reserved and reject every other unrecognized bit. Windows builds are x64/ARM64.
 let mut extra=0u64;for (i,on) in s.fun_options().into_iter().enumerate(){extra|=u64::from(on)<<(33+i);}
 (v|((s.rate as u64)<<20)|(1<<30)|(u64::from(s.enhanced_interaction)<<32)|extra|if extra!=0{1u64<<41}else{0})as isize
}
pub fn decode_apply(raw:isize)->Option<Settings>{
 let v=u64::try_from(raw).ok()?;if v&!(0x17fffffff|((0x1ffu64)<<33))!=0 || (v&(1<<30)==0 && v&!0x7fffff!=0) || ((v>>33)&0xff!=0 && v&(1u64<<41)==0){return None}
 let coat=(v&15)as u8;let size=match(v>>4)&3{0=>55,1=>78,2=>116,_=>return None};let opacity=((v>>6)&127)as u8;let ptr=((v>>13)&3)as i32;let rate=((v>>20)&3)as i32;if usize::from(coat)>=COAT_COUNT||!(10..=100).contains(&opacity)||ptr>2||rate>2{return None}
 let mut s=Settings::default();s.coat=coat;s.size=size;s.opacity=opacity;s.pointer=PointerMode::from_index(ptr);s.rate=RateMode::from_index(rate);let bit=|n:u32| (v&(1u64<<n))!=0u64;
 s.shapes=bit(15);s.sounds=bit(16);s.baked=bit(17);s.updates=bit(18);s.english=bit(19);s.auto_quiet=bit(22);if bit(30){for i in 0..7{s.set_tight_option(i,bit(23+i as u32));}s.enhanced_interaction=bit(32);if bit(41){for i in 0..8{s.set_fun_option(i,bit(33+i as u32));}}}Some(s)
}
const MAIN:&str="CatCursorRust.ModernSettings.v4";const PANEL:&str="CatCursorRust.ModernSettings.Panel.v4";
pub const TAB_FIRST:i32=2190;pub const TAB_LAST:i32=2193;
const ANIM_TIMER:usize=3;
const SCROLL_ANIM_TIMER:usize=4;
const SCROLL_TICK_MS:u32=16;
const SCROLL_EASE_MS:u32=120;
const SCROLL_RETARGET_MS:u32=104;
const SCROLL_FIRST_MS:u64=8;
const SCROLL_MAX_LEAD:i32=48; // Bound unrendered travel to one conventional notch.

const FOOTER_TOGGLES:[i32;3]=[ENHANCED_ID,QUIET_ID,SOUNDS_ID];
pub const CARD_FIRST:i32=2100;pub const POINTER_FIRST:i32=2120;pub const SIZE_FIRST:i32=2130;pub const RATE_FIRST:i32=2140;
pub const OPACITY_ID:i32=2150;pub const SHAPES_ID:i32=2160;pub const SOUNDS_ID:i32=2161;pub const BAKED_ID:i32=2162;pub const QUIET_ID:i32=2163;pub const STARTUP_ID:i32=2164;pub const UPDATES_ID:i32=2165;
pub const LANGUAGE_ID:i32=2170;pub const RESET_ID:i32=2171;pub const APPLY_ID:i32=2172;pub const PREVIEW_ID:i32=2173;pub const PAUSE_ID:i32=2174;
pub const CARD_LAST:i32=CARD_FIRST+COAT_COUNT as i32-1;
pub const TIGHT_FIRST:i32=2180;pub const TIGHT_LAST:i32=TIGHT_FIRST+6;
pub const ENHANCED_ID:i32=2166;
pub const CURSOR_THEME_ID:i32=2167;pub const RESTORE_CURSOR_ID:i32=2168;pub const CURSOR_THEME_STATUS_ID:i32=2169;
const THEME_CONTROLS:[i32;3]=[CURSOR_THEME_ID,CURSOR_THEME_STATUS_ID,RESTORE_CURSOR_ID];
pub const CACHE_LIVE_ID:i32=2230;pub const CACHE_INSTANT_ID:i32=2231;
pub const EXTRA_FIRST:i32=2232;pub const EXTRA_LAST:i32=2238;
pub const CLEAR_CACHE_ID:i32=2239;
const CACHE_CHOICES:[i32;3]=[CACHE_LIVE_ID,BAKED_ID,CACHE_INSTANT_ID];
const TOGGLES:[i32;6]=[SHAPES_ID,SOUNDS_ID,QUIET_ID,STARTUP_ID,UPDATES_ID,ENHANCED_ID];
const WS_CHILD:u32=0x40000000;const WS_VISIBLE:u32=0x10000000;const WS_TABSTOP:u32=0x10000;const WS_CLIPCHILDREN:u32=0x02000000;const WS_VSCROLL:u32=0x00200000;const GWLP_USERDATA:i32=-21;
// Move all controls without synchronous drawing or copying stale client bits.
const LAYOUT_MOVE_FLAGS:u32=0x4|0x10|0x8|0x100; // NOZORDER | NOACTIVATE | NOREDRAW | NOCOPYBITS
const LAYOUT_INVALIDATE_FLAGS:u32=0x1|0x80|0x400; // INVALIDATE | ALLCHILDREN | FRAME, deliberately no UPDATENOW/ERASENOW
unsafe fn queue_layout_repaint(w:H){if !w.is_null(){RedrawWindow(w,null(),null_mut(),LAYOUT_INVALIDATE_FLAGS);}}
const APP_ICON:usize=101; // Existing resources/app.rc icon, also used by the tray.
const WM_SETICON:u32=0x0080;
const WM_PAINT:u32=0xf;const WM_ERASEBKGND:u32=0x14;const WM_NCCREATE:u32=0x81;const WM_NCDESTROY:u32=0x82;const WM_COMMAND:u32=0x111;const WM_DRAWITEM:u32=0x2b;const WM_HSCROLL:u32=0x114;const WM_VSCROLL:u32=0x115;const WM_MOUSEWHEEL:u32=0x20a;const WM_SIZE:u32=5;
#[repr(C)]#[derive(Clone,Copy,Default,Debug,PartialEq,Eq)]struct Rect{l:i32,t:i32,r:i32,b:i32}
impl Rect{fn new(x:i32,y:i32,w:i32,h:i32)->Self{Self{l:x,t:y,r:x+w.max(0),b:y+h.max(0)}}fn w(self)->i32{self.r-self.l}fn h(self)->i32{self.b-self.t}fn inset(self,n:i32)->Self{Self{l:self.l+n,t:self.t+n,r:self.r-n,b:self.b-n}}}
fn intersect(a:Rect,b:Rect)->Rect{Rect{l:a.l.max(b.l),t:a.t.max(b.t),r:a.r.min(b.r),b:a.b.min(b.b)}}
fn overlaps(a:Rect,b:Rect)->bool{let q=intersect(a,b);q.w()>0&&q.h()>0}
// DIP layout independent of HWND and physical monitor scale. Footer controls
// never share a row in the compact layout, even at 200% on a small monitor.
const COMPACT_WIDTH:i32=700;const MIN_CLIENT_WIDTH:i32=320;const MIN_CLIENT_HEIGHT:i32=260;
// Exact signed DIP remainder for high-resolution wheels. Clamp each event
// against the pending destination; discard fractional overshoot at either edge
// so a direction reversal never has to repay movement beyond the content.
fn wheel_scroll_step(at:i32,max:i32,remainder:i32,delta:i32)->(i32,i32){
 let scaled=i64::from(remainder)-i64::from(delta)*48;
 let target=(i64::from(at)+scaled/120).clamp(0,i64::from(max.max(0)))as i32;
 let mut left=(scaled%120)as i32;
 if target==0&&left<0||target==max&&left>0{left=0;}
 (target,left)
}
// The visible offset is always the real native HWND layout (integer DIP).
// Animation only schedules bounded positions; it owns no bitmap or HWND.
#[derive(Clone,Copy,Debug)]
struct ScrollAnimation{from:i32,target:i32,start:std::time::Instant,duration_ms:u32}
impl ScrollAnimation{
 fn position(self,now:std::time::Instant)->i32{
  let t=(now.saturating_duration_since(self.start).as_secs_f64()*1000./f64::from(self.duration_ms.max(1))).clamp(0.,1.);
  if t>=1.{return self.target}
  // Quadratic ease-out: a 48-DIP notch has several visible integer-DIP
  // positions even with a 16ms timer, and does not round to the end too early.
  let p=1.-(1.-t)*(1.-t);
  (f64::from(self.from)+(f64::from(self.target)-f64::from(self.from))*p)
   .round().clamp(f64::from(self.from.min(self.target)),f64::from(self.from.max(self.target)))as i32
 }
}
fn system_scroll_motion()->bool{unsafe{
 let mut enabled=0i32;
 // SPI_GETCLIENTAREAANIMATION: respect reduced motion, fail to instant.
 SystemParametersInfoW(0x1042,0,(&mut enabled as *mut i32).cast(),0)!=0&&enabled!=0
}}

fn scroll_intersection(a:Rect,b:Rect)->Option<Rect>{
 let r=Rect{l:a.l.max(b.l),t:a.t.max(b.t),r:a.r.min(b.r),b:a.b.min(b.b)};
 (r.w()>0&&r.h()>0).then_some(r)
}
unsafe fn child_client_rect(parent:H,child:H)->Option<Rect>{
 let mut r=Rect::default();if GetWindowRect(child,&mut r)==0{return None}
 let mut a=Point{x:r.l,y:r.t};let mut b=Point{x:r.r,y:r.b};
 if ScreenToClient(parent,&mut a)==0||ScreenToClient(parent,&mut b)==0{return None}
 Some(Rect{l:a.x,t:a.y,r:b.x,b:b.y})
}
// Keep HWND geometry authoritative (including keyboard focus and native
// accessibility), and avoid a position/size message when nothing changed.
unsafe fn place_child(parent:H,child:H,next:Rect)->Option<bool>{
 let old=child_client_rect(parent,child);
 if old==Some(next){return Some(false)}
 let mut flags=LAYOUT_MOVE_FLAGS;
 if let Some(o)=old{
  if o.w()==next.w()&&o.h()==next.h(){flags|=0x1;} // SWP_NOSIZE
  if o.l==next.l&&o.t==next.t{flags|=0x2;} // SWP_NOMOVE
 }
 (SetWindowPos(child,null_mut(),next.l,next.t,next.w(),next.h(),flags)!=0).then_some(true)
}
fn compact_width(w:i32)->bool{w<COMPACT_WIDTH}
fn footer_layout(w:i32,h:i32,left:i32,compact:bool)->[Rect;3]{
 if compact{let lang=(w-28).clamp(70,126);[Rect::new(12,h-77,lang,132),Rect::new(12,h-38,92,30),Rect::new(w-94,h-38,82,30)]}
 else{let fy=(h-46).max(0);[Rect::new(left+16,fy,142,132),Rect::new(w-180,fy,92,32),Rect::new(w-78,fy,64,32)]}
}
fn compact_rows(w:i32)->bool{w<440}
fn display_offsets(compact:bool)->[i32;6]{if compact{[35,60,95,120,155,180]}else{[43,43,86,86,128,128]}}
fn display_base_height(compact:bool)->i32{if compact{229}else{179}}
const THEME_EXTRA_HEIGHT:i32=148;
fn cursor_theme_layout(w:i32,display_y:i32,compact:bool)->[Rect;3]{let x=10;let width=(w-22).max(1);let top=display_y+display_base_height(compact)-5;[Rect::new(x,top,width,42),Rect::new(x,top+44,width,58),Rect::new(x,top+108,width,34)]}
fn rate_offsets(compact:bool)->[i32;3]{if compact{[35,60,105]}else{[39,39,84]}}
fn footer_height(compact:bool)->i32{if compact{86}else{58}}
fn focus_scroll_delta(top:i32,bottom:i32,view:i32,dpi:u32)->i32{
 if view<=0{return 0}
 let delta=if top<0||bottom-top>view{top}else if bottom>view{bottom-view}else{0};
 if delta==0{return 0}
 let dpi=i64::from(dpi.max(1));let n=(i64::from(delta).abs()*96+dpi-1)/dpi;
 if delta<0{-(n.min(i64::from(i32::MAX))as i32)}else{n.min(i64::from(i32::MAX))as i32}
}
#[repr(C)]#[derive(Clone,Copy,Default)]struct Point{x:i32,y:i32}
#[repr(C)]struct MinMaxInfo{reserved:Point,max_size:Point,max_position:Point,min_track:Point,max_track:Point}
#[repr(C)]struct PaintStruct{dc:H,erase:i32,rect:Rect,restore:i32,inc_update:i32,reserved:[u8;32]}
#[repr(C)]struct WndClass{style:u32,proc:Option<unsafe extern "system" fn(H,u32,usize,isize)->isize>,cls_extra:i32,wnd_extra:i32,instance:H,icon:H,cursor:H,background:H,menu:*const u16,class:*const u16}
#[repr(C)]#[derive(Clone,Copy)]struct DrawItem{ctl_type:u32,id:u32,item_id:u32,action:u32,state:u32,hwnd:H,dc:H,rect:Rect,data:usize}
#[repr(C)]#[derive(Clone,Copy)]struct NmHeader{from:H,id:usize,code:u32}
#[repr(C)]#[derive(Clone,Copy)]struct NmCustomDraw{header:NmHeader,stage:u32,dc:H,rect:Rect,item:usize,state:u32,param:isize}
#[repr(C)]struct ComboInfo{size:u32,item_rect:Rect,button_rect:Rect,button_state:u32,combo:H,item:H,list:H}
#[repr(C)]struct ScrollInfo{size:u32,mask:u32,min:i32,max:i32,page:u32,pos:i32,track:i32}
#[repr(C)]struct MonitorInfo{size:u32,monitor:Rect,work:Rect,flags:u32}
#[repr(C)]struct BitmapHeader{size:u32,width:i32,height:i32,planes:u16,bpp:u16,compression:u32,image_size:u32,xppm:i32,yppm:i32,used:u32,important:u32}
#[repr(C)]struct BitmapInfo{header:BitmapHeader,color:u32}
#[repr(C)]#[derive(Clone,Copy)]struct Blend{op:u8,flags:u8,alpha:u8,format:u8}
#[repr(C)]struct Icc{size:u32,classes:u32}
#[repr(C)]struct Margins{left:i32,right:i32,top:i32,bottom:i32}
#[repr(C)]struct HighContrast{size:u32,flags:u32,scheme:*mut u16}
#[repr(C)]struct OsVersionInfoEx{size:u32,major:u32,minor:u32,build:u32,platform:u32,service_pack:[u16;128],sp_major:u16,sp_minor:u16,suite:u16,product:u8,reserved:u8}
#[link(name="ntdll")]extern "system"{fn RtlGetVersion(info:*mut OsVersionInfoEx)->i32;}
#[link(name="user32")]extern "system"{
 fn MessageBoxW(w:H,text:*const u16,title:*const u16,flags:u32)->i32;
 fn RegisterClassW(c:*const WndClass)->u16;fn CreateWindowExW(ex:u32,c:*const u16,title:*const u16,style:u32,x:i32,y:i32,w:i32,h:i32,parent:H,menu:H,i:H,p:H)->H;
 fn DefWindowProcW(w:H,m:u32,a:usize,b:isize)->isize;fn DestroyWindow(w:H)->i32;fn IsWindow(w:H)->i32;fn GetWindowLongPtrW(w:H,index:i32)->isize;fn SetWindowLongPtrW(w:H,index:i32,value:isize)->isize;
 fn GetCapture()->H;fn GetAsyncKeyState(vkey:i32)->i16;fn SetFocus(w:H)->H;fn IsIconic(w:H)->i32;fn IsWindowVisible(w:H)->i32;fn IsWindowEnabled(w:H)->i32;fn GetFocus()->H;fn GetParent(w:H)->H;fn GetWindowRect(w:H,r:*mut Rect)->i32;fn ScreenToClient(w:H,p:*mut Point)->i32;fn GetSysColor(i:i32)->u32;fn IsChild(parent:H,child:H)->i32;fn GetComboBoxInfo(w:H,info:*mut ComboInfo)->i32;fn GetClientRect(w:H,r:*mut Rect)->i32;fn GetDpiForWindow(w:H)->u32;fn SetWindowPos(w:H,after:H,x:i32,y:i32,cx:i32,cy:i32,flags:u32)->i32;
 fn ShowWindow(w:H,cmd:i32)->i32;fn SetForegroundWindow(w:H)->i32;fn EnableWindow(w:H,on:i32)->i32;fn SetWindowTextW(w:H,t:*const u16)->i32;fn SendMessageW(w:H,m:u32,a:usize,b:isize)->isize;fn PostMessageW(w:H,m:u32,a:usize,b:isize)->i32;
 fn InvalidateRect(w:H,r:*const Rect,erase:i32)->i32;fn RedrawWindow(w:H,r:*const Rect,region:H,flags:u32)->i32;fn BeginPaint(w:H,p:*mut PaintStruct)->H;fn EndPaint(w:H,p:*const PaintStruct)->i32;fn FillRect(dc:H,r:*const Rect,b:H)->i32;fn DrawTextW(dc:H,s:*const u16,n:i32,r:*mut Rect,flags:u32)->i32;
 fn LoadCursorW(i:H,name:*const u16)->H;fn LoadIconW(i:H,name:*const u16)->H;fn LoadImageW(i:H,name:*const u16,kind:u32,cx:i32,cy:i32,flags:u32)->H;fn DestroyIcon(icon:H)->i32;fn IsDialogMessageW(w:H,m:*mut MSG)->i32;fn SetScrollInfo(w:H,bar:i32,s:*const ScrollInfo,redraw:i32)->i32;fn GetScrollInfo(w:H,bar:i32,s:*mut ScrollInfo)->i32;
 fn SetTimer(w:H,id:usize,ms:u32,cb:H)->usize;fn KillTimer(w:H,id:usize)->i32;fn MonitorFromWindow(w:H,flags:u32)->H;fn GetMonitorInfoW(m:H,i:*mut MonitorInfo)->i32;fn GetSystemMetrics(i:i32)->i32;fn SystemParametersInfoW(action:u32,param:u32,value:H,flags:u32)->i32;
}
#[link(name="gdi32")]extern "system"{
 fn CreateSolidBrush(c:u32)->H;fn CreatePen(style:i32,width:i32,color:u32)->H;fn SelectObject(dc:H,o:H)->H;fn DeleteObject(o:H)->i32;fn RoundRect(dc:H,l:i32,t:i32,r:i32,b:i32,w:i32,h:i32)->i32;
 fn Ellipse(dc:H,l:i32,t:i32,r:i32,b:i32)->i32;fn SetBkMode(dc:H,m:i32)->i32;fn SetBkColor(dc:H,color:u32)->u32;fn SetTextColor(dc:H,color:u32)->u32;fn CreateFontW(height:i32,width:i32,esc:i32,orient:i32,weight:i32,italic:u32,underline:u32,strike:u32,charset:u32,out:u32,clip:u32,quality:u32,pitch:u32,face:*const u16)->H;
 fn CreateCompatibleDC(dc:H)->H;fn DeleteDC(dc:H)->i32;fn GetClipBox(dc:H,r:*mut Rect)->i32;fn SetViewportOrgEx(dc:H,x:i32,y:i32,old:*mut Point)->i32;fn GdiFlush()->i32;fn BitBlt(dst:H,x:i32,y:i32,w:i32,h:i32,src:H,sx:i32,sy:i32,rop:u32)->i32;fn CreateDIBSection(dc:H,bi:*const BitmapInfo,usage:u32,bits:*mut H,section:H,offset:u32)->H;
}
#[link(name="msimg32")]extern "system"{fn AlphaBlend(dst:H,x:i32,y:i32,w:i32,h:i32,src:H,sx:i32,sy:i32,sw:i32,sh:i32,b:Blend)->i32;}
#[link(name="comctl32")]extern "system"{fn InitCommonControlsEx(c:*const Icc)->i32;
 fn SetWindowSubclass(w:H,proc:Option<unsafe extern "system" fn(H,u32,usize,isize,usize,usize)->isize>,id:usize,data:usize)->i32;
 fn DefSubclassProc(w:H,m:u32,a:usize,b:isize)->isize;
 fn RemoveWindowSubclass(w:H,proc:Option<unsafe extern "system" fn(H,u32,usize,isize,usize,usize)->isize>,id:usize)->i32;
}
#[link(name="advapi32")]extern "system"{fn RegGetValueW(key:H,sub:*const u16,name:*const u16,flags:u32,typ:*mut u32,data:H,bytes:*mut u32)->i32;}
// Public UxTheme API, with normal OS theme fallback if a dark class is unavailable.
#[link(name="uxtheme")]extern "system"{fn SetWindowTheme(w:H,subapp:*const u16,subids:*const u16)->i32;}
#[link(name="dwmapi")]extern "system"{fn DwmSetWindowAttribute(w:H,a:u32,b:*const c_void,n:u32)->i32;fn DwmExtendFrameIntoClientArea(w:H,m:*const Margins)->i32;fn DwmIsCompositionEnabled(on:*mut i32)->i32;}
// Read actual process counters only while the settings performance page is shown.
#[repr(C)]struct ProcessMemoryCountersEx{cb:u32,page_fault_count:u32,peak_working_set_size:usize,working_set_size:usize,quota_peak_paged_pool_usage:usize,quota_paged_pool_usage:usize,quota_peak_non_paged_pool_usage:usize,quota_non_paged_pool_usage:usize,pagefile_usage:usize,peak_pagefile_usage:usize,private_usage:usize}
#[link(name="kernel32")]extern "system"{fn GetCurrentProcess()->H;}
// PSAPI v1 system export accepts PROCESS_MEMORY_COUNTERS_EX by cb. This avoids
// redeclaring the older-size K32 benchmark signature in an unrelated module.
#[link(name="psapi")]extern "system"{fn GetProcessMemoryInfo(process:H,counters:*mut ProcessMemoryCountersEx,bytes:u32)->i32;}
fn read_process_memory()->Option<(usize,usize)>{unsafe{let mut m:ProcessMemoryCountersEx=std::mem::zeroed();m.cb=std::mem::size_of::<ProcessMemoryCountersEx>()as u32;let size=m.cb;if GetProcessMemoryInfo(GetCurrentProcess(),&mut m,size)==0{None}else{Some((m.private_usage,m.working_set_size))}}}
fn mib_text(value:Option<usize>)->String{value.map(|n|format!("{:.1} MiB",n as f64/(1024.*1024.))).unwrap_or_else(||"—".into())}
fn rect(r:DipRect)->Rect{Rect::new(r.x,r.y,r.w,r.h)}
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
unsafe fn control_theme(w:H,dark:bool,class:&str){
 if w.is_null(){return}if dark{if SetWindowTheme(w,wide(class).as_ptr(),null())<0{let _=SetWindowTheme(w,null(),null());}}else{let _=SetWindowTheme(w,null(),null());}
}
fn rgb(r:u8,g:u8,b:u8)->u32{u32::from(r)|(u32::from(g)<<8)|(u32::from(b)<<16)}
fn system_high_contrast()->bool{unsafe{let mut hc=HighContrast{size:std::mem::size_of::<HighContrast>()as u32,flags:0,scheme:null_mut()};SystemParametersInfoW(0x42,hc.size,(&mut hc as *mut HighContrast).cast(),0)!=0&&hc.flags&1!=0}}
fn light_system()->bool{unsafe{let mut v=1u32;let mut n=4u32;let key=0x80000001u32 as i32 as isize as H;let r=RegGetValueW(key,wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize").as_ptr(),wide("AppsUseLightTheme").as_ptr(),0x10,null_mut(),(&mut v as *mut u32).cast(),&mut n);r!=0||v!=0}}
// Mica (Alt) is an opaque compositor-owned material, not a desktop screenshot
// or an app-managed blur. Respect user transparency/high contrast.
fn allow_system_glass()->bool{unsafe{
 let mut ver:OsVersionInfoEx=std::mem::zeroed();ver.size=std::mem::size_of::<OsVersionInfoEx>()as u32;
 // Windows 11 22H2 workstation only: Server and remote sessions may accept the
 // backdrop attribute but produce an unreadable or opaque composition fallback.
 if RtlGetVersion(&mut ver)<0||ver.major!=10||ver.build<22621||ver.product!=1||GetSystemMetrics(0x1000)!=0||GetSystemMetrics(0x2001)!=0{return false}
 let mut comp=0i32;if DwmIsCompositionEnabled(&mut comp)<0||comp==0{return false}
 if system_high_contrast(){return false}
 let mut v=1u32;let mut n=4u32;let key=0x80000001u32 as i32 as isize as H;
 let rc=RegGetValueW(key,wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize").as_ptr(),wide("EnableTransparency").as_ptr(),0x10,null_mut(),(&mut v as *mut u32).cast(),&mut n);
 // A clean profile can have no explicit preference. The OS default is on;
 // an explicit zero or an unexpected read error must use opaque surfaces.
 match rc{0=>v!=0,2|3=>true,_=>false}
}}
unsafe fn system_backdrop(w:H,requested:bool)->bool{
 // Public DWMWA_SYSTEMBACKDROP_TYPE (build 22621+): Mica Alt = 4,
 // ordinary Mica = 2. Never use private composition attributes or Acrylic.
 // Unsupported systems stay on the fully opaque native painting path.
 const SYSTEM_BACKDROP:u32=38;let none=1i32;
 if requested{
  for kind in [4i32,2]{
   if DwmSetWindowAttribute(w,SYSTEM_BACKDROP,(&kind as *const i32).cast(),4)>=0{
    let all=Margins{left:-1,right:-1,top:-1,bottom:-1};
    if DwmExtendFrameIntoClientArea(w,&all)>=0{return true}
   }
  }
 }
 let _=DwmSetWindowAttribute(w,SYSTEM_BACKDROP,(&none as *const i32).cast(),4);
 let zero=Margins{left:0,right:0,top:0,bottom:0};let _=DwmExtendFrameIntoClientArea(w,&zero);false
}
// Mica does not need translucent child controls. Render content exactly once
// against its fixed solid palette, then mark it opaque; only semantic
// foundation gutters reveal the DWM material. No RGB/color-key heuristic.
const GLASS_FALLBACK:u32=0x8185;const REVEAL_FOCUS:u32=0x8186;
const A_BASE:u32=0;const A_SURFACE:u32=114;const A_CARD:u32=152;
const A_BORDER:u32=132;const A_SELECTED:u32=180;const A_STATUS:u32=152;
fn alpha_color(a:u32)->u32{a|(a<<8)|(a<<16)}
thread_local!{static GLASS_PASS:std::cell::Cell<u8>=const{std::cell::Cell::new(0)};}
fn in_glass_pass()->bool{GLASS_PASS.with(|p|p.get()!=0)}
fn mask_pass()->bool{GLASS_PASS.with(|p|p.get()==2)}
struct PaintPass(u8);
impl PaintPass{fn set(pass:u8)->Self{Self(GLASS_PASS.with(|p|p.replace(pass)))}}
impl Drop for PaintPass{fn drop(&mut self){GLASS_PASS.with(|p|p.set(self.0));}}
#[cfg(test)]fn glass_pixel(px:u32,mask:u32)->u32{
 let c=px&0x00ff_ffff;let a=(mask&255).max((mask>>8)&255).max((mask>>16)&255);
 let prem=|n:u32|(((c>>n)&255)*a+127)/255;
 (a<<24)|(prem(16)<<16)|(prem(8)<<8)|prem(0)
}
fn dib_bgr(c:u32)->u32{((c&255)<<16)|(c&0x00ff00)|((c>>16)&255)}
struct Scratch{dc:H,bm:H,old:H,bits:*mut u32}
impl Scratch{unsafe fn new(dst:H,w:i32,h:i32)->Option<Self>{
 let dc=CreateCompatibleDC(dst);if dc.is_null(){return None}
 let bi=BitmapInfo{header:BitmapHeader{size:std::mem::size_of::<BitmapHeader>()as u32,width:w,height:-h,planes:1,bpp:32,compression:0,image_size:0,xppm:0,yppm:0,used:0,important:0},color:0};
 let mut bits:H=null_mut();let bm=CreateDIBSection(dc,&bi,0,&mut bits,null_mut(),0);
 if bm.is_null()||bits.is_null(){if !bm.is_null(){DeleteObject(bm);}DeleteDC(dc);return None}
 let old=SelectObject(dc,bm);if old.is_null()||old as isize==-1{DeleteObject(bm);DeleteDC(dc);return None}
 Some(Self{dc,bm,old,bits:bits.cast()})
}}
impl Drop for Scratch{fn drop(&mut self){unsafe{SelectObject(self.dc,self.old);DeleteObject(self.bm);DeleteDC(self.dc);}}}
// Set alpha by geometry after the only GDI pass. GDI is permitted to write
// RGB without alpha; force solid content to 255 and clear the Mica gutters
// to premultiplied transparent black. Span union avoids a rectangle scan per
// pixel, handles clipping, scrolling, overlapping/touching content blocks.
fn finish_mica_pixels(pixels:&mut [u32],tile:Rect,regions:Option<&[Rect]>){
 let Some(regions)=regions else{for px in pixels{*px|=0xff00_0000;}return};
 let w=tile.w()as usize;
 if w==0{return}
 let mut spans=Vec::with_capacity(regions.len());
 for (dy,row) in pixels.chunks_exact_mut(w).enumerate(){
  spans.clear();
  let y=tile.t+dy as i32;
  for r in regions{if y>=r.t&&y<r.b{
   let l=r.l.max(tile.l);let right=r.r.min(tile.r);if l<right{spans.push(((l-tile.l)as usize,(right-tile.l)as usize));}
  }}
  spans.sort_unstable();
  let mut cursor=0usize;
  for &(l,r) in &spans{
   if l>cursor{row[cursor..l].fill(0);}
   for pixel in &mut row[cursor.max(l)..r.max(cursor)]{*pixel|=0xff00_0000;}
   cursor=cursor.max(r);
  }
  row[cursor..].fill(0);
 }
}
// A single real DIB per dirty tile, capped at 4 MiB. No desktop capture,
// retained full-window texture or second paint pass/mask allocation.
unsafe fn paint_argb_regions<F:FnMut(H,Rect)>(dst:H,client:Rect,dirty:Rect,matte:u32,regions:Option<&[Rect]>,mut draw:F)->bool{
 let q=intersect(dirty,client);
 if q.w()<=0||q.h()<=0{return true}
 let cap=1024usize*1024;let w=q.w()as usize;if w>cap{return false}
 let rows=(cap/w).min(q.h()as usize) as i32;if rows<=0{return false}
 let mut top=q.t;
 while top<q.b{
  let tile=Rect{t:top,b:(top+rows).min(q.b),..q};
  let Some(n)=w.checked_mul(tile.h()as usize)else{return false};
  let Some(rgb)=Scratch::new(dst,tile.w(),tile.h())else{return false};
  std::slice::from_raw_parts_mut(rgb.bits,n).fill(dib_bgr(matte));
  if SetViewportOrgEx(rgb.dc,-tile.l,-tile.t,null_mut())==0{return false}
  {let _scope=PaintPass::set(1);draw(rgb.dc,tile);if GdiFlush()==0{return false}}
  finish_mica_pixels(std::slice::from_raw_parts_mut(rgb.bits,n),tile,regions);
  if SetViewportOrgEx(rgb.dc,0,0,null_mut())==0||BitBlt(dst,tile.l,tile.t,tile.w(),tile.h(),rgb.dc,0,0,0x00cc0020)==0{return false}
  top=tile.b;
 }true
}
unsafe fn paint_argb<F:FnMut(H)>(dst:H,client:Rect,dirty:Rect,matte:u32,mut draw:F)->bool{
 paint_argb_regions(dst,client,dirty,matte,None,|dc,_|draw(dc))
}
// The owner-draw HDC already has the native control's clipping region.
// Its logical bounding box is sufficient to bound temporary pixels; BitBlt
// still observes the exact native clip, including holes and child exclusion.
unsafe fn dc_dirty_rect(dc:H,client:Rect)->Rect{
 let mut q=Rect::default();
 match GetClipBox(dc,&mut q){1=>Rect::default(),2|3=>intersect(q,client),_=>client}
}
fn mica_content_regions(st:&State,main:bool)->Vec<Rect>{
 if main{
  // Header and footer own stable text backgrounds, and the whole preview
  // column/row is one solid content layer rather than separate text boxes.
  let sh=&st.shell;
  let mut regions=Vec::with_capacity(4);
  let q=|r:DipRect|st.pr(rect(r));
  for r in [sh.header,sh.footer,sh.dirty]{if !r.is_empty(){regions.push(q(r));}}
  let mut body:Option<Rect>=None;
  for r in [sh.preview_card,sh.badge,sh.name,sh.info,sh.hint]{
   if r.is_empty(){continue}
   let r=q(r);
   body=Some(match body{None=>r,Some(b)=>Rect{l:b.l.min(r.l),t:b.t.min(r.t),r:b.r.max(r.r),b:b.b.max(r.b)}});
  }
  if let Some(b)=body{regions.push(b);}
  regions
 }else{
  // Every current page's text/dynamic fields are in solid cards. Protect any
  // future detached labels explicitly; native child HWNDs paint opaque too.
  let mut regions:Vec<Rect>=st.page.panels.iter().map(|&r|st.panel_rect(rect(r))).collect();
  let fits=|a:Rect,b:Rect|a.l>=b.l&&a.t>=b.t&&a.r<=b.r&&a.b<=b.b;
  for dip in st.page.texts.iter().map(|t|t.rect).chain(st.page.dynamic.iter().map(|&(_,r)|r)){
   if dip.is_empty(){continue}
   let r=st.panel_rect(rect(dip));
   if !regions.iter().any(|&b|fits(r,b)){regions.push(r);}
  }
  regions
 }
}
unsafe fn paint_glass(st:&State,dst:H,client:Rect,dirty:Rect,main:bool)->bool{
 let regions=mica_content_regions(st,main);
 // The prefilled DIB already supplies an opaque palette matte. Do not paint
 // the fallback gradient into regions that will immediately be cleared.
 paint_argb_regions(dst,client,dirty,st.pal.base,Some(&regions),|mem,tile|if main{st.main_paint(mem,client,tile,true)}else{st.panel_paint(mem,client,tile,true)})
}
// Keep native controls, input, tab/focus, accessibility and native owner draw.
// The closed combo and trackbar paint their native geometry on a solid surface;
// nested WM_DRAWITEM inside WM_PRINTCLIENT does not allocate another DIB.
unsafe extern "system" fn glass_child(w:H,m:u32,a:usize,b:isize,id:usize,data:usize)->isize{
 if m==WM_NCDESTROY{RemoveWindowSubclass(w,Some(glass_child),id);return DefSubclassProc(w,m,a,b)}
 // A pressed native card/trackbar is a direct interaction, not a scroll
 // request. Stop at the actual displayed geometry before USER handles mouse
 // activation/down and possibly assigns focus; never jump to pending target
 // between mouse-down and mouse-up.
 if data!=0&&matches!(m,0x21|0x201|0x203|0x204|0x206|0x207|0x209|0x20b|0x20d){
  let cell=&*(data as *const RefCell<State>);
  if let Ok(mut st)=cell.try_borrow_mut(){if GetParent(w)==st.panel{
   let _=st.take_scroll_target();st.wheel_remainder=0;
   st.mouse_focus_child=if GetWindowLongPtrW(w,-16)as u32&WS_TABSTOP!=0{w}else{null_mut()};
  }}
 }
 if data!=0&&matches!(m,0x202|0x205|0x208|0x20c|0x1f|0x215){
  let result=DefSubclassProc(w,m,a,b);
  if IsWindow(w)!=0{
   let cell=&*(data as *const RefCell<State>);
   if let Ok(mut st)=cell.try_borrow_mut(){if st.mouse_focus_child==w{st.mouse_focus_child=null_mut();}}
  }
  return result
 }
 if m==0x7||m==0x8{
  let result=DefSubclassProc(w,m,a,b);
  InvalidateRect(w,null(),0);
  if m==0x7{
   // Mouse-origin focus may land on a partially clipped card. Do not scroll
   // it away under the pointer before the native click finishes.
   let suppress=if data==0{false}else{
    let cell=&*(data as *const RefCell<State>);
    if let Ok(mut st)=cell.try_borrow_mut(){
     if st.mouse_focus_child==w{true}else{st.mouse_focus_child=null_mut();false}
    }else{false}
   };
   let parent=GetParent(w);if !suppress&&!parent.is_null(){PostMessageW(parent,REVEAL_FOCUS,0,0);}
  }
  return result
 }
 if m!=WM_PAINT||data==0{return DefSubclassProc(w,m,a,b)}
 let cell=&*(data as *const RefCell<State>);
 let Ok(st)=cell.try_borrow()else{
  let mut ps:PaintStruct=std::mem::zeroed();if !BeginPaint(w,&mut ps).is_null(){EndPaint(w,&ps);}InvalidateRect(w,null(),0);return 0
 };
 if !st.glass{return DefSubclassProc(w,m,a,b)}
 let mut ps:PaintStruct=std::mem::zeroed();let dc=BeginPaint(w,&mut ps);
 if !dc.is_null(){let mut rc=Rect::default();GetClientRect(w,&mut rc);
  let custom=w==st.child(LANGUAGE_ID)||w==st.child(OPACITY_ID);
  let dirty=if custom{ps.rect}else{rc};
  let ok=paint_argb(dc,rc,dirty,st.pal.surface,|mem|{
   if w==st.child(LANGUAGE_ID){st.combo_paint(mem,rc,w);}
   else if w==st.child(OPACITY_ID){st.trackbar_paint(mem,w);}
   else{DefSubclassProc(w,0x318,mem as usize,0x4|0x8);}
  });
  EndPaint(w,&ps);if !ok{PostMessageW(st.main,GLASS_FALLBACK,0,0);InvalidateRect(w,null(),0);}
 }0
}
#[derive(Clone,Copy)]struct Palette{base:u32,base2:u32,surface:u32,card:u32,border:u32,text:u32,muted:u32,accent:u32,selected:u32,pill:u32,pill_text:u32,disabled:u32}
impl Palette{fn get(dark:bool)->Self{if dark{Self{base:rgb(28,31,38),base2:rgb(35,42,52),surface:rgb(39,45,56),card:rgb(47,54,67),border:rgb(67,76,91),text:rgb(240,243,248),muted:rgb(170,180,197),accent:rgb(241,129,103),selected:rgb(74,53,52),pill:rgb(46,69,63),pill_text:rgb(133,220,175),disabled:rgb(100,111,130)}}else{Self{base:rgb(238,241,249),base2:rgb(225,231,245),surface:rgb(251,252,254),card:rgb(247,249,252),border:rgb(216,222,231),text:rgb(35,42,52),muted:rgb(91,105,122),accent:rgb(235,121,93),selected:rgb(255,240,234),pill:rgb(221,244,231),pill_text:rgb(31,121,78),disabled:rgb(157,168,181)}}}}
impl Palette{fn high_contrast()->Self{unsafe{let window=GetSysColor(5);let text=GetSysColor(8);let border=GetSysColor(18);Self{base:window,base2:window,surface:window,card:window,border,text,muted:text,accent:GetSysColor(13),selected:window,pill:window,pill_text:text,disabled:GetSysColor(17)}}}}
impl Palette{fn paint(self)->Self{if !mask_pass(){return self}let a=alpha_color;
 Self{base:a(A_BASE),base2:a(72),surface:a(A_SURFACE),card:a(A_CARD),border:a(A_BORDER),text:a(255),muted:a(255),accent:a(255),selected:a(A_SELECTED),pill:a(A_STATUS),pill_text:a(255),disabled:a(255)}
}}
unsafe fn solid(dc:H,r:Rect,c:u32){if r.w()<=0||r.h()<=0{return}let b=CreateSolidBrush(c);if !b.is_null(){FillRect(dc,&r,b);DeleteObject(b);}}
unsafe fn rounded(dc:H,r:Rect,fill:u32,line:u32,rad:i32,width:i32){if r.w()<=0||r.h()<=0{return}let b=CreateSolidBrush(fill);let p=CreatePen(0,width.max(1),line);if b.is_null()||p.is_null(){if !b.is_null(){DeleteObject(b);}if !p.is_null(){DeleteObject(p);}return}let ob=SelectObject(dc,b);let op=SelectObject(dc,p);RoundRect(dc,r.l,r.t,r.r,r.b,rad,rad);SelectObject(dc,op);SelectObject(dc,ob);DeleteObject(p);DeleteObject(b);}
unsafe fn dot(dc:H,r:Rect,c:u32){let p=CreatePen(0,1,c);let b=CreateSolidBrush(c);if !p.is_null()&&!b.is_null(){let op=SelectObject(dc,p);let ob=SelectObject(dc,b);Ellipse(dc,r.l,r.t,r.r,r.b);SelectObject(dc,ob);SelectObject(dc,op);}if !b.is_null(){DeleteObject(b);}if !p.is_null(){DeleteObject(p);}}
unsafe fn write(dc:H,s:&str,mut r:Rect,font:H,c:u32,flags:u32){if r.w()<=0||r.h()<=0{return}let old=if font.is_null(){null_mut()}else{SelectObject(dc,font)};SetBkMode(dc,1);SetTextColor(dc,c);let w=wide(s);DrawTextW(dc,w.as_ptr(),(w.len()-1)as i32,&mut r,flags|0x800);if !old.is_null(){SelectObject(dc,old);}}
const CENTER:u32=1|4|0x20|0x8000;const LEFT:u32=4|0x20|0x8000;const WRAP:u32=0x10;
// The gradient's strip colors/coordinates always derive from the full client.
// A dirty paint clips the original strips rather than stretching a new gradient.
unsafe fn gradient(dc:H,r:Rect,dirty:Rect,a:u32,b:u32){let strips=32;for i in 0..strips{let t=r.t+r.h()*i/strips;let bot=r.t+r.h()*(i+1)/strips;let q=intersect(Rect{l:r.l,t,r:r.r,b:bot},dirty);if q.w()<=0||q.h()<=0{continue}let c=|sh:u32|{let x=((a>>sh)&255)as i32;let y=((b>>sh)&255)as i32;(x+(y-x)*i/(strips-1))as u32};solid(dc,q,c(0)|(c(8)<<8)|(c(16)<<16));}}
struct State{
 main:H,panel:H,owner:H,instance:H,controls:Vec<(i32,H)>,applied:Settings,draft:Settings,live:LiveDraft,theme_draft:ThemeDraft,cursor_theme_status:ThemeStatus,theme_failed:bool,reset_after_recovery:bool,pref_pending:Option<Settings>,startup_pending:Option<bool>,action_failed:bool,save_failed:bool,retry_pending:bool,startup:bool,startup_draft:bool,paused:bool,quiet:bool,hint:String,fps:Option<f64>,elapsed:f64,frame_timing:Option<(f64,f64)>,disk_stats:Option<(u8,bool,u32,u64,u32)>,cache_ui:CacheUi,cleanup_request:Option<u32>,
 dpi:u32,icon_dpi:u32,title_icons:[H;2],dark:bool,high_contrast:bool,theme_override:Option<bool>,glass:bool,glass_wanted:bool,glass_fault:bool,glass_controls:bool,glass_override:Option<bool>,pal:Palette,font:H,small:H,bold:H,large:H,panel_brush:H,images:Vec<H>,image_bits:Vec<*const u32>,image_dc:H,mask_pet:Option<Scratch>,
 tab:Tab,scrolls:[i32;4],shell:v13::Shell,page:PageLayout,page_tab:Tab,pointer_preview:PointerPreview,cursor_previews:CursorPreviews,process_memory:Option<(usize,usize)>,memory_sampled:Option<std::time::Instant>,anim_timer:bool,scroll:i32,scroll_max:i32,total:i32,panel_w:i32,view_h:i32,wheel_remainder:i32,scroll_anim:Option<ScrollAnimation>,scroll_anim_timer:bool,scroll_motion_enabled:bool,mouse_focus_child:H
}
impl State{
 fn new(owner:H,instance:H,s:&Settings,paused:bool,startup:bool,hint:&str)->Self{let dark=!light_system();Self{main:null_mut(),panel:null_mut(),owner,instance,controls:vec![],applied:*s,draft:*s,live:LiveDraft::default(),theme_draft:ThemeDraft::default(),cursor_theme_status:ThemeStatus::initial(s),theme_failed:false,reset_after_recovery:false,pref_pending:None,startup_pending:None,action_failed:false,save_failed:false,retry_pending:false,startup,startup_draft:startup,paused,quiet:false,hint:hint.into(),fps:None,elapsed:0.,frame_timing:None,disk_stats:None,cache_ui:CacheUi::default(),cleanup_request:None,dpi:96,icon_dpi:0,title_icons:[null_mut();2],dark,high_contrast:false,theme_override:None,glass:false,glass_wanted:false,glass_fault:false,glass_controls:true,glass_override:None,pal:Palette::get(dark),font:null_mut(),small:null_mut(),bold:null_mut(),large:null_mut(),panel_brush:null_mut(),images:vec![],image_bits:vec![],image_dc:null_mut(),mask_pet:None,tab:Tab::Appearance,scrolls:[0;4],shell:v13::shell_layout(1020,740),page:v13::appearance_layout(772),page_tab:Tab::Appearance,pointer_preview:PointerPreview::default(),cursor_previews:CursorPreviews::default(),process_memory:None,memory_sampled:None,anim_timer:false,scroll:0,scroll_max:0,total:0,panel_w:0,view_h:600,wheel_remainder:0,scroll_anim:None,scroll_anim_timer:false,scroll_motion_enabled:false,mouse_focus_child:null_mut()}}
 // Load exact small/large raster sizes from the existing multi-resolution ICO.
 // These LoadImageW handles are owned, not LR_SHARED; replace only after the
 // HWND accepts the new icon, and release them when the settings window closes.
 unsafe fn sync_title_icons(&mut self){
  if self.main.is_null()||self.icon_dpi==self.dpi{return}
  let mut ready=true;
  for (kind,dip) in [(0usize,16),(1usize,32)]{
   let size=self.px(dip).max(1);
   let icon=LoadImageW(self.instance,APP_ICON as *const u16,1,size,size,0);
   if icon.is_null(){ready=false;continue}
   SendMessageW(self.main,WM_SETICON,kind,icon as isize);
   let old=std::mem::replace(&mut self.title_icons[kind],icon);
   if !old.is_null(){DestroyIcon(old);}
  }
  if ready{self.icon_dpi=self.dpi;}
 }
 fn tr<'a>(&self,z:&'a str,e:&'a str)->&'a str{if self.draft.english{e}else{z}}
 fn coat_name(&self,i:usize)->&'static str{if self.draft.english{COAT_EN[i.min(COAT_COUNT-1)]}else{COAT_ZH[i.min(COAT_COUNT-1)]}}
 fn px(&self,v:i32)->i32{((v as i64*self.dpi as i64+if v>=0{48}else{-48})/96)as i32}
 fn dip(&self,v:i32)->i32{((v as i64*96+self.dpi as i64/2)/self.dpi.max(1)as i64)as i32}
 fn pr(&self,r:Rect)->Rect{Rect{l:self.px(r.l),t:self.px(r.t),r:self.px(r.r),b:self.px(r.b)}}
 fn panel_rect(&self,r:Rect)->Rect{self.pr(Rect{l:r.l,t:r.t-self.scroll,r:r.r,b:r.b-self.scroll})}
 fn child(&self,id:i32)->H{self.controls.iter().find(|(i,_)|*i==id).map(|(_,h)|*h).unwrap_or(null_mut())}
 fn dirty(&self)->bool{!preferences_equal(&self.draft,&self.applied)||self.startup!=self.startup_draft||self.save_failed}
 fn apply_ready(&self)->bool{(self.pref_pending.is_none()&&!preferences_equal(&self.draft,&self.applied))||(self.startup_pending.is_none()&&self.startup!=self.startup_draft)||(self.save_failed&&!self.retry_pending&&self.pref_pending.is_none())}
 unsafe fn post(&self,id:usize,val:isize)->bool{PostMessageW(self.owner,APP,id,val)!=0}
 unsafe fn image_init(&mut self)->io::Result<()>{
  self.image_dc=CreateCompatibleDC(null_mut());if self.image_dc.is_null(){return Err(io::Error::last_os_error())}
  let bi=BitmapInfo{header:BitmapHeader{size:std::mem::size_of::<BitmapHeader>()as u32,width:160,height:-160,planes:1,bpp:32,compression:0,image_size:0,xppm:0,yppm:0,used:0,important:0},color:0};
  // All fifteen previews are produced on demand by the same CatPack-backed
  // native rig as the desktop and bake workers, not embedded BGRA images.
  let current=crate::settings_preview_worker::new_thumbnails_isolated()?;
  for b in current.iter(){
   if b.len()!=102400{return Err(io::Error::new(io::ErrorKind::InvalidData,"invalid settings preview"))}
   let mut dst:H=null_mut();let bm=CreateDIBSection(null_mut(),&bi,0,&mut dst,null_mut(),0);if bm.is_null()||dst.is_null(){if !bm.is_null(){DeleteObject(bm);}return Err(io::Error::last_os_error())}std::ptr::copy_nonoverlapping(b.as_ptr(),dst.cast::<u8>(),b.len());self.images.push(bm);self.image_bits.push(dst.cast::<u32>());
  }
  self.mask_pet=Scratch::new(null_mut(),160,160);if self.mask_pet.is_none(){self.glass_controls=false;}
  Ok(())
 }
 unsafe fn fonts(&mut self){let newfont=|height:i32,weight:i32|CreateFontW(-self.px(height),0,0,0,weight,0,0,0,1,0,0,5,0,wide("Microsoft YaHei UI").as_ptr());
  let new=[newfont(13,400),newfont(11,400),newfont(13,600),newfont(18,600)];let old=[self.font,self.small,self.bold,self.large];self.font=new[0];self.small=new[1];self.bold=new[2];self.large=new[3];
  for (_,h)in &self.controls{SendMessageW(*h,0x30,self.font as usize,0);}
  let lang=self.child(LANGUAGE_ID);if !lang.is_null(){SendMessageW(lang,0x153,0,self.px(23)as isize);SendMessageW(lang,0x153,usize::MAX,self.px(23)as isize);}
  for f in old{if !f.is_null(){DeleteObject(f);}}
 }
 unsafe fn paint_pet(&self,dc:H,i:usize,r:Rect){self.paint_pet_alpha(dc,i,r,255)}
 unsafe fn paint_pet_alpha(&self,dc:H,i:usize,r:Rect,alpha:u8){
  if i>=self.images.len()||self.image_dc.is_null()||r.w()<=0||r.h()<=0{return}
  let n=r.w().min(r.h());let x=r.l+(r.w()-n)/2;let y=r.t+(r.h()-n)/2;
  if mask_pass(){if let Some(mask)=&self.mask_pet{
   // This is the same alpha plane as the real avatar, including antialiasing,
   // not a white-RGB key. White fur, highlights and silhouette remain correct.
   GdiFlush();for (d,p) in std::slice::from_raw_parts_mut(mask.bits,160*160).iter_mut().zip(std::slice::from_raw_parts(self.image_bits[i],160*160)){let a=*p>>24;*d=(a<<24)|alpha_color(a);}
   AlphaBlend(dc,x,y,n,n,mask.dc,0,0,160,160,Blend{op:0,flags:0,alpha,format:1});GdiFlush();
  }return}
  let old=SelectObject(self.image_dc,self.images[i]);if !old.is_null()&&old as isize!=-1{AlphaBlend(dc,x,y,n,n,self.image_dc,0,0,160,160,Blend{op:0,flags:0,alpha,format:1});SelectObject(self.image_dc,old);}
 }
 unsafe fn make(&mut self,parent:H,id:i32,class:&str,text:&str,style:u32)->io::Result<()>{
  let h=CreateWindowExW(0,wide(class).as_ptr(),wide(text).as_ptr(),WS_CHILD|WS_VISIBLE|style,0,0,1,1,parent,id as usize as H,self.instance,null_mut());if h.is_null(){return Err(io::Error::last_os_error())}self.controls.push((id,h));Ok(())
 }
 unsafe fn init(&mut self,ptr:H)->io::Result<()>{
  let icc=Icc{size:std::mem::size_of::<Icc>()as u32,classes:0x4004};if InitCommonControlsEx(&icc)==0{return Err(io::Error::last_os_error())}
  for id in TAB_FIRST..=TAB_LAST{self.make(self.main,id,"BUTTON","",WS_TABSTOP|0xb)?;}
  for id in [PREVIEW_ID,PAUSE_ID]{self.make(self.main,id,"BUTTON","",WS_TABSTOP|0xb)?;}
  self.panel=CreateWindowExW(0x10000,wide(PANEL).as_ptr(),wide("").as_ptr(),WS_CHILD|WS_VISIBLE|WS_VSCROLL|WS_CLIPCHILDREN,0,0,1,1,self.main,null_mut(),self.instance,ptr);
  if self.panel.is_null(){return Err(io::Error::last_os_error())}
  // Creation order is the dialog tab order: top tabs, preview actions,
  // current page in top-to-bottom reading order, then the shared footer.
  // Inactive page HWNDs are hidden rather than cloned, removed or recreated.
  for i in 0..COAT_COUNT as i32{self.make(self.panel,CARD_FIRST+i,"BUTTON","",WS_TABSTOP|0xb)?;}
  for i in 0..3{self.make(self.panel,SIZE_FIRST+i,"BUTTON","",WS_TABSTOP|0xb)?;}
  self.make(self.panel,OPACITY_ID,"msctls_trackbar32","",WS_TABSTOP|0x10)?;
  self.make(self.panel,RESTORE_CURSOR_ID,"BUTTON","",WS_TABSTOP|0xb)?;
  self.make(self.panel,CURSOR_THEME_ID,"BUTTON","",WS_TABSTOP|0xb)?;
  self.make(self.panel,CURSOR_THEME_STATUS_ID,"STATIC","",0xd)?;
  for id in pointer_page::ROLE_FIRST..=pointer_page::ROLE_LAST{self.make(self.panel,id,"BUTTON","",WS_TABSTOP|0xb)?;}
  for i in 0..3{self.make(self.panel,POINTER_FIRST+i,"BUTTON","",WS_TABSTOP|0xb)?;}
  self.make(self.panel,SHAPES_ID,"BUTTON","",WS_TABSTOP|0xb)?;
  for id in pointer_page::SIZE_FIRST..=pointer_page::SIZE_LAST{self.make(self.panel,id,"BUTTON","",WS_TABSTOP|0xb)?;}
  for id in EXTRA_FIRST..=EXTRA_LAST{self.make(self.panel,id,"BUTTON","",WS_TABSTOP|0xb)?;}
  for id in TIGHT_FIRST..=TIGHT_LAST{self.make(self.panel,id,"BUTTON","",WS_TABSTOP|0xb)?;}
  self.make(self.panel,CLEAR_CACHE_ID,"BUTTON","",WS_TABSTOP|0xb)?;
  for i in 0..3{self.make(self.panel,RATE_FIRST+i,"BUTTON","",WS_TABSTOP|0xb)?;}
  for id in [CACHE_LIVE_ID,BAKED_ID,CACHE_INSTANT_ID,STARTUP_ID,UPDATES_ID]{self.make(self.panel,id,"BUTTON","",WS_TABSTOP|0xb)?;}
  for id in FOOTER_TOGGLES{self.make(self.main,id,"BUTTON","",WS_TABSTOP|0xb)?;}
  // Keep actual native combo and string list for accessibility and input.
  self.make(self.main,LANGUAGE_ID,"COMBOBOX","",WS_TABSTOP|3|0x10|0x200|WS_VSCROLL)?;
  for id in [RESET_ID,APPLY_ID]{self.make(self.main,id,"BUTTON","",WS_TABSTOP|0xb)?;}
  let bar=self.child(OPACITY_ID);SendMessageW(bar,0x406,1,(100<<16)|10);SendMessageW(bar,0x404,0,10);
  let lang=self.child(LANGUAGE_ID);for t in ["简体中文","English"]{SendMessageW(lang,0x143,0,wide(t).as_ptr()as isize);}
  for (_,h) in &self.controls{if SetWindowSubclass(*h,Some(glass_child),1,ptr as usize)==0{self.glass_controls=false;}}
  // Retain any successful subclasses even in the opaque fallback; they still
  // provide focus-driven scrolling and focus repaint.
  
  self.image_init()?;self.dpi=GetDpiForWindow(self.main).max(96);self.sync_title_icons();self.fonts();self.theme(true);self.sync();self.layout();SetTimer(self.main,2,1000,null_mut());Ok(())
 }
 fn label(&self,id:i32)->String{match id{
  TAB_FIRST..=TAB_LAST=>[self.tr("外观","Appearance"),self.tr("指针","Pointer"),self.tr("互动","Interaction"),self.tr("性能","Performance")][(id-TAB_FIRST)as usize].into(),
  pointer_page::ROLE_FIRST..=pointer_page::ROLE_LAST=>pointer_page::role_label((id-pointer_page::ROLE_FIRST)as usize,self.draft.english).into(),
  pointer_page::SIZE_FIRST..=pointer_page::SIZE_LAST=>format!("{} DIP",[32,48,64][(id-pointer_page::SIZE_FIRST)as usize]),
  CARD_FIRST..=CARD_LAST=>self.coat_name((id-CARD_FIRST)as usize).into(),
  POINTER_FIRST..=2122=>[self.tr("激光光标","Laser cursor"),self.tr("系统指针","System pointer"),self.tr("系统+红点","Pointer + dot")][(id-POINTER_FIRST)as usize].into(),
  SIZE_FIRST..=2132=>["55","78","116"][(id-SIZE_FIRST)as usize].into(),
  RATE_FIRST..=2142=>[self.tr("自动高刷","Auto refresh"),"60 FPS","30 FPS"][(id-RATE_FIRST)as usize].into(),
  SHAPES_ID=>self.tr("自适应指针形状","Adaptive pointer shapes").into(),SOUNDS_ID=>self.tr("宠物音效","Animal sounds").into(),CACHE_LIVE_ID=>self.tr("实时渲染（不落盘）","Live render (no disk cache)").into(),BAKED_ID=>self.tr("完整帧烘焙（低 CPU）","Full frame bake (low CPU)").into(),CACHE_INSTANT_ID=>self.tr("即时按需缓存","On-demand disk cache").into(),EXTRA_FIRST..=EXTRA_LAST=>[
   self.tr("暂停快捷键 Ctrl+Alt+P","Pause hotkey Ctrl+Alt+P"),self.tr("录屏时隐藏宠物","Exclude pet from supported capture"),self.tr("弹性逗猫棒","Elastic cat wand"),self.tr("真实落脚爪印","Gait contact pawprints"),self.tr("原创生活动作（黑猫/橘猫实验）","Original life actions (black/orange cats experiment)"),self.tr("增强文字与候选框避让","Advanced text/context avoidance"),self.tr("情境拖拽识别","Context-sensitive dragging")][(id-EXTRA_FIRST)as usize].into(),QUIET_ID=>self.tr("全屏 / 游戏自动静默","Auto-Quiet in Fullscreen/Games").into(),STARTUP_ID=>self.tr("开机静默自启","Launch silently at login").into(),
  TIGHT_FIRST..=TIGHT_LAST=>[
   self.tr("紧密跟随","Tight Follow"),
   self.tr("坐姿后直接跟随","Follow Directly After Sitting"),
   self.tr("趴姿后直接跟随","Follow Directly After Lying"),
   self.tr("睡醒后跳过伸展和慢追","Skip Stretch and Slow Follow on Wake"),
   self.tr("停步后就近休息","Rest Nearby After Stopping"),
   self.tr("眩晕转圈时继续跟随","Keep Following While Dizzy"),
   self.tr("三花德文加快下板","Devon Leaves the Board Faster")
  ][(id-TIGHT_FIRST) as usize].into(),
  CURSOR_THEME_ID=>self.tr("使用 ChasePaw 指针主题","Use ChasePaw pointer theme").into(),RESTORE_CURSOR_ID=>self.tr("一键恢复系统指针","Restore system pointer").into(),CURSOR_THEME_STATUS_ID=>self.cursor_theme_status_text().into(),
  CLEAR_CACHE_ID=>if self.cache_ui.cleanup.running(){self.tr("正在清理…","Clearing…").into()}else{self.tr("清理全部帧缓存","Clear all caches").into()},
   ENHANCED_ID=>self.tr("互动增强（实验）","Enhanced interactions (experimental)").into(),UPDATES_ID=>self.tr("更新提醒","Update notifications").into(),RESET_ID=>self.tr("恢复默认","Reset defaults").into(),APPLY_ID=>if self.save_failed&&preferences_equal(&self.draft,&self.applied){self.tr("重试保存","Retry save").into()}else{self.tr("应用","Apply").into()},PREVIEW_ID=>self.tr("试听音效","Test sound").into(),PAUSE_ID=>if self.paused{self.tr("恢复","Resume").into()}else{self.tr("暂停","Pause").into()},_=>String::new()}}
 fn on(&self,id:i32)->bool{match id{
  TAB_FIRST..=TAB_LAST=>id==TAB_FIRST+self.tab.index()as i32,
  pointer_page::ROLE_FIRST..=pointer_page::ROLE_LAST|pointer_page::SIZE_FIRST..=pointer_page::SIZE_LAST=>self.pointer_preview.is_selected(id),CARD_FIRST..=CARD_LAST=>self.draft.coat as i32==id-CARD_FIRST,POINTER_FIRST..=2122=>self.draft.pointer as i32==id-POINTER_FIRST,SIZE_FIRST..=2132=>id==SIZE_FIRST+match self.draft.size{55=>0,116=>2,_=>1},RATE_FIRST..=2142=>self.draft.rate as i32==id-RATE_FIRST,SHAPES_ID=>self.draft.shapes,SOUNDS_ID=>self.draft.sounds,CACHE_LIVE_ID=>self.draft.cache_mode()==0,BAKED_ID=>self.draft.cache_mode()==1,CACHE_INSTANT_ID=>self.draft.cache_mode()==2,EXTRA_FIRST..=EXTRA_LAST=>self.draft.fun_options()[(id-EXTRA_FIRST)as usize],QUIET_ID=>self.draft.auto_quiet,STARTUP_ID=>self.startup_draft,UPDATES_ID=>self.draft.updates,ENHANCED_ID=>self.draft.enhanced_interaction,CURSOR_THEME_ID=>self.draft.cursor_theme,TIGHT_FIRST..=TIGHT_LAST=>self.draft.tight_options()[(id-TIGHT_FIRST)as usize],_=>false}}
 fn access_name(&self,id:i32)->String{
  let label=if id==OPACITY_ID{self.tr("透明度","Opacity").into()}else{self.label(id)};
  // The owner's painted text remains unchanged. Supply the native control name
  // with its current state instead of leaving an owner-drawn switch ambiguous.
  if id==CURSOR_THEME_ID||TOGGLES.contains(&id)||(TIGHT_FIRST..=TIGHT_LAST).contains(&id)||(EXTRA_FIRST..=EXTRA_LAST).contains(&id){format!("{}: {}",label,if self.on(id){self.tr("开启","On")}else{self.tr("关闭","Off")})}
  else if CACHE_CHOICES.contains(&id)||(CARD_FIRST..=CARD_LAST).contains(&id)||(POINTER_FIRST..=POINTER_FIRST+2).contains(&id)||(SIZE_FIRST..=SIZE_FIRST+2).contains(&id)||(RATE_FIRST..=RATE_FIRST+2).contains(&id)||(TAB_FIRST..=TAB_LAST).contains(&id)||(pointer_page::ROLE_FIRST..=pointer_page::ROLE_LAST).contains(&id)||(pointer_page::SIZE_FIRST..=pointer_page::SIZE_LAST).contains(&id){if self.on(id){format!("{}: {}",label,self.tr("已选","Selected"))}else{label}}
  else{label}
 }
 unsafe fn sync_name(&self,id:i32){let h=self.child(id);if !h.is_null(){SetWindowTextW(h,wide(&self.access_name(id)).as_ptr());}}
 fn cache_mode_locked(&self)->bool{self.cleanup_request.is_some()||self.cache_ui.cleanup.running()}
 unsafe fn sync_cache_controls(&self){
  let locked=self.cache_mode_locked();
  for id in CACHE_CHOICES{EnableWindow(self.child(id),(!locked)as i32);}
  EnableWindow(self.child(CLEAR_CACHE_ID),(!locked&&self.pref_pending.is_none())as i32);
  self.sync_name(CLEAR_CACHE_ID);
  InvalidateRect(self.child(CLEAR_CACHE_ID),null(),0);
  if self.tab==Tab::Performance{
   for id in CACHE_CHOICES{InvalidateRect(self.child(id),null(),0);}
   self.invalidate_dynamic(DynamicField::CacheCleanupStatus);
  }
 }
 unsafe fn request_disk_cleanup(&mut self){
  if self.cache_mode_locked()||self.pref_pending.is_some(){return}
  if let Some(serial)=next_live_serial(){
   if self.post(CLEAR_CACHE_REQUEST,serial as isize){self.cleanup_request=Some(serial);self.sync_cache_controls();return;}
  }
  self.cache_ui.cleanup=CacheCleanupUi::Failed(self.tr("无法发起清理请求，请重试。","Cannot request cache cleanup. Retry.").to_owned());
  self.sync_cache_controls();
 }
 unsafe fn set_cache_ui(&mut self,value:&CacheUi){
  let overview_changed=self.cache_ui.overview!=value.overview||self.cache_ui.overview_pending!=value.overview_pending;
  let cleanup_changed=self.cache_ui.cleanup!=value.cleanup;
  if !overview_changed&&!cleanup_changed{return}
  self.cache_ui=value.clone();
  if cleanup_changed{self.sync_cache_controls();}
  if overview_changed&&self.tab==Tab::Performance{self.invalidate_dynamic(DynamicField::DiskCacheOverview);}
 }

 fn cursor_theme_status_text(&self)->&'static str{if self.theme_draft.pending.is_some(){self.tr("等待确认或恢复完成…","Waiting for confirmation or recovery…")}else if self.theme_failed&&!self.cursor_theme_status.warning(){self.tr("指针主题操作未完成，请重试。","Pointer theme change failed. Please retry.")}else{self.cursor_theme_status.label(self.draft.english)}}
 unsafe fn sync_cursor_theme(&self){
  let pending=self.theme_draft.pending.is_some();let available=!pending&&!self.live.waiting(4);
  for id in THEME_CONTROLS{self.sync_name(id);InvalidateRect(self.child(id),null(),0);}
  for id in [CURSOR_THEME_ID,RESTORE_CURSOR_ID]{EnableWindow(self.child(id),available as i32);}
  for id in POINTER_FIRST..=POINTER_FIRST+2{EnableWindow(self.child(id),(!pending)as i32);}
  let reset_needs_recovery=self.draft.cursor_theme||matches!(self.cursor_theme_status,ThemeStatus::Active|ThemeStatus::Conflict|ThemeStatus::RecoveryFailed);
  EnableWindow(self.child(RESET_ID),(!pending&&(!reset_needs_recovery||available))as i32);
 }
 unsafe fn request_cursor_theme(&mut self,op:ThemeOp)->bool{
  if self.theme_draft.pending.is_some()||self.live.waiting(4){return false}
  if let Some(serial)=next_theme_serial(){if let Some(raw)=encode_theme_request(op,serial){if self.post(THEME_REQUEST,raw){self.theme_draft.pending=Some((serial,op));self.sync_cursor_theme();return true;}}}
  self.theme_failed=true;self.sync_cursor_theme();false
 }
 unsafe fn ack_cursor_theme(&mut self,serial:u32,s:&Settings,outcome:ThemeOutcome,status:ThemeStatus){
  let old=self.draft;if let Some(outcome)=self.theme_draft.ack(&mut self.applied,&mut self.draft,serial,s,outcome){
   self.cursor_theme_status=status;match outcome{ThemeOutcome::Failed=>self.theme_failed=true,ThemeOutcome::Succeeded=>self.theme_failed=false,ThemeOutcome::Cancelled=>{}}
   self.sync_appearance(4,&old);InvalidateRect(self.main,null(),0);
   let complete_reset=std::mem::take(&mut self.reset_after_recovery)&&outcome==ThemeOutcome::Succeeded;if complete_reset{self.reset_defaults();self.sync();}
  }
 }
 unsafe fn reset_defaults(&mut self){let defaults=Settings::default();self.action_failed=false;let mut any_failed=false;for w in 1..=4{self.live_change(w,appearance_value(&defaults,w).unwrap());any_failed|=self.action_failed;}self.action_failed=any_failed;let mode=self.draft.cache_mode();copy_preferences(&mut self.draft,&defaults);if self.cache_mode_locked(){self.draft.set_cache_mode(mode);}self.startup_draft=false;}
 unsafe fn set_cursor_theme_status(&mut self,status:ThemeStatus){if self.cursor_theme_status!=status{self.cursor_theme_status=status;self.sync_cursor_theme();}}
 unsafe fn sync(&mut self){
  for(id,_)in &self.controls{if *id!=LANGUAGE_ID{self.sync_name(*id);}}
  SendMessageW(self.child(LANGUAGE_ID),0x14e,self.draft.english as usize,0);SendMessageW(self.child(OPACITY_ID),0x405,1,self.draft.opacity as isize);
  EnableWindow(self.child(SHAPES_ID),(self.draft.pointer==PointerMode::Laser)as i32);self.sync_cursor_theme();self.sync_cache_controls();
  for id in TIGHT_FIRST..=TIGHT_LAST{EnableWindow(self.child(id),(self.draft.tight_available()&&(id==TIGHT_FIRST||self.draft.tight_follow)) as i32);}EnableWindow(self.child(PREVIEW_ID),(!self.quiet&&!self.paused&&self.applied.sounds&&self.draft.sounds)as i32);EnableWindow(self.child(APPLY_ID),self.apply_ready()as i32);
  SetWindowTextW(self.main,wide(&format!("{} · v{}",self.tr("ChasePaw 设置","ChasePaw Settings"),env!("CARGO_PKG_VERSION"))).as_ptr());self.repaint();
 }
 unsafe fn repaint(&self){if !self.main.is_null(){InvalidateRect(self.main,null(),0);}if !self.panel.is_null(){InvalidateRect(self.panel,null(),0);}for (_,h)in &self.controls{if GetWindowLongPtrW(*h,-16)as u32&WS_VISIBLE!=0{InvalidateRect(*h,null(),0);}}}
 // Target only appearance controls. Slider drag never resets every button,
 // label, combo, or the entire scrollbar subtree on each WM_HSCROLL.
 unsafe fn sync_appearance(&self,w:usize,old:&Settings){
  match w{
   1=>{for i in [old.coat,self.draft.coat]{self.sync_name(CARD_FIRST+i as i32);InvalidateRect(self.child(CARD_FIRST+i as i32),null(),0);}
    for id in TIGHT_FIRST..=TIGHT_LAST{EnableWindow(self.child(id),(self.draft.tight_available()&&(id==TIGHT_FIRST||self.draft.tight_follow))as i32);}
    InvalidateRect(self.main,null(),0);
   },
   2=>{for id in SIZE_FIRST..=SIZE_FIRST+2{self.sync_name(id);InvalidateRect(self.child(id),null(),0);}InvalidateRect(self.main,null(),0);},
   3=>{let h=self.child(OPACITY_ID);if SendMessageW(h,0x400,0,0)!=self.draft.opacity as isize{SendMessageW(h,0x405,1,self.draft.opacity as isize);}if self.tab==Tab::Appearance{if let Some((_,q))=self.page.dynamic.iter().find(|(f,_)|*f==DynamicField::Opacity){let q=self.panel_rect(rect(*q));InvalidateRect(self.panel,&q,0);}}InvalidateRect(self.main,null(),0);},
   4=>{for id in POINTER_FIRST..=POINTER_FIRST+2{self.sync_name(id);InvalidateRect(self.child(id),null(),0);}EnableWindow(self.child(SHAPES_ID),(self.draft.pointer==PointerMode::Laser)as i32);self.sync_cursor_theme();InvalidateRect(self.main,null(),0);},
   _=>{}
  }
 }
 unsafe fn live_change(&mut self,w:usize,value:isize){
  if !valid_live(w,value)||(w==4&&self.theme_draft.pending.is_some())||appearance_value(&self.draft,w)==Some(value){return}
  let old=self.draft;let prior_error=self.action_failed;
  if let Some(serial)=next_live_serial(){if let Some(payload)=encode_live(w,value,serial){if self.post(LIVE_MODERN,payload){self.live.record(&mut self.draft,w,value,serial);self.action_failed=false;self.sync_appearance(w,&old);if prior_error||w==1{InvalidateRect(self.main,null(),0);}return}}}
  // Post failed (or serial exhausted): do not replace the previous pending value.
  // In particular, restore the slider's actual native thumb to the displayed value.
  self.action_failed=true;self.sync_appearance(w,&old);InvalidateRect(self.main,null(),0);
 }
 unsafe fn ack_live(&mut self,serial:u32,w:usize,s:&Settings,success:bool){
  let old=self.draft;
  if let Some(ok)=self.live.ack(&mut self.applied,&mut self.draft,serial,w,s,success){
   if !ok{self.action_failed=true;}self.sync_appearance(w,&old);
   if w==1||w==4||!ok{InvalidateRect(self.main,null(),0);}
  }
 }
 unsafe fn ack_preferences(&mut self,s:&Settings){if let Some(sent)=self.pref_pending.take(){let ok=preferences_equal(&sent,s);copy_preferences(&mut self.applied,s);if !ok{self.action_failed=true;}self.sync();}}
 unsafe fn update_save(&mut self,failed:bool,ack:bool){let old_ready=self.apply_ready();let old=self.save_failed;if ack{self.retry_pending=false;}self.save_failed=failed;if old!=failed||old_ready!=self.apply_ready(){let h=self.child(APPLY_ID);SetWindowTextW(h,wide(&self.label(APPLY_ID)).as_ptr());EnableWindow(h,self.apply_ready()as i32);InvalidateRect(h,null(),0);InvalidateRect(self.main,null(),0);}}
 unsafe fn ack_startup(&mut self,value:bool){if let Some(sent)=self.startup_pending.take(){self.startup=value;if sent!=value{self.action_failed=true;}self.sync();}}
 unsafe fn theme(&mut self,force:bool){let dark=self.theme_override.unwrap_or_else(||!light_system());let hc=system_high_contrast();
  let motion=!hc&&system_scroll_motion();
  if motion!=self.scroll_motion_enabled{
   self.scroll_motion_enabled=motion;
   if !motion{self.finish_scroll_animation();}
  }
  let wanted=!hc&&self.glass_controls&&!self.glass_fault&&self.glass_override.unwrap_or_else(allow_system_glass);if !force&&dark==self.dark&&wanted==self.glass_wanted&&hc==self.high_contrast{return}self.glass_wanted=wanted;self.high_contrast=hc;
  self.dark=dark;self.pal=if hc{Palette::high_contrast()}else{Palette::get(dark)};let b=CreateSolidBrush(self.pal.surface);if !b.is_null(){let old=self.panel_brush;self.panel_brush=b;if !old.is_null(){DeleteObject(old);}}
  let d=dark as i32;let p=(&d as *const i32).cast();if DwmSetWindowAttribute(self.main,20,p,4)<0{DwmSetWindowAttribute(self.main,19,p,4);}self.glass=system_backdrop(self.main,wanted);
  let dark_controls=dark&&!hc;control_theme(self.panel,dark_controls,"DarkMode_Explorer");
  control_theme(self.child(OPACITY_ID),dark_controls,"DarkMode_Explorer");
  let lang=self.child(LANGUAGE_ID);control_theme(lang,dark_controls,"DarkMode_CFD");
  let mut ci:ComboInfo=std::mem::zeroed();ci.size=std::mem::size_of::<ComboInfo>()as u32;
  if !lang.is_null()&&GetComboBoxInfo(lang,&mut ci)!=0{control_theme(ci.item,dark_controls,"DarkMode_CFD");control_theme(ci.list,dark_controls,"DarkMode_Explorer");}
  self.repaint();
 }
 unsafe fn move_child(&self,id:i32,r:Rect,panel:bool){
  let q=if panel{self.panel_rect(r)}else{self.pr(r)};let h=self.child(id);
  if !h.is_null(){
   // The closed ComboBox's window rectangle does not represent dropdown
   // capacity; retain its existing native size-setting behavior.
   if id==LANGUAGE_ID{SetWindowPos(h,null_mut(),q.l,q.t,q.w(),q.h(),LAYOUT_MOVE_FLAGS);}
   else{let _=place_child(if panel{self.panel}else{self.main},h,q);}
  }
 }
 // Page geometry is logical DIP. Re-layout only when panel width or tab changes;
 // scroll moves native child HWNDs without synchronous redraw or copied pixels.
 fn build_page(&self,w:i32)->PageLayout{match self.tab{
  Tab::Appearance=>v13::appearance_layout(w),
  Tab::Pointer=>pointer_page::pointer_layout(w),
  Tab::Interaction=>sections_page::interaction_layout(w),
  Tab::Performance=>sections_page::performance_layout(w),
 }}
 unsafe fn visible(&self,id:i32,show:bool){
  let h=self.child(id);if h.is_null(){return}
  let current=GetWindowLongPtrW(h,-16)as u32&WS_VISIBLE!=0;
  if current!=show{SetWindowPos(h,null_mut(),0,0,0,0,LAYOUT_MOVE_FLAGS|0x1|0x2|if show{0x40}else{0x80});}
 }
 unsafe fn layout(&mut self){
  self.mouse_focus_child=null_mut();
  // Consume the old logical DIP target before recomputing client geometry.
  // No animation may run against stale rectangles after resize or DPI change.
  if let Some(target)=self.take_scroll_target(){self.scroll=target;}
  let mut r=Rect::default();if GetClientRect(self.main,&mut r)==0{return}
  let(w,h)=(self.dip(r.w()),self.dip(r.h()));if w<1||h<1{return}
  self.shell=v13::shell_layout(w,h);
  let p=self.pr(rect(self.shell.panel));let _=place_child(self.main,self.panel,p);
  for &(id,h)in &self.controls{if GetParent(h)!=self.main{continue}
   if let Some((_,q))=self.shell.controls.iter().find(|(i,_)|*i==id).filter(|(_,q)|!q.is_empty()){
    let mut q=rect(*q);
    // A native closed ComboBox is one row; the extra height is only popup capacity.
    if id==LANGUAGE_ID{q.b=q.t+(q.h()+102);}
    self.move_child(id,q,false);self.visible(id,true);
   }else{self.visible(id,false);}
  }
  self.layout_panel();self.reveal_focused_child();queue_layout_repaint(self.main);
 }
 unsafe fn layout_panel(&mut self){
  let mut r=Rect::default();if GetClientRect(self.panel,&mut r)==0{return}
  let w=self.dip(r.w()).max(1);self.view_h=self.dip(r.h()).max(1);
  if self.panel_w!=w||self.page_tab!=self.tab{self.page=self.build_page(w);self.page_tab=self.tab;self.panel_w=w;}
  self.total=self.page.total.max(1);self.scroll_max=(self.total-self.view_h).max(0);self.scroll=self.scroll.clamp(0,self.scroll_max);self.scrolls[self.tab.index()]=self.scroll;
  let sc=ScrollInfo{size:std::mem::size_of::<ScrollInfo>()as u32,mask:0xf,min:0,max:self.total-1,page:self.view_h as u32,pos:self.scroll,track:0};SetScrollInfo(self.panel,1,&sc,0);
  for &(id,h) in &self.controls{if GetParent(h)!=self.panel{continue}
   if let Some((_,q))=self.page.controls.iter().find(|(i,_)|*i==id).filter(|(_,q)|!q.is_empty()){self.move_child(id,rect(*q),true);self.visible(id,true);}else{self.visible(id,false);}
  }
  queue_layout_repaint(self.panel);
 }
 unsafe fn change_tab(&mut self,new:Tab){
  if new==self.tab{return}
  self.mouse_focus_child=null_mut();
  if let Some(target)=self.take_scroll_target(){self.scroll=target.clamp(0,self.scroll_max);}
  self.wheel_remainder=0;
  // Move focus out of the old page before hiding it, including scroll-reveal
  // messages queued by earlier focus events. Drafts and pending ACKs are not reset.
  let focus=GetFocus();if !focus.is_null()&&IsChild(self.panel,focus)!=0{SetFocus(self.child(TAB_FIRST+new.index()as i32));}
  let old=self.tab;self.scrolls[old.index()]=self.scroll;self.tab=new;self.scroll=self.scrolls[new.index()];
  self.layout_panel();
  if new==Tab::Performance{self.memory_sampled=None;self.sample_performance();}else{self.process_memory=None;self.memory_sampled=None;}
  self.sync_preview_view();
  for id in [TAB_FIRST+old.index()as i32,TAB_FIRST+new.index()as i32]{self.sync_name(id);InvalidateRect(self.child(id),null(),0);}
  queue_layout_repaint(self.main);
 }
 unsafe fn invalidate_dynamic(&self,field:DynamicField){
  if let Some((_,q))=self.page.dynamic.iter().find(|(f,_)|*f==field){
   let q=self.panel_rect(rect(*q));if q.b>0&&q.t<self.px(self.view_h){InvalidateRect(self.panel,&q,0);}
  }
 }
 unsafe fn sample_performance(&mut self){
  if self.tab==Tab::Performance&&IsWindowVisible(self.main)!=0&&IsIconic(self.main)==0{
   if self.memory_sampled.map_or(true,|t|t.elapsed()>=std::time::Duration::from_secs(1)){
    let old=self.process_memory;self.process_memory=read_process_memory();self.memory_sampled=Some(std::time::Instant::now());
    if mib_text(old.map(|m|m.0))!=mib_text(self.process_memory.map(|m|m.0)){self.invalidate_dynamic(DynamicField::PrivateMemory)}
    if mib_text(old.map(|m|m.1))!=mib_text(self.process_memory.map(|m|m.1)){self.invalidate_dynamic(DynamicField::WorkingSet)}
   }
  }
 }
 unsafe fn sync_preview_view(&mut self){
  let visible=IsWindowVisible(self.main)!=0&&IsIconic(self.main)==0;
  let grid=visible&&self.tab==Tab::Pointer;
  let active=visible&&(grid||!self.shell.cursor.is_empty());
  self.cursor_previews.set_view(active,grid,self.dpi,self.pointer_preview.role);
  self.cursor_previews.set_preview_size(self.pointer_preview.size);
  let animate=grid&&self.cursor_previews.needs_animation();
  if animate&&!self.anim_timer{self.anim_timer=SetTimer(self.main,ANIM_TIMER,134,null_mut())!=0;}
  else if !animate&&self.anim_timer{KillTimer(self.main,ANIM_TIMER);self.anim_timer=false;}
 }
 unsafe fn redraw_cursor_preview(&self){
  let q=self.pr(rect(self.shell.cursor));InvalidateRect(self.main,&q,0);
  if self.tab==Tab::Pointer{if let Some((_,q))=self.page.dynamic.iter().find(|(f,_)|*f==DynamicField::PointerPreview){let q=self.panel_rect(rect(*q));InvalidateRect(self.panel,&q,0);}}
 }
 // Wheel input is applied in this very dispatch, never delayed waiting for
 // another message or for the timer. The timer only supplies intermediate
 // elapsed-time positions for an already-visible motion.
 unsafe fn wheel(&mut self,delta:i32){self.wheel_at(delta,std::time::Instant::now());}
 unsafe fn take_scroll_target(&mut self)->Option<i32>{
  if self.scroll_anim_timer{KillTimer(self.main,SCROLL_ANIM_TIMER);self.scroll_anim_timer=false;}
  self.scroll_anim.take().map(|a|a.target)
 }
 unsafe fn finish_scroll_animation(&mut self){
  if let Some(target)=self.take_scroll_target(){self.apply_scroll_position(target);}
 }
 unsafe fn advance_scroll_at(&mut self,now:std::time::Instant){
  let Some(animation)=self.scroll_anim else{return};
  if !self.scroll_motion_enabled{self.finish_scroll_animation();return}
  let p=animation.position(now);
  if p==animation.target{let _=self.take_scroll_target();}
  self.apply_scroll_position(p);
 }
 unsafe fn wheel_at(&mut self,delta:i32,now:std::time::Instant){
  // A held click owns the pixels under the pointer until native release.
  // A noncapturing control can miss mouse-up when released outside itself;
  // never leave a stale focus marker permanently blocking later wheel input.
  if !self.mouse_focus_child.is_null(){
   if GetCapture()==self.mouse_focus_child||[1,2,4,5,6].into_iter().any(|k|GetAsyncKeyState(k)<0){return}
   self.mouse_focus_child=null_mut();
  }
  let old=self.scroll_anim;
  let pending=old.map_or(self.scroll,|a|a.target);
  let (target,left)=wheel_scroll_step(pending,self.scroll_max,self.wheel_remainder,delta);
  if target==pending{
   // Fractional input or additional wheel ticks into an edge must not restart
   // or extend an existing animation deadline.
   self.wheel_remainder=left;self.advance_scroll_at(now);return
  }
  let pending_direction=(pending-self.scroll).signum();
  let reversing=pending_direction!=0&&pending_direction==delta.signum();
  let mut from=if reversing{self.scroll}else{old.map_or(self.scroll,|a|a.position(now))};
  // A whole reverse notch always moves the target across the visible offset
  // because outstanding travel is capped at one notch. A smaller opposite
  // delta can reduce the net destination without yet crossing that offset.
  // Brake the old trajectory immediately, then ease to the reduced target;
  // do not discard any fractional or previous logical input.
  let braking=reversing&&(target-from).signum()==pending_direction;
  self.wheel_remainder=left;
  let small=delta.unsigned_abs()<120;
  if !self.scroll_motion_enabled||target==from||
     small&&(old.is_none()||reversing&&!braking||from==pending){
   let _=self.take_scroll_target();self.apply_scroll_position(target);return
  }
  // Continuous fast input retains the complete logical destination but never
  // piles up many unseen notches. Catch up only the distance beyond one
  // notch; ordinary 10–20Hz ticks still spend several time samples easing.
  let gap=target-from;
  if gap.abs()>SCROLL_MAX_LEAD{from=target-gap.signum()*SCROLL_MAX_LEAD;}
  let duration_ms=if old.is_some()&&from!=pending{SCROLL_RETARGET_MS}else{SCROLL_EASE_MS};
  let start=if braking{now}else{now.checked_sub(std::time::Duration::from_millis(SCROLL_FIRST_MS)).unwrap_or(now)};
  self.scroll_anim=Some(ScrollAnimation{from,target,start,duration_ms});
  // First visible progression synchronously (6 DIP for a single 48 DIP
  // notch), except a mixed small reverse tick which brakes the in-flight
  // trajectory at the visible offset. Sample wall time, not timer counts.
  self.advance_scroll_at(now);
  if self.scroll_anim.is_some()&&!self.scroll_anim_timer{
   self.scroll_anim_timer=SetTimer(self.main,SCROLL_ANIM_TIMER,SCROLL_TICK_MS,null_mut())!=0;
   if !self.scroll_anim_timer{self.finish_scroll_animation();}
  }
 }
 // Direct navigation (including scrollbar, keyboard, and test callers)
 // cancels easing; no stale animation may overwrite the chosen position.
 unsafe fn scroll_to(&mut self,y:i32){
  let _=self.take_scroll_target();self.apply_scroll_position(y);
 }
 unsafe fn apply_scroll_position(&mut self,y:i32){
  let v=y.clamp(0,self.scroll_max);if v==self.scroll{return}
  self.scroll=v;self.scrolls[self.tab.index()]=v;
  let mut view=Rect::default();
  if GetClientRect(self.panel,&mut view)==0||self.page_tab!=self.tab||
     self.panel_w!=self.dip(view.w()).max(1)||self.view_h!=self.dip(view.h()).max(1){
   if let Some(target)=self.take_scroll_target(){self.scroll=target;}
   self.layout_panel();return
  }
  // Ordinary scrolling cannot alter the page layout or the set of active
  // native controls. Do not touch hidden pages or rebuild layout. Keep all
  // current-page HWNDs in their true positions (even outside the viewport),
  // so Tab, accessibility, keyboard and focus-reveal still work.
  let mut ok=true;
  for &(id,q) in &self.page.controls{
   if q.is_empty(){continue}
   let h=self.child(id);if h.is_null(){ok=false;continue}
   let next=self.panel_rect(rect(q));
   match place_child(self.panel,h,next){
    None=>{ok=false;},
    Some(true)=>{
     // Invalidate only visible pixels of moved children, never their offscreen
     // surface. Native trackbar and owner-drawn buttons retain their own WndProc.
     if let Some(clip)=scroll_intersection(next,view){
      let local=Rect{l:clip.l-next.l,t:clip.t-next.t,r:clip.r-next.l,b:clip.b-next.t};
      RedrawWindow(h,&local,null_mut(),0x1|0x40|0x400); // INVALIDATE | NOCHILDREN | FRAME
     }
    },
    Some(false)=>{},
   }
  }
  if !ok{self.layout_panel();return}
  // Update only the already configured scrollbar position. Panel-owned text
  // and backgrounds move too, so repaint its viewport, not the descendant tree.
  let sc=ScrollInfo{size:std::mem::size_of::<ScrollInfo>()as u32,mask:0x4,min:0,max:0,page:0,pos:v,track:0};
  SetScrollInfo(self.panel,1,&sc,1);
  RedrawWindow(self.panel,&view,null_mut(),0x1|0x40); // INVALIDATE | NOCHILDREN
 }
 unsafe fn reveal_focused_child(&mut self){
  // Query actual focus here, never trust a stale HWND posted by an earlier
  // keyboard event. This executes after the native dialog focus transition.
  let h=GetFocus();if h.is_null()||IsChild(self.panel,h)==0||GetWindowLongPtrW(h,-16)as u32&WS_VISIBLE==0{return}
  let _=self.take_scroll_target();self.wheel_remainder=0;
  let mut r=Rect::default();let mut viewport=Rect::default();
  if GetWindowRect(h,&mut r)==0||GetClientRect(self.panel,&mut viewport)==0{return}
  let mut top=Point{x:r.l,y:r.t};let mut bottom=Point{x:r.r,y:r.b};
  if ScreenToClient(self.panel,&mut top)==0||ScreenToClient(self.panel,&mut bottom)==0{return}
  let d=focus_scroll_delta(top.y,bottom.y,viewport.h(),self.dpi);
  if d!=0{self.scroll_to(self.scroll.saturating_add(d))}
 }
 unsafe fn scroll_msg(&mut self,code:usize){
  // Native scrollbar movement is explicit. Consume any logical wheel target
  // for line/page commands, while thumb dragging uses the native track value.
  let old=self.take_scroll_target().unwrap_or(self.scroll);self.wheel_remainder=0;let mut s=ScrollInfo{size:std::mem::size_of::<ScrollInfo>()as u32,mask:0x10,min:0,max:0,page:0,pos:0,track:0};GetScrollInfo(self.panel,1,&mut s);let n=match code&0xffff{0=>old-28,1=>old+28,2=>old-(self.view_h-32).max(1),3=>old+(self.view_h-32).max(1),4|5=>s.track,6=>0,7=>self.scroll_max,_=>old};self.scroll_to(n);}
 unsafe fn button(&mut self,id:i32,notify:u16){let source=self.child(id);if !source.is_null()&&GetWindowLongPtrW(source,-16)as u32&WS_VISIBLE==0{return}if id==LANGUAGE_ID&&notify==1{self.draft.english=SendMessageW(self.child(id),0x147,0,0)==1;self.sync();return}if notify!=0{return}
  if let Some(tab)=id.checked_sub(TAB_FIRST).and_then(|n|usize::try_from(n).ok()).and_then(Tab::from_index){self.change_tab(tab);return}
  // A message for a hidden page is not a user interaction; do not send a live
  // mutation or theme request for an inactive control.
  let h=self.child(id);if !h.is_null()&&GetParent(h)==self.panel&&!self.page.controls.iter().any(|(i,r)|*i==id&&!r.is_empty()){return}
  let previous=self.pointer_preview;
  if id==CLEAR_CACHE_ID{self.request_disk_cleanup();return}
  if CACHE_CHOICES.contains(&id)&&self.cache_mode_locked(){return}
  if self.pointer_preview.select(id){
   if previous!=self.pointer_preview{
    self.sync_preview_view();
    for id in (pointer_page::ROLE_FIRST..=pointer_page::ROLE_LAST).chain(pointer_page::SIZE_FIRST..=pointer_page::SIZE_LAST){
     if previous.is_selected(id)!=self.pointer_preview.is_selected(id){self.sync_name(id);InvalidateRect(self.child(id),null(),0);}
    }
    self.redraw_cursor_preview();
    if previous.role!=self.pointer_preview.role{let q=self.pr(rect(self.shell.name));InvalidateRect(self.main,&q,0);}
   }
   return
  }
  match id{CARD_FIRST..=CARD_LAST=>{self.live_change(1,(id-CARD_FIRST)as isize);return},POINTER_FIRST..=2122=>{self.live_change(4,(id-POINTER_FIRST)as isize);return},SIZE_FIRST..=2132=>{self.live_change(2,[55,78,116][(id-SIZE_FIRST)as usize]);return},RATE_FIRST..=2142=>self.draft.rate=RateMode::from_index(id-RATE_FIRST),
  SHAPES_ID if self.draft.pointer==PointerMode::Laser=>self.draft.shapes=!self.draft.shapes,SOUNDS_ID=>self.draft.sounds=!self.draft.sounds,CACHE_LIVE_ID=>self.draft.set_cache_mode(0),BAKED_ID=>self.draft.set_cache_mode(1),CACHE_INSTANT_ID=>self.draft.set_cache_mode(2),EXTRA_FIRST..=EXTRA_LAST=>{let i=(id-EXTRA_FIRST)as usize;self.draft.set_fun_option(i,!self.draft.fun_options()[i]);},QUIET_ID=>self.draft.auto_quiet=!self.draft.auto_quiet,STARTUP_ID=>self.startup_draft=!self.startup_draft,UPDATES_ID=>self.draft.updates=!self.draft.updates,ENHANCED_ID=>self.draft.enhanced_interaction=!self.draft.enhanced_interaction,
  TIGHT_FIRST..=TIGHT_LAST if self.draft.tight_available()&&(id==TIGHT_FIRST||self.draft.tight_follow)=>{let i=(id-TIGHT_FIRST)as usize;self.draft.set_tight_option(i,!self.draft.tight_options()[i]);},
  CURSOR_THEME_ID=>{let op=if self.draft.cursor_theme{ThemeOp::Disable}else{ThemeOp::Enable};self.request_cursor_theme(op);return},RESTORE_CURSOR_ID=>{self.request_cursor_theme(ThemeOp::Recover);return},
  RESET_ID=>{if self.theme_draft.pending.is_some(){return}let recover=self.draft.cursor_theme||matches!(self.cursor_theme_status,ThemeStatus::Active|ThemeStatus::Conflict|ThemeStatus::RecoveryFailed);if recover{if self.request_cursor_theme(ThemeOp::Recover){self.reset_after_recovery=true;}return}self.reset_defaults();},
  APPLY_ID=>{
   self.action_failed=false;
   if self.pref_pending.is_none()&&!preferences_equal(&self.draft,&self.applied){
    let sent=self.draft;if self.post(APPLY_MODERN,encode_apply(&sent)){self.pref_pending=Some(sent);}else{self.action_failed=true;}
   }else if self.save_failed&&!self.retry_pending&&self.pref_pending.is_none(){
    if self.post(RETRY_SAVE,0){self.retry_pending=true;}else{self.action_failed=true;}
   }
   if self.startup_pending.is_none()&&self.startup!=self.startup_draft{
    let sent=self.startup_draft;if self.post(8,sent as isize){self.startup_pending=Some(sent);}else{self.action_failed=true;}
   }
  },
  PREVIEW_ID if !self.quiet&&!self.paused&&self.applied.sounds&&self.draft.sounds=>{let _=self.post(PREVIEW_SOUND,self.draft.coat as isize);},
  PAUSE_ID=>{let _=self.post(11,0);},_=>{}}
  self.sync();
 }
 unsafe fn refresh(&mut self,s:&Settings,paused:bool,startup:bool,hint:&str){
  let old_view=self.draft;let old_applied=self.applied;let old_startup=self.startup_draft;let old_paused=self.paused;let old_ready=self.apply_ready();let old_dirty=self.dirty();let info_changed=self.hint!=hint;
  refresh_draft(&mut self.draft,&self.applied,s,&self.live,self.pref_pending.is_some());self.theme_draft.refresh(&mut self.draft,s);
  if self.startup_pending.is_none()&&self.startup_draft==self.startup{self.startup_draft=startup;}
  self.applied=*s;self.paused=paused;self.startup=startup;if info_changed{self.hint=hint.to_owned();}
  if !preferences_equal(&old_view,&self.draft)||old_applied.sounds!=s.sounds||old_startup!=self.startup_draft||old_paused!=paused||old_ready!=self.apply_ready()||old_dirty!=self.dirty(){self.sync();return}
  for w in 1..=4{if appearance_value(&old_view,w)!=appearance_value(&self.draft,w){self.sync_appearance(w,&old_view);}}
  if old_view.cursor_theme!=self.draft.cursor_theme{self.sync_cursor_theme();}
  if info_changed||old_applied.coat!=s.coat||old_applied.pointer!=s.pointer||old_applied.cache_mode()!=s.cache_mode(){InvalidateRect(self.main,null(),0);if self.tab==Tab::Performance{if info_changed{self.invalidate_dynamic(DynamicField::CacheStatus);}if old_applied.cache_mode()!=s.cache_mode(){self.invalidate_dynamic(DynamicField::RenderMode);}}}
 }
}
impl Drop for State{fn drop(&mut self){unsafe{for h in self.title_icons{if !h.is_null(){DestroyIcon(h);}}for h in self.images.drain(..){DeleteObject(h);}if !self.image_dc.is_null(){DeleteDC(self.image_dc);}for h in [self.font,self.small,self.bold,self.large,self.panel_brush]{if !h.is_null(){DeleteObject(h);}}}}}
impl State{
 unsafe fn paint_cursor(&self,dc:H,role:usize,animated:bool,r:Rect){let _=self.cursor_previews.paint(dc,role,animated,mask_pass(),[r.l,r.t,r.r,r.b]);}
 unsafe fn paint_selected_cursor(&self,dc:H,animated:bool,r:Rect){let _=self.cursor_previews.paint_selected(dc,animated,mask_pass(),[r.l,r.t,r.r,r.b]);}
 fn status_text(&self)->String{if self.quiet{self.tr("全屏静默中","Fullscreen quiet").into()}else if self.paused{self.tr("已暂停","Paused").into()}else if let Some(f)=self.fps{format!("{} · {:.0} FPS",self.tr("运行中","Running"),f)}else{self.tr("运行中 · — FPS","Running · — FPS").into()}}
 // Use the same full geometry as before. Skip out-of-dirty work, never
 // reshape text, rounded corners or images to the dirty rectangle.
 unsafe fn main_paint(&self,dc:H,r:Rect,dirty:Rect,glass:bool){
  let dirty=intersect(r,dirty);if dirty.w()<=0||dirty.h()<=0{return}
  if !glass{gradient(dc,r,dirty,self.pal.base,self.pal.base2);}let p=self.pal.paint();let sh=&self.shell;let q=|r:DipRect|self.pr(rect(r));
  let seen=|a:Rect|overlaps(a.inset(-1),dirty);
  let footer=q(sh.footer);if seen(footer){solid(dc,footer,p.surface);solid(dc,Rect::new(footer.l,footer.t,footer.w(),1),p.border);}
  if !sh.header.is_empty()&&seen(q(sh.header)){write(dc,&format!("ChasePaw {} · v{}",self.tr("设置","Settings"),env!("CARGO_PKG_VERSION")),q(sh.header),self.bold,p.text,LEFT);}
  if seen(q(sh.preview_card)){rounded(dc,q(sh.preview_card),p.surface,p.border,self.px(14),1);}
  let pet=q(sh.pet);let factor=match self.draft.size{55=>70,116=>100,_=>85};
  let side=pet.w().min(pet.h())*factor/100;
  let pet=Rect::new(pet.l+(pet.w()-side)/2,pet.t+(pet.h()-side)/2,side,side);
  if seen(pet){self.paint_pet_alpha(dc,self.draft.coat as usize,pet,(u16::from(self.draft.opacity)*255/100)as u8);}
  if seen(q(sh.cursor)){self.paint_selected_cursor(dc,self.tab==Tab::Pointer,q(sh.cursor));}
  if seen(q(sh.badge)){
   rounded(dc,q(sh.badge),p.pill,p.pill,self.px(20),1);
   write(dc,&self.status_text(),q(sh.badge).inset(self.px(4)),self.small,p.pill_text,CENTER);
  }
  if seen(q(sh.name)){
   let name=if sh.compact{format!("{} · {}",self.coat_name(self.draft.coat as usize),self.tr("预览","Preview"))}else{format!("{} · {} ({})",self.coat_name(self.draft.coat as usize),pointer_page::role_label(self.pointer_preview.role,self.draft.english),self.tr("预览","Preview"))};
   write(dc,&name,q(sh.name),self.bold,p.text,CENTER);
  }
  if seen(q(sh.info)){
   let secs=self.elapsed.max(0.)as u64;
   let info=format!("{}  {:02}:{:02}:{:02}",self.tr("运行时间","Uptime"),secs/3600,(secs/60)%60,secs%60);
   write(dc,&info,q(sh.info),self.small,p.muted,CENTER);
  }
  if seen(q(sh.hint)){
   let hint=if self.save_failed{self.tr("保存失败，请重试保存","Not saved. Retry save.")}else if self.action_failed{self.tr("设置未完全应用，请重试","Change not fully applied")}else if self.live.waiting(1){self.tr("正在切换宠物…","Switching pet…")}else if !self.hint.is_empty(){&self.hint}else{self.tr("实际资产 · 主题样式预览","Native assets · Theme preview only")};
   write(dc,hint,q(sh.hint),self.small,if self.save_failed||self.action_failed{p.accent}else{p.muted},WRAP);
  }
  if seen(q(sh.dirty))&&(self.dirty()||self.action_failed){let label=if self.save_failed{self.tr("保存失败","Not saved")}else if self.action_failed{self.tr("设置未完全应用","Change failed")}else{self.tr("有未应用更改","Unapplied changes")};write(dc,label,q(sh.dirty),self.small,p.accent,CENTER);}
 }
 unsafe fn panel_paint(&self,dc:H,r:Rect,dirty:Rect,glass:bool){
  let dirty=intersect(r,dirty);if dirty.w()<=0||dirty.h()<=0{return}
  if !glass{solid(dc,dirty,self.pal.base);}let p=self.pal.paint();let q=|r:DipRect|self.panel_rect(rect(r));
  for &panel in &self.page.panels{let a=q(panel);if overlaps(a.inset(-1),dirty){rounded(dc,a,p.surface,p.border,self.px(13),1)}}
  for item in &self.page.texts{let a=q(item.rect);if !overlaps(a.inset(-self.px(8).max(1)),dirty){continue}let t=self.tr(item.zh,item.en);match item.kind{
   TextKind::Heading=>{let n=self.px(8);dot(dc,Rect::new(a.l,a.t+(a.h()-n)/2,n,n),p.accent);write(dc,t,Rect::new(a.l+self.px(16),a.t,(a.w()-self.px(16)).max(0),a.h()),self.bold,p.text,if self.panel_w<240&&a.h()>=self.px(30){WRAP}else{LEFT});},
   TextKind::Label=>write(dc,t,a,self.font,p.text,WRAP),
   TextKind::Note=>write(dc,t,a,self.small,p.muted,WRAP),
  }}
  for &(field,area) in &self.page.dynamic{let a=q(area);if !overlaps(a.inset(-self.px(8).max(1)),dirty){continue}match field{
   DynamicField::Opacity=>write(dc,&format!("{}%",self.draft.opacity),a,self.font,p.text,CENTER),
   DynamicField::PointerPreview=>{
    rounded(dc,a,p.card,p.border,self.px(10),1);
    let pad=self.px(8);let n=self.px(self.pointer_preview.size).min(a.h()-2*pad).min(a.w()/3).max(1);
    let image=Rect::new(a.l+pad,a.t+(a.h()-n)/2,n,n);self.paint_selected_cursor(dc,true,image);
    let text=Rect::new(image.r+pad,a.t+pad,(a.r-image.r-2*pad).max(0),a.h()-2*pad);
    let hint=if n<self.px(self.pointer_preview.size){self.tr("按空间缩略，不修改系统","Fit to space; no system change")}else{self.tr("仅预览，不修改系统","Preview only; no system change")};let t=format!("{} · {} DIP / {} px\n{}",pointer_page::role_label(self.pointer_preview.role,self.draft.english),self.pointer_preview.size,self.px(self.pointer_preview.size),hint);
    write(dc,&t,text,self.small,p.text,WRAP);
   },
   DynamicField::Fps=>write(dc,&self.fps.map(|f|format!("{f:.0} FPS")).unwrap_or_else(||"— FPS".into()),a,self.large,p.text,CENTER),
   DynamicField::PrivateMemory=>write(dc,&mib_text(self.process_memory.map(|m|m.0)),a,self.large,p.text,CENTER),
   DynamicField::WorkingSet=>write(dc,&mib_text(self.process_memory.map(|m|m.1)),a,self.large,p.text,CENTER),
   DynamicField::CacheStatus=>write(dc,if self.hint.is_empty(){self.tr("无缓存状态报告","No cache status reported")}else{&self.hint},a,self.small,p.muted,WRAP),
   DynamicField::RenderMode=>write(dc,match self.applied.cache_mode(){1=>self.tr("已应用：完整烘焙","Applied: full bake"),2=>self.tr("已应用：即时按需缓存","Applied: on-demand cache"),_=>self.tr("已应用：实时渲染","Applied: live render")},a,self.small,p.text,WRAP),
   DynamicField::FrameP95|DynamicField::FrameMax=>{let ms=self.frame_timing.map(|v|if field==DynamicField::FrameP95{v.0}else{v.1});write(dc,&ms.map(|v|format!("{v:.2} ms")).unwrap_or_else(||"—".into()),a,self.large,p.text,CENTER);},
   DynamicField::DiskCacheStatus=>{let t=match self.disk_stats{Some((0,_,_,_,_))=>self.tr("实时模式 · 不使用磁盘帧缓存","Live mode · no disk frame cache").into(),Some((1,true,frames,bytes,pending))=>format!("{}: {frames} / {:.2} MiB · {} {pending}",self.tr("完整缓存","Complete cache"),bytes as f64/1048576.,self.tr("等待","Pending")),Some((2,true,frames,bytes,pending))=>format!("{}: {frames} / {:.2} MiB · {} {pending}",self.tr("即时索引记录","On-demand index records"),bytes as f64/1048576.,self.tr("等待","Pending")),Some((_,false,_,_,pending))=>format!("{} · {} {pending}",self.tr("索引尚未就绪","Index not ready"),self.tr("等待","Pending")),_=>"—".into()};write(dc,&t,a,self.small,p.text,WRAP);},
   DynamicField::DiskCacheOverview=>{
    let t=if self.cache_ui.cleanup.running(){self.tr("清理中，完成后重新扫描。","Clearing; scan again after completion.").into()}
    else if let Some(Ok(q))=self.cache_ui.overview.as_ref(){
     let files=q.full_files.saturating_add(q.demand_files);
     let bytes=q.full_bytes.saturating_add(q.demand_bytes);
     let mut text=format!("{} {:.2} MiB · {files} {}",if q.failed_entries>0{self.tr("已识别至少","Recognized, at least")}else{self.tr("已识别合计","Recognized total")},bytes as f64/1048576.,self.tr("个文件","files"));
     if q.failed_entries>0{text.push_str(&format!("\n{} {}",self.tr("未完整扫描的条目：","Entries not fully scanned:"),q.failed_entries));}
     if self.cache_ui.overview_pending{text.push_str(self.tr("\n正在刷新上次扫描结果…","\nRefreshing previous scan…"));}
     text
    }else if self.cache_ui.overview_pending{self.tr("正在扫描全部缓存文件…","Scanning all cache files…").into()}
    else if let Some(Err(e))=self.cache_ui.overview.as_ref(){format!("{}: {e}",self.tr("无法读取缓存大小","Cannot read cache size"))}
    else{self.tr("—（尚未测量）","— (not measured)").into()};
    write(dc,&t,a,self.small,p.text,WRAP);
   },
   DynamicField::CacheCleanupStatus=>{
    let t=if self.cleanup_request.is_some(){self.tr("等待确认…","Waiting for confirmation…").into()}
    else{match &self.cache_ui.cleanup{
     CacheCleanupUi::Idle=>self.tr("清理独立于应用按钮；确认后保存实时模式，清完不自动重建。","Separate from Apply: confirmation saves live rendering and prevents automatic rebuilding.").into(),
     CacheCleanupUi::Running=>self.tr("正在停止缓存写入并清理，请稍候。清理期间不能启用磁盘缓存。","Stopping cache writes and clearing files. Disk cache stays disabled during cleanup.").into(),
     CacheCleanupUi::Done(q) if q.failed_files==0=>format!("{} {} {} · {:.2} MiB。{}",self.tr("已清理","Removed"),q.removed_files,self.tr("个文件","files"),q.removed_bytes as f64/1048576.,self.tr("清理前已保存实时模式。","Live rendering was saved before cleanup.")),
     CacheCleanupUi::Done(q)=>format!("{} {} {} / {:.2} MiB；{} {}。{}",self.tr("部分清理：已删除","Partial cleanup: removed"),q.removed_files,self.tr("个文件","files"),q.removed_bytes as f64/1048576.,self.tr("未清理的条目：","Entries not cleared:"),q.failed_files,self.tr("请检查权限并重试。","Check permissions and retry.")),
     CacheCleanupUi::Failed(e)=>format!("{}: {e}",self.tr("清理未完成","Cleanup incomplete")),
    }};
    write(dc,&t,a,self.small,p.text,WRAP);
   },
  }}
 }
 // NM_CUSTOMDRAW only paints the native opacity trackbar. Drag, keyboard,
 // actual value and hit areas still belong entirely to the real Win32 control.
 unsafe fn combo_paint(&self,dc:H,r:Rect,w:H){
  let p=self.pal.paint();solid(dc,r,p.surface);let inside=r.inset(self.px(1));
  rounded(dc,inside,p.card,if GetFocus()==w{p.accent}else{p.border},self.px(7),1);
  let arrow=self.px(24).min(r.w()/2);
  let i=SendMessageW(w,0x147,0,0);let language=if i==1{"English"}else{"简体中文"};
  write(dc,language,Rect::new(r.l+self.px(7),r.t,(r.w()-arrow-self.px(9)).max(0),r.h()),self.font,p.text,LEFT);
  write(dc,"▾",Rect::new(r.r-arrow,r.t,arrow,r.h()),self.font,p.muted,CENTER);
 }
 unsafe fn dark_trackbar(&self,n:&NmCustomDraw)->bool{
  if !(self.dark||self.glass||self.high_contrast)||n.header.from!=self.child(OPACITY_ID)||n.header.code!=(-12i32)as u32||n.stage!=1||n.dc.is_null(){return false}
  self.trackbar_paint(n.dc,n.header.from)
 }
 unsafe fn trackbar_paint(&self,dc:H,w:H)->bool{
  let mut r=Rect::default();let mut channel=Rect::default();let mut thumb=Rect::default();
  if GetClientRect(w,&mut r)==0{return false}
  SendMessageW(w,0x41a,0,(&mut channel as *mut Rect)as isize);
  SendMessageW(w,0x419,0,(&mut thumb as *mut Rect)as isize);
  if r.w()<=0||r.h()<=0||channel.w()<=0||thumb.w()<=0||thumb.h()<=0{return false}
  let p=self.pal.paint();solid(dc,r,p.surface);
  let cy=(channel.t+channel.b)/2;let rail=Rect::new(channel.l,cy-self.px(2),channel.w(),self.px(4).max(3));rounded(dc,rail,p.border,p.border,self.px(4),1);
  let center=((thumb.l+thumb.r)/2).clamp(rail.l,rail.r);if center>rail.l{rounded(dc,Rect{r:center,..rail},p.accent,p.accent,self.px(4),1);}
  let knob=thumb.inset(self.px(1));rounded(dc,knob,p.accent,p.accent,self.px(7),1);
  if GetFocus()==w{rounded(dc,Rect::new(knob.l+1,knob.t+1,(knob.w()-2).max(0),(knob.h()-2).max(0)),p.accent,p.text,self.px(5),1);}
  true
 }
 unsafe fn button_paint(&self,d:&DrawItem){let id=d.id as i32;let p=self.pal.paint();let r=d.rect;
  if id==LANGUAGE_ID{
   let selected=d.state&1!=0;let field=d.state&0x1000!=0;let bg=if selected&&!field{p.selected}else{p.surface};solid(d.dc,r,bg);
   let i=if d.item_id<2{d.item_id}else{self.draft.english as u32};
   write(d.dc,if i==1{"English"}else{"简体中文"},Rect::new(r.l+self.px(5),r.t,r.w()-self.px(10),r.h()),self.font,p.text,LEFT);return
  }let selected=self.on(id);let disabled=d.state&4!=0;let focus=d.state&0x10!=0;let pressed=d.state&1!=0;let focus_color=if focus{p.accent}else{p.border};
  if (pointer_page::ROLE_FIRST..=pointer_page::ROLE_LAST).contains(&id){
   solid(d.dc,r,p.surface);let inner=r.inset(self.px(1));rounded(d.dc,inner,if selected{p.selected}else{p.card},if selected||focus{p.accent}else{p.border},self.px(9),if selected{self.px(2)}else{1});
   let label_h=self.px(25).min(inner.h()/2);let pic=Rect::new(inner.l+self.px(4),inner.t+self.px(4),inner.w()-self.px(8),(inner.h()-label_h-self.px(7)).max(1));self.paint_cursor(d.dc,(id-pointer_page::ROLE_FIRST)as usize,false,pic);
   write(d.dc,&self.label(id),Rect::new(inner.l+2,inner.b-label_h-1,inner.w()-4,label_h),self.small,p.text,WRAP|1);
   if selected{let n=self.px(14);dot(d.dc,Rect::new(inner.r-n-4,inner.t+4,n,n),p.accent);write(d.dc,"✓",Rect::new(inner.r-n-4,inner.t+4,n,n),self.small,if self.high_contrast{GetSysColor(14)}else{rgb(255,255,255)},CENTER);}
   return
  }
  if (TAB_FIRST..=TAB_LAST).contains(&id){solid(d.dc,r,p.surface);rounded(d.dc,r.inset(self.px(1)),if selected{p.card}else{p.surface},if focus||selected{p.accent}else{p.border},self.px(10),1);let narrow=self.dip(r.w())<95;let t=if narrow&&self.draft.english{["Looks","Pointer","Interact","Perf."][(id-TAB_FIRST)as usize].to_owned()}else{self.label(id)};write(d.dc,&t,r.inset(self.px(3)),if narrow{self.small}else{self.bold},if selected{p.text}else{p.muted},CENTER);return}
  if (CARD_FIRST..=CARD_LAST).contains(&id){solid(d.dc,r,p.surface);let inner=r.inset(self.px(1));rounded(d.dc,inner,if selected{p.selected}else{p.card},if selected||focus{p.accent}else{p.border},self.px(11),if selected{self.px(2)}else{1});
   let nr=self.px(16);let wrap=self.draft.english&&(compact_rows(self.panel_w)||(self.dip(inner.w())<180&&self.label(id).chars().count()>12));let label_h=if self.draft.english&&self.dip(inner.w())<110&&self.label(id).chars().count()>12{42}else if wrap{30}else{19};let image=Rect::new(inner.l+self.px(4),inner.t+self.px(4),inner.w()-self.px(8),(inner.h()-self.px(label_h+5)).max(self.px(19)));self.paint_pet(d.dc,(id-CARD_FIRST)as usize,image);
   write(d.dc,&self.label(id),Rect::new(inner.l+2,inner.b-self.px(label_h+2),inner.w()-4,self.px(label_h)),self.small,p.text,if wrap{WRAP|1|0x8000}else{CENTER});if selected{dot(d.dc,Rect::new(inner.r-nr-5,inner.t+4,nr,nr),p.accent);write(d.dc,"✓",Rect::new(inner.r-nr-5,inner.t+3,nr,nr),self.small,if self.high_contrast{GetSysColor(14)}else{rgb(255,255,255)},CENTER);}return
  }
  if id==CURSOR_THEME_STATUS_ID{solid(d.dc,r,p.surface);write(d.dc,self.cursor_theme_status_text(),r.inset(self.px(6)),self.small,if self.theme_failed||self.cursor_theme_status.warning(){p.accent}else{p.muted},WRAP);return}
  if FOOTER_TOGGLES.contains(&id){solid(d.dc,r,p.surface);let inner=r.inset(1);rounded(d.dc,inner,if pressed{p.card}else{p.surface},if focus{p.accent}else{p.surface},self.px(7),1);
   let label=match id{ENHANCED_ID=>self.tr("互动增强","Enhanced"),QUIET_ID=>self.tr("自动静默","Quiet"),_=>self.tr("音效","Sound")};
   let ww=self.px(32).min(inner.w()/3);let hh=self.px(18).min(inner.h()-2).max(1);let s=Rect::new(inner.l+2,inner.t+(inner.h()-hh)/2,ww,hh);let col=if selected&&!disabled{p.accent}else{p.border};rounded(d.dc,s,col,col,hh,1);
   let n=(hh-self.px(5)).max(1);let x=if selected{s.r-n-self.px(2)}else{s.l+self.px(2)};dot(d.dc,Rect::new(x,s.t+(hh-n)/2,n,n),if self.high_contrast{if selected{GetSysColor(14)}else{p.text}}else{rgb(255,255,255)});
   write(d.dc,label,Rect::new(s.r+self.px(4),r.t,(r.r-s.r-self.px(4)).max(0),r.h()),self.small,if disabled{p.disabled}else{p.text},LEFT);
   return
  }
  if id==CURSOR_THEME_ID||TOGGLES.contains(&id)||(TIGHT_FIRST..=TIGHT_LAST).contains(&id)||(EXTRA_FIRST..=EXTRA_LAST).contains(&id){solid(d.dc,r,p.surface);rounded(d.dc,r.inset(1),if pressed{p.card}else{p.surface},if focus{p.accent}else{p.surface},self.px(7),1);let tcol=if disabled{p.disabled}else{p.text};write(d.dc,&self.label(id),Rect::new(r.l+self.px(8),r.t+if id==CURSOR_THEME_ID{self.px(4)}else{0},r.w()-self.px(62),r.h()-if id==CURSOR_THEME_ID{self.px(8)}else{0}),self.font,tcol,if id==CURSOR_THEME_ID||self.dip(r.w())<360||(TIGHT_FIRST..=TIGHT_LAST).contains(&id){WRAP}else{LEFT});
   let ww=self.px(40);let hh=self.px(20);let q=Rect::new(r.r-ww-self.px(9),r.t+(r.h()-hh)/2,ww,hh);let switch=if selected&&!disabled{p.accent}else{p.border};rounded(d.dc,q,switch,switch,hh,1);let n=hh-self.px(6);let xx=if selected{q.r-n-self.px(3)}else{q.l+self.px(3)};dot(d.dc,Rect::new(xx,q.t+self.px(3),n,n),if disabled{p.disabled}else if self.high_contrast{if selected{GetSysColor(14)}else{p.base}}else{rgb(255,255,255)});return
  }
  let prim=id==APPLY_ID&&!disabled;let b=if prim{p.accent}else if selected{p.selected}else if pressed{p.base2}else{p.card};solid(d.dc,r,p.surface);rounded(d.dc,r.inset(1),b,if selected||prim{p.accent}else{focus_color},self.px(9),1);let c=if prim&&!mask_pass(){if self.high_contrast{GetSysColor(14)}else{rgb(32,35,40)}}else if disabled{p.disabled}else{p.text};write(d.dc,&self.label(id),r.inset(self.px(3)),self.small,c,CENTER);
 }
}
// Isolated native QA: inspect production premultiplied pixels after transfer
// into a real DIB. This does not capture or impersonate desktop composition.
type GlassAudit=(String,usize,usize,usize,usize,usize);
unsafe fn audit_pixels(name:&str,b:&Scratch,client:Rect,region:Rect)->GlassAudit{
 let r=Rect{l:region.l.max(client.l),t:region.t.max(client.t),r:region.r.min(client.r),b:region.b.min(client.b)};
 let mut zero=0;let mut partial=0;let mut opaque=0;let mut invalid=0;let mut opaque_white=0;
 for y in r.t..r.b{for x in r.l..r.r{
  let px=*b.bits.add(((y-client.t)*client.w()+(x-client.l))as usize);let a=px>>24;let bb=px&255;let g=(px>>8)&255;let rr=(px>>16)&255;
  if a==0{zero+=1}else if a==255{opaque+=1;if bb>=230&&g>=230&&rr>=230{opaque_white+=1}}else{partial+=1}
  if bb>a||g>a||rr>a{invalid+=1}
 }}
 (name.into(),zero,partial,opaque,invalid,opaque_white)
}
impl State{unsafe fn audit_glass(&self)->Vec<GlassAudit>{
 let mut out=Vec::new();if !self.glass{return out}
 let mut r=Rect::default();GetClientRect(self.main,&mut r);
 if let Some(buf)=Scratch::new(null_mut(),r.w(),r.h()){
  if paint_glass(self,buf.dc,r,r,true){GdiFlush();
   for (name,q) in [("outer",r),("preview",self.pr(rect(self.shell.preview_card))),("status",self.pr(rect(self.shell.badge))),("info",self.pr(rect(self.shell.info))),("footer",self.pr(rect(self.shell.footer)))]{out.push(audit_pixels(name,&buf,r,q));}
  }
 }
 let mut panel=Rect::default();GetClientRect(self.panel,&mut panel);
 if let Some(buf)=Scratch::new(null_mut(),panel.w(),panel.h()){
  if paint_glass(self,buf.dc,panel,panel,false){GdiFlush();out.push(audit_pixels("sections",&buf,panel,panel));}
 }
 for (name,id) in [("selected-card",CARD_FIRST+self.draft.coat as i32),("ordinary-card",CARD_FIRST+(self.draft.coat as i32+1)%COAT_COUNT as i32),("pointer",POINTER_FIRST),("toggle",SOUNDS_ID),("trackbar",OPACITY_ID),("language",LANGUAGE_ID),("reset",RESET_ID),("apply",APPLY_ID),("selected-tab",TAB_FIRST+self.tab.index()as i32),("selected-cursor-role",pointer_page::ROLE_FIRST+self.pointer_preview.role as i32),("ordinary-cursor-role",pointer_page::ROLE_FIRST+((self.pointer_preview.role+1)%17)as i32)]{
  let w=self.child(id);if GetWindowLongPtrW(w,-16)as u32&WS_VISIBLE==0{continue}let mut r=Rect::default();GetClientRect(w,&mut r);
  if r.w()<=0||r.h()<=0{continue}if let Some(buf)=Scratch::new(null_mut(),r.w(),r.h()){
   let ok=paint_argb(buf.dc,r,r,self.pal.surface,|dc|{
    if id==LANGUAGE_ID{self.combo_paint(dc,r,w)}
    else if id==OPACITY_ID{self.trackbar_paint(dc,w);}
    else{SendMessageW(w,0x318,dc as usize,0x4|0x8);}
   });
   if ok{GdiFlush();out.push(audit_pixels(name,&buf,r,r));}
  }
 }
 out
}}
unsafe fn state_of(w:H)->Option<&'static RefCell<State>>{let p=GetWindowLongPtrW(w,GWLP_USERDATA)as *const RefCell<State>;p.as_ref()}
unsafe fn set_on_create(w:H,lp:isize)->isize{if lp==0{return 0}let p=*(lp as *const H);if p.is_null(){return 0}SetWindowLongPtrW(w,GWLP_USERDATA,p as isize);1}
unsafe fn paint_proc(w:H,main:bool){let mut retry=false;let mut ps:PaintStruct=std::mem::zeroed();let dc=BeginPaint(w,&mut ps);if !dc.is_null(){let mut r=Rect::default();GetClientRect(w,&mut r);if let Some(cell)=state_of(w){if let Ok(st)=cell.try_borrow(){if !st.glass||!paint_glass(&st,dc,r,ps.rect,main){if st.glass{PostMessageW(st.main,GLASS_FALLBACK,0,0);}if main{st.main_paint(dc,r,ps.rect,false)}else{st.panel_paint(dc,r,ps.rect,false)}}}else{retry=true;}}EndPaint(w,&ps);}if retry{InvalidateRect(w,null(),0);}}
unsafe fn common(w:H,m:u32,a:usize,b:isize,main:bool)->Option<isize>{
 if m==WM_NCCREATE{return Some(set_on_create(w,b))}
 if m==WM_NCDESTROY{SetWindowLongPtrW(w,GWLP_USERDATA,0);return None}
 if m==WM_ERASEBKGND{return Some(1)}
 if main&&m==0x24&&b!=0{
  // Refuse manually resized windows smaller than a usable compact layout,
  // bounded by the actual nearest monitor work area.
  let dpi=GetDpiForWindow(w).max(96);
  let scale=|n:i32|((i64::from(n)*i64::from(dpi)+95)/96)as i32;
  let mut outer=Rect::default();let mut client=Rect::default();
  let (x,y)=if GetWindowRect(w,&mut outer)!=0&&GetClientRect(w,&mut client)!=0{((outer.w()-client.w()).max(0),(outer.h()-client.h()).max(0))}else{(scale(16),scale(42))};
  let mut min_w=scale(MIN_CLIENT_WIDTH)+x;let mut min_h=scale(MIN_CLIENT_HEIGHT)+y;
  let mut mi=MonitorInfo{size:std::mem::size_of::<MonitorInfo>()as u32,monitor:Rect::default(),work:Rect::default(),flags:0};
  if GetMonitorInfoW(MonitorFromWindow(w,2),&mut mi)!=0{min_w=min_w.min((mi.work.w()-8).max(1));min_h=min_h.min((mi.work.h()-8).max(1));}
  let mm=&mut*(b as *mut MinMaxInfo);mm.min_track.x=mm.min_track.x.max(min_w);mm.min_track.y=mm.min_track.y.max(min_h);
  return Some(0)
 }
 if m==WM_PAINT{paint_proc(w,main);return Some(0)}
 let cell=state_of(w)?;
 if m==REVEAL_FOCUS{if let Ok(mut st)=cell.try_borrow_mut(){
  if st.mouse_focus_child.is_null(){
   let _=st.take_scroll_target();st.wheel_remainder=0;
   if !main{st.reveal_focused_child();}
  }
 }return Some(0)}
 if !main&&matches!(m,0xa1|0x201|0x203|0x204|0x206|0x207|0x209|0x20b|0x20d){
  // Direct scrollbar / panel-background press takes over visible geometry.
  if let Ok(mut st)=cell.try_borrow_mut(){let _=st.take_scroll_target();st.wheel_remainder=0;st.mouse_focus_child=null_mut();}
 }
 if main&&m==GLASS_FALLBACK{if let Ok(mut st)=cell.try_borrow_mut(){st.glass_fault=true;st.theme(true);}return Some(0)}
 // PrintWindow/WM_PRINT uses the very same real native client-paint handlers.
 if m==0x318&&a!=0{if let Ok(st)=cell.try_borrow(){let mut r=Rect::default();GetClientRect(w,&mut r);if main{st.main_paint(a as H,r,r,false)}else{st.panel_paint(a as H,r,r,false)}}return Some(0)}
 if m==WM_DRAWITEM&&b!=0{
  let d=&*(b as *const DrawItem);
  if let Ok(st)=cell.try_borrow(){
   // Dropdown list itself is a real native popup outside the extended frame;
   // leave list rows opaque for readability. Closed field is glass_child.
   if !st.glass||in_glass_pass()||(d.id as i32==LANGUAGE_ID&&d.state&0x1000==0){st.button_paint(d);}
   else{let mut item=*d;let dirty=dc_dirty_rect(d.dc,d.rect);let ok=paint_argb(d.dc,d.rect,dirty,st.pal.surface,|mem|{item.dc=mem;st.button_paint(&item);});if !ok{PostMessageW(st.main,GLASS_FALLBACK,0,0);}}
  }else if !d.hwnd.is_null()&&IsChild(w,d.hwnd)!=0{InvalidateRect(d.hwnd,null(),0);}return Some(1)
 }
 if m==0x4e&&b!=0{let hdr=&*(b as *const NmHeader);if hdr.code==(-12i32)as u32{
  if let Ok(st)=cell.try_borrow(){if hdr.from==st.child(OPACITY_ID){
   let n=&*(b as *const NmCustomDraw);
   if st.glass&&n.stage==1&&!n.dc.is_null()&&!in_glass_pass(){let mut rc=Rect::default();GetClientRect(n.header.from,&mut rc);let mut painted=false;
    let ok=paint_argb(n.dc,rc,dc_dirty_rect(n.dc,rc),st.pal.surface,|mem|{painted=st.trackbar_paint(mem,n.header.from);});
    if !ok{PostMessageW(st.main,GLASS_FALLBACK,0,0);}if painted&&ok{return Some(4)}
   }else if st.dark_trackbar(n){return Some(4)}
  }}else if !hdr.from.is_null()&&IsChild(w,hdr.from)!=0{InvalidateRect(hdr.from,null(),0);}
 }}
 if matches!(m,0x132|0x133|0x134|0x135|0x136|0x137|0x138){if let Ok(st)=cell.try_borrow(){SetBkMode(a as H,1);SetTextColor(a as H,st.pal.text);SetBkColor(a as H,st.pal.surface);if !st.panel_brush.is_null(){return Some(st.panel_brush as isize)}}}
 if m==0x10&&main{DestroyWindow(w);return Some(0)}
 if m==2&&main{KillTimer(w,SCROLL_ANIM_TIMER);KillTimer(w,ANIM_TIMER);KillTimer(w,2);
  if let Ok(mut st)=cell.try_borrow_mut(){st.scroll_anim=None;st.scroll_anim_timer=false;st.mouse_focus_child=null_mut();st.cursor_previews.clear();let _=st.post(12,w as isize);}return Some(0)}
 if m==WM_COMMAND{let id=(a&0xffff)as i32;if main&&id==2{DestroyWindow(w);return Some(0)}if let Ok(mut st)=cell.try_borrow_mut(){st.button(id,((a>>16)&0xffff)as u16);}return Some(0)}
 if m==WM_HSCROLL{if let Ok(mut st)=cell.try_borrow_mut(){if st.tab==Tab::Appearance&&b as H==st.child(OPACITY_ID){let v=SendMessageW(st.child(OPACITY_ID),0x400,0,0).clamp(10,100);st.live_change(3,v);}}return Some(0)}
 if m==WM_VSCROLL&&!main{if let Ok(mut st)=cell.try_borrow_mut(){st.scroll_msg(a);}return Some(0)}
 if m==WM_MOUSEWHEEL{if let Ok(mut st)=cell.try_borrow_mut(){st.wheel(((a>>16)&0xffff)as u16 as i16 as i32);}return Some(0)}
 if main&&m==0x113&&a==SCROLL_ANIM_TIMER{if let Ok(mut st)=cell.try_borrow_mut(){st.advance_scroll_at(std::time::Instant::now());}return Some(0)}
 if m==WM_SIZE&&main{if let Ok(mut st)=cell.try_borrow_mut(){if !st.panel.is_null(){if a!=1{st.layout();}else{st.finish_scroll_animation();}st.sync_preview_view();}}return Some(0)}
 if m==0x02e0&&main&&b!=0{if let Ok(mut st)=cell.try_borrow_mut(){let proposed=&*(b as *const Rect);st.dpi=((a&0xffff)as u32).clamp(72,768);st.sync_title_icons();SetWindowPos(w,null_mut(),proposed.l,proposed.t,proposed.w(),proposed.h(),LAYOUT_MOVE_FLAGS);st.fonts();st.layout();st.sync_preview_view();}return Some(0)}
 if main&&m==0x18{if let Ok(mut st)=cell.try_borrow_mut(){if a==0{st.finish_scroll_animation();st.wheel_remainder=0;st.mouse_focus_child=null_mut();st.cursor_previews.clear();if st.anim_timer{KillTimer(w,ANIM_TIMER);st.anim_timer=false;}}else{st.sync_preview_view();}}return None}
 if main&&m==0x113&&a==ANIM_TIMER{if let Ok(mut st)=cell.try_borrow_mut(){if st.tab==Tab::Pointer&&IsWindowVisible(st.main)!=0&&IsIconic(st.main)==0{if st.cursor_previews.tick(){st.redraw_cursor_preview();}}else{st.sync_preview_view();}}return Some(0)}
 if main&&(m==0x1a||m==0x31a||m==0x15||m==0x31e||m==0x113&&a==2){if let Ok(mut st)=cell.try_borrow_mut(){st.theme(matches!(m,0x1a|0x31a|0x15|0x31e));}return Some(0)}
 None
}
unsafe extern "system" fn wnd_proc(w:H,m:u32,a:usize,b:isize)->isize{match std::panic::catch_unwind(||common(w,m,a,b,true)){Ok(Some(r))=>r,_=>DefWindowProcW(w,m,a,b)}}
unsafe extern "system" fn panel_proc(w:H,m:u32,a:usize,b:isize)->isize{match std::panic::catch_unwind(||common(w,m,a,b,false)){Ok(Some(r))=>r,_=>DefWindowProcW(w,m,a,b)}}
unsafe fn reg(instance:H,name:&str,proc:unsafe extern "system" fn(H,u32,usize,isize)->isize)->io::Result<()>{let n=wide(name);let wc=WndClass{style:0,proc:Some(proc),cls_extra:0,wnd_extra:0,instance,icon:if name==MAIN{LoadIconW(instance,APP_ICON as *const u16)}else{null_mut()},cursor:LoadCursorW(null_mut(),32512usize as*const u16),background:null_mut(),menu:null(),class:n.as_ptr()};if RegisterClassW(&wc)==0{let e=io::Error::last_os_error();if e.raw_os_error()!=Some(1410){return Err(e)}}Ok(())}
// Test-only attribution of the real Win32 invalidation requests emitted by
// status(). This distinguishes app damage from async USER/DWM/window damage.
#[cfg(test)]
thread_local!{static QA_STATUS_DAMAGE:RefCell<Vec<(usize,Rect,i32)>>=const{RefCell::new(Vec::new())};}
struct ModernWindow{hwnd:HWND,state:Box<RefCell<State>>}
impl ModernWindow{
 fn open(instance:HINSTANCE,owner:HWND,s:&Settings,paused:bool,startup:bool,hint:&str)->io::Result<Self>{unsafe{
  reg(instance.0,MAIN,wnd_proc)?;reg(instance.0,PANEL,panel_proc)?;let state=Box::new(RefCell::new(State::new(owner.0,instance.0,s,paused,startup,hint)));let ptr=(&*state as *const RefCell<State>)as H;
  let screen_w=GetSystemMetrics(0).max(640);let screen_h=GetSystemMetrics(1).max(480);let w=1020.min(screen_w-24).max(500);let h=780.min(screen_h-36).max(400);
  let win=CreateWindowExW(0x40000|0x10000,wide(MAIN).as_ptr(),wide("ChasePaw 设置").as_ptr(),0x00cf0000|WS_CLIPCHILDREN,(screen_w-w)/2,(screen_h-h)/2,w,h,owner.0,null_mut(),instance.0,ptr);
  if win.is_null(){return Err(io::Error::last_os_error())}let result={let mut st=state.borrow_mut();st.main=win;st.init(ptr)};if let Err(e)=result{DestroyWindow(win);return Err(e)}
  let mut mi=MonitorInfo{size:std::mem::size_of::<MonitorInfo>()as u32,monitor:Rect::default(),work:Rect::default(),flags:0};if GetMonitorInfoW(MonitorFromWindow(win,2),&mut mi)!=0{let st=state.borrow();let dw=st.px(1020).min((mi.work.w()-16).max(400));let dh=st.px(780).min((mi.work.h()-16).max(360));drop(st);SetWindowPos(win,null_mut(),mi.work.l+(mi.work.w()-dw)/2,mi.work.t+(mi.work.h()-dh)/2,dw,dh,0x4|0x10);}
  ShowWindow(win,1);{let mut st=state.borrow_mut();st.sync_preview_view();st.repaint();SetFocus(st.child(TAB_FIRST));}SetForegroundWindow(win);Ok(Self{hwnd:HWND(win),state})
 }}
 fn is_open(&self)->bool{!self.hwnd.0.is_null()&&unsafe{IsWindow(self.hwnd.0)!=0&&GetWindowLongPtrW(self.hwnd.0,GWLP_USERDATA)==(&*self.state as *const RefCell<State>)as isize}}
 fn focus(&self){if self.is_open(){unsafe{ShowWindow(self.hwnd.0,1);SetForegroundWindow(self.hwnd.0);let mut s=self.state.borrow_mut();s.sync_preview_view();s.repaint();}}}
 fn preprocess(&self,m:&mut MSG)->bool{self.is_open()&&unsafe{IsDialogMessageW(self.hwnd.0,m)!=0}}
 fn close(&mut self){if self.is_open(){unsafe{DestroyWindow(self.hwnd.0);}}{let mut s=self.state.borrow_mut();s.scroll_anim=None;s.scroll_anim_timer=false;s.mouse_focus_child=null_mut();s.cursor_previews.clear();}self.hwnd=HWND(null_mut());}
 fn refresh(&mut self,s:&Settings,paused:bool,startup:bool,hint:&str){if self.is_open(){unsafe{self.state.borrow_mut().refresh(s,paused,startup,hint);}}}
 fn ack_live(&mut self,serial:u32,w:usize,s:&Settings,success:bool){if self.is_open(){unsafe{self.state.borrow_mut().ack_live(serial,w,s,success);}}}
 fn ack_preferences(&mut self,s:&Settings){if self.is_open(){unsafe{self.state.borrow_mut().ack_preferences(s);}}}
 fn ack_cursor_theme(&mut self,serial:u32,s:&Settings,outcome:ThemeOutcome,status:ThemeStatus){if self.is_open(){unsafe{self.state.borrow_mut().ack_cursor_theme(serial,s,outcome,status);}}}
 fn set_cursor_theme_status(&mut self,status:ThemeStatus){if self.is_open(){unsafe{self.state.borrow_mut().set_cursor_theme_status(status);}}}
 fn update_save(&mut self,failed:bool,ack:bool){if self.is_open(){unsafe{self.state.borrow_mut().update_save(failed,ack)}}}
 fn ack_startup(&mut self,value:bool){if self.is_open(){unsafe{self.state.borrow_mut().ack_startup(value);}}}
 fn status(&mut self,fps:Option<f64>,elapsed:f64,quiet:bool){
  if !self.is_open(){return}
  let mut s=self.state.borrow_mut();
  let old_quiet=s.quiet;let old_badge=s.status_text();
  let old_fps=s.fps.map(|f|format!("{f:.0}"));let old_secs=s.elapsed.max(0.)as u64;
  s.fps=fps.filter(|v|v.is_finite()&&*v>=0.&&*v<=1000.);
  s.elapsed=if elapsed.is_finite(){elapsed.max(0.)}else{0.};s.quiet=quiet;
  unsafe{
   s.sample_performance();
   if s.tab==Tab::Performance&&old_fps!=s.fps.map(|f|format!("{f:.0}")){s.invalidate_dynamic(DynamicField::Fps);}
   if old_quiet!=quiet{
    // Quiet affects only the badge and the audible preview button.
    let h=s.child(PREVIEW_ID);let enabled=!quiet&&!s.paused&&s.applied.sounds&&s.draft.sounds;
    if !h.is_null()&&(IsWindowEnabled(h)!=0)!=enabled{EnableWindow(h,enabled as i32);InvalidateRect(h,null(),0);}
   }
   for (changed,q) in [(old_badge!=s.status_text(),s.shell.badge),(old_secs!=s.elapsed.max(0.)as u64,s.shell.info)]{
    if changed&&!q.is_empty(){
     let q=s.pr(rect(q));let result=InvalidateRect(s.main,&q,0);
     #[cfg(test)]
     QA_STATUS_DAMAGE.with(|events|events.borrow_mut().push((s.main as usize,q,result)));
     #[cfg(not(test))]
     let _=result;
    }
   }
  }
 }
 fn theme_override(&mut self,dark:bool){if self.is_open(){let mut s=self.state.borrow_mut();s.theme_override=Some(dark);unsafe{s.theme(true);}}}
}
impl Drop for ModernWindow{fn drop(&mut self){self.close();}}
enum Inner{Modern(ModernWindow),Legacy(SettingsDialog)}
/// Drop-in wrapper: a failure to create the modern window leaves the proven legacy settings available.
pub struct SettingsWindow{inner:Inner}
impl SettingsWindow{
 pub fn open(instance:HINSTANCE,owner:HWND,s:&Settings,paused:bool,startup:bool,hint:&str)->io::Result<Self>{let inner=match ModernWindow::open(instance,owner,s,paused,startup,hint){Ok(w)=>Inner::Modern(w),Err(e)=>{if crate::settings_preview_worker::is_isolation_error(&e){let text=if s.english{format!("The native thumbnail worker could not finish: {e}\n\nOpening compatibility settings instead. Your pet, system pointer recovery and saved settings remain available. Close and reopen settings to retry.")}else{format!("动物缩略图工作进程未能完成：{e}\n\n将打开兼容设置，桌宠、系统指针恢复和已保存设置仍可使用。关闭后可重试打开设置。")};crate::host::message(&text);}let d=SettingsDialog::open(instance,owner,s,paused,startup,hint)?;unsafe{let icon=LoadIconW(instance.0,APP_ICON as *const u16);if !icon.is_null(){SendMessageW(d.hwnd().0,WM_SETICON,0,icon as isize);SendMessageW(d.hwnd().0,WM_SETICON,1,icon as isize);}}Inner::Legacy(d)}};Ok(Self{inner})}
 pub fn is_modern(&self)->bool{matches!(&self.inner,Inner::Modern(_))}
 pub fn hwnd(&self)->HWND{match &self.inner{Inner::Modern(w)=>w.hwnd,Inner::Legacy(w)=>w.hwnd()}}
 pub fn is_open(&self)->bool{match &self.inner{Inner::Modern(w)=>w.is_open(),Inner::Legacy(w)=>w.is_open()}}
 pub fn focus(&self){match &self.inner{Inner::Modern(w)=>w.focus(),Inner::Legacy(w)=>w.focus()}}
 pub fn preprocess(&self,m:&mut MSG)->bool{match &self.inner{Inner::Modern(w)=>w.preprocess(m),Inner::Legacy(w)=>w.preprocess(m)}}
 pub fn close(&mut self){match &mut self.inner{Inner::Modern(w)=>w.close(),Inner::Legacy(w)=>w.close()}}
 pub fn refresh(&mut self,s:&Settings,paused:bool,startup:bool,hint:&str){match &mut self.inner{Inner::Modern(w)=>w.refresh(s,paused,startup,hint),Inner::Legacy(w)=>w.refresh(s,paused,startup,hint)}}
 pub fn ack_live(&mut self,serial:u32,field_w:usize,s:&Settings,success:bool){if let Inner::Modern(w)=&mut self.inner{w.ack_live(serial,field_w,s,success);}}
 pub fn ack_preferences(&mut self,s:&Settings){if let Inner::Modern(w)=&mut self.inner{w.ack_preferences(s);}}
 pub fn accepts_cursor_theme_request(&self,serial:u32,op:ThemeOp)->bool{match &self.inner{Inner::Modern(w)=>w.is_open()&&w.state.borrow().theme_draft.pending==Some((serial,op)),Inner::Legacy(w)=>w.accepts_cursor_theme_request(serial,op)}}
 pub fn ack_cursor_theme(&mut self,serial:u32,s:&Settings,outcome:ThemeOutcome,status:ThemeStatus){match &mut self.inner{Inner::Modern(w)=>w.ack_cursor_theme(serial,s,outcome,status),Inner::Legacy(w)=>w.ack_cursor_theme(serial,s,outcome,status)}}
 pub fn set_cursor_theme_status(&mut self,status:ThemeStatus){match &mut self.inner{Inner::Modern(w)=>w.set_cursor_theme_status(status),Inner::Legacy(w)=>w.set_cursor_theme_status(status)}}
 pub fn set_save_failed(&mut self,failed:bool){if let Inner::Modern(w)=&mut self.inner{w.update_save(failed,false);}}
 pub fn ack_save(&mut self,failed:bool){if let Inner::Modern(w)=&mut self.inner{w.update_save(failed,true);}}
 pub fn ack_startup(&mut self,value:bool){if let Inner::Modern(w)=&mut self.inner{w.ack_startup(value);}}
 pub fn set_status(&mut self,fps:Option<f64>,elapsed:f64,quiet:bool){if let Inner::Modern(w)=&mut self.inner{w.status(fps,elapsed,quiet)}}
 pub fn set_frame_timing(&mut self,timing:Option<(f64,f64)>){if let Inner::Modern(w)=&mut self.inner{if w.is_open(){let mut s=w.state.borrow_mut();let value=timing.filter(|(a,b)|a.is_finite()&&b.is_finite()&&*a>=0.&&*a<=*b);if value!=s.frame_timing{s.frame_timing=value;if s.tab==Tab::Performance{unsafe{s.invalidate_dynamic(DynamicField::FrameP95);s.invalidate_dynamic(DynamicField::FrameMax);}}}}}}
 pub fn set_disk_cache_status(&mut self,mode:u8,index_ready:bool,frames:u32,bytes:u64,pending:u32){if let Inner::Modern(w)=&mut self.inner{if w.is_open(){let mut s=w.state.borrow_mut();let value=(mode<=2).then_some((mode,index_ready,frames,bytes,pending));if value!=s.disk_stats{s.disk_stats=value;if s.tab==Tab::Performance{unsafe{s.invalidate_dynamic(DynamicField::DiskCacheStatus);}}}}}}
 pub fn cache_overview_visible(&self)->bool{
  match &self.inner{Inner::Modern(w)=>w.is_open()&&{
   let s=w.state.borrow();s.tab==Tab::Performance&&unsafe{IsWindowVisible(s.main)!=0&&IsIconic(s.main)==0}
  },_=>false}
 }
 pub fn accepts_disk_cleanup_request(&self,serial:u32)->bool{
  matches!(&self.inner,Inner::Modern(w) if w.is_open()&&w.state.borrow().cleanup_request==Some(serial))
 }
 pub fn set_cache_ui(&mut self,value:&CacheUi){
  if let Inner::Modern(w)=&mut self.inner{if w.is_open(){unsafe{w.state.borrow_mut().set_cache_ui(value);}}}
 }
 pub fn ack_disk_cleanup_request(&mut self,serial:u32,actual_mode:Option<u8>,value:&CacheUi){
  if let Inner::Modern(w)=&mut self.inner{if w.is_open(){
   let mut s=w.state.borrow_mut();if s.cleanup_request!=Some(serial){return}
   s.cleanup_request=None;
   // A confirmed operation owns only the cache-mode fields. Never overwrite
   // other uncommitted preferences or the live coat/size/pointer selections.
   if let Some(mode)=actual_mode.filter(|&n|n<=2){s.applied.set_cache_mode(mode);s.draft.set_cache_mode(mode);}
   s.cache_ui=value.clone();
   unsafe{s.sync();}
  }}
 }

 /// Isolated screenshot QA only; changes no global OS theme preference.
 #[doc(hidden)]pub fn set_theme_for_test(&mut self,dark:bool){if let Inner::Modern(w)=&mut self.inner{w.theme_override(dark)}}
 #[doc(hidden)]pub fn glass_alpha_probe_for_test(&self)->Vec<GlassAudit>{match &self.inner{Inner::Modern(w)=>unsafe{w.state.borrow().audit_glass()},_=>Vec::new()}}
 #[doc(hidden)]pub fn backdrop_active_for_test(&self)->bool{match &self.inner{Inner::Modern(w)=>w.state.borrow().glass,_=>false}}
 #[doc(hidden)]pub fn set_glass_for_test(&mut self,force:Option<bool>){if let Inner::Modern(w)=&mut self.inner{let mut s=w.state.borrow_mut();s.glass_override=force;s.glass_fault=false;unsafe{s.theme(true);}}}
 /// Inspect the actual WM_GETICON handles and the owned resource handles.
 #[doc(hidden)]pub fn title_icon_contract_for_test(&self)->bool{match &self.inner{Inner::Modern(w)=>unsafe{let st=w.state.borrow();st.icon_dpi==st.dpi&&st.title_icons.iter().enumerate().all(|(kind,icon)|!icon.is_null()&&SendMessageW(w.hwnd.0,0x007f,kind,0)as H==*icon)},_=>false}}
 /// The actual native child HWND, exposed for isolated UI QA (not a fake control model).
 #[doc(hidden)]pub fn control_for_test(&self,id:i32)->HWND{match &self.inner{Inner::Modern(w)=>HWND(w.state.borrow().child(id)),_=>HWND(null_mut())}}

}
#[cfg(test)]mod tests{use super::*;
 #[test]fn mica_pixel_spans_are_opaque_content_and_clear_gutters(){
  let tile=Rect::new(10,20,6,3);let color=0x00112233;
  let mut pixels=vec![color;18];
  let regions=[Rect::new(8,20,4,2),Rect::new(11,20,3,1),Rect::new(15,21,3,1)];
  finish_mica_pixels(&mut pixels,tile,Some(&regions));
  let opaque=0xff112233;
  assert_eq!(pixels,[opaque,opaque,opaque,opaque,0,0,opaque,opaque,0,0,0,opaque,0,0,0,0,0,0]);
  let mut solid=[0x00112233,0x11001122,0xffffffff,0];
  finish_mica_pixels(&mut solid,Rect::new(0,0,2,2),None);
  assert_eq!(solid,[0xff112233,0xff001122,0xffffffff,0xff000000]);
 }
 #[test]fn premultiplied_glass_pixels_are_bounded(){
 assert_eq!(glass_pixel(0xffffff,0),0);assert_eq!(glass_pixel(0,0xffffff),0xff000000);assert_eq!(glass_pixel(0xffffff,0xffffff),0xffffffff);
 for a in [A_BASE,A_SURFACE,A_CARD,A_BORDER,A_SELECTED,A_STATUS,255]{let q=glass_pixel(0x00abcdef,alpha_color(a));assert_eq!(q>>24,a);assert!((q&255)<=a&&((q>>8)&255)<=a&&((q>>16)&255)<=a);}
 assert!(A_SURFACE>0&&A_SURFACE<200&&A_CARD<220&&A_SELECTED<230&&A_STATUS<220);
}#[test]fn layout_repaint_is_deferred_and_covers_children(){assert_eq!(LAYOUT_MOVE_FLAGS&0x11c,0x11c);assert_eq!(LAYOUT_INVALIDATE_FLAGS&0x481,0x481);assert_eq!(LAYOUT_INVALIDATE_FLAGS&(0x100|0x200),0);}#[test]fn packed_roundtrip_and_invalid_inputs(){for c in 0..COAT_COUNT as u8{for size in [55,78,116]{for o in [10,55,100]{let mut s=Settings::default();s.coat=c;s.size=size;s.opacity=o;s.pointer=PointerMode::SystemDot;s.rate=RateMode::Fps30;s.auto_quiet=false;s.english=true;s.tight_follow=true;s.tight_sit=false;s.tight_prone=false;s.tight_wake=false;s.tight_rest=true;s.tight_dizzy=true;s.tight_board=true;s.enhanced_interaction=true;assert_eq!(decode_apply(encode_apply(&s)),Some(s));}}}assert_eq!(decode_apply(encode_apply(&Settings::default())&0x7fffff),Some(Settings::default()));assert!(decode_apply(-1).is_none());assert!(decode_apply(1isize<<31).is_none());assert!(decode_apply(1isize<<32).is_none());assert!(decode_apply(1isize<<33).is_none());assert!(decode_apply(1<<23).is_none());assert!(decode_apply(0).is_none());}}

#[cfg(test)]mod live_settings_tests{
 use super::*;
 #[test]fn bounded_live_protocol(){
  for (w,values) in [(1,(0..COAT_COUNT as isize).collect::<Vec<_>>()),(2,vec![55,78,116]),(3,vec![10,11,55,100]),(4,vec![0,1,2])]{for v in values{for n in [1,LIVE_SERIAL_MAX]{assert_eq!(decode_live(encode_live(w,v,n).unwrap()),Some((w,v,n)));}}}
  for (w,v,n) in [(0,1,1),(5,1,1),(1,COAT_COUNT as isize,1),(2,56,1),(3,101,1),(4,3,1),(1,1,0),(1,1,LIVE_SERIAL_MAX+1)]{assert!(encode_live(w,v,n).is_none());}
  assert!(decode_live(-1).is_none());assert!(decode_live(0).is_none());assert!(decode_live(1isize<<31).is_none());
 }
 #[test]fn live_aba_stale_refresh_and_ack_never_rollback(){
  let mut applied=Settings::default();let mut draft=applied;draft.baked=true;draft.rate=RateMode::Fps30;
  let mut live=LiveDraft::default();live.record(&mut draft,2,55,1);live.record(&mut draft,2,78,2);live.record(&mut draft,2,55,3);
  let stale=applied;refresh_draft(&mut draft,&applied,&stale,&live,false);assert_eq!(draft.size,55);assert!(draft.baked);
  let mut old=applied;old.size=55;assert_eq!(live.ack(&mut applied,&mut draft,1,2,&old,true),None);assert!(live.waiting(2));assert_eq!(draft.size,55);
  old.size=78;assert_eq!(live.ack(&mut applied,&mut draft,2,2,&old,true),None);assert_eq!(draft.size,55);
  old.size=55;assert_eq!(live.ack(&mut applied,&mut draft,3,2,&old,true),Some(true));assert!(!live.waiting(2));assert_eq!(applied.size,55);assert!(draft.baked);assert_eq!(draft.rate,RateMode::Fps30);
 }
 #[test]fn unrelated_ack_failure_and_reopen(){
  let mut applied=Settings::default();let mut draft=applied;let mut live=LiveDraft::default();
  live.record(&mut draft,1,14,100);live.record(&mut draft,3,32,101);
  let mut s=applied;s.coat=14;assert_eq!(live.ack(&mut applied,&mut draft,100,1,&s,true),Some(true));assert_eq!(draft.opacity,32);assert!(live.waiting(3));
  assert_eq!(live.ack(&mut applied,&mut draft,101,3,&s,false),Some(false));assert_eq!(draft.opacity,100);assert!(!live.waiting(3));
  let mut reopened=LiveDraft::default();let first=next_live_serial().unwrap();let second=next_live_serial().unwrap();assert_ne!(first,second);reopened.record(&mut draft,1,2,second);assert_eq!(reopened.ack(&mut applied,&mut draft,first,1,&s,true),None);assert_eq!(draft.coat,2);
 }
 #[test]fn preferences_apply_and_reset_do_not_copy_appearance(){
  let mut applied=Settings::default();let mut draft=applied;let mut live=LiveDraft::default();
  live.record(&mut draft,2,116,1);live.record(&mut draft,3,42,2);
  assert!(preferences_equal(&draft,&applied));draft.sounds=false;draft.english=true;assert!(!preferences_equal(&draft,&applied));
  // Apply is pending for these preferences, then user toggles sound back.
  let sent=draft;draft.sounds=true;let mut incoming=applied;incoming.coat=7;refresh_draft(&mut draft,&applied,&incoming,&live,true);applied=incoming;
  assert!(draft.sounds);assert!(draft.english);assert_eq!((draft.size,draft.opacity),(116,42));
  copy_preferences(&mut incoming,&sent);assert_eq!(incoming.coat,7);assert!(incoming.english);assert!(!incoming.sounds);
  refresh_draft(&mut draft,&applied,&incoming,&live,true);copy_preferences(&mut applied,&incoming);
  assert!(draft.sounds);assert!(!preferences_equal(&draft,&applied));
  copy_preferences(&mut draft,&Settings::default());assert_eq!((draft.size,draft.opacity),(116,42));
  // Closing the dialog discards this local draft; committed state remains.
  let reopened=applied;assert_eq!(reopened.coat,7);assert!(!reopened.sounds);
 }
}

#[cfg(test)]mod v101_settings_tests{
 use super::*;
 #[test]fn footer_is_disjoint_in_logical_and_scaled_client_bounds(){
  for dpi in [96,120,144,168,192]{
   for w in [320,360,400,480,500,699,700,760,1020]{
    for h in [260,340,480,780]{
     let compact=compact_width(w)||h<380;
     let left=if compact{0}else{(w*26/100).clamp(170,252)};
     let [l,r,a]=footer_layout(w,h,left,compact);
     // The native dropdown's extended height is popup capacity, not its
     // closed field. Use its actual row height for nonintersection here.
     let l=Rect::new(l.l,l.t,l.w(),30);
     let scale=|v:i32|((i64::from(v)*dpi+48)/96)as i32;
     let rects=[l,r,a].map(|q|Rect{l:scale(q.l),t:scale(q.t),r:scale(q.r),b:scale(q.b)});
     for q in rects {assert!(q.l>=0&&q.t>=0&&q.r<=scale(w)&&q.b<=scale(h));}
     for i in 0..3{for j in i+1..3{let a=rects[i];let b=rects[j];assert!(a.r<=b.l||b.r<=a.l||a.b<=b.t||b.b<=a.t,"overlap at {w}x{h} DPI={dpi}");}}
    }
   }
  }
 }
 #[test]fn wheel_ease_elapsed_monotone(){
  let start=std::time::Instant::now();
  let a=ScrollAnimation{from:0,target:48,start,duration_ms:SCROLL_EASE_MS};
  let b=ScrollAnimation{from:48,target:0,..a};
  let mut values=Vec::new();for ms in [0u64,8,24,40,56,72,88,104,120,500]{
   let t=start+std::time::Duration::from_millis(ms);
   let v=a.position(t);assert!((v+b.position(t)-48).abs()<=1);values.push(v);
  }
  assert_eq!(values[0],0);assert!(values[1]>0&&values[1]<48);
  assert_eq!(*values.last().unwrap(),48);
  assert!(values.windows(2).all(|w|w[0]<=w[1]));
  assert!(values.windows(2).filter(|w|w[0]!=w[1]).count()>=5);
 }
 #[test]fn wheel_fraction_and_edges(){
  let mut state=(50,0);
  for _ in 0..120{state=wheel_scroll_step(state.0,100,state.1,-1);}
  assert_eq!(state,(98,0));
  for _ in 0..120{state=wheel_scroll_step(state.0,100,state.1,1);}
  assert_eq!(state,(50,0));
  assert_eq!(wheel_scroll_step(0,100,0,1),(0,0));
  assert_eq!(wheel_scroll_step(100,100,0,-1),(100,0));
  assert_eq!(wheel_scroll_step(99,100,0,-3),(100,0));
  assert_eq!(wheel_scroll_step(100,100,0,3),(99,-24));
  assert_eq!(wheel_scroll_step(99,100,-24,-3),(100,0));
  assert_eq!(wheel_scroll_step(0,0,0,-32768),(0,0));
  assert_eq!(wheel_scroll_step(0,100,0,-32768),(100,0));
 }
 #[test]fn scroll_clip_keeps_only_viewport(){
  let view=Rect::new(0,0,100,80);
  assert_eq!(scroll_intersection(Rect::new(4,-10,30,20),view),Some(Rect::new(4,0,30,10)));
  assert_eq!(scroll_intersection(Rect::new(88,70,40,30),view),Some(Rect::new(88,70,12,10)));
  assert_eq!(scroll_intersection(Rect::new(4,-20,30,20),view),None);
  assert_eq!(scroll_intersection(Rect::new(4,80,30,20),view),None);
 }
 #[test]fn focus_reveal_rounds_away_from_clipping(){
  for dpi in [96,120,144,168,192]{
   assert_eq!(focus_scroll_delta(0,40,100,dpi),0);
   assert_eq!(focus_scroll_delta(40,100,100,dpi),0);
   let below=focus_scroll_delta(82,111,100,dpi);assert!(i64::from(below)*i64::from(dpi)>=11*96);
   let above=focus_scroll_delta(-11,29,100,dpi);assert!(i64::from(above)*i64::from(dpi)<=-11*96);
  }
  assert_eq!(focus_scroll_delta(12,90,70,96),12);
 }
}

#[cfg(test)]mod cursor_theme_ui_tests{
 use super::*;
 #[test]fn cleanup_request_bounded(){
  assert_eq!(decode_disk_cleanup_request(1),Some(1));assert_eq!(decode_disk_cleanup_request(LIVE_SERIAL_MAX as isize),Some(LIVE_SERIAL_MAX));
  for bad in [-1,0,i64::from(LIVE_SERIAL_MAX)as isize+1,isize::MAX]{assert_eq!(decode_disk_cleanup_request(bad),None);}
 }
 #[test]fn theme_request_bounded_and_separate(){
  for op in [ThemeOp::Disable,ThemeOp::Enable,ThemeOp::Recover]{for serial in [1,LIVE_SERIAL_MAX]{assert_eq!(decode_theme_request(encode_theme_request(op,serial).unwrap()),Some((op,serial)));}}
  for serial in [0,LIVE_SERIAL_MAX+1]{assert!(encode_theme_request(ThemeOp::Enable,serial).is_none());}
  for raw in [-1,0,1,2,3,7,1isize<<31,1isize<<24]{assert!(decode_theme_request(raw).is_none());}
  assert!(!valid_live(4,3));assert!(decode_apply(encode_apply(&Settings::default())|3<<13).is_none()); // original 3-mode contract
 }
 #[test]fn theme_ack_never_optimistic_and_apply_cannot_rollback(){
  let mut applied=Settings::default();let mut draft=applied;draft.opacity=37;draft.sounds=false;let mut theme=ThemeDraft::default();
  theme.pending=Some((10,ThemeOp::Enable));let old=applied;
  assert_eq!(theme.ack(&mut applied,&mut draft,9,&old,ThemeOutcome::Succeeded),None);assert!(!draft.cursor_theme);
  assert_eq!(theme.ack(&mut applied,&mut draft,10,&old,ThemeOutcome::Cancelled),Some(ThemeOutcome::Cancelled));assert!(!draft.cursor_theme);
  theme.pending=Some((11,ThemeOp::Enable));let mut on=old;on.cursor_theme=true;
  assert_eq!(theme.ack(&mut applied,&mut draft,11,&on,ThemeOutcome::Succeeded),Some(ThemeOutcome::Succeeded));assert!(draft.cursor_theme);
  assert_eq!(draft.opacity,37);assert!(!draft.sounds);assert!(applied.with_preferences_from(decode_apply(encode_apply(&old)).unwrap()).cursor_theme);
  copy_preferences(&mut draft,&old);assert!(draft.cursor_theme);
  theme.pending=Some((12,ThemeOp::Recover));on.pointer=PointerMode::SystemDot;
  assert_eq!(theme.ack(&mut applied,&mut draft,12,&on,ThemeOutcome::Failed),Some(ThemeOutcome::Failed));assert!(draft.cursor_theme);assert_eq!(draft.pointer,PointerMode::SystemDot);
  theme.pending=Some((13,ThemeOp::Recover));assert_eq!(theme.ack(&mut applied,&mut draft,13,&old,ThemeOutcome::Succeeded),Some(ThemeOutcome::Succeeded));assert!(!draft.cursor_theme);assert_eq!(draft.pointer,PointerMode::System);
  assert!(ThemeStatus::Conflict.warning());assert!(ThemeStatus::RecoveryFailed.warning());
 }
 #[test]fn new_controls_stay_inside_existing_scrollable_section(){
  for dpi in [96i32,120,144,168,192]{for w in [80,120,220,296,320,439,440,700,1010]{let compact=compact_rows(w);let y=317;let rects=cursor_theme_layout(w,y,compact);let b=y+display_base_height(compact)+THEME_EXTRA_HEIGHT;
   let q=|n:i32|((i64::from(n)*i64::from(dpi)+48)/96)as i32;
   let opacity_bottom=y+display_offsets(compact)[5]+33;assert!(q(rects[0].t)>=q(opacity_bottom));
   for r in rects{assert!(r.l>=0&&r.r<=w-2&&r.t>=y&&q(r.b)<q(b));}
   for a in 0..3{for z in a+1..3{assert!(q(rects[a].b)<=q(rects[z].t));}}
  }}
 }
}

#[cfg(test)]mod cursor_theme_native_tests{
 use super::*;
 #[link(name="user32")]extern "system"{
  fn PeekMessageW(m:*mut MSG,w:H,min:u32,max:u32,flags:u32)->i32;
  fn GetWindowTextW(w:H,text:*mut u16,n:i32)->i32;
  fn GetDlgItem(w:H,id:i32)->H;
 }
 #[link(name="kernel32")]extern "system"{fn GetModuleHandleW(name:*const u16)->H;}
 struct Owner(H);impl Drop for Owner{fn drop(&mut self){unsafe{DestroyWindow(self.0);}}}
 unsafe fn title(w:H)->String{let mut buf=[0u16;512];let n=GetWindowTextW(w,buf.as_mut_ptr(),512).max(0)as usize;String::from_utf16_lossy(&buf[..n])}
 unsafe fn request(owner:H,h:H)->(ThemeOp,u32){
  assert!(!h.is_null());SendMessageW(h,0xf5,0,0); // real button BM_CLICK, no system cursor operation
  let mut m:MSG=std::mem::zeroed();assert_ne!(PeekMessageW(&mut m,owner,APP,APP,1),0,"button did not send owner message");
  assert_eq!(m.wParam.0,THEME_REQUEST);decode_theme_request(m.lParam.0).expect("bounded theme token")
 }
 #[test]fn native_theme_controls_are_real_and_wait_for_matching_ack(){
  unsafe{
   let _=crate::initialize_asset_runtime().unwrap();
   let inst=GetModuleHandleW(null());assert!(!inst.is_null());
   let owner=Owner(CreateWindowExW(0,wide("STATIC").as_ptr(),wide("UI QA owner").as_ptr(),0x80000000,0,0,1,1,null_mut(),null_mut(),inst,null_mut()));assert!(!owner.0.is_null());
   let mut s=Settings::default();s.english=true;
   let mut win=SettingsWindow::open(HINSTANCE(inst),HWND(owner.0),&s,false,false,"").expect("real native settings window");
   assert!(win.is_modern());win.focus();SendMessageW(win.control_for_test(TAB_FIRST+1).0,0xf5,0,0);
   let toggle=win.control_for_test(CURSOR_THEME_ID).0;let recover=win.control_for_test(RESTORE_CURSOR_ID).0;let status=win.control_for_test(CURSOR_THEME_STATUS_ID).0;
   assert!(title(toggle).contains("Off"));assert!(title(status).contains("17 cursor roles"));
   assert!(!win.accepts_cursor_theme_request(1,ThemeOp::Enable));
   let (op,n)=request(owner.0,toggle);assert_eq!(op,ThemeOp::Enable);assert!(win.accepts_cursor_theme_request(n,op));assert!(!win.accepts_cursor_theme_request(n,ThemeOp::Recover));assert_eq!(IsWindowEnabled(toggle),0);assert_eq!(IsWindowEnabled(win.control_for_test(POINTER_FIRST).0),0);assert!(title(toggle).contains("Off"));
   win.ack_cursor_theme(n+1,&s,ThemeOutcome::Cancelled,ThemeStatus::Off);assert!(win.accepts_cursor_theme_request(n,op));
   win.ack_cursor_theme(n,&s,ThemeOutcome::Cancelled,ThemeStatus::Off);assert!(!win.accepts_cursor_theme_request(n,op));assert_ne!(IsWindowEnabled(toggle),0);assert!(title(toggle).contains("Off"));
   let (op,n)=request(owner.0,toggle);assert_eq!(op,ThemeOp::Enable);s.cursor_theme=true;win.ack_cursor_theme(n,&s,ThemeOutcome::Succeeded,ThemeStatus::Active);assert!(title(toggle).contains("On"));assert!(title(status).contains("17 system cursor roles"));
   let (op,n)=request(owner.0,recover);assert_eq!(op,ThemeOp::Recover);win.ack_cursor_theme(n,&s,ThemeOutcome::Failed,ThemeStatus::RecoveryFailed);assert!(title(toggle).contains("On"));assert!(title(status).contains("Recovery failed"));assert_ne!(IsWindowEnabled(recover),0);
   let (op,n)=request(owner.0,recover);assert_eq!(op,ThemeOp::Recover);s.cursor_theme=false;win.ack_cursor_theme(n,&s,ThemeOutcome::Succeeded,ThemeStatus::Off);assert!(title(toggle).contains("Off"));assert!(!win.accepts_cursor_theme_request(n,op));win.close();
   // Remove only the old window's harmless close notification from this fake owner.
   let mut m:MSG=std::mem::zeroed();while PeekMessageW(&mut m,owner.0,APP,APP,1)!=0{}
   let mut legacy=SettingsDialog::open(HINSTANCE(inst),HWND(owner.0),&s,false,false,"").expect("native legacy dialog");
   legacy.focus();let toggle=GetDlgItem(legacy.hwnd().0,1024);let recover=GetDlgItem(legacy.hwnd().0,1025);let status=GetDlgItem(legacy.hwnd().0,1026);
   assert_eq!(SendMessageW(toggle,0xf0,0,0),0);
   let (op,n)=request(owner.0,toggle);assert_eq!(op,ThemeOp::Enable);assert!(legacy.accepts_cursor_theme_request(n,op));assert_eq!(SendMessageW(toggle,0xf0,0,0),0);
   legacy.ack_cursor_theme(n,&s,ThemeOutcome::Cancelled,ThemeStatus::Off);assert!(!legacy.accepts_cursor_theme_request(n,op));assert_eq!(SendMessageW(toggle,0xf0,0,0),0);
   let (_,n)=request(owner.0,toggle);s.cursor_theme=true;legacy.ack_cursor_theme(n,&s,ThemeOutcome::Succeeded,ThemeStatus::Active);assert_eq!(SendMessageW(toggle,0xf0,0,0),1);
   let (op,n)=request(owner.0,recover);assert_eq!(op,ThemeOp::Recover);legacy.ack_cursor_theme(n,&s,ThemeOutcome::Failed,ThemeStatus::Conflict);assert_eq!(SendMessageW(toggle,0xf0,0,0),1);assert!(title(status).contains("scheme/session needs recovery confirmation"));
   let (_,n)=request(owner.0,recover);s.cursor_theme=false;legacy.ack_cursor_theme(n,&s,ThemeOutcome::Succeeded,ThemeStatus::Off);assert_eq!(SendMessageW(toggle,0xf0,0,0),0);assert!(title(status).contains("Theme off"));legacy.close();
  }
 }
}

#[cfg(test)]mod v13_native_page_tests{
 use super::*;
 #[link(name="user32")]extern "system"{
  fn PeekMessageW(m:*mut MSG,w:H,min:u32,max:u32,flags:u32)->i32;
  fn PrintWindow(w:H,dc:H,flags:u32)->i32;
  fn ValidateRect(w:H,r:*const Rect)->i32;
  fn GetUpdateRect(w:H,r:*mut Rect,erase:i32)->i32;
 }
 #[link(name="kernel32")]extern "system"{fn GetModuleHandleW(name:*const u16)->H;}
 struct Owner(H);impl Drop for Owner{fn drop(&mut self){unsafe{DestroyWindow(self.0);}}}
 unsafe fn click(win:&SettingsWindow,id:i32){let h=win.control_for_test(id).0;assert!(!h.is_null());SendMessageW(h,0xf5,0,0);}
 unsafe fn message(owner:H)->Option<(usize,isize)>{let mut m:MSG=std::mem::zeroed();if PeekMessageW(&mut m,owner,APP,APP,1)!=0{Some((m.wParam.0,m.lParam.0))}else{None}}
 fn page_state(win:&SettingsWindow)->std::cell::Ref<'_,State>{match &win.inner{Inner::Modern(w)=>w.state.borrow(),_=>panic!("modern settings fallback")}}
 unsafe fn verify_page(win:&SettingsWindow,expected:Tab){
  let s=page_state(win);assert_eq!(s.tab,expected);assert_eq!(s.page_tab,expected);
  assert!(s.scroll>=0&&s.scroll<=s.scroll_max);
  for &(id,h) in &s.controls{if GetParent(h)!=s.panel{continue}
   let on=s.page.controls.iter().any(|(i,r)|*i==id&&!r.is_empty());
   assert_eq!(GetWindowLongPtrW(h,-16)as u32&WS_VISIBLE!=0,on,"tab {:?} id {id}",expected);
  }
  assert_eq!(s.cursor_previews.needs_animation(),expected==Tab::Pointer&&matches!(s.pointer_preview.role,2|3)&&IsWindowVisible(s.main)!=0&&IsIconic(s.main)==0);
 }
 // Native PrintWindow result: a real HWND requests GDI paint, not a generated
 // mockup. Deliberately report as hosted window capture, not physical DWM.
 unsafe fn dump(win:&SettingsWindow,path:&std::path::Path)->Result<(),String>{
  let w=win.hwnd().0;
  let mut r=Rect::default();if GetClientRect(w,&mut r)==0||r.w()<2||r.h()<2{return Err("client unavailable".into())}
  let buf=Scratch::new(null_mut(),r.w(),r.h()).ok_or("DIB unavailable")?;
  if PrintWindow(w,buf.dc,1)==0{return Err("PrintWindow failed".into())}
  GdiFlush();let raw=std::slice::from_raw_parts(buf.bits,r.w()as usize*r.h()as usize);
  if raw.iter().all(|p|*p&0xffffff==raw[0]&0xffffff){return Err("PrintWindow uniform/blocked".into())}
  let mut rgb=Vec::with_capacity(raw.len()*3);for &p in raw{rgb.extend_from_slice(&[(p>>16)as u8,(p>>8)as u8,p as u8]);}
  let out=std::fs::File::create(path).map_err(|e|e.to_string())?;
  let mut enc=png::Encoder::new(std::io::BufWriter::new(out),r.w()as u32,r.h()as u32);enc.set_color(png::ColorType::Rgb);enc.set_depth(png::BitDepth::Eight);
  enc.write_header().map_err(|e|e.to_string())?.write_image_data(&rgb).map_err(|e|e.to_string())?;
  Ok(())
 }
 // Validate the real emitted status() damage with HWND identity, exact
 // physical rectangle and InvalidateRect result, not an unrelated async OS
 // invalidation queued while creating or activating a new window.
 fn take_status_damage()->Vec<(usize,Rect,i32)>{QA_STATUS_DAMAGE.with(|events|std::mem::take(&mut *events.borrow_mut()))}
 unsafe fn status_dirty_contract(win:&mut SettingsWindow){
  let main=win.hwnd().0;
  assert_eq!(page_state(win).tab,Tab::Appearance);
  win.set_status(Some(60.),41.,false);
  // Drain startup drawing and validate before measuring each operation.
  RedrawWindow(main,null(),null_mut(),0x1|0x80|0x100); // INVALIDATE | ALLCHILDREN | UPDATENOW (QA only)
  GdiFlush();assert_ne!(ValidateRect(main,null()),0);
  let _=take_status_damage();
  let mut update=Rect::default();
  for (fps,elapsed) in [(60.,41.),(60.1,41.8)]{
   assert_ne!(ValidateRect(main,null()),0);
   win.set_status(Some(fps),elapsed,false);
   assert!(take_status_damage().is_empty(),"unchanged displayed status emitted an InvalidateRect call");
   // OS-generated damage may arrive asynchronously (e.g. foreground/DWM
   // layout on hosted ARM); never attribute an unowned update to status().
   if GetUpdateRect(main,&mut update,0)!=0{println!("STATUS_OS_ASYNC_DAMAGE unchanged={update:?}; zero status-generated invalidations");}
  }
  for (fps,elapsed,badge) in [(61.,41.8,true),(61.,42.,false)]{
   assert_ne!(ValidateRect(main,null()),0);
   let (requested,q)={let st=page_state(win);let mut client=Rect::default();assert_ne!(GetClientRect(main,&mut client),0);
    let dip=if badge{st.shell.badge}else{st.shell.info};
    let r=st.pr(rect(dip));
    ((!dip.is_empty()).then_some(r),intersect(client,r))
   };
   win.set_status(Some(fps),elapsed,false);
   let actual=take_status_damage();
   if let Some(r)=requested{
    assert_eq!(actual.len(),1,"changed status must emit exactly one damage request");
    assert_eq!((actual[0].0,actual[0].1),(main as usize,r),"status damaged unrelated bounds");
    assert_ne!(actual[0].2,0,"actual InvalidateRect failed");
   }else{assert!(actual.is_empty(),"omitted status emitted damage");}
   if q.w()<=0||q.h()<=0{
    if GetUpdateRect(main,&mut update,0)!=0{println!("STATUS_OS_ASYNC_DAMAGE omitted={update:?}");}
   }else{
    assert_ne!(GetUpdateRect(main,&mut update,0),0,"changed visible status has no Win32 damage");
    if !(overlaps(q,update)&&update.l>=q.l&&update.r<=q.r&&update.t>=q.t&&update.b<=q.b){
     println!("STATUS_OS_ASYNC_DAMAGE visible={update:?}; exact status-generated={q:?}");
    }
   }
  }
  assert_ne!(ValidateRect(main,null()),0);
  let preview=win.control_for_test(PREVIEW_ID).0;let enabled=IsWindowEnabled(preview)!=0;
  win.set_status(Some(61.),42.,true);assert_eq!(IsWindowEnabled(preview),0);
  win.set_status(Some(61.),42.,false);assert_eq!(IsWindowEnabled(preview)!=0,enabled);
  // Restore the ordinary invalidation for remaining regression/capture tests.
  InvalidateRect(main,null(),0);
  println!("STATUS_DIRTY_HWND: actual calls unchanged none; FPS/badge and uptime bounded separately; OS damage diagnosed; quiet preview retained");
 }
 // Compare the real paint entry for full and dirty Mica BGRA DIBs, including
 // transparent gutters, rounded card clipping and text background. No desktop
 // pixel capture or claim that DWM is available on the hosted test runner.
 unsafe fn dirty_mica_paint_contract(st:&State,main:bool,q:Rect){
  let w=if main{st.main}else{st.panel};
  let mut client=Rect::default();assert_ne!(GetClientRect(w,&mut client),0);
  let q=intersect(client,q);if q.w()<=0||q.h()<=0{return}
  let full=Scratch::new(null_mut(),client.w(),client.h()).expect("full native test DIB");
  let partial=Scratch::new(null_mut(),client.w(),client.h()).expect("partial native test DIB");
  assert!(paint_glass(st,full.dc,client,client,main));assert_ne!(GdiFlush(),0);
  let n=(client.w()*client.h())as usize;
  let sentinel=0xff123456;
  std::slice::from_raw_parts_mut(partial.bits,n).fill(sentinel);
  assert!(paint_glass(st,partial.dc,client,q,main));assert_ne!(GdiFlush(),0);
  for y in 0..client.h(){for x in 0..client.w(){
   let i=(y*client.w()+x)as usize;
   if x>=q.l&&x<q.r&&y>=q.t&&y<q.b{
    assert_eq!(*full.bits.add(i),*partial.bits.add(i),"partial paint differs at ({x},{y})");
   }else{assert_eq!(*partial.bits.add(i),sentinel,"partial paint touched clean pixels");}
  }}
 }
 #[test]fn native_four_pages_keep_settings_protocol_and_scroll(){
  unsafe{
   let _=crate::initialize_asset_runtime().unwrap();let inst=GetModuleHandleW(null());assert!(!inst.is_null());
   let owner=Owner(CreateWindowExW(0,wide("STATIC").as_ptr(),wide("v1.3 QA owner").as_ptr(),0x80000000,0,0,1,1,null_mut(),null_mut(),inst,null_mut()));assert!(!owner.0.is_null());
   let mut settings=Settings::default();settings.english=false;
   let isolated_before=crate::settings_preview_worker::successful_workers_for_test();
    let mut win=SettingsWindow::open(HINSTANCE(inst),HWND(owner.0),&settings,false,false,"").expect("native settings");
    if std::env::var_os("CHASEPAW_TEST_THUMBNAIL_WORKER_EXE").is_some(){
     assert_eq!(crate::settings_preview_worker::successful_workers_for_test(),isolated_before+1,
         "production Settings image_init must actually invoke one validated native worker");
     println!("PRODUCTION_IMAGE_INIT_WORKER_CONFIRMED 1");
    }
   assert!(win.is_modern());win.focus();verify_page(&win,Tab::Appearance);
   status_dirty_contract(&mut win);
   for dark in [false,true]{
    win.set_theme_for_test(dark);
    let st=page_state(&win);
    let badge=st.pr(rect(st.shell.badge));dirty_mica_paint_contract(&st,true,badge);
    let panel=st.panel_rect(rect(st.page.panels[0]));let q=Rect::new(panel.l-3,panel.t-3,panel.w()+6,st.px(42));
    dirty_mica_paint_contract(&st,false,q);
   }
   println!("DIRTY_MICA_BGRA: intersecting visible regions of light/dark real full and partial native paint identical");
   let same=win.control_for_test(CARD_FIRST).0;
   click(&win,CURSOR_THEME_ID);
   assert!(message(owner.0).is_none(),"hidden theme switch must not emit action");
   let coat=(settings.coat as usize+1)%COAT_COUNT;click(&win,CARD_FIRST+coat as i32);
   let (action,data)=message(owner.0).expect("live color");assert_eq!(action,LIVE_MODERN);let (field,value,serial)=decode_live(data).unwrap();assert_eq!((field,value),(1,coat as isize));settings.coat=coat as u8;win.ack_live(serial,field,&settings,true);
   click(&win,TAB_FIRST+1);verify_page(&win,Tab::Pointer);assert_eq!(win.control_for_test(CARD_FIRST).0,same);
   click(&win,pointer_page::ROLE_FIRST+2);click(&win,pointer_page::SIZE_LAST);assert!(message(owner.0).is_none(),"local preview must not emit system action");
   {let st=page_state(&win);assert_eq!((st.pointer_preview.role,st.pointer_preview.size),(2,64));assert!(st.anim_timer);}
   click(&win,CURSOR_THEME_ID);let (a,data)=message(owner.0).unwrap();assert_eq!(a,THEME_REQUEST);let (op,n)=decode_theme_request(data).unwrap();assert_eq!(op,ThemeOp::Enable);
   click(&win,TAB_FIRST+2);verify_page(&win,Tab::Interaction);assert!(win.accepts_cursor_theme_request(n,op));
   win.ack_cursor_theme(n,&settings,ThemeOutcome::Cancelled,ThemeStatus::Off);assert!(!win.accepts_cursor_theme_request(n,op));
   assert!(!page_state(&win).anim_timer);
   for id in EXTRA_FIRST..=EXTRA_LAST{assert!(!page_state(&win).on(id));click(&win,id);assert!(page_state(&win).on(id));assert!(message(owner.0).is_none(),"extra must stay staged");}
   click(&win,ENHANCED_ID);assert!(message(owner.0).is_none());assert_ne!(page_state(&win).draft.enhanced_interaction,settings.enhanced_interaction);
   click(&win,TAB_FIRST+3);verify_page(&win,Tab::Performance);assert!(page_state(&win).process_memory.is_some());assert!(message(owner.0).is_none());
   // Real native button posts an isolated bounded owner request. A duplicate
   // click and hidden-page action cannot enqueue a second operation. This test
   // does not invoke the owner confirmation or delete files.
   click(&win,CLEAR_CACHE_ID);
   let (clear_action,raw)=message(owner.0).expect("clear-cache owner request");assert_eq!(clear_action,CLEAR_CACHE_REQUEST);
   let clear_serial=decode_disk_cleanup_request(raw).unwrap();
   assert!(win.accepts_disk_cleanup_request(clear_serial));
   click(&win,CLEAR_CACHE_ID);assert!(message(owner.0).is_none());
   let before=page_state(&win).draft;
   win.ack_disk_cleanup_request(clear_serial,None,&CacheUi::default());
   assert!(!win.accepts_disk_cleanup_request(clear_serial));
   assert_eq!(page_state(&win).draft,before,"cancel does not modify draft");
   let running=CacheUi{cleanup:CacheCleanupUi::Running,..Default::default()};
   win.set_cache_ui(&running);
   click(&win,BAKED_ID);assert_eq!(page_state(&win).draft,before);
   click(&win,CLEAR_CACHE_ID);assert!(message(owner.0).is_none());
   win.set_cache_ui(&CacheUi::default());
   println!("NATIVE_CACHE_CLEANUP_REQUEST_CANCEL_LOCK_OK");
   click(&win,EXTRA_FIRST);assert!(message(owner.0).is_none(),"hidden extra must not mutate");
   for (mode,id) in [(1,BAKED_ID),(0,CACHE_LIVE_ID),(2,CACHE_INSTANT_ID)]{click(&win,id);assert_eq!(page_state(&win).draft.cache_mode(),mode);assert_eq!(CACHE_CHOICES.iter().filter(|id|page_state(&win).on(**id)).count(),1);}
   win.set_frame_timing(Some((12.5,18.75)));assert_eq!(page_state(&win).frame_timing,Some((12.5,18.75)));win.set_frame_timing(Some((20.,10.)));assert!(page_state(&win).frame_timing.is_none());
   win.set_disk_cache_status(2,true,33,1024,4);assert_eq!(page_state(&win).disk_stats,Some((2,true,33,1024,4)));
   click(&win,APPLY_ID);let (a,data)=message(owner.0).unwrap();assert_eq!(a,APPLY_MODERN);let draft=decode_apply(data).unwrap();assert_ne!(draft.enhanced_interaction,settings.enhanced_interaction);assert_eq!(draft.fun_options(),[true;8]);assert_eq!(draft.cache_mode(),2);settings=settings.with_preferences_from(draft);win.ack_preferences(&settings);assert_eq!(page_state(&win).applied.fun_options(),[true;8]);
   // Compact right panel and actual scrollbar, then leave/return without
   // allowing focus to pull a hidden page into view.
   SetWindowPos(win.hwnd().0,null_mut(),20,20,520,440,0x4|0x10);
   click(&win,TAB_FIRST+1);verify_page(&win,Tab::Pointer);
   let old;{let Inner::Modern(w)=&win.inner else{unreachable!()};let mut s=w.state.borrow_mut();let max=s.scroll_max;assert!(max>0);s.scroll_to(max/2);old=s.scroll;assert!(old>0);}
   click(&win,TAB_FIRST+3);click(&win,TAB_FIRST+1);verify_page(&win,Tab::Pointer);assert_eq!(page_state(&win).scroll,old);
   // Keep the existing exact fractional/disabled-motion checks on the real
   // native WndProc. Force the window-local reduced-motion path, not the OS.
   let old_motion;{let Inner::Modern(w)=&win.inner else{unreachable!()};let mut st=w.state.borrow_mut();
    old_motion=st.scroll_motion_enabled;st.scroll_motion_enabled=false;st.scroll_to(0);st.wheel_remainder=0;assert!(st.scroll_max>=50);}
   let panel=page_state(&win).panel;
   let wheel_word=((-1i16)as u16 as usize)<<16;
   for _ in 0..2{SendMessageW(panel,WM_MOUSEWHEEL,wheel_word,0);}
   assert_eq!(page_state(&win).scroll,0);
   assert_eq!(page_state(&win).wheel_remainder,96);
   SendMessageW(panel,WM_MOUSEWHEEL,wheel_word,0);
   // No pumping or WM_TIMER is required for the third fractional event.
   assert_eq!(page_state(&win).scroll,1);
   assert_eq!(page_state(&win).wheel_remainder,24);
   let word=((-60i16)as u16 as usize)<<16;
   SendMessageW(panel,WM_MOUSEWHEEL,word,0);
   assert_eq!(page_state(&win).scroll,25);
   SendMessageW(panel,WM_MOUSEWHEEL,word,0);
   assert_eq!(page_state(&win).scroll,49);
   {let st=page_state(&win);for &(id,q)in &st.page.controls{if q.is_empty(){continue}
    assert_eq!(child_client_rect(st.panel,st.child(id)),Some(st.panel_rect(rect(q))),"scroll geometry for {id}");
   }}
   SendMessageW(panel,WM_MOUSEWHEEL,word,0);
   let saved=73.min(page_state(&win).scroll_max);
   assert_eq!(page_state(&win).scroll,saved);
   click(&win,TAB_FIRST+3);click(&win,TAB_FIRST+1);
   assert_eq!(page_state(&win).scroll,saved);
   SendMessageW(panel,WM_VSCROLL,7,0);assert_eq!(page_state(&win).scroll,page_state(&win).scroll_max);
   SendMessageW(panel,WM_VSCROLL,6,0);assert_eq!(page_state(&win).scroll,0);
   // A full conventional notch must also be reflected synchronously, not
   // wait for a later message during an otherwise idle input stream.
   SendMessageW(panel,WM_MOUSEWHEEL,((-120i16)as u16 as usize)<<16,0);
   assert_eq!(page_state(&win).scroll,48);
   SendMessageW(panel,WM_VSCROLL,6,0);
   println!("NATIVE_WHEEL_IMMEDIATE_REMAINDER_TAB_BOUNDARY_GEOMETRY_OK");
   // Force local animation for a deterministic native HWND exercise (hosted
   // machines can disable OS animations). The actual timer WndProc advances
   // this same elapsed-time planner; use exact timestamps to remove scheduler
   // jitter and check native control placement at every intermediate offset.
   {let Inner::Modern(w)=&win.inner else{unreachable!()};let mut st=w.state.borrow_mut();st.scroll_motion_enabled=true;}
   let notch=((-120i16)as u16 as usize)<<16;
   SendMessageW(panel,WM_MOUSEWHEEL,notch,0);
   let first=page_state(&win).scroll;
   let initial=page_state(&win).scroll_anim.expect("one notch starts local interpolation");
   assert_eq!(initial.target,48);assert!(first>0&&first<36,"first wheel step must be visible but smaller than a notch");
   let mut positions=vec![first];
   for ms in [24u64,40,56,72,88,104,120]{
    let Inner::Modern(w)=&win.inner else{unreachable!()};let mut st=w.state.borrow_mut();
    st.advance_scroll_at(initial.start+std::time::Duration::from_millis(ms));positions.push(st.scroll);
    for &(id,q)in &st.page.controls{if q.is_empty(){continue}
     assert_eq!(child_client_rect(st.panel,st.child(id)),Some(st.panel_rect(rect(q))),"animated scroll geometry for {id}");
    }
   }
   assert!(positions.windows(2).all(|w|w[0]<=w[1]));
   assert!(positions.windows(2).filter(|w|w[0]!=w[1]).count()>=3,"not enough native intermediate positions: {positions:?}");
   assert_eq!(page_state(&win).scroll,48);assert!(page_state(&win).scroll_anim.is_none());assert!(!page_state(&win).scroll_anim_timer);
   // 20Hz conventional notches preserve exact accumulated target, and the
   // first reverse notch reverses the visible direction without a tail queue.
   {let Inner::Modern(w)=&win.inner else{unreachable!()};let mut st=w.state.borrow_mut();
    st.scroll_to(0);let t=std::time::Instant::now();let mut expected=0;
    for i in 0..4{
     expected=(expected+48).min(st.scroll_max);st.wheel_at(-120,t+std::time::Duration::from_millis(i*50));
     assert_eq!(st.scroll_anim.map_or(st.scroll,|a|a.target),expected);
     assert!(expected-st.scroll<=SCROLL_MAX_LEAD);
    }
    let before=st.scroll;let reverse_target=(expected-48).max(0);
    st.wheel_at(120,t+std::time::Duration::from_millis(200));
    assert!(st.scroll<=before,"reverse wheel cannot keep moving forward");
    if let Some(a)=st.scroll_anim{assert_eq!(a.target,reverse_target);st.advance_scroll_at(a.start+std::time::Duration::from_millis(u64::from(a.duration_ms)));}
    assert_eq!(st.scroll,reverse_target);assert!(!st.scroll_anim_timer);
    // Mixed high-resolution reversal which only partially cancels a previous
    // notch must preserve the exact net logical destination.
    let midpoint=if st.scroll_max>=96{st.scroll_max/2}else{0};st.scroll_to(midpoint);st.wheel_remainder=0;
    let t=std::time::Instant::now();st.wheel_at(-120,t);let visible=st.scroll;
    st.wheel_at(30,t+std::time::Duration::from_millis(16));
    assert_eq!(st.scroll,visible,"small opposite input must brake, not jump forward");
    assert_eq!(st.scroll_anim.expect("reduced target pending").target,midpoint+36);
    st.wheel_at(90,t+std::time::Duration::from_millis(32));
    if let Some(a)=st.scroll_anim{assert_eq!(a.target,midpoint);st.advance_scroll_at(a.start+std::time::Duration::from_millis(u64::from(a.duration_ms)));}
    assert_eq!(st.scroll,midpoint,"mixed -120/+30/+90 net-zero");assert_eq!(st.wheel_remainder,0);
   }
   // A real native pointer-preview button press during easing must freeze
   // its actual rectangle, including any focus-reveal queued while held.
   {let Inner::Modern(w)=&win.inner else{unreachable!()};w.state.borrow_mut().scroll_to(0);}
   SendMessageW(panel,WM_MOUSEWHEEL,notch,0);
   let (mouse_offset,role,role_rect)={let st=page_state(&win);let role=st.child(pointer_page::ROLE_FIRST);
    (st.scroll,role,child_client_rect(st.panel,role).unwrap())};
   SendMessageW(role,0x201,1,0x00080008); // WM_LBUTTONDOWN inside preview button
   SendMessageW(panel,REVEAL_FOCUS,0,0);
   SendMessageW(win.hwnd().0,0x113,SCROLL_ANIM_TIMER,0);
   assert_eq!(page_state(&win).scroll,mouse_offset);assert!(page_state(&win).scroll_anim.is_none());
   assert_eq!(child_client_rect(panel,role),Some(role_rect),"held button rectangle moved");
   SendMessageW(role,0x202,0,0x00080008); // WM_LBUTTONUP
   assert!(page_state(&win).mouse_focus_child.is_null());
   // Tab navigation consumes the pending DIP destination into the old tab,
   // never allowing a later timer to move a different page.
   {let Inner::Modern(w)=&win.inner else{unreachable!()};w.state.borrow_mut().scroll_to(0);}
   SendMessageW(panel,WM_MOUSEWHEEL,notch,0);
   click(&win,TAB_FIRST+3);click(&win,TAB_FIRST+1);
   assert_eq!(page_state(&win).scroll,48);assert!(page_state(&win).scroll_anim.is_none());
   SendMessageW(win.hwnd().0,0x113,SCROLL_ANIM_TIMER,0);
   assert_eq!(page_state(&win).scroll,48);
   SendMessageW(panel,WM_VSCROLL,6,0);
   {let Inner::Modern(w)=&win.inner else{unreachable!()};let mut st=w.state.borrow_mut();st.scroll_motion_enabled=old_motion;}
   println!("NATIVE_WHEEL_SMOOTH_ELAPSED_MIXED_REVERSE_MOUSE_GEOMETRY_OK {positions:?}");
   // Synthetic WM_DPICHANGED on real HWNDs; this is not multi-monitor
   // physical verification. Assert page visibility and scrollbar limits.
   for dpi in [96u32,120,144,168,192]{
    let p=Rect::new(20,20,(520*dpi/96)as i32,(440*dpi/96)as i32);
    SendMessageW(win.hwnd().0,0x02e0,((dpi<<16)|dpi)as usize,(&p as *const Rect)as isize);
    assert_eq!(page_state(&win).dpi,dpi);
    for tab in Tab::ALL{click(&win,tab.control_id());verify_page(&win,tab);}
   }
   let p=Rect::new(20,20,1060,780);SendMessageW(win.hwnd().0,0x02e0,((96u32<<16)|96)as usize,(&p as *const Rect)as isize);
   click(&win,TAB_FIRST+1);
   {let Inner::Modern(w)=&win.inner else{unreachable!()};w.state.borrow_mut().scroll_to(0);}
   {let st=page_state(&win);let mut client=Rect::default();assert_ne!(GetClientRect(st.panel,&mut client),0);
    for id in pointer_page::SIZE_FIRST..=pointer_page::SIZE_LAST{let h=st.child(id);assert_ne!(IsWindowVisible(h),0);let mut r=Rect::default();assert_ne!(GetWindowRect(h,&mut r),0);
     let mut a=Point{x:r.l,y:r.t};let mut b=Point{x:r.r,y:r.b};assert_ne!(ScreenToClient(st.panel,&mut a),0);assert_ne!(ScreenToClient(st.panel,&mut b),0);
     assert!(a.x>=0&&a.y>=0&&b.x<=client.r&&b.y<=client.b,"real preview-size HWND outside normal first viewport: id {id} ({},{})-({},{}) vs {}x{}",a.x,a.y,b.x,b.y,client.r,client.b);
    }
   }
   if let Some(dir)=std::env::var_os("CHASEPAW_V13_QA_OUT"){
    let dir=std::path::PathBuf::from(dir);std::fs::create_dir_all(&dir).unwrap();
    // On hosted VMs the actual compositor may be inaccessible. The
    // opaque fallback is a genuine supported mode, opt in just for capture.
    win.set_glass_for_test(Some(false));
    for dark in [false,true]{win.set_theme_for_test(dark);
     for tab in Tab::ALL{click(&win,tab.control_id());{let Inner::Modern(w)=&win.inner else{unreachable!()};w.state.borrow_mut().scroll_to(0);}
      let path=dir.join(format!("native-{:?}-{}.png",tab,if dark{"dark"}else{"light"}));
      match dump(&win,&path){Ok(())=>println!("CAPTURE native HWND PrintWindow {}",path.display()),Err(e)=>println!("UNTESTED native HWND PrintWindow: {e}")}
     }
    }
    win.set_glass_for_test(None);
    println!("MICA native default: eligible={} active={}; PrintWindow fallback captures above do not record DWM composition",allow_system_glass(),win.backdrop_active_for_test());
    // This forced run validates application paint/alpha only, not what the
    // user sees in the physical compositor. Unsupported systems may reject it.
    win.set_glass_for_test(Some(true));
    for tab in Tab::ALL{click(&win,tab.control_id());let rows=win.glass_alpha_probe_for_test();
     if !win.backdrop_active_for_test(){println!("UNTESTED forced Mica app paint {:?}",tab);continue}
     assert!(!rows.is_empty(),"missing Mica paint evidence: {tab:?}");
     let outer=rows.iter().find(|r|r.0=="outer").expect("main composition sample");
     assert!(outer.1>0&&outer.3>0,"main window must contain material gutters and solid content: {outer:?}");
     for row in &rows{
      assert_eq!(row.2+row.4,0,"partial alpha or invalid premultiplication: {row:?}");
      if matches!(row.0.as_str(),"preview"|"status"|"footer"|"ordinary-card"|"selected-card"|"toggle"|"trackbar"|"language"){
       assert!(row.1==0&&row.3>0,"opaque semantic surface missing: {row:?}");
      }
     }
     println!("MICA APP PAINT {tab:?}: {} regions (not compositor evidence)",rows.len());
    }
   }
   win.close();
   assert_eq!(page_state(&win).cursor_previews.stats().image_count,0,"close releases preview storage immediately");
  }
 }
}

#[cfg(test)]mod v14_apply_tests{use super::*;
 #[test]fn extra_payload_has_explicit_marker_and_old_defaults(){let old=Settings::default();let p=encode_apply(&old);assert_eq!((p as u64)>>33,0);assert_eq!(decode_apply(p),Some(old));
 for i in 0..8{let mut s=old;s.set_fun_option(i,true);let p=encode_apply(&s);assert_eq!(decode_apply(p),Some(s));assert!(decode_apply(p&!(1isize<<41)).is_none());assert!(decode_apply(p|(1isize<<42)).is_none());}
 let mut s=old;for i in 0..8{s.set_fun_option(i,true);}assert_eq!(decode_apply(encode_apply(&s)),Some(s));}
}
