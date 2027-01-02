//! Stage 3 scene evidence through the same native AOT UI entry. Demo scene,
//! independent offline adapter actual-config/path tests are separate.
use super::*;
#[derive(Default)]
pub struct Stage3 {
    step:usize, next:Option<Instant>, wait:Option<Instant>, shot_index:usize,
    old_count:i32,
}
fn expect(q:&mut Qa,n:impl Into<String>,ok:bool){q.checks.push((n.into(),ok));}
fn snap(q:&mut Qa,ui:&SettingsWindow,d:&Path,n:&str){let r=snapshot(ui,&d.join(format!("{n}.bmp")));expect(q,format!("snapshot {n}"),r.is_ok());if let Err(e)=r{q.notes.push(e.to_string());}}
fn nav(ui:&SettingsWindow,p:usize){let(w,_)=logical_size(ui);let n=560f32.min(w-350.);click(ui,(w-n)/2.+(p as f32+0.5)*n/4.,34.);}
fn scroll_to(ui:&SettingsWindow,y:f32){wheel(ui,ui.get_scroll_pos()-y.clamp(0.,ui.get_scroll_limit()));}
fn cclick(ui:&SettingsWindow,x:f32,y:f32){let(_,h)=logical_size(ui);scroll_to(ui,y-(h-158.)/2.);click(ui,panel_left(ui)+x,86.+y-ui.get_scroll_pos());}
fn dark(ui:&SettingsWindow,on:bool){let p=ui.get_panel_width_dip();cclick(ui,120.+(if on{0.75}else{0.25})*(p-142.)+if on{6.}else{0.},624.);}
fn pet(ui:&SettingsWindow,i:usize){let p=ui.get_panel_width_dip();let tw=(p-72.)/5.;cclick(ui,14.+(i%5)as f32*(tw+11.)+tw/2.,76.+(i/5)as f32*106.+49.);}
fn ready(ui:&SettingsWindow)->bool{
    let s=ui.window().scale_factor();
    ui.get_native_preview_ready()&&ui.get_native_preview_coat()==ui.get_pet_index()&&
     ui.get_native_preview_px()==(ui.get_preview_side_dip()*s).round() as i32&&
     (ui.get_native_preview_scale()-s).abs()<0.01&&
     ui.get_native_preview().to_rgba8_premultiplied().is_some_and(|p|p.width()==ui.get_native_preview_px()as u32&&p.height()==p.width())
}
const SHOTS:[(usize,bool,f32,&str);20]=[
    (0,true,0.,"appearance-dark"),(0,true,1.,"appearance-dark-bottom"),
    (1,true,0.,"pointer-dark"),(1,true,1.,"pointer-dark-bottom"),
    (2,true,0.,"interaction-dark"),(2,true,0.5,"interaction-dark-middle"),(2,true,1.,"interaction-dark-bottom"),
    (3,true,0.,"performance-dark"),(3,true,0.5,"performance-dark-middle"),(3,true,1.,"performance-dark-bottom"),
    (0,false,0.,"appearance-light"),(0,false,1.,"appearance-light-bottom"),
    (1,false,0.,"pointer-light"),(1,false,1.,"pointer-light-bottom"),
    (2,false,0.,"interaction-light"),(2,false,0.5,"interaction-light-middle"),(2,false,1.,"interaction-light-bottom"),
    (3,false,0.,"performance-light"),(3,false,0.5,"performance-light-middle"),(3,false,1.,"performance-light-bottom")];
