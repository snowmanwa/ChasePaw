// Compile only Windows resource data (manifest, icon, dialog, WAV). No C/C++ compiler or linker bridge.
use std::{env, path::PathBuf, process::Command};
use sha2::{Digest,Sha256};

fn render_field(h:&mut Sha256,s:&str){h.update((s.as_bytes().len()as u64).to_le_bytes());h.update(s.as_bytes());}
fn normalized(path:&std::path::Path)->String{let s=std::fs::read_to_string(path).expect("read renderer dependency").replace("\r\n","\n");format!("{}\n",s.trim_end())}
fn render_fingerprint(root:&std::path::Path)->String{
    let mut h=Sha256::new();
    render_field(&mut h,"ChasePaw-renderer-cache-v10-abi-1");
    for p in ["src/animal_hooks.rs","src/cache_codec.rs","src/clip_index.rs","src/d2d.rs","src/dog_exact.rs","src/draw_sink.rs","src/m2/ccir.rs","src/m2/eval.rs","src/m2/pack.rs","src/m2/render.rs","src/new_cats.rs","src/panda_hooks.rs","src/pose.rs","src/render.rs","src/retriever_exact.rs","src/rig_draw.rs","src/rig_engine.rs","src/rig_render.rs","src/small_exact.rs","src/species_hooks.rs","src/standard_paint.rs","src/yarn_draw.rs"]{
        println!("cargo:rerun-if-changed={p}");render_field(&mut h,p);render_field(&mut h,&normalized(&root.join(p)));
    }
    // Keep the encoder/decoder contract in the fingerprint without treating
    // retention, migration or UI-only cache edits as pixel changes.
    println!("cargo:rerun-if-changed=src/cache.rs");
    let cache=normalized(&root.join("src/cache.rs"));
    let first=cache.find("fn valid_dims(").expect("cache codec start");
    let last=cache.find("// The sidecar is bound").expect("cache codec end");
    render_field(&mut h,"cache.rs canonical PNG/Frame pixel codec");render_field(&mut h,&cache[first..last]);
    println!("cargo:rerun-if-changed=Cargo.lock");
    let lock=normalized(&root.join("Cargo.lock"));
    let lock=lock.split("[[package]]").map(|part|part.split('\n').filter(|line|!(part.contains("\nname = \"catcursor-rust\"\n")&&line.starts_with("version = "))).collect::<Vec<_>>().join("\n")).collect::<Vec<_>>().join("[[package]]");
    render_field(&mut h,"Cargo.lock without root package version");render_field(&mut h,&lock);format!("{:x}",h.finalize())
}

fn main() {
    let root=PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rustc-env=CHASEPAW_BAKE_RENDERER_SHA={}",render_fingerprint(&root));
    // Only v9 trust uses the entire old generated source fingerprint. v10
    // serializes actual selected native skin values independently.
    println!("cargo:rerun-if-changed=src/animals_gen.rs");
    let native=normalized(&root.join("src/animals_gen.rs"));
    println!("cargo:rustc-env=CHASEPAW_LEGACY_NATIVE_SHA={:x}",Sha256::digest(native.as_bytes()));
    println!("cargo:rerun-if-changed=resources");
    println!("cargo:rerun-if-changed=assets");
    let target=env::var("TARGET").unwrap();
    if !target.contains("windows") { return; }
    let out=PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let msvc=target.ends_with("msvc");
    let rc=root.join("resources/app.rc");
    let res=out.join(if msvc{"app.res"}else{"app-res.o"});
    let exe=env::var_os("CATCURSOR_RC").or_else(||env::var_os("RC")).unwrap_or_else(||if msvc{"rc.exe".into()}else{"x86_64-w64-mingw32-windres".into()});
    let mut cmd=Command::new(exe);
    cmd.current_dir(&root);
    if msvc {cmd.arg("/nologo").arg("/I").arg(root.join("resources")).arg("/fo").arg(&res).arg(&rc);}
    else {cmd.arg("-I").arg(root.join("resources")).arg("-i").arg(&rc).arg("-O").arg("coff").arg("-o").arg(&res);}
    assert!(cmd.status().expect("run Windows resource compiler").success(),"resource compiler failed");
    println!("cargo:rustc-link-arg={}",res.display());
}
