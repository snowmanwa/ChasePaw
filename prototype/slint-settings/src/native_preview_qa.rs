//! Explicit stage3 QA command. Actual Slint/winit software compositing
//! readbacks, using the same native worker and same premul bridge as Settings.
#![cfg(windows)]
use crate::{native_preview::frame_image,native_preview_worker::{self,Frame,Request}};
use raw_window_handle::{HasWindowHandle,RawWindowHandle};
use slint::{ComponentHandle,PhysicalSize,LogicalSize,Timer,TimerMode};
use sha2::{Digest,Sha256};
use std::{cell::RefCell,fs,io::Write,path::{Path,PathBuf},rc::Rc,sync::atomic::AtomicBool,time::{Duration,Instant}};
slint::slint!{
 export component PreviewPixelWindow inherits Window {
  title: "ChasePaw actual native pixel QA";
  preferred-width: 222px;
  preferred-height: 222px;
  in property <image> art;
  in property <color> matte: #323d4e;
  in property <float> opacity-factor: 1.;
  background: matte;
  Image {
   source: root.art;
   x:0px; y:0px; width: root.width; height: root.height;
   image-fit: contain; image-rendering: smooth;
   opacity:root.opacity-factor;
  }
 }
}
#[link(name="user32")]extern "system"{fn GetDpiForWindow(hwnd:*mut core::ffi::c_void)->u32;}
fn dpi(w:&PreviewPixelWindow)->u32{
 let h=w.window().window_handle();
 if let Ok(r)=h.window_handle(){if let RawWindowHandle::Win32(h)=r.as_raw(){return unsafe{GetDpiForWindow(h.hwnd.get() as *mut _)}}}0
}
fn write_bmp(path:&Path,n:usize,p:&[u8])->Result<(),String>{
 if p.len()!=n*n*4{return Err("snapshot length".into())}
 let mut f=std::io::BufWriter::new(fs::File::create(path).map_err(|e|e.to_string())?);
 let mut header=[0u8;54];header[..2].copy_from_slice(b"BM");
 header[2..6].copy_from_slice(&((54+n*n*4)as u32).to_le_bytes());header[10..14].copy_from_slice(&54u32.to_le_bytes());
 header[14..18].copy_from_slice(&40u32.to_le_bytes());header[18..22].copy_from_slice(&(n as i32).to_le_bytes());
 header[22..26].copy_from_slice(&(-(n as i32)).to_le_bytes());header[26..28].copy_from_slice(&1u16.to_le_bytes());
 header[28..30].copy_from_slice(&32u16.to_le_bytes());header[34..38].copy_from_slice(&((n*n*4)as u32).to_le_bytes());
 f.write_all(&header).map_err(|e|e.to_string())?;
 for pix in p.chunks_exact(4){f.write_all(&[pix[2],pix[1],pix[0],255]).map_err(|e|e.to_string())?;}f.flush().map_err(|e|e.to_string())
}
// Slint 1.19.1 software renderer integer reference, independently checked
// against the locked published crate SHA256
// 5ec483856c0dc16a6ad3d9048162231db2e018a389625967ce975ad8025d9b33:
// lib.rs apply_opacity and texture alpha (global_alpha * 255. as u8),
// draw_functions.rs fetch_blend_pixel RGBA-premul and TargetPixel::blend.
// At 1:1 native size this is an exact per-channel arithmetic oracle, not a
// widened tolerance. The original continuous-float ideal is also retained
// separately to make intentional quantization visible.
struct Comparison{
 ideal_max:u32,ideal_edge_max:u32,ideal_over2:u64,ideal_edge_mae:f64,
 fixed_max:u32,fixed_edge_max:u32,fixed_nonzero:u64,global_alpha:u32,
}
fn compare(frame:&Frame,actual:&[u8],matte:[u8;3],opacity:f32)->Result<Comparison,String>{
 if actual.len()!=frame.bgra.len(){return Err("physical screenshot/source length mismatch".into())}
 let(mut max_all,mut max_edge,mut over,mut edge_n,mut edge_sum)=(0u32,0u32,0u64,0u64,0u64);
 let(mut fixed_max,mut fixed_edge_max,mut fixed_nonzero)=(0u32,0u32,0u64);
 let ga=(opacity*255.) as u32;
 for(p,q)in frame.bgra.chunks_exact(4).zip(actual.chunks_exact(4)){
  let a=p[3]as f32/255.*opacity;let a8=p[3]as u32*ga/255;
  for c in 0..3{
   let expected=(p[2-c]as f32*opacity+matte[c]as f32*(1.-a)).round().clamp(0.,255.)as u8;
   let ideal=u32::from(expected.abs_diff(q[c]));max_all=max_all.max(ideal);
   if ideal>2{over+=1}if p[3]>0&&p[3]<255{max_edge=max_edge.max(ideal);edge_n+=1;edge_sum+=ideal as u64;}
   let fixed=p[2-c]as u32*ga/255+matte[c]as u32*(255-a8)/255;
   let e=fixed.abs_diff(q[c] as u32);fixed_max=fixed_max.max(e);
   if e!=0{fixed_nonzero+=1}if p[3]>0&&p[3]<255{fixed_edge_max=fixed_edge_max.max(e);}
  }
  if q[3]!=255{return Err("opaque matte readback contains unexpected transparent pixel".into())}
 }
 if edge_n==0{return Err("no native antialias edge pixels".into())}
 Ok(Comparison{ideal_max:max_all,ideal_edge_max:max_edge,ideal_over2:over,ideal_edge_mae:edge_sum as f64/edge_n as f64,fixed_max,fixed_edge_max,fixed_nonzero,global_alpha:ga})
}
const COATS:[u32;3]=[0,3,13];
const MATTES:[([u8;3],f32,&str);3]=[([0x32,0x3d,0x4e],1.,"dark"),([0xdf,0xe9,0xf6],1.,"light"),([0x32,0x3d,0x4e],0.78,"dark78")];
struct Probe{dir:PathBuf,file:fs::File,coat:usize,matte:usize,frame:Option<Frame>,step:u8,mark:Instant,start:Instant,side:u32,scale:f32,actual_dpi:u32,failure:Option<String>}
impl Probe{
 fn fail(&mut self,e:String){self.failure=Some(e);let _=slint::quit_event_loop();}
 fn tick(&mut self,ui:&PreviewPixelWindow)->Result<(),String>{
  if self.start.elapsed()>Duration::from_secs(35){return Err("native composition QA timeout".into())}
  match self.step{
   0 if self.mark.elapsed()>Duration::from_millis(120)=>{
    let scale=ui.window().scale_factor();if !scale.is_finite()||scale<=0.{return Err("actual Slint scale invalid".into())}
    self.scale=scale;self.side=(222.*scale).round()as u32;self.actual_dpi=dpi(ui);
    if self.actual_dpi==0{return Err("no real native HWND DPI".into())}
    ui.window().set_size(PhysicalSize::new(self.side,self.side));
    self.step=1;self.mark=Instant::now();
   }
   1 if self.mark.elapsed()>Duration::from_millis(120)=>{
    let s=ui.window().size();
    if s.width!=self.side||s.height!=self.side{
     if self.mark.elapsed()>Duration::from_secs(2){return Err(format!("physical window not exact: {}x{} target {}",s.width,s.height,self.side))}
     return Ok(())
    }
    let r=Request{generation:self.coat as u64+1,coat:COATS[self.coat],side:self.side};
    // This diagnostic deliberately measures composition after synchronous
    // worker completion; the actual Settings controller is asynchronous.
    let f=native_preview_worker::generate(r,&AtomicBool::new(false))?;
    // Preserve checksum-authenticated exact input for independent recomposition.
    fs::write(self.dir.join(format!("native-coat{:02}-{}px-premul.bgra",f.request.coat,self.side)),&f.bgra).map_err(|e|e.to_string())?;
    ui.set_art(frame_image(&f)?);self.frame=Some(f);self.matte=0;self.step=2;
   }
   2=>{
    let(m,opacity,_)=MATTES[self.matte];
    ui.set_matte(slint::Color::from_rgb_u8(m[0],m[1],m[2]));ui.set_opacity_factor(opacity);
    ui.window().request_redraw();self.step=3;self.mark=Instant::now();
   }
   3 if self.mark.elapsed()>Duration::from_millis(160)=>{
    let shot=ui.window().take_snapshot().map_err(|e|e.to_string())?;
    if shot.width()!=self.side||shot.height()!=self.side{return Err(format!("readback physical size mismatch {}x{}",shot.width(),shot.height()))}
    let f=self.frame.as_ref().ok_or("missing native source")?;let(m,opacity,name)=MATTES[self.matte];
    let cmp=compare(f,shot.as_bytes(),m,opacity)?;
    let path=self.dir.join(format!("slint-coat{:02}-{}-{}px.bmp",f.request.coat,name,self.side));
    write_bmp(&path,self.side as usize,shot.as_bytes())?;
    writeln!(self.file,"{},{},{:.4},{},{},{},{},{},{},{},{},{},{},{:.5},{},{},{},{},{:x}",f.request.coat,self.side,self.scale,self.actual_dpi,name,opacity,shot.width(),shot.height(),f.worker_pid,f.elapsed_ms,cmp.ideal_max,cmp.ideal_edge_max,cmp.ideal_over2,cmp.ideal_edge_mae,cmp.fixed_max,cmp.fixed_edge_max,cmp.fixed_nonzero,cmp.global_alpha,Sha256::digest(&f.bgra)).map_err(|e|e.to_string())?;
    self.file.flush().map_err(|e|e.to_string())?;
    // Renderer match is now *exact* (stricter than the former <=2).
    // Mathematical ideal check is separate: for opaque 1:1 only final
    // one floor operation; for partial opacity, one global quantization
    // and two integer floor operations, at most 3 LSB vs rounded ideal.
    // Cannot waive an unexpected source/mapping/compositor mismatch.
    if cmp.fixed_max!=0||cmp.fixed_nonzero!=0||cmp.ideal_max>if opacity==1.{1}else{3}{
     return Err(format!("premul composition oracle failed coat {} {name}: fixed max {} nonzero {}, ideal max {} over2 {}",f.request.coat,cmp.fixed_max,cmp.fixed_nonzero,cmp.ideal_max,cmp.ideal_over2))
    }
    self.matte+=1;if self.matte>=MATTES.len(){self.coat+=1;self.frame=None;ui.set_art(slint::Image::default());
     if self.coat>=COATS.len(){self.step=4;let _=slint::quit_event_loop();}
     else{self.step=1;self.mark=Instant::now();}
    }else{self.step=2;}
   }
   _=>{}
  }Ok(())
 }
}
pub fn run(out:PathBuf)->Result<(),Box<dyn std::error::Error>>{
 fs::create_dir_all(&out)?;
 let mut file=fs::File::create(out.join("native-composition.csv"))?;
 writeln!(file,"coat,target_px,slint_scale,actual_dpi,matte,opacity,readback_width,readback_height,worker_pid,worker_wall_ms,ideal_max_delta,ideal_max_edge_delta,ideal_channels_over2,ideal_edge_mae,fixed_max_delta,fixed_max_edge_delta,fixed_nonzero_channels,global_alpha,source_bgra_sha256")?;
 let ui=PreviewPixelWindow::new()?;ui.window().set_size(LogicalSize::new(222.,222.));ui.show()?;
 let now=Instant::now();let p=Rc::new(RefCell::new(Probe{dir:out.clone(),file,coat:0,matte:0,frame:None,step:0,mark:now,start:now,side:0,scale:0.,actual_dpi:0,failure:None}));
 let q=p.clone();let weak=ui.as_weak();let timer=Timer::default();
 timer.start(TimerMode::Repeated,Duration::from_millis(30),move||{
  let Some(ui)=weak.upgrade()else{let _=slint::quit_event_loop();return};
  let mut q=q.borrow_mut();if let Err(e)=q.tick(&ui){q.fail(e);}
 });
 slint::run_event_loop()?;drop(timer);ui.hide()?;
 let p=p.borrow();if let Some(e)=&p.failure{fs::write(out.join("native-composition-failure.txt"),e)?;return Err(e.clone().into())}
 if p.step!=4{return Err("native composition probe did not complete all nine cases".into())}
 fs::write(out.join("native-composition-ok.txt"),format!("9 Slint software readback cases PASS; exact fixed-point pixel equation (0 LSB), continuous-float ideal residual disclosed separately. Actual DPI {}, renderer scale {}, exact {}x{} output. Renderer reference, not DWM displayed frame.",p.actual_dpi,p.scale,p.side,p.side))?;
 Ok(())
}
