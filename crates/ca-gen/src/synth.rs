//! Terreno sintetico: colline, un fiume che sfocia in un mare a est, boschi.
//! Serve per lavorare e per i test senza un export da Minecraft.

use crate::grid::{distance, smoothstep};
use crate::noise::fbm;
use ca_core::bundle::{standard_layers, TerrainBundle, TerrainMeta, TERRAIN_FORMAT};
use ca_core::rng::{derive_seed, hash2, hash2_f64};
use ca_core::{Raster, Rng};

pub const BIOMES: [&str; 6] = [
    "minecraft:ocean",
    "minecraft:beach",
    "minecraft:river",
    "minecraft:plains",
    "minecraft:forest",
    "minecraft:windswept_hills",
];

pub fn generate(seed: u64, size: usize) -> TerrainBundle {
    let n = size;
    let nf = n as f64;
    let (min_y, sea) = (-64i32, 63i32);
    let s_elev = derive_seed(seed, &["synth", "elev"]);
    let s_det = derive_seed(seed, &["synth", "detail"]);
    let s_coast = derive_seed(seed, &["synth", "coast"]);
    let s_forest = derive_seed(seed, &["synth", "forest"]);
    let s_tree = derive_seed(seed, &["synth", "tree"]);

    // Scala: le forme restano simili a ogni dimensione, ma con un minimo in blocchi.
    let k = (nf / 1024.0).max(0.25);
    let coast_x = |z: f64| nf * 0.80 + nf * 0.05 * fbm(s_coast, z / (220.0 * k), 0.0, 3);

    // 1. Rilievo di base
    let mut hgt = vec![0.0f64; n * n];
    for z in 0..n {
        for x in 0..n {
            let (xf, zf) = (x as f64, z as f64);
            let e = fbm(s_elev, xf / (320.0 * k), zf / (320.0 * k), 4);
            let d = fbm(s_det, xf / 60.0, zf / 60.0, 3);
            let mut h = 74.0 + 24.0 * e + 1.5 * d;
            // colline più alte verso ovest
            h += 14.0 * (1.0 - xf / nf);
            let c = xf - coast_x(zf);
            if c > -40.0 * k {
                h -= (c + 40.0 * k) * 0.22;
            }
            hgt[z * n + x] = h.max(38.0);
        }
    }

    // 2. Fiume: cammino casuale da nord verso il mare
    let mut rng = Rng::new(derive_seed(seed, &["synth", "river"]));
    let mut pts: Vec<(f64, f64)> = Vec::new();
    let (mut px, mut pz) = (nf * rng.range_f64(0.25, 0.4), -5.0);
    let mut ang = std::f64::consts::FRAC_PI_2; // verso sud
    while pz < nf + 5.0 && px < coast_x(pz.clamp(0.0, nf)) + 30.0 && px > -5.0 && pts.len() < 4000 {
        pts.push((px, pz));
        let target = if pz > nf * 0.55 {
            0.15
        } else {
            std::f64::consts::FRAC_PI_2
        };
        ang += rng.range_f64(-0.25, 0.25) + (target - ang) * 0.06;
        px += 3.0 * libm::cos(ang);
        pz += 3.0 * libm::sin(ang);
    }
    let mut src = vec![false; n * n];
    for &(x, z) in &pts {
        let (xi, zi) = (x.round() as i64, z.round() as i64);
        if xi >= 0 && zi >= 0 && (xi as usize) < n && (zi as usize) < n {
            src[zi as usize * n + xi as usize] = true;
        }
    }
    let (dist, _) = distance(n, n, &src, None);
    for i in 0..n * n {
        let d = dist[i] as f64;
        if !d.is_finite() {
            continue;
        }
        let hw = 5.0;
        let h = &mut hgt[i];
        // valle: il terreno sale piano dal fiume
        let valley = sea as f64 + 2.0 + (d - hw).max(0.0) * 0.10;
        if *h > valley {
            *h = valley + (*h - valley) * smoothstep(hw, hw + 120.0, d);
        }
        if d < hw {
            *h = (*h).min(sea as f64 - 1.0 - (hw - d) * 0.6);
        }
    }

    // 3. Raster finali
    let mut ground = Raster::new(n, n, 0u16);
    let mut water = Raster::new(n, n, 0u16);
    let mut biome = Raster::new(n, n, 0u8);
    for i in 0..n * n {
        let gy = hgt[i].round() as i32;
        ground.data[i] = (gy - min_y) as u16;
        if gy < sea {
            water.data[i] = (sea - min_y) as u16;
        }
    }
    // 4. Alberi su una griglia con scarto casuale
    let mut canopy = Raster::new(n, n, 0u16);
    let cell = 6i64;
    for gz in 0..(n as i64 / cell + 1) {
        for gx in 0..(n as i64 / cell + 1) {
            let cx = gx * cell + (hash2(s_tree, gx, gz) % cell as u64) as i64;
            let cz = gz * cell + (hash2(s_tree ^ 1, gx, gz) % cell as u64) as i64;
            if cx >= n as i64 || cz >= n as i64 {
                continue;
            }
            let ci = cz as usize * n + cx as usize;
            if water.data[ci] != 0 || (ground.data[ci] as i32 + min_y) < sea + 2 {
                continue;
            }
            let f = fbm(
                s_forest,
                cx as f64 / (130.0 * k),
                cz as f64 / (130.0 * k),
                4,
            );
            let p = smoothstep(-0.05, 0.35, f) * 0.95 + 0.03;
            if hash2_f64(s_tree ^ 2, gx, gz) > p {
                continue;
            }
            let top = ground.data[ci] + 6 + (hash2(s_tree ^ 3, gx, gz) % 3) as u16;
            for dz in -2i64..=2 {
                for dx in -2i64..=2 {
                    if dx.abs() == 2 && dz.abs() == 2 {
                        continue;
                    }
                    let (x, z) = (cx + dx, cz + dz);
                    if x < 0 || z < 0 || x >= n as i64 || z >= n as i64 {
                        continue;
                    }
                    let j = z as usize * n + x as usize;
                    if water.data[j] == 0 {
                        canopy.data[j] = canopy.data[j].max(top);
                    }
                }
            }
        }
    }
    for z in 0..n {
        for x in 0..n {
            let i = z * n + x;
            let gy = ground.data[i] as i32 + min_y;
            let sea_side = (x as f64) > coast_x(z as f64) - 60.0 * k;
            biome.data[i] = if water.data[i] != 0 {
                if sea_side {
                    0
                } else {
                    2
                }
            } else if sea_side && gy <= sea + 2 {
                1
            } else if gy > 100 {
                5
            } else if canopy.data[i] != 0 {
                4
            } else {
                3
            };
        }
    }

    let meta = TerrainMeta {
        format: TERRAIN_FORMAT.into(),
        origin: [0, 0],
        width: n,
        depth: n,
        min_y,
        max_y: 320,
        sea_level: sea,
        source: format!("sintetico seed={seed} size={size}"),
        layers: standard_layers(false),
        biomes: BIOMES.iter().map(|s| s.to_string()).collect(),
        missing_chunks: 0,
    };
    TerrainBundle {
        meta,
        dir: Default::default(),
        ground,
        water,
        canopy,
        biome,
        valid: None,
    }
}
