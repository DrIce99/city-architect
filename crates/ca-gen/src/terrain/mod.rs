//! Fase 1: analisi del terreno.
//!
//! Input: pacchetto del terreno. Output: raster di pendenza, classi, acqua, piena,
//! bosco, edificabilità, più un riepilogo JSON con specchi d'acqua e punti notevoli.

use crate::grid::{box_blur, components, distance, max_filter, smoothstep, Integral, NONE};
use ca_core::bundle::TerrainBundle;
use ca_core::output::round2;
use ca_core::Raster;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Codici di `class`.
pub mod class {
    pub const PIANURA: u8 = 0;
    pub const COLLINA: u8 = 1;
    pub const RIPIDO: u8 = 2;
    pub const SCOGLIERA: u8 = 3;
    pub const ACQUA: u8 = 4;
    pub const SCONOSCIUTO: u8 = 255;
    pub const NAMES: [&str; 5] = ["pianura", "collina", "ripido", "scogliera", "acqua"];
}

/// Codici di `water_kind`.
pub mod water {
    pub const NESSUNA: u8 = 0;
    pub const MARE: u8 = 1;
    pub const LAGO: u8 = 2;
    pub const FIUME: u8 = 3;
    pub const STAGNO: u8 = 4;
    pub const NAMES: [&str; 5] = ["nessuna", "mare", "lago", "fiume", "stagno"];
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TerrainParams {
    /// Raggio (blocchi) della levigatura prima di calcolare la pendenza: toglie la
    /// scalettatura dei blocchi, che altrimenti fa sembrare ripido ogni gradino.
    pub smoothing: u32,
    /// Soglie di pendenza (dislivello / distanza: 0.10 = 10%, 1.0 = 45 gradi).
    pub flat_max: f64,
    pub hill_max: f64,
    pub cliff_slope: f64,
    /// Oltre questa pendenza l'edificabilità è zero.
    pub max_build_slope: f64,
    /// Raggio (blocchi) oltre il quale un'acqua conta come "larga": mare o lago, non fiume.
    pub wide_water_radius: u32,
    /// Area massima (celle) di uno stagno.
    pub pond_max_area: u32,
    /// Allungamento minimo perché un'acqua stretta sia un fiume.
    pub river_elongation: f64,
    /// Altezza sopra l'acqua (blocchi) da cui il rischio di piena è nullo.
    pub flood_safe: f64,
    /// Raggio (blocchi) della densità del bosco.
    pub forest_radius: u32,
    /// Quanto il bosco abbassa l'edificabilità (0 = per niente, 1 = la azzera).
    pub forest_weight: f64,
    pub peak_radius: u32,
    pub peak_min_relief: f64,
    pub max_peaks: usize,
    pub plateau_min_area: u32,
    pub max_plateaus: usize,
}

impl Default for TerrainParams {
    fn default() -> Self {
        TerrainParams {
            smoothing: 3,
            flat_max: 0.05,
            hill_max: 0.15,
            cliff_slope: 1.0,
            max_build_slope: 0.35,
            wide_water_radius: 10,
            pond_max_area: 64,
            river_elongation: 4.0,
            flood_safe: 3.0,
            forest_radius: 8,
            forest_weight: 0.3,
            peak_radius: 24,
            peak_min_relief: 8.0,
            max_peaks: 12,
            plateau_min_area: 400,
            max_plateaus: 16,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WaterBody {
    pub id: String,
    pub kind: String,
    pub area: usize,
    /// Quota più frequente della superficie.
    pub level: i32,
    /// [x0, z0, x1, z1] in coordinate di blocco, estremi inclusi.
    pub bbox: [i32; 4],
    pub centroid: [f64; 2],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Feature {
    pub id: String,
    /// "cima" | "terrazzo"
    pub kind: String,
    pub pos: [f64; 2],
    pub y: f64,
    /// Cima: quanto sporge sulla media dei dintorni. Terrazzo: quota sul livello del mare.
    pub relief: f64,
    /// Solo terrazzi: area in blocchi.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TerrainSummary {
    pub class_counts: BTreeMap<String, usize>,
    pub water_bodies: Vec<WaterBody>,
    pub features: Vec<Feature>,
}

pub struct TerrainAnalysis {
    /// Pendenza in percento (0-255, saturata).
    pub slope: Raster<u8>,
    pub class: Raster<u8>,
    pub water_kind: Raster<u8>,
    /// Distanza dall'acqua più vicina (stagni esclusi), in blocchi.
    pub water_dist: Raster<u16>,
    /// Quota sopra la superficie dell'acqua più vicina, in blocchi (0-255).
    pub flood: Raster<u8>,
    /// Frazione di chioma nel raggio `forest_radius`, 0-255.
    pub forest: Raster<u8>,
    /// Edificabilità 0-255.
    pub buildable: Raster<u8>,
    pub summary: TerrainSummary,
}

impl TerrainAnalysis {
    /// Raster in ordine fisso: (nome, dtype, unità, dati).
    pub fn layers(&self) -> Vec<(&'static str, &'static str, &'static str, Vec<u8>)> {
        vec![
            (
                "slope",
                "u8",
                "% (dislivello/distanza x 100)",
                self.slope.to_bytes(),
            ),
            (
                "class",
                "u8",
                "0 pianura, 1 collina, 2 ripido, 3 scogliera, 4 acqua, 255 sconosciuto",
                self.class.to_bytes(),
            ),
            (
                "water_kind",
                "u8",
                "0 nessuna, 1 mare, 2 lago, 3 fiume, 4 stagno",
                self.water_kind.to_bytes(),
            ),
            ("water_dist", "u16", "blocchi", self.water_dist.to_bytes()),
            (
                "flood",
                "u8",
                "blocchi sopra l'acqua vicina",
                self.flood.to_bytes(),
            ),
            (
                "forest",
                "u8",
                "0-255 = 0-100% di chioma",
                self.forest.to_bytes(),
            ),
            ("buildable", "u8", "0-255 = 0-1", self.buildable.to_bytes()),
        ]
    }
}

pub fn analyze(t: &TerrainBundle, p: &TerrainParams) -> TerrainAnalysis {
    let (w, h) = (t.meta.width, t.meta.depth);
    let n = w * h;
    let [ox, oz] = t.meta.origin;
    let valid: Vec<bool> = (0..n).map(|i| t.is_valid(i)).collect();
    let is_water: Vec<bool> = (0..n).map(|i| valid[i] && t.water.data[i] != 0).collect();

    // --- Pendenza (sulla superficie: acqua dove c'è, suolo altrove) ---
    let surface: Vec<f32> = (0..n)
        .map(|i| t.water_y(i).unwrap_or(t.ground_y(i)).max(t.ground_y(i)) as f32)
        .collect();
    let smooth = box_blur(w, h, &surface, p.smoothing as usize, 2);
    let mut slope_f = vec![0.0f32; n];
    for z in 0..h {
        for x in 0..w {
            let g = |dx: isize, dz: isize| {
                let xx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                let zz = (z as isize + dz).clamp(0, h as isize - 1) as usize;
                smooth[zz * w + xx]
            };
            // Metodo di Horn
            let dzdx = ((g(1, -1) + 2.0 * g(1, 0) + g(1, 1))
                - (g(-1, -1) + 2.0 * g(-1, 0) + g(-1, 1)))
                / 8.0;
            let dzdz = ((g(-1, 1) + 2.0 * g(0, 1) + g(1, 1))
                - (g(-1, -1) + 2.0 * g(0, -1) + g(1, -1)))
                / 8.0;
            slope_f[z * w + x] = libm::sqrtf(dzdx * dzdx + dzdz * dzdz);
        }
    }
    let slope = Raster::from_vec(
        w,
        h,
        slope_f
            .iter()
            .map(|&s| (s * 100.0).round().clamp(0.0, 255.0) as u8)
            .collect(),
    );

    // --- Classi ---
    let mut class_r = Raster::new(w, h, class::SCONOSCIUTO);
    for i in 0..n {
        if !valid[i] {
            continue;
        }
        let s = slope_f[i] as f64;
        class_r.data[i] = if is_water[i] {
            class::ACQUA
        } else if s < p.flat_max {
            class::PIANURA
        } else if s < p.hill_max {
            class::COLLINA
        } else if s < p.cliff_slope {
            class::RIPIDO
        } else {
            class::SCOGLIERA
        };
    }

    // --- Acqua: mare, lago, fiume, stagno ---
    let land: Vec<bool> = is_water.iter().map(|&b| !b).collect();
    let (inner, _) = distance(w, h, &land, None); // distanza dalla riva, dentro l'acqua
    let r = p.wide_water_radius as f32;
    let core: Vec<bool> = (0..n).map(|i| is_water[i] && inner[i] >= r).collect();
    let (dcore, _) = distance(w, h, &core, Some(&is_water));
    let wide: Vec<bool> = (0..n).map(|i| is_water[i] && dcore[i] <= r + 1.0).collect();
    let narrow: Vec<bool> = (0..n).map(|i| is_water[i] && !wide[i]).collect();
    let mut kind = Raster::new(w, h, water::NESSUNA);
    let sea = t.meta.sea_level;
    let touches_border = |cells: &[u32]| {
        cells.iter().any(|&c| {
            let (x, z) = (c as usize % w, c as usize / w);
            x == 0 || z == 0 || x == w - 1 || z == h - 1
        })
    };
    let level_of = |cells: &[u32]| -> i32 {
        let mut hist: BTreeMap<i32, usize> = BTreeMap::new();
        for &c in cells {
            *hist
                .entry(t.water_y(c as usize).unwrap_or(sea))
                .or_default() += 1;
        }
        // moda; a parità vince la quota più bassa (BTreeMap ordinata)
        let mut best = (sea, 0usize);
        for (y, k) in hist {
            if k > best.1 {
                best = (y, k);
            }
        }
        best.0
    };
    let (_, wide_comps) = components(w, h, &wide);
    for cells in &wide_comps {
        let k = if touches_border(cells) && level_of(cells) <= sea + 1 {
            water::MARE
        } else {
            water::LAGO
        };
        for &c in cells {
            kind.data[c as usize] = k;
        }
    }
    let (_, narrow_comps) = components(w, h, &narrow);
    for cells in &narrow_comps {
        let maxd = cells
            .iter()
            .map(|&c| inner[c as usize])
            .fold(0.5f32, f32::max) as f64;
        let elong = cells.len() as f64 / (4.0 * maxd * maxd);
        let k = if cells.len() <= p.pond_max_area as usize {
            water::STAGNO
        } else if elong >= p.river_elongation {
            water::FIUME
        } else {
            water::LAGO
        };
        for &c in cells {
            kind.data[c as usize] = k;
        }
    }
    // Specchi d'acqua: componenti dello stesso tipo (il fiume resta separato dal mare in cui sfocia)
    let mut bodies = Vec::new();
    for k in [water::MARE, water::LAGO, water::FIUME] {
        let mask: Vec<bool> = kind.data.iter().map(|&v| v == k).collect();
        let (_, comps) = components(w, h, &mask);
        for cells in comps.iter().filter(|c| c.len() > p.pond_max_area as usize) {
            let (mut x0, mut z0, mut x1, mut z1) = (usize::MAX, usize::MAX, 0, 0);
            let (mut sx, mut sz) = (0.0f64, 0.0f64);
            for &c in cells {
                let (x, z) = (c as usize % w, c as usize / w);
                x0 = x0.min(x);
                z0 = z0.min(z);
                x1 = x1.max(x);
                z1 = z1.max(z);
                sx += x as f64;
                sz += z as f64;
            }
            let m = cells.len() as f64;
            bodies.push(WaterBody {
                id: String::new(),
                kind: water::NAMES[k as usize].into(),
                area: cells.len(),
                level: level_of(cells),
                bbox: [
                    x0 as i32 + ox,
                    z0 as i32 + oz,
                    x1 as i32 + ox,
                    z1 as i32 + oz,
                ],
                centroid: [
                    round2(sx / m + ox as f64 + 0.5),
                    round2(sz / m + oz as f64 + 0.5),
                ],
            });
        }
    }
    bodies.sort_by(|a, b| b.area.cmp(&a.area).then(a.bbox.cmp(&b.bbox)));
    for (j, b) in bodies.iter_mut().enumerate() {
        b.id = format!("acqua_{}", j + 1);
    }

    // --- Distanza dall'acqua e piena ---
    let water_src: Vec<bool> = (0..n)
        .map(|i| is_water[i] && kind.data[i] != water::STAGNO)
        .collect();
    let (wd, wlab) = distance(w, h, &water_src, None);
    let water_dist = Raster::from_vec(
        w,
        h,
        wd.iter()
            .map(|&d| {
                if d.is_finite() {
                    d.round().min(65535.0) as u16
                } else {
                    65535
                }
            })
            .collect(),
    );
    let flood = Raster::from_vec(
        w,
        h,
        (0..n)
            .map(|i| {
                if is_water[i] {
                    return 0;
                }
                if wlab[i] == NONE {
                    return 255;
                }
                let wl = t.water_y(wlab[i] as usize).unwrap_or(sea);
                (t.ground_y(i) - wl).clamp(0, 255) as u8
            })
            .collect(),
    );

    // --- Bosco ---
    let canopy = Integral::new(w, h, |i| if t.canopy.data[i] != 0 { 1.0 } else { 0.0 });
    let fr = p.forest_radius as usize;
    let mut forest = Raster::new(w, h, 0u8);
    for z in 0..h {
        for x in 0..w {
            forest.data[z * w + x] = (canopy.mean(w, h, x, z, fr) * 255.0).round() as u8;
        }
    }

    // --- Edificabilità ---
    let mut buildable = Raster::new(w, h, 0u8);
    for i in 0..n {
        let c = class_r.data[i];
        if c == class::ACQUA || c == class::SCOGLIERA || c == class::SCONOSCIUTO {
            continue;
        }
        let s_slope = 1.0 - smoothstep(p.flat_max, p.max_build_slope, slope_f[i] as f64);
        let s_flood = smoothstep(0.0, p.flood_safe, flood.data[i] as f64);
        let s_forest = 1.0 - p.forest_weight.clamp(0.0, 1.0) * forest.data[i] as f64 / 255.0;
        buildable.data[i] = ((s_slope * s_flood * s_forest).clamp(0.0, 1.0) * 255.0).round() as u8;
    }

    // --- Punti notevoli ---
    let mut features = Vec::new();
    // Cime: massimo locale nel raggio, abbastanza sopra la media dei dintorni.
    let pr = p.peak_radius as usize;
    let land_h: Vec<f32> = (0..n)
        .map(|i| if valid[i] { smooth[i] } else { f32::MIN })
        .collect();
    let mx = max_filter(w, h, &land_h, pr);
    let mean_int = Integral::new(w, h, |i| smooth[i] as f64);
    let mut cand: Vec<(f64, usize)> = Vec::new();
    for z in 0..h {
        for x in 0..w {
            let i = z * w + x;
            if !valid[i] || is_water[i] || land_h[i] < mx[i] {
                continue;
            }
            let relief = smooth[i] as f64 - mean_int.mean(w, h, x, z, pr * 2);
            if relief >= p.peak_min_relief {
                cand.push((relief, i));
            }
        }
    }
    cand.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap().then(a.1.cmp(&b.1)));
    let mut peaks: Vec<(f64, usize)> = Vec::new();
    for (rel, i) in cand {
        let (x, z) = ((i % w) as f64, (i / w) as f64);
        let far = peaks.iter().all(|&(_, j)| {
            let (px, pz) = ((j % w) as f64, (j / w) as f64);
            (px - x).powi(2) + (pz - z).powi(2) > (2 * pr * 2 * pr) as f64
        });
        if far {
            peaks.push((rel, i));
            if peaks.len() >= p.max_peaks {
                break;
            }
        }
    }
    for (k, (rel, i)) in peaks.iter().enumerate() {
        features.push(Feature {
            id: format!("cima_{}", k + 1),
            kind: "cima".into(),
            pos: [
                (i % w) as f64 + ox as f64 + 0.5,
                (i / w) as f64 + oz as f64 + 0.5,
            ],
            y: t.ground_y(*i) as f64,
            relief: round2(*rel),
            area: None,
        });
    }
    // Terrazzi: zone pianeggianti e ben edificabili.
    let flat: Vec<bool> = (0..n)
        .map(|i| class_r.data[i] == class::PIANURA && buildable.data[i] >= 153)
        .collect();
    let (_, flat_comps) = components(w, h, &flat);
    let mut plats: Vec<&Vec<u32>> = flat_comps
        .iter()
        .filter(|c| c.len() >= p.plateau_min_area as usize)
        .collect();
    plats.sort_by(|a, b| b.len().cmp(&a.len()).then(a[0].cmp(&b[0])));
    for (k, cells) in plats.iter().take(p.max_plateaus).enumerate() {
        let m = cells.len() as f64;
        let (mut sx, mut sz, mut sy) = (0.0, 0.0, 0.0);
        for &c in cells.iter() {
            let c = c as usize;
            sx += (c % w) as f64;
            sz += (c / w) as f64;
            sy += t.ground_y(c) as f64;
        }
        features.push(Feature {
            id: format!("terrazzo_{}", k + 1),
            kind: "terrazzo".into(),
            pos: [
                round2(sx / m + ox as f64 + 0.5),
                round2(sz / m + oz as f64 + 0.5),
            ],
            y: round2(sy / m),
            relief: round2(sy / m - sea as f64),
            area: Some(cells.len()),
        });
    }

    let mut class_counts = BTreeMap::new();
    for (k, name) in class::NAMES.iter().enumerate() {
        class_counts.insert(
            name.to_string(),
            class_r.data.iter().filter(|&&c| c as usize == k).count(),
        );
    }
    let unknown = class_r
        .data
        .iter()
        .filter(|&&c| c == class::SCONOSCIUTO)
        .count();
    if unknown > 0 {
        class_counts.insert("sconosciuto".into(), unknown);
    }

    TerrainAnalysis {
        slope,
        class: class_r,
        water_kind: kind,
        water_dist,
        flood,
        forest,
        buildable,
        summary: TerrainSummary {
            class_counts,
            water_bodies: bodies,
            features,
        },
    }
}
