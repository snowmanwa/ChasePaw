// Scratch-only native pixel quality proof, not a production preview API.
#[cfg(test)]
mod preview_aa_probe {
 use super::*;
 use crate::draw_sink::DrawSink;
 use std::{ffi::c_void,io::Write,path::{Path,PathBuf},ptr::{null,null_mut}};
 const NATIVE:usize=2048;
 const MID_SCALE:f64=3.0;
 const REF_SCALE:f64=4.5;
 const SIZES:[(u32,usize,usize);3]=[(96,193,222),(168,338,389),(192,386,444)];
 type H=*mut c_void;
 #[repr(C)]struct BitmapHeader{size:u32,width:i32,height:i32,planes:u16,bpp:u16,compression:u32,image_size:u32,xppm:i32,yppm:i32,used:u32,important:u32}
 #[repr(C)]struct BitmapInfo{header:BitmapHeader,color:u32}
 #[repr(C)]#[derive(Clone,Copy)]struct Blend{op:u8,flags:u8,alpha:u8,format:u8}
 #[link(name="gdi32")]extern "system"{
  fn CreateCompatibleDC(dc:H)->H;fn CreateDIBSection(dc:H,info:*const BitmapInfo,usage:u32,bits:*mut H,section:H,offset:u32)->H;
  fn SelectObject(dc:H,obj:H)->H;fn DeleteObject(obj:H)->i32;fn DeleteDC(dc:H)->i32;fn GdiFlush()->i32;
 }
 #[link(name="msimg32")]extern "system"{
  fn AlphaBlend(dst:H,x:i32,y:i32,w:i32,h:i32,src:H,sx:i32,sy:i32,sw:i32,sh:i32,b:Blend)->i32;
 }
 struct Dib{dc:H,bm:H,old:H,bits:*mut u8,n:usize}
 impl Dib {
  fn new(n:usize)->Self{unsafe{
   assert!((1..=1024).contains(&n));let dc=CreateCompatibleDC(null_mut());assert!(!dc.is_null(),"QA CreateCompatibleDC failed");
   let mut d=Self{dc,bm:null_mut(),old:null_mut(),bits:null_mut(),n};
   let bi=BitmapInfo{header:BitmapHeader{size:40,width:n as i32,height:-(n as i32),planes:1,bpp:32,compression:0,image_size:0,xppm:0,yppm:0,used:0,important:0},color:0};
   let mut ptr:H=null_mut();d.bm=CreateDIBSection(dc,&bi,0,&mut ptr,null_mut(),0);d.bits=ptr.cast();
   assert!(!d.bm.is_null()&&!d.bits.is_null(),"QA DIB creation failed");
   d.old=SelectObject(dc,d.bm);assert!(!d.old.is_null()&&d.old as isize!=-1,"QA SelectObject failed");d
  }}
  fn bytes(&self)->&[u8]{unsafe{std::slice::from_raw_parts(self.bits,self.n*self.n*4)}}
  fn bytes_mut(&mut self)->&mut[u8]{unsafe{std::slice::from_raw_parts_mut(self.bits,self.n*self.n*4)}}
 }
 impl Drop for Dib{fn drop(&mut self){unsafe{if !self.old.is_null()&&self.old as isize!=-1{SelectObject(self.dc,self.old);}if !self.bm.is_null(){DeleteObject(self.bm);}if !self.dc.is_null(){DeleteDC(self.dc);}}}}
 fn validate(p:&[u8],n:usize){
  assert_eq!(p.len(),n*n*4);
  assert!(p.chunks_exact(4).all(|v|v[0]<=v[3]&&v[1]<=v[3]&&v[2]<=v[3]),"not premultiplied");
  assert!(p.chunks_exact(4).any(|v|v[3]!=0),"empty");
 }
 fn bbox(p:&[u8],n:usize)->(usize,usize,usize,usize){
  let(mut x0,mut y0,mut x1,mut y1)=(n,n,0,0);
  for(y,row)in p.chunks_exact(n*4).enumerate(){for(x,v)in row.chunks_exact(4).enumerate(){if v[3]!=0{x0=x0.min(x);x1=x1.max(x+1);y0=y0.min(y);y1=y1.max(y+1);}}}
  assert!(x1>x0&&y1>y0);(x0,y0,x1,y1)
 }
 fn fit(p:&[u8],n:usize,target:usize)->Vec<u8>{
  let(x0,y0,x1,y1)=bbox(p,n);assert!(x0>0&&y0>0&&x1<n&&y1<n,"native alpha clipped");
  let(w,h)=(x1-x0,y1-y0);let fit=(target*FIT+THUMB/2)/THUMB;
  let scale=fit as f64/(w.max(h)as f64);
  let dw=(w as f64*scale).round().clamp(1.,fit as f64)as usize;
  let dh=(h as f64*scale).round().clamp(1.,fit as f64)as usize;
  let xt=taps(w,dw);let yt=taps(h,dh);
  // All four premultiplied channels together. Preserve temporary float
  // precision until both axes have filtered, clamp RGB to alpha just once.
  let mut horiz=vec![0f32;h*dw*4];
  for y in 0..h{for(x,wx)in xt.iter().enumerate(){
   for&(ix,k)in wx{let src=((y0+y)*n+x0+ix)*4;let dst=(y*dw+x)*4;
    for c in 0..4{horiz[dst+c]+=f32::from(p[src+c])*k as f32;}}
  }}
  let mut out=vec![0u8;target*target*4];let(ox,oy)=((target-dw)/2,(target-dh)/2);
  for(y,wy)in yt.iter().enumerate(){for x in 0..dw{
   let mut a=[0f32;4];for&(iy,k)in wy{for c in 0..4{a[c]+=horiz[(iy*dw+x)*4+c]*k as f32;}}
   let i=((oy+y)*target+ox+x)*4;let alpha=a[3].round().clamp(0.,255.)as u8;
   out[i+3]=alpha;for c in 0..3{out[i+c]=a[c].round().clamp(0.,f32::from(alpha))as u8;}
  }}
  validate(&out,target);out
 }
 fn render(rig:&mut LiveRig,canvas:&mut D2dRenderer,coat:usize,scale:f64){
  let id=SIT_FRAME|((coat as u32)<<12);let(_,_,_,k)=LiveRig::draw_params(id,scale).unwrap();
  let mut sink=DrawSink::new();sink.reset((NATIVE/2)as f64,(NATIVE/2)as f64,k);
  rig.commands(id,scale,&mut sink).unwrap();canvas.render(&sink).unwrap();
  validate(canvas.pixels(),NATIVE);let(x0,y0,x1,y1)=bbox(canvas.pixels(),NATIVE);
  assert!(x0>2&&y0>2&&x1+2<NATIVE&&y1+2<NATIVE,"native {} at scale {} clipped: {:?}",coat,scale,(x0,y0,x1,y1));
 }
 // Match original production GDI AlphaBlend for both 160px legacy stretch
 // and physically-sized HQ buffer. Compose onto the UI's actual solid mattes.
 fn compose(p:&[u8],src_n:usize,target:usize,matte:[u8;3],opacity:u8)->Vec<u8>{
  validate(p,src_n);
  let mut src=Dib::new(src_n);src.bytes_mut().copy_from_slice(p);
  let mut dst=Dib::new(target);
  for px in dst.bytes_mut().chunks_exact_mut(4){px.copy_from_slice(&[matte[0],matte[1],matte[2],255]);}
  unsafe{assert_ne!(AlphaBlend(dst.dc,0,0,target as i32,target as i32,src.dc,0,0,src_n as i32,src_n as i32,Blend{op:0,flags:0,alpha:opacity,format:1}),0,"GDI AlphaBlend failed");GdiFlush();}
  let mut out=dst.bytes().to_vec();for p in out.chunks_exact_mut(4){p[3]=255;}out
 }
 // Black/white matte pairs reconstruct effective GDI alpha without assuming
 // that the destination DIB alpha channel has defined composition semantics.
 fn effective_alpha(black:&[u8],white:&[u8])->Vec<u8>{
  black.chunks_exact(4).zip(white.chunks_exact(4)).map(|(b,w)|{
   let delta=(0..3).map(|c|(i32::from(w[c])-i32::from(b[c])).clamp(0,255)).sum::<i32>();
   (255-(delta+1)/3)as u8
  }).collect()
 }
 fn edge_mask(r:&[u8],n:usize)->Vec<bool>{
  let a=|x:usize,y:usize|r[(y*n+x)*4+3];
  let mut out=vec![false;n*n];
  for y in 0..n{for x in 0..n{
   let v=a(x,y);
   let partial=(1..255).contains(&v);
   let mut edge=partial;
   for yy in y.saturating_sub(2)..=(y+2).min(n-1){for xx in x.saturating_sub(2)..=(x+2).min(n-1){
    let q=a(xx,yy);edge|=(q>=128)!=(v>=128)||(1..255).contains(&q);
   }}
   out[y*n+x]=edge;
  }}
  out
 }
 fn alpha_mae(a:&[u8],r:&[u8],edge:&[bool])->f64{
  let mut sum=0u64;let mut count=0u64;for (i,&e)in edge.iter().enumerate(){if e{sum+=u64::from(a[i].abs_diff(r[i*4+3]));count+=1;}}
  sum as f64/count.max(1)as f64
 }
 fn rgb_mae(a:&[u8],r:&[u8],edge:&[bool])->f64{
  let mut sum=0u64;let mut count=0u64;for (i,&e)in edge.iter().enumerate(){if e{for c in 0..3{sum+=u64::from(a[i*4+c].abs_diff(r[i*4+c]));count+=1;}}}
  sum as f64/count.max(1)as f64
 }
 fn iou(a:&[u8],r:&[u8])->f64{
  let(mut intersection,mut union)=(0u64,0u64);for(i,&v)in a.iter().enumerate(){let b=r[i*4+3]>=128;let a=v>=128;intersection+=u64::from(a&&b);union+=u64::from(a||b);}
  intersection as f64/union.max(1)as f64
 }
 fn save(path:&Path,bytes:&[u8]){std::fs::write(path,bytes).unwrap();}
 #[test]fn native_preview_aa_quality(){
  use windows::Win32::System::Com::{CoInitializeEx,CoUninitialize,COINIT_APARTMENTTHREADED};
  let hr=unsafe{CoInitializeEx(None,COINIT_APARTMENTTHREADED)};assert!(hr.is_ok()||hr.0 as u32==0x80010106,"COM error {:?}",hr);
  struct ComGuard(bool);impl Drop for ComGuard{fn drop(&mut self){if self.0{unsafe{CoUninitialize()}}}}
  let _com=ComGuard(hr.is_ok());let _asset=crate::initialize_asset_runtime().unwrap();
  let dir=PathBuf::from(std::env::var_os("CHASEPAW_PREVIEW_AA_OUT").expect("QA output path"));std::fs::create_dir_all(&dir).unwrap();
  let legacy=new_thumbnails().unwrap();
  let mut rig=LiveRig::new();let mut mid=D2dRenderer::new(NATIVE as i32,NATIVE as i32).unwrap();let mut reference=D2dRenderer::new(NATIVE as i32,NATIVE as i32).unwrap();
  let mut csv=std::fs::File::create(dir.join("metrics.csv")).unwrap();
  writeln!(csv,"coat,layout_dpi,logical_size,physical_side,legacy_source_side,mid_native_bbox_w,mid_native_bbox_h,ref_native_bbox_w,ref_native_bbox_h,mid_native_per_fit,ref_native_per_fit,edge_px,old_alpha_mae,new_alpha_mae,old_dark_mae,new_dark_mae,old_light_mae,new_light_mae,old_iou,new_iou,old_dark78_mae,new_dark78_mae,mid_render_ms,ref_render_ms,mid_fit_ms,ref_fit_ms").unwrap();
  for coat in 0..15{
   let start=std::time::Instant::now();render(&mut rig,&mut mid,coat,MID_SCALE);let mr=start.elapsed().as_secs_f64()*1000.;let t=std::time::Instant::now();render(&mut rig,&mut reference,coat,REF_SCALE);let rr=t.elapsed().as_secs_f64()*1000.;
   let(m0,m1,m2,m3)=bbox(mid.pixels(),NATIVE);let(r0,r1,r2,r3)=bbox(reference.pixels(),NATIVE);
   validate(&legacy[coat],THUMB);
   for(dpi,def,large)in SIZES{for(logical,n)in[(193,def),(222,large)]{
    let fit_px=(n*FIT+THUMB/2)/THUMB;
    let t=std::time::Instant::now();let high=fit(mid.pixels(),NATIVE,n);let mf=t.elapsed().as_secs_f64()*1000.;let t=std::time::Instant::now();let ref_px=fit(reference.pixels(),NATIVE,n);let rf=t.elapsed().as_secs_f64()*1000.;
    let edge=edge_mask(&ref_px,n);
    let old_black=compose(&legacy[coat],THUMB,n,[0,0,0],255);
    let old_white=compose(&legacy[coat],THUMB,n,[255,255,255],255);
    let oa=effective_alpha(&old_black,&old_white);
    let na:Vec<u8>=high.chunks_exact(4).map(|p|p[3]).collect();
    let dark=[0x4e,0x3d,0x32];let light=[0xf6,0xe9,0xdf];
    let old_d=compose(&legacy[coat],THUMB,n,dark,255);let new_d=compose(&high,n,n,dark,255);let ref_d=compose(&ref_px,n,n,dark,255);
    let old_l=compose(&legacy[coat],THUMB,n,light,255);let new_l=compose(&high,n,n,light,255);let ref_l=compose(&ref_px,n,n,light,255);
    let old78=compose(&legacy[coat],THUMB,n,dark,199);let new78=compose(&high,n,n,dark,199);let ref78=compose(&ref_px,n,n,dark,199);
    writeln!(csv,"{coat},{dpi},{logical},{n},{THUMB},{},{},{},{},{:.4},{:.4},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.6},{:.6},{:.4},{:.4},{:.3},{:.3},{:.3},{:.3}",m2-m0,m3-m1,r2-r0,r3-r1,(m2-m0).max(m3-m1)as f64/fit_px as f64,(r2-r0).max(r3-r1)as f64/fit_px as f64,edge.iter().filter(|&&x|x).count(),alpha_mae(&oa,&ref_px,&edge),alpha_mae(&na,&ref_px,&edge),rgb_mae(&old_d,&ref_d,&edge),rgb_mae(&new_d,&ref_d,&edge),rgb_mae(&old_l,&ref_l,&edge),rgb_mae(&new_l,&ref_l,&edge),iou(&oa,&ref_px),iou(&na,&ref_px),rgb_mae(&old78,&ref78,&edge),rgb_mae(&new78,&ref78,&edge),mr,rr,mf,rf).unwrap();
    // High-quality raw buffers from the actual native source; preserve
    // selected representatives for optional later Slint readback comparison.
    if matches!(coat,0|3|13)&&logical==222{
     let prefix=format!("coat{coat:02}-dpi{dpi}-n{n}");
     for(name,data)in[("old-dark",&old_d),("hq-dark",&new_d),("ref-dark",&ref_d),("old-light",&old_l),("hq-light",&new_l),("ref-light",&ref_l),("old-dark78",&old78),("hq-dark78",&new78),("ref-dark78",&ref78),("hq-premul",&high),("ref-premul",&ref_px)]{save(&dir.join(format!("{prefix}-{name}.bgra")),data);}
    }
   }}
   csv.flush().unwrap();println!("native coat {coat} mid_bbox={}x{} ref_bbox={}x{} elapsed_ms={}",m2-m0,m3-m1,r2-r0,r3-r1,start.elapsed().as_millis());
  }
 }
}
