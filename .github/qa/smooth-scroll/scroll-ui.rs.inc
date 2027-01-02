// QA-only module appended to scratch modern_settings.rs. No product IPC, no global DPI/theme changes.
#[derive(Clone, Copy)]
pub(crate) struct QaScrollView {
 pub panel:usize,pub xy:isize,pub scroll:i32,pub max:i32,pub dpi:u32,pub actual_dpi:u32,
 pub width:i32,pub height:i32,pub glass:bool,pub eligible:bool,pub dark:bool,pub high_contrast:bool,
 pub focus:usize,pub focus_panel:bool,pub focus_visible:bool,pub layout_errors:usize,pub offset_px:i32,pub anchors:u32,pub system_motion:i32,pub scrollbar_pos:i32,
}
#[derive(Clone,Copy)]
pub(crate) struct QaScrollEvent {pub kind:u8,pub msg:u32,pub hwnd:usize,pub start_us:u64,pub end_us:u64,pub rect_px:i64,pub client_px:i64,pub delta:i32,pub scroll:i32,pub offset_px:i32,pub anchors:u32,pub timer_id:usize}
struct QaScrollTrace{origin:std::time::Instant,events:Vec<QaScrollEvent>}
thread_local!{
 static QA_SCROLL_TRACE:RefCell<Option<QaScrollTrace>>=const{RefCell::new(None)};
 static QA_SCROLL_MOTION:std::cell::Cell<i8>=const{std::cell::Cell::new(-1)};
}
pub(crate) fn qa_scroll_set_motion(mode:i8){QA_SCROLL_MOTION.with(|x|x.set(mode));}
fn qa_scroll_motion_override()->Option<bool>{QA_SCROLL_MOTION.with(|x|match x.get(){0=>Some(false),1=>Some(true),_=>None})}
#[link(name="user32")]extern "system"{#[link_name="SystemParametersInfoW"]fn qa_system_parameters_info(a:u32,b:u32,c:H,d:u32)->i32;}
fn qa_scroll_system_motion()->i32{unsafe{let mut v=0i32;if qa_system_parameters_info(0x1042,0,(&mut v as *mut i32).cast(),0)==0{-1}else{(v!=0)as i32}}}
// Physical position is obtained from the *real* observable child HWNDs, not
// from State.scroll alone. Up to three intersecting anchors remove ±1 px
// independent DIP rounding. Empty anchor sets are explicitly unverified.
unsafe fn qa_scroll_observed_offset(s:&State)->(i32,u32){
 let mut viewport=Rect::default();if GetClientRect(s.panel,&mut viewport)==0{return(i32::MIN,0)}
 let mut values=[0i32;3];let mut n=0;
 for &(id,dip) in &s.page.controls{
  if dip.is_empty(){continue}
  let h=s.child(id);if h.is_null()||IsWindowVisible(h)==0{continue}
  let expected=s.panel_rect(rect(dip));if expected.b<=0||expected.t>=viewport.b||expected.r<=0||expected.l>=viewport.r{continue}
  let mut r=Rect::default();if GetWindowRect(h,&mut r)==0{continue}
  let mut a=Point{x:r.l,y:r.t};let mut b=Point{x:r.r,y:r.b};
  if ScreenToClient(s.panel,&mut a)==0||ScreenToClient(s.panel,&mut b)==0||b.y<=0||a.y>=viewport.b||b.x<=0||a.x>=viewport.r{continue}
  values[n]=s.px(dip.y)-a.y;n+=1;if n==values.len(){break}
 }
 if n==0{return(i32::MIN,0)}values[..n].sort_unstable();(values[n/2],n as u32)
}
#[link(name="user32")] extern "system"{#[link_name="GetUpdateRect"] fn qa_get_update_rect(w:H,r:*mut Rect,erase:i32)->i32;}
pub(crate) fn qa_scroll_begin(origin:std::time::Instant){QA_SCROLL_TRACE.with(|t|*t.borrow_mut()=Some(QaScrollTrace{origin,events:Vec::with_capacity(8192)}));}
pub(crate) fn qa_scroll_end()->Vec<QaScrollEvent>{QA_SCROLL_TRACE.with(|t|t.borrow_mut().take().map_or_else(Vec::new,|x|x.events))}
unsafe fn qa_scroll_enter(w:H,m:u32,a:usize,kind:u8)->Option<QaScrollEvent>{
 if !matches!(m,WM_PAINT|WM_MOUSEWHEEL|WM_DRAWITEM|WM_VSCROLL|WM_SIZE|WM_COMMAND)&&!(m==0x113&&kind==0){return None}
 QA_SCROLL_TRACE.with(|t|{let t=t.borrow();let st=t.as_ref()?;let mut r=Rect::default();let mut c=Rect::default();
 let area=if m==WM_PAINT&&qa_get_update_rect(w,&mut r,0)!=0{i64::from(r.w().max(0))*i64::from(r.h().max(0))}else{0};
 let ca=if m==WM_PAINT&&GetClientRect(w,&mut c)!=0{i64::from(c.w().max(0))*i64::from(c.h().max(0))}else{0};
 Some(QaScrollEvent{kind,msg:m,hwnd:w as usize,start_us:st.origin.elapsed().as_micros()as u64,end_us:0,rect_px:area,client_px:ca,delta:if m==WM_MOUSEWHEEL{((a>>16)&0xffff)as u16 as i16 as i32}else{0},scroll:-1,offset_px:i32::MIN,anchors:0,timer_id:if m==0x113{a}else{0}})
 })
}
unsafe fn qa_scroll_leave(w:H,event:Option<QaScrollEvent>){
 let Some(mut e)=event else{return};
 // End is the true handler completion before QA geometry sampling.
 QA_SCROLL_TRACE.with(|t|{if let Some(st)=t.borrow().as_ref(){e.end_us=st.origin.elapsed().as_micros()as u64;}});
 if e.kind<=1{if let Some(c)=state_of(w){if let Ok(s)=c.try_borrow(){
  e.scroll=s.scroll;
  if e.kind==1&&e.msg==WM_PAINT||e.kind==0&&e.msg==0x113&&e.timer_id==4{
   (e.offset_px,e.anchors)=qa_scroll_observed_offset(&s);
  }
 }}}
 QA_SCROLL_TRACE.with(|t|{if let Some(st)=t.borrow_mut().as_mut(){st.events.push(e);}});
}
unsafe extern "system" fn wnd_proc(w:H,m:u32,a:usize,b:isize)->isize{
 let q=qa_scroll_enter(w,m,a,0);let ret=qa_scroll_original_main(w,m,a,b);qa_scroll_leave(w,q);ret
}
unsafe extern "system" fn panel_proc(w:H,m:u32,a:usize,b:isize)->isize{
 let q=qa_scroll_enter(w,m,a,1);let ret=qa_scroll_original_panel(w,m,a,b);qa_scroll_leave(w,q);ret
}
unsafe extern "system" fn glass_child(w:H,m:u32,a:usize,b:isize,id:usize,data:usize)->isize{
 let q=qa_scroll_enter(w,m,a,2);let ret=qa_scroll_original_child(w,m,a,b,id,data);qa_scroll_leave(w,q);ret
}
impl SettingsWindow{
 pub(crate) fn qa_scroll_select(&mut self,tab:usize,dark:bool,force_opaque:bool,first:bool)->Result<(),String>{
  if !self.is_open()||!self.is_modern(){return Err("real modern settings HWND unavailable".into())}
  self.set_theme_for_test(dark);self.set_glass_for_test(if force_opaque{Some(false)}else{None});
  unsafe{
   if first{let w=self.hwnd().0;let mut mi:MonitorInfo=std::mem::zeroed();mi.size=std::mem::size_of::<MonitorInfo>()as u32;
    if GetMonitorInfoW(MonitorFromWindow(w,2),&mut mi)==0{return Err("monitor work area unavailable".into())}
    let d=GetDpiForWindow(w).max(96)as i32;let ww=(760*d/96).min((mi.work.w()-16).max(400));let hh=(560*d/96).min((mi.work.h()-16).max(360));
    if SetWindowPos(w,null_mut(),mi.work.l+8,mi.work.t+8,ww,hh,0x4|0x10)==0{return Err("QA window resize failed".into())}
   }
   let h=self.control_for_test(TAB_FIRST+tab as i32).0;if h.is_null(){return Err("tab HWND missing".into())}
   SendMessageW(h,0xf5,0,0);if let Inner::Modern(w)=&self.inner{if w.state.borrow().tab.index()!=tab{return Err("native BM_CLICK did not activate requested tab".into())}}let v=self.qa_scroll_view()?;SendMessageW(v.panel as H,WM_VSCROLL,6,0);SetFocus(h);
  }
  Ok(())
 }
 pub(crate) fn qa_scroll_synthetic_dpi(&mut self,dpi:u32)->Result<(),String>{unsafe{
  let w=self.hwnd().0;let mut mi:MonitorInfo=std::mem::zeroed();mi.size=std::mem::size_of::<MonitorInfo>()as u32;
  if GetMonitorInfoW(MonitorFromWindow(w,2),&mut mi)==0{return Err("monitor unavailable".into())}
  let ww=(760*dpi as i32/96).min((mi.work.w()-16).max(400));let hh=(560*dpi as i32/96).min((mi.work.h()-16).max(360));
  let proposed=Rect::new(mi.work.l+8,mi.work.t+8,ww,hh);
  SendMessageW(w,0x02e0,((dpi<<16)|dpi)as usize,(&proposed as *const Rect)as isize);
  if self.qa_scroll_view()?.dpi!=dpi{return Err("synthetic WM_DPICHANGED did not update layout DPI".into())}Ok(())
 }}
 pub(crate) fn qa_scroll_view(&self)->Result<QaScrollView,String>{unsafe{
  let Inner::Modern(w)=&self.inner else{return Err("not a modern window".into())};
  let s=w.state.borrow();let mut c=Rect::default();let mut screen=Rect::default();
  if GetClientRect(s.panel,&mut c)==0||GetWindowRect(s.panel,&mut screen)==0{return Err("panel geometry unavailable".into())}
  let x=screen.l+c.w()/2;let y=screen.t+c.h()/2;let xy=((x as u16 as u32)|((y as u16 as u32)<<16))as isize;
  let f=GetFocus();let fp=!f.is_null()&&IsChild(s.panel,f)!=0;
  let mut fr=Rect::default();let mut fv=false;
  if fp&&GetWindowRect(f,&mut fr)!=0{let mut a=Point{x:fr.l,y:fr.t};let mut b=Point{x:fr.r,y:fr.b};
   if ScreenToClient(s.panel,&mut a)!=0&&ScreenToClient(s.panel,&mut b)!=0{fv=if fr.h()<=c.h(){a.y>=-1&&b.y<=c.b+1}else{b.y>0&&a.y<c.b};}}
  let mut errors=0;
  for &(id,dip) in &s.page.controls {if dip.is_empty(){continue}
   let target=s.panel_rect(rect(dip));if target.b<=0||target.t>=c.b||target.r<=0||target.l>=c.r{continue}
   let h=s.child(id);let mut r=Rect::default();if h.is_null()||IsWindowVisible(h)==0||GetWindowRect(h,&mut r)==0{errors+=1;continue}
   let mut a=Point{x:r.l,y:r.t};let mut b=Point{x:r.r,y:r.b};
   if ScreenToClient(s.panel,&mut a)==0||ScreenToClient(s.panel,&mut b)==0||[(a.x-target.l).abs(),(a.y-target.t).abs(),(b.x-target.r).abs(),(b.y-target.b).abs()].into_iter().any(|v|v>1){errors+=1}
  }
  let(offset_px,anchors)=qa_scroll_observed_offset(&s);
  let mut si:ScrollInfo=std::mem::zeroed();si.size=std::mem::size_of::<ScrollInfo>()as u32;si.mask=4;let scrollbar_pos=if GetScrollInfo(s.panel,1,&mut si)!=0{si.pos}else{-1};
  Ok(QaScrollView{panel:s.panel as usize,xy,scroll:s.scroll,max:s.scroll_max,dpi:s.dpi,actual_dpi:GetDpiForWindow(w.hwnd.0),width:c.w(),height:c.h(),glass:s.glass,eligible:allow_system_glass(),dark:s.dark,high_contrast:s.high_contrast,focus:f as usize,focus_panel:fp,focus_visible:fv,layout_errors:errors,offset_px,anchors,system_motion:qa_scroll_system_motion(),scrollbar_pos})
 }}
}
impl SettingsWindow{
 pub(crate) fn qa_scroll_focus_control(&self,id:i32)->Result<usize,String>{unsafe{
  let Inner::Modern(w)=&self.inner else{return Err("not modern".into())};let (panel,h)={let s=w.state.borrow();(s.panel,s.child(id))};if h.is_null(){return Err("control HWND missing".into())}
  if IsChild(panel,h)!=0{SendMessageW(panel,WM_VSCROLL,7,0);}
  SetFocus(h);Ok(if GetFocus()==h{h as usize}else{0})
 }}
 pub(crate) fn qa_scroll_read_control(&self,id:i32,m:u32)->Result<isize,String>{let h=self.control_for_test(id).0;if h.is_null(){Err("control missing".into())}else{Ok(unsafe{SendMessageW(h,m,0,0)})}}
}

