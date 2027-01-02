#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use slint::{ComponentHandle, LogicalPosition, LogicalSize, Timer, TimerMode};
use slint::platform::{PointerEventButton, WindowEvent};
use std::{cell::RefCell, fs, io::{self, Write}, path::{Path, PathBuf}, rc::Rc, time::{Duration, Instant}};
slint::include_modules!();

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
fn system_reduce_motion()->bool {
    #[link(name="user32")]
    extern "system" { fn SystemParametersInfoW(action:u32,param:u32,pv:*mut i32,flags:u32)->i32; }
    let mut animations = 0i32;
    // SPI_GETCLIENTAREAANIMATION. A failed read conservatively disables UI motion.
    unsafe { SystemParametersInfoW(0x1042,0,&mut animations,0)==0 || animations==0 }
}
#[cfg(not(windows))]
fn system_reduce_motion()->bool { false }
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
                wheel(&ui,-48.0);q.step+=1;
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
                if !ui.get_reduce_motion(){expect(&mut q,"multiple intermediate offsets (motion allowed)",interiors>=2);}
                let csv=String::from("elapsed_ms,offset_dip\n")+&q.samples.iter().map(|(ms,p)|format!("{ms:.3},{p:.3}\n")).collect::<String>();
                let _=fs::write(d.join("scroll-offset.csv"),csv);
                wheel(&ui,-800.0);q.step+=1;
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
                wheel(&ui,800.0);q.step+=1;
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
                ui.window().set_size(LogicalSize::new(840.,560.));q.step+=1;
            }
            12 if t>=4200=>{
                q.notes.push(format!("resized physical={}x{} scale={}",ui.window().size().width,ui.window().size().height,ui.window().scale_factor()));
                expect(&mut q,"compact resize reaches requested logical bounds",(w-840.).abs()<3.0&&(h-560.).abs()<3.0);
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
                let mut report=String::from("Stage 1 native Winit scene QA. Renderer readbacks only.\n");
                for (n,ok) in &q.checks {report.push_str(&format!("{} {n}\n",if *ok {"PASS"}else{"FAIL"}));}
                for v in &q.notes{report.push_str(v);report.push('\n');}
                let _=fs::write(d.join("probe.txt"),report);q.step+=1;let _=slint::quit_event_loop();
            }
            _=>{if t>=20000{let _=fs::write(d.join("error.txt"),"timeout");let _=slint::quit_event_loop();}}
        }
    });
    ui.show()?;slint::run_event_loop()?;drop(timer);ui.hide()?;
    let q=state.borrow();
    if q.step<16 || q.checks.iter().any(|(_,ok)| !*ok){return Err("QA failure, inspect probe.txt".into());}
    Ok(())
}
fn main()->Result<(),Box<dyn std::error::Error>>{
    let start=Instant::now();
    std::env::set_var("SLINT_BACKEND","winit-software");
    let ui=SettingsWindow::new()?;
    ui.set_reduce_motion(system_reduce_motion());
    ui.window().set_size(LogicalSize::new(1120.,720.));
    let mut args=std::env::args_os().skip(1);
    if args.next().as_deref()==Some(std::ffi::OsStr::new("--qa")){
        let path=args.next().map(PathBuf::from).ok_or("expected QA directory")?;
        let result=qa_run(&ui,path.clone(),start);
        if let Err(ref e)=result{let _=fs::write(path.join("error.txt"),e.to_string());}
        result
    } else {
        // No persistence, no IPC, no registry or pet process; X exits the loop.
        ui.run()?;
        Ok(())
    }
}
