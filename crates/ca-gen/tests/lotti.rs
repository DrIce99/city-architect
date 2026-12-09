//! Fase 3: isolati e lotti sul terreno sintetico.

use ca_core::hash::Fnv64;
use ca_gen::ctx::TerrainCtx;
use ca_gen::lots::{self, kind, LotsConfig, LotsInput};
use ca_gen::roads::{self, RoadsConfig, UrbanInput};
use ca_gen::synth;
use ca_gen::terrain::{water, TerrainParams};
use ca_gen::urban::{self, UrbanConfig};
use std::collections::BTreeMap;

fn lotti(seed: u64, form: &str) -> (TerrainCtx, lots::LotsResult) {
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
    let li = LotsInput {
        districts: &u.districts,
        pois: &u.pois,
        density: &u.density,
        district: &u.district,
        edges: &r.edges,
    };
    let l = lots::generate(&t, &li, &LotsConfig::default());
    (t, l)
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
fn golden_lotti() {
    let (_, l) = lotti(7, "organico");
    let h = hash(&l);
    println!("lotti: {h}");
    assert_eq!(h, GOLDEN_LOTS, "lots è cambiato");
}

const GOLDEN_LOTS: &str = "fnv:92521944b84c2fea";
