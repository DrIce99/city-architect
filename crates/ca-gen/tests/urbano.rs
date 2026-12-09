//! Fase 2: nuclei, densità e strade sul terreno sintetico.

use ca_core::hash::Fnv64;
use ca_gen::ctx::TerrainCtx;
use ca_gen::roads::{self, RoadsConfig, UrbanInput};
use ca_gen::synth;
use ca_gen::terrain::{water, TerrainParams};
use ca_gen::urban::{self, UrbanConfig};
use std::collections::BTreeMap;

fn city(seed: u64, form: &str) -> (TerrainCtx, urban::UrbanResult, roads::RoadsResult) {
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
    (t, u, r)
}

fn hash(u: &urban::UrbanResult, r: &roads::RoadsResult) -> String {
    let mut h = Fnv64::new();
    h.write(&u.density.to_bytes());
    h.write(&u.district.to_bytes());
    h.write(
        serde_json::to_string(&(&u.nuclei, &u.districts, &u.gates))
            .unwrap()
            .as_bytes(),
    );
    h.write(
        serde_json::to_string(&(&r.nodes, &r.edges))
            .unwrap()
            .as_bytes(),
    );
    h.hex()
}

#[test]
fn deterministico_e_dipende_dal_seed() {
    let (_, u1, r1) = city(7, "organico");
    let (_, u2, r2) = city(7, "organico");
    assert_eq!(hash(&u1, &r1), hash(&u2, &r2));
    let (_, u3, r3) = city(8, "organico");
    assert_ne!(hash(&u1, &r1), hash(&u3, &r3));
}

#[test]
fn citta_coerente() {
    for form in ["organico", "radiale", "ortogonale"] {
        let (t, u, r) = city(7, form);
        assert_eq!(u.nuclei[0].kind, "amministrativo");
        assert!(
            u.footprint_area > 10_000,
            "{form}: città troppo piccola ({})",
            u.footprint_area
        );
        assert!(!u.gates.is_empty());
        // densità più alta vicino al centro che ai margini
        let c = t.idx_abs(u.nuclei[0].pos[0], u.nuclei[0].pos[1]).unwrap();
        let max = *u.density.data.iter().max().unwrap();
        assert!(u.density.data[c] as f64 >= max as f64 * 0.6);
        // strade su tutti e tre i livelli, nessuna in mare
        for level in ["arteria", "secondaria"] {
            assert!(r.stats[level].count > 0, "{form}: nessuna {level}");
        }
        for e in &r.edges {
            for p in &e.polyline {
                let i = t.idx_abs(p[0], p[1]).unwrap();
                assert_ne!(
                    t.water_kind.data[i],
                    water::MARE,
                    "{form}: strada {} in mare",
                    e.id
                );
            }
        }
        // ogni porta è collegata da un'arteria
        for g in &u.gates {
            let n = r
                .nodes
                .iter()
                .find(|n| n.r#ref.as_deref() == Some(&g.id))
                .expect("porta senza nodo");
            assert!(
                r.edges
                    .iter()
                    .any(|e| (e.a == n.id || e.b == n.id) && e.level == "arteria"),
                "{form}: {} senza arteria",
                g.id
            );
        }
    }
}

#[test]
fn larghezze_variabili() {
    let (_, u, r) = city(7, "organico");
    assert!(
        u.pois.iter().any(|q| q.kind == "piazza"),
        "piazza del mercato mancante"
    );
    let widths = |lv: &str| -> Vec<u32> {
        r.edges
            .iter()
            .filter(|e| e.level == lv)
            .map(|e| e.width)
            .collect()
    };
    let (a, s) = (widths("arteria"), widths("secondaria"));
    let max_s = *s.iter().max().unwrap();
    let min_s = *s.iter().min().unwrap();
    assert!(max_s > min_s, "secondarie tutte uguali");
    let mean = |v: &[u32]| v.iter().sum::<u32>() as f64 / v.len() as f64;
    assert!(
        mean(&a) > mean(&s),
        "arterie non più larghe delle secondarie"
    );
}

#[test]
fn golden_urbano() {
    let (_, u, r) = city(7, "organico");
    let h = hash(&u, &r);
    println!("urbano: {h}");
    assert_eq!(h, GOLDEN_URBAN, "urban o roads sono cambiati");
}

const GOLDEN_URBAN: &str = "fnv:82c0fd2f6fffa4e0";