impl Stage3 {
    fn go(&mut self,ms:u64){self.step+=1;self.next=Some(Instant::now()+Duration::from_millis(ms));self.wait=None;}
    fn wait_ready(&mut self,ui:&SettingsWindow,q:&mut Qa,label:&str)->bool{
        if ready(ui){expect(q,label,true);q.notes.push(format!("HQ ready: coat={} px={} scale={} gen={} count={}",ui.get_native_preview_coat(),ui.get_native_preview_px(),ui.get_native_preview_scale(),ui.get_native_preview_generation(),ui.get_native_preview_render_count()));return true}
        if self.wait.get_or_insert_with(Instant::now).elapsed()>Duration::from_secs(12){
            expect(q,label,false);q.notes.push(format!("HQ unavailable: {}",ui.get_native_preview_status()));return true
        } false
    }
    pub fn tick(&mut self,ui:&SettingsWindow,q:&mut Qa,d:&Path)->bool{
        if self.next.is_some_and(|x|Instant::now()<x){return false}
        let(w,h)=logical_size(ui);let p=ui.get_panel_width_dip();
        match self.step {
            0=>{ui.window().set_size(LogicalSize::new(1120.,720.));nav(ui,0);self.go(300);}
            1=>{pet(ui,0);scroll_to(ui,0.);self.go(100);}
            2=>{if self.wait_ready(ui,q,"native HQ selection actual physical dimensions"){self.old_count=ui.get_native_preview_render_count();self.go(150);}}
            3=>{expect(q,"stable HQ selection does not regenerate",ui.get_native_preview_render_count()==self.old_count);pet(ui,1);pet(ui,13);self.go(150);}
            4=>{if self.wait_ready(ui,q,"rapid selection converges to latest Devon generation"){expect(q,"latest selected animal is Devon",ui.get_native_preview_coat()==13);pet(ui,0);self.go(150);}}
            5=>{if self.wait_ready(ui,q,"native HQ restored black cat"){nav(ui,3);self.go(150);}}
            6=>{
                expect(q,"performance page and missing core measurements explicit",ui.get_page()==3&&[ui.get_metric_fps(),ui.get_metric_private(),ui.get_metric_working_set(),ui.get_metric_frame_p95(),ui.get_metric_frame_max(),ui.get_metric_render_mode(),ui.get_metric_runtime_status(),ui.get_metric_cache_index(),ui.get_metric_cache_overview()].iter().all(|s|s.as_str()=="—"));
                cclick(ui,100.,605.);expect(q,"cache cleanup confirmation is demo only",ui.get_show_cache_confirm()&&ui.get_demo_mode());
                click(ui,w/2.+86.,h/2.+76.);expect(q,"cancel closes cache confirmation",!ui.get_show_cache_confirm());self.go(80);
            }
            7=>{
                cclick(ui,128.+2.5*(p-144.)/3.,766.);cclick(ui,p/2.,844.+2.*46.);
                expect(q,"30fps and on-demand setting are draft only",ui.get_rate_mode()==2&&ui.get_cache_mode()==2&&ui.get_draft_dirty());
                cclick(ui,p-38.,1153.);cclick(ui,128.+1.5*(p-144.)/2.,1204.);
                expect(q,"language and updates also draft only",ui.get_english()&&!ui.get_applied_english()&&!ui.get_updates());
                click(ui,w-45.,h-29.);self.go(150);
            }
            8=>{
                expect(q,"Apply commits demo preferences including EN",!ui.get_draft_dirty()&&ui.get_applied_english());scroll_to(ui,ui.get_scroll_limit());snap(q,ui,d,"stage3-performance-english-bottom");
                cclick(ui,128.+0.5*(p-144.)/2.,1204.);click(ui,w-45.,h-29.);self.go(120);
            }
            9=>{
                expect(q,"Chinese language restored on Apply",!ui.get_english()&&!ui.get_applied_english());
                click(ui,w-166.,h-29.);click(ui,w-45.,h-29.);self.go(120);
            }
            10=>{
                expect(q,"reset restores demo performance defaults",ui.get_rate_mode()==0&&ui.get_cache_mode()==0&&ui.get_updates()&&!ui.get_english()&&!ui.get_draft_dirty());
                nav(ui,0);dark(ui,true);scroll_to(ui,0.);self.go(140);
            }
            11=>{
                if !self.wait_ready(ui,q,"final captures use actual HQ preview"){return false}
                // All pages are captured in both themes, with lower sections
                // separately captured rather than pretending entire scrollable
                // content fits the native viewport.
                if self.shot_index>=SHOTS.len(){return true}
                let(page,is_dark,fraction,name)=SHOTS[self.shot_index];
                if ui.get_dark_mode()!=is_dark{nav(ui,0);dark(ui,is_dark);}
                nav(ui,page);scroll_to(ui,ui.get_scroll_limit()*fraction);
                // allow the next tick to capture after layout + image updates
                self.step=12;self.next=Some(Instant::now()+Duration::from_millis(140));
                q.notes.push(format!("capture next stage3-{name}")); 
            }
            12=>{
                let(page,theme,fraction,name)=SHOTS[self.shot_index];
                expect(q,format!("capture {name} page, theme and exact viewport"),ui.get_page()==page as i32&&ui.get_dark_mode()==theme&&(ui.get_scroll_pos()-ui.get_scroll_limit()*fraction).abs()<2.);
                if page!=1{
                    let n=raster_size(46,ui.window().scale_factor());
                    expect(q,format!("{name} normal-stage arrow is exact original vector at physical px"),ui.get_stage_cursor_raster_px()==n&&ui.get_stage_cursor_image().to_rgba8_premultiplied().is_some_and(|p|p.width()==n as u32&&p.height()==n as u32&&p.as_bytes()==art_pixels(0,n,0).as_bytes()));
                } else { expect(q,"pointer page releases separate stage arrow",ui.get_stage_cursor_raster_px()==0); }
                snap(q,ui,d,&format!("stage3-{name}"));self.shot_index+=1;self.step=11;self.wait=None;self.next=Some(Instant::now()+Duration::from_millis(80));
            }
            _=>return true,
        }false
    }
}
