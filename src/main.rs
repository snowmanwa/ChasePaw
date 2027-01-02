#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod config;
mod m2;
mod cache_identity;

// The production host has one immutable embedded asset. Validate its
// registry against the persisted 0.8.x coat identities before any windows,
// cursor changes, background jobs, or preference migration can start.
#[cfg(any(windows,test))]
fn initialize_asset_runtime() -> Result<std::sync::Arc<m2::pack::Pack>, String> {
    let pack = m2::embedded::embedded_pack()
        .map_err(|error| format!("Embedded CatPack: {error}"))?;
    if pack.skins.len() != config::COAT_COUNT
        || !pack.skins.iter().zip(config::COAT_KEYS)
            .all(|(skin, key)| skin.key == key)
    {
        return Err("Embedded CatPack does not match the installed coat registry".into());
    }
    clip_index::initialize_runtime(&pack)
        .map_err(|error| format!("Embedded CatPack clip index: {error}"))?;
    // Cache identity is eager while the verified Pack is already resident,
    // but a cache-only error cannot prevent ordinary live rendering.
    let _=cache_identity::initialize(&pack);
    Ok(pack)
}

#[cfg(test)]
mod startup_asset_tests {
    #[test]
    fn startup_validates_embedded_registry_and_runtime_index() {
        let pack = super::initialize_asset_runtime().expect("production asset must validate");
        assert_eq!(pack.skins.len(), super::config::COAT_COUNT);
        assert_eq!(pack.sha256, super::m2::embedded::EMBEDDED_PACK_SHA256);
        for (skin, key) in pack.skins.iter().zip(super::config::COAT_KEYS) {
            assert_eq!(skin.key, key);
        }
    }
}
mod desktop_policy;
mod updates;
mod update_download;
#[cfg(windows)] mod update_install;
#[cfg(windows)] mod update_ui;
mod input;
mod pump;
mod gesture;
mod orbit;
mod text_fade;
mod input_context;
mod motion;
mod render;
mod clip_index;
mod draw_sink;
mod pose;
mod fun_pose;
mod fun_features;
#[cfg(windows)] mod fun_native;
mod animals_gen;
mod rig_engine;
mod rig_render;
mod rig_draw;
mod standard_paint;
mod animal_hooks;
mod species_hooks;
mod panda_hooks;
mod dog_exact;
mod retriever_exact;
mod small_exact;
mod yarn_draw;
#[cfg(windows)] mod d2d;
mod cache;
mod cursor_art;
mod cursor_theme_art;
mod cursor_theme_format;
mod audio_native;
#[cfg(windows)] mod pet;
#[cfg(windows)] mod host;
#[cfg(windows)] mod cursor_recovery;
#[cfg(windows)] mod cursor;
#[cfg(windows)] mod app;
#[cfg(windows)] mod settings_ui;
// Pure DIP page geometry is also tested on Linux. No product state here.
mod settings_v13_layout;
mod settings_v13_pointer;
mod settings_v13_sections;
#[cfg(any(windows,test))] mod settings_v13_previews;
#[cfg(windows)] mod modern_settings;
#[cfg(windows)] mod settings_preview;
#[cfg(windows)] mod settings_preview_worker;
#[cfg(windows)] mod installation;
#[cfg(windows)] fn main(){std::process::exit(app::entry())}
#[cfg(not(windows))] fn main(){eprintln!("ChasePaw is a native Windows program. The Linux build is for pure logic tests only.");}
