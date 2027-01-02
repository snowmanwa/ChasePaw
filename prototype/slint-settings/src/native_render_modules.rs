// Stage 3 prototype only: compile the actual production renderer modules from
// the same repository checkout. No copies of asset bytes or production edits.
// The independent preview worker dispatch exclusively initializes these modules.
#[cfg(windows)] #[path="../../../src/m2/mod.rs"] mod m2;
#[cfg(windows)] #[path="../../../src/clip_index.rs"] mod clip_index;
#[cfg(windows)] #[path="../../../src/draw_sink.rs"] mod draw_sink;
#[cfg(windows)] #[path="../../../src/pose.rs"] mod pose;
#[cfg(windows)] #[path="../../../src/render.rs"] mod render;
#[cfg(windows)] #[path="../../../src/d2d.rs"] mod d2d;
#[cfg(windows)] #[path="../../../src/animals_gen.rs"] mod animals_gen;
#[cfg(windows)] #[path="../../../src/rig_engine.rs"] mod rig_engine;
#[cfg(windows)] #[path="../../../src/rig_draw.rs"] mod rig_draw;
#[cfg(windows)] #[path="../../../src/rig_render.rs"] mod rig_render;
#[cfg(windows)] #[path="../../../src/standard_paint.rs"] mod standard_paint;
#[cfg(windows)] #[path="../../../src/animal_hooks.rs"] mod animal_hooks;
#[cfg(windows)] #[path="../../../src/species_hooks.rs"] mod species_hooks;
#[cfg(windows)] #[path="../../../src/panda_hooks.rs"] mod panda_hooks;
#[cfg(windows)] #[path="../../../src/dog_exact.rs"] mod dog_exact;
#[cfg(windows)] #[path="../../../src/retriever_exact.rs"] mod retriever_exact;
#[cfg(windows)] #[path="../../../src/small_exact.rs"] mod small_exact;
#[cfg(windows)] #[path="../../../src/yarn_draw.rs"] mod yarn_draw;