impl SettingsWindow{
 pub(crate) fn qa_scroll_command(&self,code:usize)->Result<(),String>{let v=self.qa_scroll_view()?;unsafe{SendMessageW(v.panel as H,WM_VSCROLL,code,0);}Ok(())}
 pub(crate) fn qa_scroll_switch_tab(&self,tab:usize)->Result<(),String>{
  let h=self.control_for_test(TAB_FIRST+tab as i32).0;if h.is_null(){return Err("tab HWND absent".into())}
  unsafe{SendMessageW(h,0xf5,0,0);}
  if let Inner::Modern(w)=&self.inner{if w.state.borrow().tab.index()!=tab{return Err("tab did not switch via real BM_CLICK".into())}}Ok(())
 }
 pub(crate) fn qa_scroll_resize(&self)->Result<(),String>{unsafe{
  let w=self.hwnd().0;let mut r=Rect::default();if GetWindowRect(w,&mut r)==0||SetWindowPos(w,null_mut(),r.l,r.t,(r.w()-60).max(300),(r.h()-70).max(300),0x4|0x10)==0{return Err("native QA resize failed".into())}Ok(())
 }}
}

impl SettingsWindow{
 pub(crate) fn qa_scroll_pointer_role(&self,role:usize)->Result<(),String>{
  let h=self.control_for_test(pointer_page::ROLE_FIRST+role as i32).0;
  if h.is_null(){return Err("pointer preview role HWND missing".into())}
  unsafe{SendMessageW(h,0xf5,0,0);}
  if let Inner::Modern(w)=&self.inner{if w.state.borrow().pointer_preview.role!=role{return Err("native pointer role click did not select".into())}}Ok(())
 }
 // This functional check is intentionally synchronous: actual native button
 // messages, no timing claim. Its press must freeze visible position without
 // snapping to the outstanding wheel target, then release on the same HWND.
 pub(crate) fn qa_scroll_mouse_bounds(&self,h:usize)->Result<[i32;4],String>{let mut r=Rect::default();if unsafe{GetWindowRect(h as H,&mut r)}==0{return Err("pressed card HWND geometry unavailable".into())}Ok([r.l,r.t,r.r,r.b])}
 pub(crate) fn qa_scroll_pointer_mouse_down(&self)->Result<(usize,usize,isize,i32,[i32;4]),String>{unsafe{
  let Inner::Modern(w)=&self.inner else{return Err("not modern".into())};
  let (h,role,xy,before)={
   let s=w.state.borrow();let mut view=Rect::default();GetClientRect(s.panel,&mut view);
   let mut target=None;
   for id in pointer_page::ROLE_FIRST..=pointer_page::ROLE_LAST{
    let role=(id-pointer_page::ROLE_FIRST)as usize;if role==s.pointer_preview.role{continue}
    let h=s.child(id);let mut r=Rect::default();if h.is_null()||IsWindowVisible(h)==0||GetWindowRect(h,&mut r)==0{continue}
    let mut a=Point{x:r.l,y:r.t};let mut b=Point{x:r.r,y:r.b};
    if ScreenToClient(s.panel,&mut a)==0||ScreenToClient(s.panel,&mut b)==0||a.y<0||b.y>view.b||a.x<0||b.x>view.r{continue}
    let mut c=Rect::default();if GetClientRect(h,&mut c)==0||c.w()<4||c.h()<4{continue}
    let xy=((c.w()/2)as u16 as u32|(((c.h()/2)as u16 as u32)<<16))as isize;
    target=Some((h,role,xy,s.scroll));break
   }target.ok_or("no completely visible different pointer role for in-flight click")?
  };
  let bounds=self.qa_scroll_mouse_bounds(h as usize)?;SendMessageW(h,0x0201,1,xy);Ok((h as usize,role,xy,before,bounds))
 }}
 pub(crate) fn qa_scroll_pointer_mouse_up(&self,h:usize,role:usize,xy:isize)->Result<(),String>{
  unsafe{SendMessageW(h as H,0x0202,0,xy);}
  if let Inner::Modern(w)=&self.inner{if w.state.borrow().pointer_preview.role!=role{return Err("native same-card mouse release failed to select preview".into())}}Ok(())
 }
}
