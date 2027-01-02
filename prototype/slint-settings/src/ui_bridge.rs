//! UI binding to the isolated configuration / core connection adapter.
//! No use of the core's same-process private window message. Offline editing
//! is an explicit, gated operation and is never presented as live hot reload.
use crate::{SettingsWindow,config_bridge::{OfflineConfig,Settings,PointerMode,RateMode,ConfigError}};
use slint::ComponentHandle;
use std::{cell::RefCell,rc::Rc};

pub(crate) fn sync_live(ui:&SettingsWindow,s:Settings){
    ui.set_pet_index(s.coat as i32);
    ui.set_pet_size(s.size as i32);
    ui.set_pet_opacity(s.opacity as f32);
    ui.set_pointer_mode(s.pointer as i32);
    ui.set_theme_enabled(s.cursor_theme);
}
pub(crate) fn sync_prefs(ui:&SettingsWindow,s:Settings,startup:Option<bool>){
    ui.set_adaptive_shapes(s.shapes);
    ui.set_sounds(s.sounds);ui.set_auto_quiet(s.auto_quiet);
    ui.set_enhanced(s.enhanced_interaction);
    ui.set_pause_hotkey(s.pause_hotkey);ui.set_hide_capture(s.hide_capture);
    ui.set_cat_wand(s.cat_wand);ui.set_pawprints(s.pawprints);ui.set_fun_actions(s.fun_actions);
    ui.set_advanced_text_avoidance(s.advanced_text_avoidance);ui.set_contextual_drag(s.contextual_drag);
    ui.set_tight_follow(s.tight_follow);ui.set_tight_sit(s.tight_sit);ui.set_tight_prone(s.tight_prone);
    ui.set_tight_wake(s.tight_wake);ui.set_tight_rest(s.tight_rest);ui.set_tight_dizzy(s.tight_dizzy);ui.set_tight_board(s.tight_board);
    ui.set_rate_mode(s.rate as i32);ui.set_cache_mode(s.cache_mode()as i32);ui.set_updates(s.updates);
    ui.set_english(s.english);
    ui.set_startup_known(startup.is_some());ui.set_start_at_login(startup.unwrap_or(false));
}
pub(crate) fn mark_applied(ui:&SettingsWindow,s:Settings){
    // Call only after verified readback / authoritative ACK and after draft
    // controls have been synchronized to the committed preference values.
    ui.set_applied_sounds(s.sounds);ui.set_applied_english(s.english);
    ui.set_applied_mask(ui.get_draft_mask());
}
pub(crate) fn draft_from_ui(ui:&SettingsWindow,mut s:Settings)->Result<Settings,ConfigError>{
    if !(0..=2).contains(&ui.get_rate_mode())||!(0..=2).contains(&ui.get_cache_mode()){return Err(ConfigError::Invalid("invalid rate or cache mode"));}
    s.shapes=ui.get_adaptive_shapes();
    s.sounds=ui.get_sounds();s.auto_quiet=ui.get_auto_quiet();s.enhanced_interaction=ui.get_enhanced();
    s.pause_hotkey=ui.get_pause_hotkey();s.hide_capture=ui.get_hide_capture();s.cat_wand=ui.get_cat_wand();
    s.pawprints=ui.get_pawprints();s.fun_actions=ui.get_fun_actions();
    s.advanced_text_avoidance=ui.get_advanced_text_avoidance();s.contextual_drag=ui.get_contextual_drag();
    s.tight_follow=ui.get_tight_follow();s.tight_sit=ui.get_tight_sit();s.tight_prone=ui.get_tight_prone();
    s.tight_wake=ui.get_tight_wake();s.tight_rest=ui.get_tight_rest();s.tight_dizzy=ui.get_tight_dizzy();s.tight_board=ui.get_tight_board();
    s.rate=RateMode::from_index(ui.get_rate_mode());
    // Do not canonicalize an unchanged legacy both=true setting.
    let cache=ui.get_cache_mode() as u8;
    if cache!=s.cache_mode(){s.set_cache_mode(cache);}
    s.updates=ui.get_updates();s.english=ui.get_english();
    Ok(s)
}
fn loc(ui:&SettingsWindow,zh:&str,en:&str)->slint::SharedString{
    if ui.get_applied_english(){en.into()}else{zh.into()}
}
fn offline_status(ui:&SettingsWindow,s:Settings,writable:bool){
    ui.set_core_connected(false);ui.set_config_editable(writable);ui.set_startup_known(false);
    ui.set_bridge_status(if writable{loc(ui,"离线配置 · 下次启动生效","Offline · applies next launch")}else{loc(ui,"只读配置","Read-only preferences")});
    ui.set_bridge_theme_status(if s.cursor_theme{
        loc(ui,"已保存启用偏好；核心未连接，实际系统状态未知","Saved theme preference; actual system state unavailable")
    }else{loc(ui,"主题偏好关闭；核心未连接，不修改系统指针","Theme preference off; core disconnected; no system changes")});
}
fn saved(ui:&SettingsWindow,s:Settings){
    offline_status(ui,s,true);
    ui.set_status_line(loc(ui,"已保存 · 桌宠下次启动生效","Saved · applies at next core launch"));
}
fn failed(ui:&SettingsWindow,session:&OfflineConfig,e:ConfigError){
    // Roll back the temporary slider/selection display to the last authority.
    sync_live(ui,session.settings());
    ui.set_bridge_pending(false);
    if matches!(e,ConfigError::Conflict|ConfigError::Busy(_)){
        ui.set_config_editable(false);ui.set_offline_available(false);
        ui.set_bridge_status(loc(ui,"配置已变化或核心运行 · 请重开","Configuration changed / core running · reopen"));
    } else {
        let ok=session.can_write().is_ok();ui.set_offline_available(ok);offline_status(ui,session.settings(),ok&&ui.get_config_editable());
    }
    let msg=if ui.get_applied_english(){format!("Save failed: {e}")}else{format!("保存失败：{e}")};
    ui.set_status_line(msg.into());
}
pub fn install_offline(ui:&SettingsWindow){
    ui.set_demo_mode(false);ui.set_config_editable(false);ui.set_core_connected(false);
    ui.set_status_line(loc(ui,"正在读取原有配置…","Loading existing preferences…"));
    let session = match OfflineConfig::load(){
        Ok(s)=>s,
        Err(e)=>{
            ui.set_bridge_status(loc(ui,"配置读取失败 · 只读","Read failed · read-only"));
            ui.set_status_line(format!("配置读取失败：{e}").into());
            ui.set_bridge_theme_status(loc(ui,"未读取系统指针状态","Actual cursor state unavailable"));
            return;
        }
    };
    let s=session.settings();sync_live(ui,s);sync_prefs(ui,s,None);mark_applied(ui,s);
    let gate=session.can_write();
    ui.set_offline_available(gate.is_ok());
    offline_status(ui,s,false);
    if gate.is_ok(){ui.set_bridge_status(loc(ui,"只读预览 · 可开启离线编辑","Read-only preview · offline editing available"));}
    ui.set_status_line(if gate.is_ok(){loc(ui,"配置已读取 · 未写入","Preferences loaded · no writes")}else{loc(ui,"核心运行或写入条件不满足 · 只读","Core running / write gate unavailable · read-only")});
    let shared=Rc::new(RefCell::new(session));
    {
        let weak=ui.as_weak();let session=shared.clone();
        ui.on_request_offline_edit(move||{
            if let Some(ui)=weak.upgrade(){
                let s=session.borrow();
                match s.can_write(){
                    Ok(())=>{ui.set_offline_available(true);offline_status(&ui,s.settings(),true);ui.set_status_line(loc(&ui,"已授权本次离线编辑 · 下次启动生效","Offline editing enabled · applies next launch"));}
                    Err(e)=>{ui.set_offline_available(false);failed(&ui,&s,e);}
                }
            }
        });
    }
    {
        let weak=ui.as_weak();let session=shared.clone();
        ui.on_request_live(move|kind,value|{
            if let Some(ui)=weak.upgrade(){
                if !ui.get_config_editable(){sync_live(&ui,session.borrow().settings());return;}
                ui.set_bridge_pending(true);
                let mut s=session.borrow_mut();
                let result=if (1..=4).contains(&kind){s.apply_live(kind as u8,value)}else{Err(ConfigError::Invalid("invalid live field"))};
                match result{
                    Ok(state)=>{sync_live(&ui,state);saved(&ui,state);}
                    Err(e)=>failed(&ui,&s,e),
                }
                ui.set_bridge_pending(false);
            }
        });
    }
    {
        let weak=ui.as_weak();let session=shared.clone();
        ui.on_request_apply(move||{
            if let Some(ui)=weak.upgrade(){
                if !ui.get_config_editable()||!ui.get_draft_dirty(){return;}
                ui.set_bridge_pending(true);
                let mut s=session.borrow_mut();let result=draft_from_ui(&ui,s.settings()).and_then(|draft|s.apply_preferences(draft));
                match result{
                    Ok(state)=>{sync_live(&ui,state);sync_prefs(&ui,state,None);mark_applied(&ui,state);saved(&ui,state);}
                    Err(e)=>failed(&ui,&s,e),
                }
                ui.set_bridge_pending(false);
            }
        });
    }
    {
        let weak=ui.as_weak();let session=shared.clone();
        ui.on_request_reset(move||{
            if let Some(ui)=weak.upgrade(){
                if !ui.get_config_editable(){return;}
                ui.set_bridge_pending(true);
                let mut s=session.borrow_mut();
                match s.reset_defaults(){
                    Ok(state)=>{sync_live(&ui,state);sync_prefs(&ui,state,None);mark_applied(&ui,state);saved(&ui,state);}
                    Err(e)=>failed(&ui,&s,e),
                }
                ui.set_bridge_pending(false);
            }
        });
    }
    // No fake authority over system cursor / cache / autostart / audio. The
    // controls are disabled offline; defensive callbacks still refuse them.
    for _ in [0]{
        let weak=ui.as_weak();
        ui.on_request_theme(move|_|if let Some(ui)=weak.upgrade(){ui.set_status_line(loc(&ui,"实际主题操作需连接核心","Theme changes require the core"));});
        let weak=ui.as_weak();
        ui.on_request_cache_cleanup(move||if let Some(ui)=weak.upgrade(){ui.set_status_line(loc(&ui,"清理缓存需连接核心","Cache cleanup requires the core"));});
        let weak=ui.as_weak();
        ui.on_request_preview_action(move|_|if let Some(ui)=weak.upgrade(){ui.set_status_line(loc(&ui,"桌宠操作需连接核心","Pet actions require the core"));});
    }
}
