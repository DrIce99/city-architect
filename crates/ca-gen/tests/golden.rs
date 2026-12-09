//! Test golden: stesso seed e stessi parametri → stessi byte.
//! Se un cambio di codice altera l'output volutamente, aggiorna gli hash qui sotto
//! e aumenta `GENERATOR_VERSION` in ca-core.

use ca_core::hash::Fnv64;
use ca_gen::synth;
use ca_gen::terrain::{analyze, TerrainParams};

fn analysis_hash(seed: u64, size: usize) -> (String, String) {
    let b = synth::generate(seed, size);
    let a = analyze(&b, &TerrainParams::default());
    let mut h = Fnv64::new();
    for (name, _, _, bytes) in a.layers() {
        h.write(name.as_bytes());
        h.write(&bytes);
    }
    h.write(serde_json::to_string(&a.summary).unwrap().as_bytes());
    (b.content_hash(), h.hex())
}

#[test]
fn deterministico() {
    assert_eq!(analysis_hash(42, 256), analysis_hash(42, 256));
    assert_ne!(analysis_hash(42, 256).0, analysis_hash(43, 256).0);
}

#[test]
fn golden_synth_e_analisi() {
    let (terrain, analysis) = analysis_hash(42, 256);
    println!("terreno: {terrain}\nanalisi: {analysis}");
    assert_eq!(terrain, GOLDEN_TERRAIN, "il terreno sintetico è cambiato");
    assert_eq!(
        analysis, GOLDEN_ANALYSIS,
        "l'analisi del terreno è cambiata"
    );
}

const GOLDEN_TERRAIN: &str = "fnv:8deaa7ed510d1db4";
const GOLDEN_ANALYSIS: &str = "fnv:4901212b8bab7ba5";
