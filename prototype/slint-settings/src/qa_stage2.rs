//! Independent stage-two scene smoke tests; no input sent outside our window.
use super::*;
use slint::Model;
#[derive(Default)]
pub struct Stage2 {
    step:usize,
    index:usize,
    next:Option<Instant>,
    anim_started:Option<Instant>,
    baseline_count:i32,
    frames:u16,
    frame_samples:Vec<(f64,i32,i32,i32)>,
    warm_raster_count:Option<i32>,
    wheel_started:Option<Instant>,
    wheel_samples:Vec<(f64,f32)>,
    base_applied:i32,
    grid_count:i32,
    notes:Vec<String>,
}
fn expect(q:&mut Qa,name:impl Into<String>,ok:bool){q.checks.push((name.into(),ok));}
fn snap(q:&mut Qa,ui:&SettingsWindow,d:&Path,name:&str){
    let r=snapshot(ui,&d.join(format!("{name}.bmp")));expect(q,format!("snapshot {name}"),r.is_ok());
    if let Err(e)=r{q.notes.push(format!("snapshot {name}: {e}"));}
}
fn nav(ui:&SettingsWindow,page:usize){
    let(w,_)=logical_size(ui);let nav_w=560f32.min(w-350.);
    click(ui,(w-nav_w)/2.+(page as f32+0.5)*nav_w/4.,34.);
}
fn scroll_to(ui:&SettingsWindow,pos:f32){wheel(ui,ui.get_scroll_pos()-pos.clamp(0.,ui.get_scroll_limit()));}
fn cclick(ui:&SettingsWindow,x:f32,y:f32){
    let(_,h)=logical_size(ui);
    // Stage1 unchanged panel geometry; center the control in the actual viewport.
    scroll_to(ui,y-(h-158.)/2.);
    click(ui,panel_left(ui)+x,86.+y-ui.get_scroll_pos());
}
fn mode(ui:&SettingsWindow,i:usize){
    let pw=ui.get_panel_width_dip();cclick(ui,128.+(i as f32+0.5)*(pw-144.)/3.,ui.get_pointer_card_height_dip()+14.+74.+18.);
}
fn size(ui:&SettingsWindow,i:usize){
    let pw=ui.get_panel_width_dip();cclick(ui,150.+(i as f32+0.5)*(pw-166.)/3.,ui.get_pointer_card_height_dip()-67.);
}
fn role(ui:&SettingsWindow,i:usize){
    let pw=ui.get_panel_width_dip();let cols=ui.get_pointer_cols()as usize;let tw=(pw-28.-(cols-1)as f32*8.)/cols as f32;
    cclick(ui,14.+(i%cols)as f32*(tw+8.)+tw/2.,150.+(i/cols)as f32*88.+40.);
}
fn theme_toggle(ui:&SettingsWindow){cclick(ui,ui.get_panel_width_dip()/4.,91.);}
fn recover(ui:&SettingsWindow){cclick(ui,ui.get_panel_width_dip()-99.,91.);}
fn confirm(ui:&SettingsWindow,yes:bool){let(w,h)=logical_size(ui);click(ui,w/2.+if yes{191.}else{86.},h/2.+76.);}
fn pet(ui:&SettingsWindow,i:usize){
    let pw=ui.get_panel_width_dip();let tw=(pw-72.)/5.;
    cclick(ui,14.+(i%5)as f32*(tw+11.)+tw/2.,76.+(i/5)as f32*106.+49.);
}
fn visual_theme(ui:&SettingsWindow,dark:bool){
    let pw=ui.get_panel_width_dip();cclick(ui,120.+(if dark{0.75}else{0.25})*(pw-142.)+if dark{6.}else{0.},424.+182.+18.);
}
fn extra(ui:&SettingsWindow,i:usize){cclick(ui,ui.get_panel_width_dip()-38.,476.+74.+i as f32*72.+32.);}
fn tight(ui:&SettingsWindow,i:usize){cclick(ui,ui.get_panel_width_dip()-38.,1080.+106.+i as f32*46.+20.);}
fn shapes(ui:&SettingsWindow){cclick(ui,ui.get_panel_width_dip()-38.,ui.get_pointer_card_height_dip()+14.+124.+29.);}
fn preview_action(ui:&SettingsWindow,pause:bool){
    let(w,h)=logical_size(ui);let lw=if w<940.{218.}else{264.};
    let x=18.+if pause{(lw+6.)/2.+(lw-30.)/4.}else{12.+(lw-30.)/4.};
    click(ui,x,86.+43.+(h-350.).max(155.)+65.+15.);
}
fn key(ui:&SettingsWindow,k:slint::platform::Key){
    let text:slint::SharedString=k.into();
    ui.window().dispatch_event(WindowEvent::KeyPressed{text:text.clone()});
    ui.window().dispatch_event(WindowEvent::KeyReleased{text});
}
impl Stage2{
    fn delay(&mut self,ms:u64){self.next=Some(Instant::now()+Duration::from_millis(ms));}
    fn advance(&mut self,ms:u64){self.step+=1;self.delay(ms);}
    fn start_anim(&mut self,ui:&SettingsWindow){
        self.anim_started=Some(Instant::now());self.frames=0;self.frame_samples.clear();self.warm_raster_count=None;
        self.baseline_count=ui.get_cursor_render_count();
    }
    fn anim_tick(&mut self,ui:&SettingsWindow,q:&mut Qa,dir:&Path,r:usize)->bool{
        let t=self.anim_started.unwrap().elapsed().as_secs_f64()*1000.;
        let f=ui.get_cursor_frame();
        if self.frame_samples.last().is_none_or(|row|row.1!=f){
            self.frame_samples.push((t,f,ui.get_cursor_render_count(),ui.get_cursor_raster_count()));
            self.frames|=1u16<<(f.clamp(0,7)as u32);
            expect(q,format!("role {r} rendered vector frame {f} exact at current DPI"),valid_preview(ui));
        }
        if t>=1280. && self.warm_raster_count.is_none(){self.warm_raster_count=Some(ui.get_cursor_raster_count());}
        if t<2350.{return false;}
        expect(q,format!("role {r} uses bounded selected cache; second cycle reuses pixels"),ui.get_cursor_cached_frames()<=8 && self.warm_raster_count==Some(ui.get_cursor_raster_count()) && if ui.get_reduce_motion(){ui.get_cursor_cached_frames()==1}else{ui.get_cursor_cached_frames()==8});
        expect(q,format!("role {r} {} animation frame policy",if ui.get_reduce_motion(){"reduced"}else{"enabled"}),
            if ui.get_reduce_motion(){self.frames==1&&ui.get_cursor_render_count()==self.baseline_count}else{self.frames==255&&ui.get_cursor_render_count()>self.baseline_count+6});
        let csv=String::from("elapsed_ms,frame,presentation_count,raster_count\n")+&self.frame_samples.iter().map(|(t,f,c,r)|format!("{t:.3},{f},{c},{r}\n")).collect::<String>();
        let _=fs::write(dir.join(format!("stage2-role-{r}-animation.csv")),csv);
        self.notes.push(format!("role {r}: {} distinct actual selected-vector frames; {} frame updates",self.frames.count_ones(),ui.get_cursor_render_count()-self.baseline_count));
        true
    }
    fn start_wheel(&mut self,ui:&SettingsWindow,q:&mut Qa){
        scroll_to(ui,0.);self.wheel_started=Some(Instant::now());self.wheel_samples=vec![(0.,ui.get_scroll_pos())];
        #[cfg(windows)] expect(q,"stage2 posted native wheel only to own HWND",native::post_native_wheel(ui,-120));
    }
    fn wheel_tick(&mut self,ui:&SettingsWindow,q:&mut Qa,d:&Path,name:&str)->bool{
        let t=self.wheel_started.unwrap().elapsed().as_secs_f64()*1000.;let p=ui.get_scroll_pos();self.wheel_samples.push((t,p));
        if t<700.{return false;}
        let mut middle=self.wheel_samples.iter().filter(|(_,v)|*v>0.5&&*v<59.5).map(|(_,v)|(*v*2.).round()as i32).collect::<Vec<_>>();
        middle.sort_unstable();middle.dedup();let jump=self.wheel_samples.windows(2).fold(0f32,|v,x|v.max((x[1].1-x[0].1).abs()));
        expect(q,format!("{name} native monotonic 60 DIP"),(p-60.).abs()<1.5&&self.wheel_samples.windows(2).all(|w|w[1].1+0.5>=w[0].1));
        expect(q,format!("{name} native motion preference"),if ui.get_reduce_motion(){middle.is_empty()&&jump>=58.}else{middle.len()>=2&&jump<58.});
        self.notes.push(format!("{name}: {} intermediate positions, max adjacent {jump:.3} DIP",middle.len()));
        let csv=String::from("elapsed_ms,offset_dip\n")+&self.wheel_samples.iter().map(|(t,p)|format!("{t:.3},{p:.3}\n")).collect::<String>();
        let _=fs::write(d.join(format!("{name}-wheel.csv")),csv);
        #[cfg(windows)] expect(q,"stage2 posted reverse native wheel",native::post_native_wheel(ui,120));
        true
    }
    pub fn tick(&mut self,ui:&SettingsWindow,q:&mut Qa,d:&Path)->bool {
        if self.next.is_some_and(|t|Instant::now()<t){return false;}
        let(w,h)=logical_size(ui);
        match self.step {
            0=>{ui.window().set_size(LogicalSize::new(1120.,720.));self.advance(220);}
            1=>{
                expect(q,"stage2 full window restored",(w-1120.).abs()<3.&&(h-720.).abs()<3.);
                expect(q,"real production interaction defaults",ui.get_extra_mask()==0&&ui.get_tight_mask()==14&&!ui.get_enhanced()&&ui.get_auto_quiet()&&ui.get_sounds()&&ui.get_adaptive_shapes());
                nav(ui,1); self.advance(240);
            }
            2=>{
                expect(q,"pointer page visible; local defaults Normal/32 DIP, theme off and System",ui.get_page()==1&&ui.get_pointer_role()==0&&ui.get_cursor_size()==32&&ui.get_pointer_mode()==1&&!ui.get_theme_enabled());
                expect(q,"17 original vector cards exact at render DPI",valid_grid(ui));expect(q,"original selected preview exact",valid_preview(ui));
                snap(q,ui,d,"10-dark-pointer-top");theme_toggle(ui);self.advance(120);
            }
            3=>{
                expect(q,"explicit enable confirmation, no change before consent",ui.get_show_theme_confirm()&&!ui.get_theme_enabled());
                snap(q,ui,d,"11-pointer-enable-confirmation");
                expect(q,"theme confirmation defaults to Cancel keyboard focus",ui.get_focus_probe_tag().as_str()=="theme-cancel");
                let before=(ui.get_draft_mask(),ui.get_applied_mask(),ui.get_pointer_role(),ui.get_page(),ui.get_scroll_pos());
                click(ui,w-45.,h-29.);click(ui,68.,h-29.);nav(ui,0);wheel(ui,-60.);
                expect(q,"modal blocks background actions and scrolling",ui.get_show_theme_confirm()&&(ui.get_draft_mask(),ui.get_applied_mask(),ui.get_pointer_role(),ui.get_page(),ui.get_scroll_pos())==before);
                key(ui,slint::platform::Key::Tab);expect(q,"modal Tab moves only to Confirm",ui.get_focus_probe_tag().as_str()=="theme-yes");
                key(ui,slint::platform::Key::Tab);expect(q,"modal Tab wraps to Cancel",ui.get_focus_probe_tag().as_str()=="theme-cancel");
                key(ui,slint::platform::Key::Return);self.advance(90);
            }
            4=>{
                expect(q,"default Cancel Enter leaves theme off",!ui.get_show_theme_confirm()&&!ui.get_theme_enabled());
                theme_toggle(ui);key(ui,slint::platform::Key::Escape);
                expect(q,"Escape cancels without effect",!ui.get_show_theme_confirm()&&!ui.get_theme_enabled());
                theme_toggle(ui);self.advance(90);
            }
            5=>{confirm(ui,true);self.advance(120);}
            6=>{
                expect(q,"confirmed theme active only as demonstration",ui.get_theme_enabled()&&!ui.get_theme_suspended()&&ui.get_pointer_mode()==1);
                mode(ui,0);self.advance(120);
            }
            7=>{
                expect(q,"Laser mode suspends opted-in theme",ui.get_theme_enabled()&&ui.get_theme_suspended()&&ui.get_pointer_mode()==0);
                self.base_applied=ui.get_applied_mask();shapes(ui);self.advance(120);
            }
            8=>{
                expect(q,"adaptive shape is editable only in Laser, draft unapplied",!ui.get_adaptive_shapes()&&ui.get_draft_dirty()&&ui.get_applied_mask()==self.base_applied);
                mode(ui,2);self.advance(80);
            }
            9=>{
                expect(q,"System plus dot also suspends opted-in theme",ui.get_pointer_mode()==2&&ui.get_theme_suspended());
                shapes(ui);self.advance(80);
            }
            10=>{
                expect(q,"non-Laser adaptive shape control disabled",!ui.get_adaptive_shapes());
                // Disable preserves pointer mode, Recover (below) is distinct.
                theme_toggle(ui);self.advance(80);
            }
            11=>{expect(q,"disable preserves SystemDot mode",!ui.get_theme_enabled()&&ui.get_pointer_mode()==2);theme_toggle(ui);self.advance(80);}
            12=>{confirm(ui,true);self.advance(80);}
            13=>{expect(q,"enable in SystemDot remains suspended",ui.get_theme_enabled()&&ui.get_theme_suspended()&&ui.get_pointer_mode()==2);recover(ui);self.advance(120);}
            14=>{
                expect(q,"one-click recovery disables theme, returns to System, leaves shapes",!ui.get_theme_enabled()&&ui.get_pointer_mode()==1&&!ui.get_adaptive_shapes());
                self.grid_count=ui.get_cursor_grid_render_count();size(ui,0);role(ui,0);self.index=0;self.advance(70);
            }
            15=>{
                let i=self.index;let r=i%17;let sz=[32,48,64][i/17];
                expect(q,format!("role {r} size {sz} actual card click, preview equals vector pixels + hotspot"),ui.get_pointer_role()==r as i32&&ui.get_cursor_size()==sz&&valid_preview(ui)&&!ui.get_theme_enabled());
                if i<50{
                    self.index+=1;
                    if self.index%17==0{size(ui,self.index/17);}
                    role(ui,self.index%17);self.delay(55);
                }else{expect(q,"51 role/size selections reuse previously generated grid",ui.get_cursor_grid_render_count()==self.grid_count);size(ui,0);self.index=0;self.advance(70);}
            }
            16=>{
                let i=self.index;expect(q,format!("preview size {} DIP exact raster and hotspot",[32,48,64][i]),ui.get_cursor_size()==[32,48,64][i]&&valid_preview(ui));
                if i<2{self.index+=1;size(ui,self.index);self.delay(80);}else{scroll_to(ui,ui.get_scroll_limit());snap(q,ui,d,"12-dark-pointer-bottom");role(ui,2);self.advance(150);}
            }
            17=>{expect(q,"Busy selected",ui.get_pointer_role()==2);self.start_anim(ui);self.advance(0);}
            18=>{
                if self.anim_tick(ui,q,d,2){scroll_to(ui,0.);snap(q,ui,d,"13-dark-pointer-busy");role(ui,3);self.advance(120);}
            }
            19=>{expect(q,"Background selected",ui.get_pointer_role()==3);self.start_anim(ui);self.advance(0);}
            20=>{
                if self.anim_tick(ui,q,d,3){scroll_to(ui,0.);snap(q,ui,d,"14-dark-pointer-background");self.start_wheel(ui,q);self.advance(0);}
            }
            21=>{if self.wheel_tick(ui,q,d,"stage2-pointer",){self.advance(760);}}
            22=>{
                expect(q,"pointer native reverse returns to top",ui.get_scroll_pos()<1.5);
                self.baseline_count=ui.get_cursor_render_count();nav(ui,0);self.advance(220);
            }
            23=>{
                expect(q,"leaving pointer page releases vector properties",ui.get_page()==0&&ui.get_cursor_grid_images().row_count()==0&&ui.get_cursor_raster_px()==0&&ui.get_cursor_cached_frames()==0&&ui.get_cursor_render_count()==self.baseline_count);
                visual_theme(ui,false);self.advance(100);
            }
            24=>{expect(q,"appearance light change retained across pages",!ui.get_dark_mode());nav(ui,1);self.advance(100);}
            25=>{scroll_to(ui,0.);snap(q,ui,d,"15-light-pointer-top");scroll_to(ui,ui.get_scroll_limit());snap(q,ui,d,"16-light-pointer-bottom");nav(ui,2);self.advance(140);}
            26=>{
                expect(q,"interaction page retains shared light theme",ui.get_page()==2&&!ui.get_dark_mode());
                scroll_to(ui,0.);snap(q,ui,d,"17-light-interaction-top");
                scroll_to(ui,476.);snap(q,ui,d,"18-light-interaction-extras");
                scroll_to(ui,ui.get_scroll_limit());snap(q,ui,d,"19-light-interaction-tight");
                self.base_applied=ui.get_applied_mask();extra(ui,0);self.index=0;self.advance(80);
            }
            27=>{
                let i=self.index;expect(q,format!("extra {i} toggles independently as draft"),ui.get_extra_mask()==(1<<(i+1))-1&&ui.get_applied_mask()==self.base_applied&&!ui.get_enhanced());
                if i<6{self.index+=1;extra(ui,self.index);self.delay(70);}else{tight(ui,1);self.advance(90);}
            }
            28=>{expect(q,"tight children disabled when master off",ui.get_tight_mask()==14);tight(ui,0);self.advance(80);}
            29=>{expect(q,"tight master enabled for supported pet",ui.get_tight_mask()==15);tight(ui,1);self.index=1;self.advance(80);}
            30=>{
                let i=self.index;let expected=15^(((1<<(i+1))-1)&!1);
                expect(q,format!("tight child {i} click changes its value"),ui.get_tight_mask()==expected);
                if i<6{self.index+=1;tight(ui,self.index);self.delay(70);}else{tight(ui,0);self.advance(80);}
            }
            31=>{
                expect(q,"master off preserves all tight child settings",ui.get_tight_mask()==112);
                nav(ui,0);self.advance(80);
            }
            32=>{pet(ui,2);visual_theme(ui,true);self.advance(100);}
            33=>{expect(q,"unsupported pet disables tight group",!ui.get_tight_available()&&ui.get_pet_index()==2);nav(ui,2);self.advance(100);}
            34=>{tight(ui,0);tight(ui,6);self.advance(90);}
            35=>{
                expect(q,"disabled group cannot mutate retained values",ui.get_tight_mask()==112);
                scroll_to(ui,0.);snap(q,ui,d,"20-dark-interaction-top");scroll_to(ui,476.);snap(q,ui,d,"21-dark-interaction-extras");scroll_to(ui,ui.get_scroll_limit());snap(q,ui,d,"22-dark-interaction-tight-disabled");
                nav(ui,0);self.advance(80);
            }
            36=>{pet(ui,0);self.advance(80);}
            37=>{expect(q,"supported pet returns",ui.get_tight_available());nav(ui,2);self.advance(80);}
            38=>{tight(ui,0);self.advance(80);}
            39=>{
                expect(q,"tight master restores retained child settings",ui.get_tight_mask()==113);
                click(ui,68.,h-29.);click(ui,178.,h-29.);click(ui,273.,h-29.);self.advance(80);
            }
            40=>{
                expect(q,"footer three shared toggles stage independently",ui.get_enhanced()&&!ui.get_auto_quiet()&&!ui.get_sounds()&&ui.get_draft_dirty()&&ui.get_applied_mask()==self.base_applied);
                click(ui,w-45.,h-29.);self.advance(90);
            }
            41=>{
                expect(q,"Apply only copies local interaction draft",!ui.get_draft_dirty()&&ui.get_applied_mask()==ui.get_draft_mask());
                scroll_to(ui,ui.get_scroll_limit());snap(q,ui,d,"23-dark-interaction-tight-active");self.start_wheel(ui,q);self.advance(0);
            }
            42=>{if self.wheel_tick(ui,q,d,"stage2-interaction"){self.advance(760);}}
            43=>{
                expect(q,"interaction native reverse reaches top",ui.get_scroll_pos()<1.5);
                ui.window().set_size(LogicalSize::new(840.,500.));nav(ui,1);self.advance(200);
            }
            44=>{
                expect(q,"compact pointer 4 columns and exact vector grid",(w-840.).abs()<3.&&(h-500.).abs()<3.&&ui.get_pointer_cols()==4&&valid_grid(ui));
                role(ui,0);ui.set_focus_probe_tag("".into());let mut hit=false;
                for _ in 0..30{key(ui,slint::platform::Key::Tab);if ui.get_focus_probe_tag().as_str()=="cursor-size-32"{hit=true;break;}}
                expect(q,"compact pointer keyboard Tab reaches local size",hit);self.advance(80);
            }
            45=>{
                expect(q,"compact pointer size focus scrolled into view",ui.get_scroll_pos()>100.);key(ui,slint::platform::Key::Return);
                expect(q,"compact pointer keyboard activates 32 DIP",ui.get_cursor_size()==32&&valid_preview(ui));
                snap(q,ui,d,"24-compact-pointer-keyboard");nav(ui,2);self.advance(100);
            }
            46=>{
                extra(ui,0);ui.set_focus_probe_tag("".into());let mut hit=false;
                for _ in 0..20{key(ui,slint::platform::Key::Tab);if ui.get_focus_probe_tag().as_str()=="extra-6"{hit=true;break;}}
                expect(q,"compact interaction keyboard reaches last extra setting",hit);self.advance(80);
            }
            47=>{
                expect(q,"compact interaction keyboard reveals lower extra",ui.get_scroll_pos()>600.);snap(q,ui,d,"25-compact-interaction-keyboard");
                nav(ui,3);self.advance(90);
            }
            48=>{
                expect(q,"performance page open but unavailable core metrics are dashes",ui.get_page()==3&&ui.get_metric_fps().as_str()=="—"&&ui.get_metric_private().as_str()=="—");
                nav(ui,2);
                click(ui,w-166.,h-29.);self.advance(110);
            }
            49=>{
                expect(q,"Reset restores demonstration defaults without persistence",ui.get_extra_mask()==0&&ui.get_tight_mask()==14&&!ui.get_enhanced()&&ui.get_auto_quiet()&&ui.get_sounds()&&ui.get_adaptive_shapes()&&!ui.get_theme_enabled()&&ui.get_pointer_mode()==1);
                click(ui,w-45.,h-29.);self.advance(90);
            }
            50=>{
                expect(q,"compact footer Apply reachable and draft clean",!ui.get_draft_dirty()&&ui.get_status_line().as_str().contains("已应用"));
                nav(ui,0);self.index=0;self.advance(100);
            }
            51=>{
                let i=self.index;pet(ui,i);
                expect(q,format!("tight availability matches production for coat {i}"),ui.get_pet_index()==i as i32&&ui.get_tight_available()==matches!(i,0|1|12|13|14));
                if i<14{self.index+=1;self.delay(60);}else{pet(ui,0);nav(ui,2);self.advance(120);}
            }
            52=>{
                preview_action(ui,false);expect(q,"sound preview explanation accessible with draft+applied sounds enabled",ui.get_status_line().as_str().contains("试听"));
                click(ui,273.,h-29.);let prev=ui.get_status_line();preview_action(ui,false);
                expect(q,"unapplied draft sounds off disables preview",!ui.get_sounds()&&ui.get_status_line()==prev);
                click(ui,w-45.,h-29.);click(ui,273.,h-29.);let prev=ui.get_status_line();preview_action(ui,false);
                expect(q,"applied sounds off disables even if re-enabled in draft",ui.get_sounds()&&ui.get_status_line()==prev);
                click(ui,w-45.,h-29.);preview_action(ui,false);
                expect(q,"sound preview re-enabled after apply",ui.get_status_line().as_str().contains("试听"));
                preview_action(ui,true);let prev=ui.get_status_line();preview_action(ui,false);
                expect(q,"pause preview disables sound preview",ui.get_preview_paused()&&ui.get_status_line()==prev);
                nav(ui,1);self.advance(150);
            }
            53=>{
                expect(q,"pointer page preserves preview pause",ui.get_preview_paused());
                theme_toggle(ui);confirm(ui,true);role(ui,2);self.advance(150);
            }
            54=>{
                expect(q,"pause makes selected Busy stationary and theme suspended",ui.get_preview_paused()&&ui.get_theme_suspended()&&ui.get_theme_enabled()&&ui.get_cursor_frame()==0&&valid_preview(ui));
                self.baseline_count=ui.get_cursor_render_count();self.advance(600);
            }
            55=>{
                expect(q,"paused animation produces no additional rasterization",ui.get_cursor_frame()==0&&ui.get_cursor_render_count()==self.baseline_count);
                nav(ui,2);self.advance(90);
            }
            56=>{preview_action(ui,true);expect(q,"resume preview unpauses local state",!ui.get_preview_paused());nav(ui,1);self.advance(150);}
            57=>{
                expect(q,"resume in System mode lifts simulated suspension",!ui.get_theme_suspended()&&ui.get_theme_enabled()&&ui.get_pointer_mode()==1);
                self.baseline_count=ui.get_cursor_render_count();self.advance(600);
            }
            58=>{
                expect(q,"resumed Busy honors actual motion preference",if ui.get_reduce_motion(){ui.get_cursor_frame()==0&&ui.get_cursor_render_count()==self.baseline_count}else{ui.get_cursor_render_count()>self.baseline_count});
                recover(ui);role(ui,0);self.advance(120);
            }
            59=>{self.baseline_count=ui.get_cursor_render_count();self.advance(500);}
            60=>{
                expect(q,"static role does not rerasterize during idle",ui.get_cursor_render_count()==self.baseline_count&&ui.get_cursor_frame()==0);
                nav(ui,0);self.advance(350);
            }
            61=>{
                expect(q,"pointer images released and no raster activity after exit",ui.get_cursor_grid_images().row_count()==0&&ui.get_cursor_raster_px()==0&&ui.get_cursor_cached_frames()==0&&ui.get_cursor_render_count()==self.baseline_count);
                q.notes.append(&mut self.notes);return true;
            }
            _=>return true,
        }
        false
    }
}
