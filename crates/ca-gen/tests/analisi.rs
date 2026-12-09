//! Test di comportamento dell'analisi su terreni costruiti a mano.

use ca_core::bundle::{standard_layers, TerrainBundle, TerrainMeta, TERRAIN_FORMAT};
use ca_core::Raster;
use ca_gen::terrain::{analyze, class, water, TerrainParams};

fn bundle(
    w: usize,
    h: usize,
    f: impl Fn(usize, usize) -> (i32, Option<i32>, bool),
) -> TerrainBundle {
    let min_y = -64;
    let mut ground = Raster::new(w, h, 0u16);
    let mut wat = Raster::new(w, h, 0u16);
    let mut can = Raster::new(w, h, 0u16);
    for z in 0..h {
        for x in 0..w {
            let (g, wy, tree) = f(x, z);
            ground.set(x, z, (g - min_y) as u16);
            if let Some(y) = wy {
                wat.set(x, z, (y - min_y) as u16);
            }
            if tree {
                can.set(x, z, (g + 6 - min_y) as u16);
            }
        }
    }
    TerrainBundle {
        meta: TerrainMeta {
            format: TERRAIN_FORMAT.into(),
            origin: [1000, -500],
            width: w,
            depth: h,
            min_y,
            max_y: 320,
            sea_level: 63,
            source: "test".into(),
            layers: standard_layers(false),
            biomes: vec!["minecraft:plains".into()],
            missing_chunks: 0,
        },
        dir: Default::default(),
        ground,
        water: wat,
        canopy: can,
        biome: Raster::new(w, h, 0),
        valid: None,
    }
}

#[test]
fn pianura_e_pendio() {
    // metà ovest piatta, metà est in salita del 30%
    let b = bundle(128, 64, |x, _| {
        (
            if x < 64 {
                70
            } else {
                70 + ((x - 64) as f64 * 0.3) as i32
            },
            None,
            false,
        )
    });
    let a = analyze(&b, &TerrainParams::default());
    assert_eq!(a.class.get(20, 32), class::PIANURA);
    assert_eq!(a.class.get(100, 32), class::RIPIDO);
    let s = a.slope.get(100, 32);
    assert!((25..=35).contains(&s), "pendenza {s}% invece di circa 30%");
    assert!(a.buildable.get(20, 32) > a.buildable.get(100, 32));
}

#[test]
fn mare_fiume_e_piena() {
    // mare a est (x >= 96), fiume largo 4 lungo z = 30..34 che ci sfocia
    let b = bundle(128, 64, |x, z| {
        if x >= 96 {
            (50, Some(62), false)
        } else if (30..34).contains(&z) {
            (58, Some(62), false)
        } else {
            (64 + (x / 16) as i32, None, x < 16)
        }
    });
    let a = analyze(&b, &TerrainParams::default());
    assert_eq!(a.water_kind.get(120, 10), water::MARE);
    assert_eq!(a.water_kind.get(40, 31), water::FIUME);
    assert_eq!(a.class.get(40, 31), class::ACQUA);
    // quota sopra l'acqua più vicina (superficie a 62)
    assert_eq!(a.flood.get(40, 36), 66 - 62);
    assert_eq!(a.flood.get(20, 36), 65 - 62);
    let kinds: Vec<&str> = a
        .summary
        .water_bodies
        .iter()
        .map(|b| b.kind.as_str())
        .collect();
    assert_eq!(kinds, vec!["mare", "fiume"]);
    // coordinate assolute (origine 1000, -500)
    assert!(a.summary.water_bodies[0].bbox[0] >= 1090); // la foce conta come mare
                                                        // bosco a ovest
    assert!(a.forest.get(4, 10) > 200);
    assert_eq!(a.forest.get(60, 10), 0);
}

#[test]
fn lago_interno() {
    let b = bundle(96, 96, |x, z| {
        let d = ((x as f64 - 48.0).powi(2) + (z as f64 - 48.0).powi(2)).sqrt();
        if d < 25.0 {
            (60, Some(66), false)
        } else {
            (68, None, false)
        }
    });
    let a = analyze(&b, &TerrainParams::default());
    assert_eq!(a.water_kind.get(48, 48), water::LAGO);
    assert_eq!(a.summary.water_bodies.len(), 1);
    assert_eq!(a.summary.water_bodies[0].level, 66);
}
