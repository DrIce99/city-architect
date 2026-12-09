//! Fase 3: isolati e lotti sul terreno sintetico.

use ca_core::hash::Fnv64;
use ca_gen::ctx::TerrainCtx;
use ca_gen::lots::{self, kind, LotsConfig, LotsInput};
use ca_gen::roads::{self, RoadsConfig, UrbanInput};
use ca_gen::synth;
use ca_gen::terrain::{water, TerrainParams};
use ca_gen::urban::{self, UrbanConfig};
use ca_gen::walls::{self, cell, WallsConfig, WallsInput};
use std::collections::BTreeMap;

fn lotti(seed: u64, form: &str) -> (TerrainCtx, lots::LotsResult) {
    let (t, l, _) = lotti_mura(seed, form, "nessuna");
    (t, l)
}

fn lotti_mura(
    seed: u64,
    form: &str,
    mode: &str,
) -> (TerrainCtx, lots::LotsResult, walls::WallsResult) {
    let t = TerrainCtx::from_params(synth::generate(42, 384), &TerrainParams::default());
    let mut cfg = UrbanConfig::default();
    cfg.params.radius = 150.0;
    cfg.params.form = form.into();
    let u = urban::generate(&t, &cfg, seed, &BTreeMap::new());
    let ui = UrbanInput {
        nuclei: &u.nuclei,
        gates: &u.gates,
        districts: &u.districts,
        pois: &u.pois,
        density: &u.density,
        district: &u.district,
    };
    let r = roads::generate(&t, &ui, &RoadsConfig::default(), seed);
    let mut wcfg = WallsConfig::default();
    wcfg.params.mode = mode.into();
    let wi = WallsInput {
        nuclei: &u.nuclei,
        districts: &u.districts,
        density: &u.density,
        district: &u.district,
        footprint_area: u.footprint_area,
        edges: &r.edges,
    };
    let wr = walls::generate(&t, &wi, &wcfg);
    let li = LotsInput {
        districts: &u.districts,
        pois: &u.pois,
        density: &u.density,
        district: &u.district,
        edges: &r.edges,
        wall: Some(&wr.wall),
    };
    let l = lots::generate(&t, &li, &LotsConfig::default());
    (t, l, wr)
}

fn hash(l: &lots::LotsResult) -> String {
    let mut h = Fnv64::new();
    h.write(&l.lot.to_bytes());
    h.write(&l.block.to_bytes());
    h.write(&l.kind.to_bytes());
    h.write(
        serde_json::to_string(&(&l.blocks, &l.lots))
            .unwrap()
            .as_bytes(),
    );
    h.hex()
}

#[test]
fn lotti_deterministici() {
    let (_, a) = lotti(7, "organico");
    let (_, b) = lotti(7, "organico");
    assert_eq!(hash(&a), hash(&b));
}

#[test]
fn lotti_coerenti() {
    for form in ["organico", "radiale", "ortogonale"] {
        let (t, l) = lotti(7, form);
        assert!(l.lots.len() > 20, "{form}: pochi lotti ({})", l.lots.len());
        assert!(l.blocks.len() > 5, "{form}: pochi isolati");
        let mut area = vec![0usize; l.lots.len()];
        for (i, &v) in l.lot.data.iter().enumerate() {
            if v == 0 {
                continue;
            }
            area[v as usize - 1] += 1;
            // i lotti non stanno su strade né in acqua
            assert_eq!(
                l.kind.data[i],
                kind::LOTTO,
                "{form}: lotto su tipo {}",
                l.kind.data[i]
            );
            assert_eq!(
                t.water_kind.data[i],
                water::NESSUNA,
                "{form}: lotto in acqua"
            );
            assert_ne!(l.block.data[i], 0, "{form}: lotto fuori da un isolato");
        }
        for (k, lot) in l.lots.iter().enumerate() {
            assert_eq!(area[k], lot.area, "{form}: area di {} incoerente", lot.id);
            assert!(
                lot.frontage > 0,
                "{form}: {} senza fronte su strada",
                lot.id
            );
            assert!(lot.polygon.len() >= 4, "{form}: {} senza contorno", lot.id);
            assert!(lot.y_min <= lot.y_max);
        }
        assert_eq!(l.stats.lots, l.lots.len());
    }
}

#[test]
fn mura_nei_vari_modi() {
    let (_, l0, w0) = lotti_mura(7, "organico", "nessuna");
    assert_eq!(w0.walls.mode, "nessuna");
    assert!(w0.wall.data.iter().all(|&c| c == cell::NESSUNO));
    assert_eq!(l0.stats.wall_area, 0);
    let mut prev_area = 0;
    for mode in ["centro", "tutta"] {
        let (t, l, w) = lotti_mura(7, "organico", mode);
        assert_eq!(w.walls.mode, mode);
        assert!(w.walls.protected_area > prev_area, "{mode}: area protetta");
        prev_area = w.walls.protected_area;
        if mode == "tutta" {
            assert!(!w.walls.gates.is_empty(), "{mode}: nessuna porta");
        }
        assert!(!w.walls.towers.is_empty(), "{mode}: nessuna torre");
        assert!(l.stats.wall_area > 0);
        for i in 0..w.wall.data.len() {
            if w.wall.data[i] != cell::NESSUNO {
                assert_eq!(
                    t.water_kind.data[i],
                    water::NESSUNA,
                    "{mode}: mura in acqua"
                );
                assert_eq!(l.lot.data[i], 0, "{mode}: lotto sulle mura");
            }
        }
    }
}

#[test]
fn piazza_e_strade_larghe() {
    let (_, l) = lotti(7, "organico");
    assert!(l.stats.square_area > 100, "piazza del mercato mancante");
    assert!(
        l.lots.iter().any(|x| x.road_level == "piazza"),
        "nessun lotto sulla piazza"
    );
    // lotti sulle arterie in media più grandi di quelli sui vicoli
    let mean = |lv: &str| {
        let v: Vec<f64> = l
            .lots
            .iter()
            .filter(|x| x.road_level == lv)
            .map(|x| x.area as f64)
            .collect();
        v.iter().sum::<f64>() / v.len().max(1) as f64
    };
    assert!(
        mean("arteria") > mean("vicolo"),
        "{} vs {}",
        mean("arteria"),
        mean("vicolo")
    );
}

#[test]
fn golden_lotti() {
    let (_, l) = lotti(7, "organico");
    let h = hash(&l);
    println!("lotti: {h}");
    assert_eq!(h, GOLDEN_LOTS, "lots è cambiato");
}

const GOLDEN_LOTS: &str = "fnv:71205123f30fe432";
