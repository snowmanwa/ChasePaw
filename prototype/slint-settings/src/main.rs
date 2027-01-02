#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use slint::{ComponentHandle, LogicalPosition, LogicalSize, Timer, TimerMode};
use slint::platform::{PointerEventButton, WindowEvent};
use std::{cell::RefCell, fs, io::{self, Write}, path::{Path, PathBuf}, rc::Rc, time::{Duration, Instant}};
slint::include_modules!();
mod qa_stage2;
mod qa_stage3;
mod config_bridge;
mod ui_bridge;
#[cfg(windows)] include!("native_render_modules.rs");
#[cfg(windows)] mod native_preview_worker;
#[cfg(windows)] mod native_preview;
#[cfg(windows)] mod native_preview_qa;
#[cfg(windows)] mod native_preview_lifecycle_qa;


#[path="../../../src/cursor_theme_art.rs"]
mod cursor_theme_art; // exact original production vector renderer, not system cursor APIs

fn art_pixels(role:usize,n:i32,frame:usize)->slint::SharedPixelBuffer<slint::Rgba8Pixel>{
    let mut raw=vec![0u32;(n*n) as usize];
    cursor_theme_art::rasterize(role,n,frame,&mut raw).expect("valid preview art bounds");
    let mut pixels=slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(n as u32,n as u32);
    for (dst,&src) in pixels.make_mut_bytes().chunks_exact_mut(4).zip(&raw) {
        // AARRGGBB premultiplied words -> premultiplied RGBA, preserve every channel.
        dst.copy_from_slice(&[(src>>16)as u8,(src>>8)as u8,src as u8,(src>>24)as u8]);
    }
    pixels
}
fn art_image(role:usize,n:i32,frame:usize)->slint::Image{
    slint::Image::from_rgba8_premultiplied(art_pixels(role,n,frame))
}
fn raster_size(dip:i32,scale:f32)->i32{((dip as f32*scale).round()as i32).clamp(16,256)}
#[derive(Default)]
struct CursorArtState {
    grid_px:i32,
    stage_px:i32,
    preview:Option<(usize,i32,usize)>,
    epoch:Option<Instant>,
    frames:[Option<slint::Image>;8], // only current role/physical size, lazily filled
}
impl CursorArtState{
    fn refresh(&mut self,ui:&SettingsWindow){
        let s=ui.window().scale_factor();
        if !s.is_finite()||s<=0.{return;}
        if ui.get_page()!=1{
            if self.grid_px!=0 || self.preview.is_some(){
                self.grid_px=0;self.preview=None;self.epoch=None;self.frames=Default::default();
                ui.set_cursor_cached_frames(0);
                ui.set_cursor_grid_images(slint::ModelRc::default());
                ui.set_cursor_preview_image(slint::Image::default());
                ui.set_cursor_frame(0);ui.set_cursor_raster_px(0);
            }
            // Left-stage normal arrow is the same original vector, not the
            // old small screenshot enlarged at 175/200% renderer scale.
            let n=raster_size(46,s);
            if self.stage_px!=n{
                ui.set_stage_cursor_image(art_image(0,n,0));
                ui.set_stage_cursor_raster_px(n);
                self.stage_px=n;
            }
            ui.set_stage_cursor_dip(n as f32/s);
            return;
        }
        if self.stage_px!=0{self.stage_px=0;ui.set_stage_cursor_raster_px(0);ui.set_stage_cursor_image(slint::Image::default());}
        let grid_px=raster_size(48,s);
        if grid_px!=self.grid_px{
            let imgs=(0..cursor_theme_art::ROLE_COUNT).map(|r|art_image(r,grid_px,0)).collect::<Vec<_>>();
            ui.set_cursor_grid_images(slint::ModelRc::new(slint::VecModel::from(imgs)));
            self.grid_px=grid_px;ui.set_cursor_grid_render_count(ui.get_cursor_grid_render_count()+1);
        }
        let role=(ui.get_pointer_role().clamp(0,16)) as usize;
        let n=raster_size(ui.get_cursor_size(),s);
        let changed=self.preview.is_none_or(|(r,p,_)|r!=role || p!=n);
        if changed { self.epoch=None; self.frames=Default::default(); ui.set_cursor_cached_frames(0); }
        let animate=matches!(role,2|3)&&!ui.get_reduce_motion()&&!ui.get_preview_paused();
        let frame=if animate{
            // Original ANI: 8/60 seconds per frame. Monotonic elapsed time,
            // no accumulated tick error and no work if the frame is unchanged.
            let epoch=self.epoch.get_or_insert_with(Instant::now);
            ((epoch.elapsed().as_micros()*60 / 8_000_000) as usize)%cursor_theme_art::ANIMATION_FRAMES
        }else{self.epoch=None;0};
        if self.preview!=Some((role,n,frame)){
            let (hx,hy)=cursor_theme_art::hotspot(role,n);
            if self.frames[frame].is_none() {
                self.frames[frame]=Some(art_image(role,n,frame));
                ui.set_cursor_raster_count(ui.get_cursor_raster_count()+1);
                ui.set_cursor_cached_frames(self.frames.iter().filter(|p|p.is_some()).count()as i32);
            }
            ui.set_cursor_preview_image(self.frames[frame].as_ref().unwrap().clone());
            ui.set_cursor_frame(frame as i32);
            ui.set_cursor_raster_px(n);
            ui.set_cursor_hot_x(hx as i32);ui.set_cursor_hot_y(hy as i32);
            ui.set_cursor_render_count(ui.get_cursor_render_count()+1);
            self.preview=Some((role,n,frame));
        }
    }
}
fn install_cursor_art(ui:&SettingsWindow){
    let state=Rc::new(RefCell::new(CursorArtState::default()));
    state.borrow_mut().refresh(ui);
    let weak=ui.as_weak();
    ui.on_refresh_cursor_art(move||{
        if let Some(ui)=weak.upgrade(){ state.borrow_mut().refresh(&ui); }
    });
}
fn valid_preview(ui:&SettingsWindow)->bool{
    let r=ui.get_pointer_role()as usize;let n=raster_size(ui.get_cursor_size(),ui.window().scale_factor());let f=ui.get_cursor_frame()as usize;
    let (hx,hy)=cursor_theme_art::hotspot(r,n);
    ui.get_cursor_raster_px()==n&&ui.get_cursor_hot_x()==hx as i32&&ui.get_cursor_hot_y()==hy as i32&&
      ui.get_cursor_preview_image().to_rgba8_premultiplied().is_some_and(|p|p.width()==n as u32&&p.height()==n as u32&&p.as_bytes()==art_pixels(r,n,f).as_bytes())
}
fn valid_grid(ui:&SettingsWindow)->bool{
    use slint::Model;
    let n=raster_size(48,ui.window().scale_factor());let imgs=ui.get_cursor_grid_images();
    imgs.row_count()==17&&(0..17usize).all(|r|imgs.row_data(r).and_then(|img|img.to_rgba8_premultiplied()).is_some_and(|p|p.width()==n as u32&&p.height()==n as u32&&p.as_bytes()==art_pixels(r,n,0).as_bytes()))
}


fn click(ui: &SettingsWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let win = ui.window();
    win.dispatch_event(WindowEvent::PointerMoved { position });
    win.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
    win.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
}
fn snapshot(ui: &SettingsWindow, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    // This is a software renderer readback, not a DWM/desktop screenshot.
    let frame = ui.window().take_snapshot()?;
    let (w,h) = (frame.width(), frame.height());
    let stride = w.checked_mul(4).ok_or("bmp overflow")?;
    let size = stride.checked_mul(h).ok_or("bmp overflow")?;
    let mut f = io::BufWriter::new(fs::File::create(path)?);
    f.write_all(b"BM")?;
    f.write_all(&(54u32+size).to_le_bytes())?;
    f.write_all(&[0;4])?;
    f.write_all(&54u32.to_le_bytes())?;
    f.write_all(&40u32.to_le_bytes())?;
    f.write_all(&(w as i32).to_le_bytes())?;
    f.write_all(&(-(h as i32)).to_le_bytes())?; // top-down
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&32u16.to_le_bytes())?;
    f.write_all(&0u32.to_le_bytes())?;
    f.write_all(&size.to_le_bytes())?;
    f.write_all(&[0;16])?;
    let mut row = vec![0u8; stride as usize];
    for pixels in frame.as_bytes().chunks_exact(stride as usize) {
        for (dst,src) in row.chunks_exact_mut(4).zip(pixels.chunks_exact(4)) {
            dst.copy_from_slice(&[src[2],src[1],src[0],255]);
        }
        f.write_all(&row)?;
    }
    f.flush()?;
    Ok(())
}
#[cfg(windows)]
mod native {
    use std::ffi::c_void;
    use slint::ComponentHandle;
    #[repr(C)]
    #[derive(Default)]
    struct Rect { left:i32,top:i32,right:i32,bottom:i32 }
    #[repr(C)]
    struct Point {x:i32,y:i32}
    struct OwnWindow {pid:u32,hwnd:isize,area:i64}
    #[link(name="user32")]
    extern "system" {
        fn SystemParametersInfoW(action:u32,param:u32,pv:*mut c_void,flags:u32)->i32;
        fn GetDpiForSystem()->u32;
        fn GetSystemMetricsForDpi(index:i32,dpi:u32)->i32;
        fn EnumWindows(callback:Option<unsafe extern "system" fn(isize,isize)->i32>,param:isize)->i32;
        fn GetWindowThreadProcessId(hwnd:isize,pid:*mut u32)->u32;
        fn IsWindowVisible(hwnd:*mut c_void)->i32;
        fn GetClientRect(hwnd:isize,rect:*mut Rect)->i32;
        fn ClientToScreen(hwnd:isize,point:*mut Point)->i32;
        fn PostMessageW(hwnd:isize,message:u32,wparam:usize,lparam:isize)->i32;
    }
    unsafe extern "system" fn own_window(hwnd:isize,param:isize)->i32{
        let search=unsafe{&mut *(param as *mut OwnWindow)};
        let mut owner=0u32;let mut r=Rect::default();
        if unsafe{GetWindowThreadProcessId(hwnd,&mut owner)}!=0 && owner==search.pid &&
            unsafe{IsWindowVisible(hwnd as *mut c_void)}!=0 && unsafe{GetClientRect(hwnd,&mut r)}!=0
        {
            let area=(r.right-r.left) as i64*(r.bottom-r.top) as i64;
            if area>search.area{search.area=area;search.hwnd=hwnd;}
        }
        1
    }
    pub fn post_native_wheel(ui:&super::SettingsWindow,delta:i16)->bool{
        let mut search=OwnWindow{pid:std::process::id(),hwnd:0,area:0};
        unsafe{EnumWindows(Some(own_window),(&mut search as *mut OwnWindow) as isize);}
        if search.hwnd==0{return false;}
        // No global SendInput, no movement of the user's pointer; target only our HWND.
        let scale=ui.window().scale_factor();
        let size=ui.window().size();
        let x=(size.width as f32-70.*scale).round() as i32;
        let y=(105.*scale).round() as i32;
        let mut screen=Point{x,y};
        if unsafe{ClientToScreen(search.hwnd,&mut screen)}==0{return false;}
        let pack=|x:i32,y:i32|((x as u16 as u32)|((y as u16 as u32)<<16)) as isize;
        let move_ok=unsafe{PostMessageW(search.hwnd,0x0200,0,pack(x,y))}!=0;
        let wp=(delta as u16 as usize)<<16;
        move_ok&&unsafe{PostMessageW(search.hwnd,0x020A,wp,pack(screen.x,screen.y))}!=0

    }
    pub fn system_reduce_motion()->bool{
        let mut animations=0i32;
        // Read-only SPI_GETCLIENTAREAANIMATION. No app setting writes.
        unsafe{SystemParametersInfoW(0x1042,0,(&mut animations as *mut i32).cast(),0)==0 || animations==0}
    }
    pub fn fit_startup(ui:&super::SettingsWindow) {
        let mut work=Rect::default();
        let ok=unsafe{SystemParametersInfoW(0x0030,0,(&mut work as *mut Rect).cast(),0)}!=0;
        let dpi=unsafe{GetDpiForSystem()}.max(96);
        let real_scale=dpi as f32/96.;
        let scale=std::env::var("SLINT_SCALE_FACTOR").ok().and_then(|s|s.parse::<f32>().ok()).filter(|x|x.is_finite()&&*x>=0.5&&*x<=4.).unwrap_or(real_scale);
        let metric=|i|unsafe{GetSystemMetricsForDpi(i,dpi)}.max(0);
        // SM_CXSIZEFRAME, SM_CYSIZEFRAME, SM_CXPADDEDBORDER, SM_CYCAPTION.
        let border_w=2*(metric(32)+metric(92));
        let border_h=2*(metric(33)+metric(92))+metric(4);
        // Workarea already excludes taskbar. Margin is outside client and frame.
        let margin=(4.*real_scale).ceil() as i32;
        let available_w=work.right-work.left;
        let available_h=work.bottom-work.top;
        if !ok || available_w<=0 || available_h<=0 {
            ui.window().set_size(slint::LogicalSize::new(1120.,720.));return;
        }
        let (w,h)=super::fit_dips(available_w,available_h,border_w,border_h,margin,scale);
        let outer_w=(w*scale).ceil() as i32+border_w;
        let outer_h=(h*scale).ceil() as i32+border_h;
        ui.window().set_size(slint::LogicalSize::new(w,h));
        ui.window().set_position(slint::PhysicalPosition::new(
            work.left+(available_w-outer_w).max(0)/2,
            work.top+(available_h-outer_h).max(0)/2,
        ));
    }
}
fn fit_dips(work_w:i32,work_h:i32,frame_w:i32,frame_h:i32,margin:i32,scale:f32)->(f32,f32){
    // Keep the compact layout's text size and minimum bounds, no font shrink.
    // If a monitor is smaller than the minimum layout even after frame removal,
    // retain accessible layout and report that physical environment separately.
    (((work_w-frame_w-2*margin) as f32/scale).floor().clamp(820.,1120.),
     ((work_h-frame_h-2*margin) as f32/scale).floor().clamp(500.,720.))
}
#[cfg(windows)] use native::system_reduce_motion;
#[cfg(not(windows))]
fn system_reduce_motion()->bool{false}
fn logical_size(ui:&SettingsWindow)->(f32,f32) {
    let w=ui.window(); let sz=w.size(); let f=w.scale_factor();
    (sz.width as f32/f,sz.height as f32/f)
}
fn wheel(ui:&SettingsWindow, dy:f32) {
    let (w,_)=logical_size(ui);
    let p=LogicalPosition::new(w-70.0,105.0);
    ui.window().dispatch_event(WindowEvent::PointerMoved{position:p});
    ui.window().dispatch_event(WindowEvent::PointerScrolled{position:p,delta_x:0.0,delta_y:dy});
}
fn panel_left(ui:&SettingsWindow)->f32 { let(w,_)=logical_size(ui); if w<940.0 {254.0} else {300.0} }
#[derive(Default)]
struct Qa {
    step:usize,
    samples:Vec<(f64,f32)>,
    checks:Vec<(String,bool)>,
    notes:Vec<String>,
    scroll_start:Option<Instant>,
    stream_start:Option<Instant>,
    native_single:Vec<(f64,f32)>,
    native_start:Option<Instant>,
    stream_samples:Vec<(f64,f32)>,
    phase2:qa_stage2::Stage2,
    phase3:qa_stage3::Stage3,
}
fn qa_run(ui:&SettingsWindow,dir:PathBuf,process_start:Instant)->Result<(),Box<dyn std::error::Error>> {
    fs::create_dir_all(&dir)?;
    let state=Rc::new(RefCell::new(Qa::default()));
    fn snap(q:&mut Qa,ui:&SettingsWindow,path:&Path,name:&str){
        let result=snapshot(ui,&path.join(format!("{name}.bmp")));
        if let Err(ref e)=result {q.notes.push(format!("snapshot {name}: {e}"));}
        q.checks.push((format!("snapshot {name}"),result.is_ok()));
    }
    fn expect(q:&mut Qa,name:&str,ok:bool){q.checks.push((name.into(),ok));}
    let weak=ui.as_weak();let s=state.clone();let d=dir.clone();let start=Instant::now();
    let timer=Timer::default();
    timer.start(TimerMode::Repeated,Duration::from_millis(12),move||{
        let Some(ui)=weak.upgrade() else {let _=slint::quit_event_loop();return;};
        let mut q=s.borrow_mut();let t=start.elapsed().as_millis();let(w,h)=logical_size(&ui);
        let left=panel_left(&ui);let panel=w-left-45.0;
        if q.step==17 { if let Some(start)=q.native_start {q.native_single.push((start.elapsed().as_secs_f64()*1000.,ui.get_scroll_pos()));} }
        if q.step>=19 && q.step<=26 {
            if let Some(start)=q.stream_start {q.stream_samples.push((start.elapsed().as_secs_f64()*1000.,ui.get_scroll_pos()));}
        }
        if q.step==3 {
            let ms=q.scroll_start.unwrap().elapsed().as_secs_f64()*1000.;q.samples.push((ms,ui.get_scroll_pos()));
        }
        match q.step {
            0 if t>=400=>{
                q.notes.push(format!("startup_to_first_readback_request_ms={:.2}",process_start.elapsed().as_secs_f64()*1000.0));
                q.notes.push(format!("physical_window={}x{} scale={} logical={}x{} override={} reduce_motion={}",ui.window().size().width,ui.window().size().height,ui.window().scale_factor(),w,h,std::env::var("SLINT_SCALE_FACTOR").unwrap_or_else(|_|"none".into()),ui.get_reduce_motion()));
                expect(&mut q,"real visible native window",ui.window().is_visible());
                if let Ok(v)=std::env::var("SLINT_SCALE_FACTOR") {
                    if let Ok(expected)=v.parse::<f32>() {expect(&mut q,"actual Slint scale matches override",(ui.window().scale_factor()-expected).abs()<0.01);}
                }
                expect(&mut q,"dark default",ui.get_dark_mode());
                if let Ok(expect_motion)=std::env::var("CHASEPAW_QA_EXPECT_MOTION") {
                    expect(&mut q,"actual SPI reduced-motion state matches disposable QA mode",ui.get_reduce_motion()==(expect_motion=="reduced"));
                }
                let (fw,fh)=fit_dips(1920,996,42,82,7,1.75);
                expect(&mut q,"fit math 1920x1080 / 175% respects workarea and frame",
                    fw>=820. && fh>=500. && (fw*1.75).ceil() as i32+42+14<=1920 && (fh*1.75).ceil() as i32+82+14<=996);
                expect(&mut q,"appearance is scrollable",ui.get_scroll_limit()>24.0);
                snap(&mut q,&ui,&d,"01-dark-appearance-top");
                click(&ui,left+14.0+1.5*(panel-72.0)/5.0+11.0,86.0+76.0+49.0);
                q.step+=1;
            }
            1 if t>=650=>{
                expect(&mut q,"orange card changes immediately",ui.get_pet_index()==1 && ui.get_selected_key().as_str()=="orange");
                snap(&mut q,&ui,&d,"02-dark-orange-preview");
                q.step+=1;
            }
            2 if t>=870=>{
                let before=ui.get_scroll_pos();q.samples.push((0.,before));q.scroll_start=Some(Instant::now());
                wheel(&ui,-48.0);
                if ui.get_reduce_motion(){expect(&mut q,"reduced-motion wheel reaches target immediately",(ui.get_scroll_pos()-before-48.).abs()<1.5);}
                q.step+=1;
            }
            3 if t>=1320=>{
                let final_pos=ui.get_scroll_pos();let first=q.samples.first().map(|a|a.1).unwrap_or(0.);
                let mut distinct=q.samples.iter().filter(|(_,p)|*p>first+0.5 && *p<final_pos-0.5).map(|(_,p)|(*p*2.).round() as i32).collect::<Vec<_>>();
                distinct.sort_unstable();distinct.dedup();let interiors=distinct.len();
                let first_change=q.samples.iter().find(|(_,p)|*p>first+0.5).map(|(ms,_)|*ms);
                let settle=q.samples.iter().find(|(_,p)|*p>first+0.5 && (final_pos-*p).abs()<0.5).map(|(ms,_)|*ms);
                let max_jump=q.samples.windows(2).fold(0.0f32,|v,w|v.max((w[1].1-w[0].1).abs()));
                let monotonic=q.samples.windows(2).all(|w|w[1].1+0.5>=w[0].1);
                expect(&mut q,"wheel scroll moves real scene",final_pos>first+20.);
                expect(&mut q,"single wheel moves 48 DIP",(final_pos-first-48.).abs()<1.5);
                expect(&mut q,"wheel motion monotonic",monotonic);
                q.notes.push(format!("wheel initial={first:.3} final={final_pos:.3} distinct_intermediate={interiors} first_change_ms={first_change:?} settle_ms={settle:?} max_adjacent_jump_dip={max_jump:.3}; scene offset samples not DWM presents"));
                // WindowEvent::PointerScrolled is intentionally Cancelled phase in Slint
                // 1.19.1. This direct-scene path is not the native mousewheel animation gate.
                q.notes.push("Direct scene wheel: Slint public API uses Cancelled phase; smoothness is tested through actual Win32 WM_MOUSEWHEEL below.".into());
                let csv=String::from("elapsed_ms,offset_dip\n")+&q.samples.iter().map(|(ms,p)|format!("{ms:.3},{p:.3}\n")).collect::<String>();
                let _=fs::write(d.join("scroll-offset.csv"),csv);
                wheel(&ui,-(ui.get_scroll_limit()-ui.get_scroll_pos()));q.step+=1;
            }
            4 if t>=1800=>{
                expect(&mut q,"scroll reaches bottom",(ui.get_scroll_limit()-ui.get_scroll_pos()).abs()<2.0);
                let offset=ui.get_scroll_pos();
                snap(&mut q,&ui,&d,"03-dark-appearance-bottom");
                click(&ui,left+120.0+2.5*(panel-136.0)/3.0,86.0+424.0+76.0+18.0-offset);
                q.step+=1;
            }
            5 if t>=2050=>{
                expect(&mut q,"size selection applies only preview",ui.get_pet_size()==116);
                let offset=ui.get_scroll_pos();
                click(&ui,left+120.0+(panel-194.0)*0.46,86.0+424.0+128.0+16.0-offset);
                q.step+=1;
            }
            6 if t>=2290=>{
                expect(&mut q,"opacity slider responds",ui.get_pet_opacity()<95.0 && ui.get_pet_opacity()>=10.0);
                let offset=ui.get_scroll_pos();
                click(&ui,left+120.0+(panel-142.0)/4.0,86.0+424.0+182.0+18.0-offset);
                q.step+=1;
            }
            7 if t>=2550=>{
                expect(&mut q,"light theme actual click",!ui.get_dark_mode());
                snap(&mut q,&ui,&d,"04-light-appearance-bottom");
                wheel(&ui,ui.get_scroll_pos());q.step+=1;
            }
            8 if t>=3050=>{
                expect(&mut q,"scroll reverses and reaches top",ui.get_scroll_pos()<1.5);
                snap(&mut q,&ui,&d,"05-light-appearance-top");
                click(&ui,w-166.,h-29.);q.step+=1;
            }
            9 if t>=3300=>{
                expect(&mut q,"reset restores local appearance",ui.get_dark_mode()&&ui.get_pet_index()==0&&ui.get_pet_size()==78&&(ui.get_pet_opacity()-100.).abs()<0.1);
                click(&ui,w-263.,h-29.);q.step+=1;
            }
            10 if t>=3550=>{
                expect(&mut q,"AboutSlint accessible in About",ui.get_show_about());
                snap(&mut q,&ui,&d,"06-about-attribution");
                click(&ui,w/2.+197.,h/2.+116.);
                q.step+=1;
            }
            11 if t>=3770=>{
                expect(&mut q,"About closed",!ui.get_show_about());
                ui.window().set_size(LogicalSize::new(840.,500.));q.step+=1;
            }
            12 if t>=4200=>{
                q.notes.push(format!("resized physical={}x{} scale={}",ui.window().size().width,ui.window().size().height,ui.window().scale_factor()));
                expect(&mut q,"compact resize reaches requested logical bounds",(w-840.).abs()<3.0&&(h-500.).abs()<3.0);
                snap(&mut q,&ui,&d,"07-compact-resized");
                click(&ui,left+14.0+1.5*(panel-72.0)/5.0+11.0,86.0+76.0+49.0);
                q.step+=1;
            }
            13 if t>=4480=>{
                expect(&mut q,"compact view animal card still works",ui.get_pet_index()==1);
                wheel(&ui,-48.0);q.step+=1;
            }
            14 if t>=4950=>{
                expect(&mut q,"compact view scroll still works",ui.get_scroll_pos()>20.0);
                snap(&mut q,&ui,&d,"08-compact-scrolled");
                q.step+=1;
            }
            15 if t>=5200=>{
                wheel(&ui,ui.get_scroll_pos());q.step+=1;
            }
            16 if t>=5900=>{
                expect(&mut q,"compact native wheel starts at top",ui.get_scroll_pos()<1.5);
                q.native_start=Some(Instant::now());q.native_single.push((0.,ui.get_scroll_pos()));
                #[cfg(windows)] expect(&mut q,"posted wheel to own native HWND",native::post_native_wheel(&ui,-120));
                q.step+=1;
            }
            17 if t>=6600=>{
                let final_pos=ui.get_scroll_pos();
                let mut offsets=q.native_single.iter().filter(|(_,p)|*p>0.5&&*p<final_pos-0.5).map(|(_,p)|(*p*2.).round() as i32).collect::<Vec<_>>();
                offsets.sort_unstable();offsets.dedup();
                let jump=q.native_single.windows(2).fold(0.0f32,|v,w|v.max((w[1].1-w[0].1).abs()));
                let first=q.native_single.iter().find(|(_,p)|*p>0.5).map(|(ms,_)|*ms);
                let settle=q.native_single.iter().find(|(_,p)|*p>0.5 && (final_pos-*p).abs()<0.5).map(|(ms,_)|*ms);
                let mono=q.native_single.windows(2).all(|w|w[1].1+0.5>=w[0].1);
                expect(&mut q,"native Winit notch settles 60 DIP",(final_pos-60.).abs()<1.5);
                expect(&mut q,"native Winit notch monotonic",mono);
                if ui.get_reduce_motion(){
                    expect(&mut q,"native reduced-motion wheel one direct step",offsets.is_empty()&&jump>=58.);
                }else{
                    expect(&mut q,"native animation-enabled wheel has multiple distinct intermediate offsets",offsets.len()>=2&&jump<58.);
                }
                q.notes.push(format!("native WM_MOUSEWHEEL 120 delta => 60 DIP (Winit LineDelta x60): final={final_pos:.3} distinct_intermediate={} first_ms={first:?} settle_ms={settle:?} max_adjacent_dip={jump:.3}; native queue, not physical mouse or DWM present",offsets.len()));
                let csv=String::from("elapsed_ms,offset_dip\n")+&q.native_single.iter().map(|(ms,p)|format!("{ms:.3},{p:.3}\n")).collect::<String>();
                let _=fs::write(d.join("native-wheel-offset.csv"),csv);
                #[cfg(windows)] expect(&mut q,"posted reverse notch",native::post_native_wheel(&ui,120));
                q.step+=1;
            }
            18 if t>=7300=>{
                expect(&mut q,"native reverse reaches top",ui.get_scroll_pos()<1.5);
                q.stream_start=Some(Instant::now());q.stream_samples.push((0.,ui.get_scroll_pos()));
                #[cfg(windows)] let _=native::post_native_wheel(&ui,-120);
                q.step+=1;
            }
            19 if t>=7350=>{#[cfg(windows)] let _=native::post_native_wheel(&ui,-120);q.step+=1;}
            20 if t>=7400=>{#[cfg(windows)] let _=native::post_native_wheel(&ui,-120);q.step+=1;}
            21 if t>=8100=>{
                expect(&mut q,"native continuous 3x60 DIP settled",(ui.get_scroll_pos()-180.).abs()<1.5);
                #[cfg(windows)] let _=native::post_native_wheel(&ui,120);
                q.step+=1;
            }
            22 if t>=8150=>{#[cfg(windows)] let _=native::post_native_wheel(&ui,120);q.step+=1;}
            23 if t>=8200=>{#[cfg(windows)] let _=native::post_native_wheel(&ui,120);q.step+=1;}
            24 if t>=8900=>{
                expect(&mut q,"native continuous reverse 3x60 DIP returns to top",ui.get_scroll_pos()<1.5);
                #[cfg(windows)] let _=native::post_native_wheel(&ui,-120);
                q.step+=1;
            }
            25 if t>=8960=>{
                expect(&mut q,"native in-flight reverse had already advanced",ui.get_scroll_pos()>0.5);
                #[cfg(windows)] let _=native::post_native_wheel(&ui,120);
                q.step+=1;
            }
            26 if t>=9700=>{
                expect(&mut q,"native in-flight reversal preserves net input",ui.get_scroll_pos()<1.5);
                click(&ui,left+14.0+0.5*(panel-72.0)/5.0,86.0+76.0+49.0);
                ui.set_focus_probe_tag("".into());
                let mut reached=false;
                for _ in 0..30 {
                    ui.window().dispatch_event(WindowEvent::KeyPressed{text:slint::platform::Key::Tab.into()});
                    ui.window().dispatch_event(WindowEvent::KeyReleased{text:slint::platform::Key::Tab.into()});
                    if ui.get_focus_probe_tag().as_str()=="size-55"{reached=true;break;}
                }
                expect(&mut q,"compact keyboard Tab reaches size control",reached);
                q.step+=1;
            }
            27 if t>=10000=>{
                expect(&mut q,"compact keyboard Tab reveals lower focus",ui.get_scroll_pos()>60.);
                ui.window().dispatch_event(WindowEvent::KeyPressed{text:slint::platform::Key::Return.into()});
                ui.window().dispatch_event(WindowEvent::KeyReleased{text:slint::platform::Key::Return.into()});
                expect(&mut q,"compact keyboard Enter activates size option",ui.get_pet_size()==55);
                snap(&mut q,&ui,&d,"09-compact-keyboard-focus");
                let prev=ui.get_status_line();
                click(&ui,w-45.,h-29.);
                expect(&mut q,"clean live appearance changes do not enable preference Apply",!ui.get_draft_dirty()&&ui.get_status_line()==prev);
                click(&ui,68.,h-29.);
                expect(&mut q,"footer draft changes enable Apply",ui.get_draft_dirty()&&ui.get_enhanced());
                click(&ui,w-45.,h-29.);
                q.step+=1;
            }
            28 if t>=10300=>{
                expect(&mut q,"compact footer Apply remains reachable",ui.get_status_line().as_str().contains("已应用")&&!ui.get_draft_dirty());
                click(&ui,68.,h-29.);click(&ui,w-45.,h-29.);
                let csv=String::from("elapsed_ms,offset_dip\n")+&q.stream_samples.iter().map(|(ms,p)|format!("{ms:.3},{p:.3}\n")).collect::<String>();
                let _=fs::write(d.join("continuous-reverse-offset.csv"),csv);
                q.step+=1;
            }
            29=>{
                let mut phase2=std::mem::take(&mut q.phase2);
                let done=phase2.tick(&ui,&mut q,&d);q.phase2=phase2;
                if done{q.step=30;}
                else if t>90000{q.checks.push(("stage2 completed before timeout".into(),false));q.step=30;}
            }
            30=>{
                let mut phase3=std::mem::take(&mut q.phase3);
                let done=phase3.tick(&ui,&mut q,&d);q.phase3=phase3;
                if done||t>130000{
                    if !done{q.checks.push(("stage3 completed before timeout".into(),false));}
                    let mut report=String::from("Stage 3 native Winit scene QA, including earlier-stage regression. Renderer readbacks and demo scene events; no config writes.\n");
                    for (n,ok) in &q.checks {report.push_str(&format!("{} {n}\n",if *ok {"PASS"}else{"FAIL"}));}
                    for v in &q.notes{report.push_str(v);report.push('\n');}
                    let _=fs::write(d.join("probe.txt"),report);q.step=31;let _=slint::quit_event_loop();
                }
            }
            _=>{if t>=20000{let _=fs::write(d.join("error.txt"),"timeout");let _=slint::quit_event_loop();}}
        }
    });
    ui.show()?;slint::run_event_loop()?;drop(timer);ui.hide()?;
    let q=state.borrow();
    if q.step<31 || q.checks.iter().any(|(_,ok)| !*ok){return Err("QA failure, inspect probe.txt".into());}
    Ok(())
}
fn main()->Result<(),Box<dyn std::error::Error>>{
    #[cfg(windows)]
    if let Some(code)=native_preview_worker::dispatch_worker(){std::process::exit(code)}
    let start=Instant::now();
    std::env::set_var("SLINT_BACKEND","winit-software");
    let mut args=std::env::args_os().skip(1);
    let first=args.next();
    #[cfg(windows)]
    if first.as_deref()==Some(std::ffi::OsStr::new("--qa-native-preview")){
        let path=args.next().map(PathBuf::from).ok_or("expected native preview QA directory")?;
        return native_preview_qa::run(path);
    }
    #[cfg(windows)]
    if first.as_deref()==Some(std::ffi::OsStr::new("--qa-hq-lifecycle")){
        let path=args.next().map(PathBuf::from).ok_or("expected HQ lifecycle QA directory")?;
        return native_preview_lifecycle_qa::run(path);
    }
    let ui=SettingsWindow::new()?;
    install_cursor_art(&ui);
    ui.set_reduce_motion(system_reduce_motion());
    #[cfg(windows)] let _native_preview=native_preview::install_native_preview(&ui);
    if first.as_deref()==Some(std::ffi::OsStr::new("--qa")){
        // Exact logical renderer captures; scale override is explicitly synthetic.
        ui.window().set_size(LogicalSize::new(1120.,720.));
        let path=args.next().map(PathBuf::from).ok_or("expected QA directory")?;
        let result=qa_run(&ui,path.clone(),start);
        if let Err(ref e)=result{let _=fs::write(path.join("error.txt"),e.to_string());}
        result
    } else {
        // Normal entry loads existing preferences without a migration write.
        // The offline adapter rejects any write while the real core/update gates exist.
        // Explicit --demo remains an isolated visual-only session.
        if first.as_deref()!=Some(std::ffi::OsStr::new("--demo")) {ui_bridge::install_offline(&ui);}
        // Normal entry point clamps primary monitor work area including native frame.
        #[cfg(windows)] native::fit_startup(&ui);
        #[cfg(not(windows))] ui.window().set_size(LogicalSize::new(1120.,720.));
        ui.run()?;
        Ok(())
    }
}
