//! Fase 2a: nuclei, quartieri, porte e campo di densità.
//!
//! La distanza dal centro è una distanza "di fatica": pendenze e acqua la allungano, il mare
//! la interrompe. Così la città cresce verso le pianure e si divide lungo i fiumi.

use crate::ctx::TerrainCtx;
use crate::grid::{cost_distance, distance, rasterize_polygon, Integral, NONE};
use crate::terrain::{class, water};
use ca_core::output::round2;
use ca_core::rng::derive_seed;
use ca_core::{Raster, Rng};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DensityParams {
    /// Densità al centro (D_c) e in periferia (D_e), tra 0 e 1.
    pub center: f64,
    pub edge: f64,
    /// Forma della transizione (γ): 1 lineare, >1 centro più concentrato.
    pub gamma: f64,
}
impl Default for DensityParams {
    fn default() -> Self {
        DensityParams {
            center: 1.0,
            edge: 0.15,
            gamma: 1.6,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UrbanParams {
    /// Centro indicativo [x, z]; assente = centro del terreno. Il nucleo amministrativo
    /// si posa sul punto più edificabile vicino.
    pub center: Option<[f64; 2]>,
    /// Raggio R della città, in blocchi "di fatica".
    pub radius: f64,
    pub density: DensityParams,
    /// Forma predefinita dei quartieri: "radiale", "organico", "ortogonale".
    pub form: String,
    /// Aggiunge i nuclei mancanti (commerciale, porto, religioso, artigiano).
    pub auto_nuclei: bool,
    /// Porte da creare se `gates` è vuoto.
    pub gates_count: usize,
    /// Quanto la pendenza allunga le distanze (1 + slope_cost * pendenza).
    pub slope_cost: f64,
    /// Moltiplicatore della distanza attraverso fiumi e laghi.
    pub water_cost: f64,
    /// Raggio d'influenza di un nucleo secondario, in frazioni di R.
    pub nucleus_radius: f64,
    /// Sotto questa edificabilità (0-1) la densità è zero.
    pub min_buildable: f64,
    /// Piazze automatiche per tipo di nucleo: [lunghezza, larghezza] in blocchi.
    /// Il lato lungo punta verso il nucleo amministrativo.
    pub squares: BTreeMap<String, [f64; 2]>,
}
impl Default for UrbanParams {
    fn default() -> Self {
        UrbanParams {
            center: None,
            radius: 400.0,
            density: DensityParams::default(),
            form: "organico".into(),
            auto_nuclei: true,
            gates_count: 4,
            slope_cost: 4.0,
            water_cost: 6.0,
            nucleus_radius: 0.3,
            min_buildable: 0.15,
            squares: BTreeMap::from([("commerciale".to_string(), [32.0, 22.0])]),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct NucleusIn {
    pub id: String,
    pub kind: String,
    pub pos: [f64; 2],
    #[serde(default)]
    pub weight: Option<f64>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct DistrictIn {
    pub id: String,
    pub nucleus: Option<String>,
    pub kind: Option<String>,
    pub form: Option<String>,
    pub seed: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PoiIn {
    pub id: String,
    pub kind: String,
    pub polygon: Vec<[f64; 2]>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GateIn {
    pub id: String,
    pub pos: [f64; 2],
}

/// `steps.urban` di city.json.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct UrbanConfig {
    pub params: UrbanParams,
    pub nuclei: Vec<NucleusIn>,
    pub districts: Vec<DistrictIn>,
    pub pois: Vec<PoiIn>,
    pub gates: Vec<GateIn>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Nucleus {
    pub id: String,
    pub kind: String,
    pub pos: [f64; 2],
    pub y: i32,
    pub weight: f64,
    /// true = proposto dal generatore, false = scritto in city.json.
    pub auto: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct District {
    pub id: String,
    pub kind: String,
    pub nucleus: String,
    pub form: String,
    pub seed: String,
    pub area: usize,
    pub mean_density: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Gate {
    pub id: String,
    pub pos: [f64; 2],
    pub y: i32,
    pub auto: bool,
}

pub struct UrbanResult {
    pub center: [f64; 2],
    pub radius: f64,
    pub nuclei: Vec<Nucleus>,
    pub districts: Vec<District>,
    pub gates: Vec<Gate>,
    pub pois: Vec<PoiIn>,
    /// 0-255 = densità 0-1; 0 fuori città.
    pub density: Raster<u8>,
    /// Indice in `districts`, 255 = fuori città.
    pub district: Raster<u8>,
    pub footprint_area: usize,
}

fn default_weight(kind: &str) -> f64 {
    match kind {
        "amministrativo" => 1.0,
        "commerciale" => 0.9,
        "porto" => 0.75,
        "religioso" => 0.6,
        "artigiano" => 0.65,
        _ => 0.6,
    }
}

fn pow(a: f64, b: f64) -> f64 {
    libm::pow(a.max(0.0), b)
}

pub fn generate(
    t: &TerrainCtx,
    cfg: &UrbanConfig,
    seed: u64,
    overrides: &BTreeMap<String, serde_json::Value>,
) -> UrbanResult {
    let p = &cfg.params;
    let (w, h) = (t.w, t.h);
    let n = w * h;
    let r_city = p.radius.max(16.0);
    let mut rng = Rng::new(derive_seed(seed, &["urban"]));
    let sea_level = t.bundle.meta.sea_level;

    // --- POI riservati ---
    let mut poi_mask = vec![false; n];
    for poi in &cfg.pois {
        let rel: Vec<[f64; 2]> = poi
            .polygon
            .iter()
            .map(|q| [q[0] - t.origin[0] as f64, q[1] - t.origin[1] as f64])
            .collect();
        rasterize_polygon(w, h, &rel, &mut poi_mask);
    }

    let land = |i: usize| t.class.data[i] != class::SCONOSCIUTO && t.class.data[i] != class::ACQUA;
    let step = |_: usize, j: usize, len: f32| -> Option<f32> {
        let c = t.class.data[j];
        if c == class::SCONOSCIUTO || t.water_kind.data[j] == water::MARE {
            return None;
        }
        let mut cost = len * (1.0 + p.slope_cost as f32 * t.slope.data[j] as f32 / 100.0);
        if t.water_kind.data[j] != water::NESSUNA {
            cost *= p.water_cost as f32;
        }
        Some(cost)
    };
    let bsm = Integral::new(w, h, |i| t.buildable.data[i] as f64 / 255.0);
    let bsmooth = |i: usize| bsm.mean(w, h, i % w, i / w, 8);
    let edist = |a: usize, b: usize| {
        let (ax, az, bx, bz) = (
            (a % w) as f64,
            (a / w) as f64,
            (b % w) as f64,
            (b / w) as f64,
        );
        ((ax - bx).powi(2) + (az - bz).powi(2)).sqrt()
    };
    // Miglior cella di terra entro `radius` da `c`, secondo `score` (a parità, indice minore).
    let best_near =
        |c: usize, radius: f64, score: &dyn Fn(usize) -> Option<f64>| -> Option<usize> {
            let (cx, cz) = ((c % w) as i64, (c / w) as i64);
            let r = radius.ceil() as i64;
            let mut best: Option<(f64, usize)> = None;
            for z in (cz - r).max(0)..=(cz + r).min(h as i64 - 1) {
                for x in (cx - r).max(0)..=(cx + r).min(w as i64 - 1) {
                    let i = z as usize * w + x as usize;
                    if !land(i) || poi_mask[i] || edist(i, c) > radius {
                        continue;
                    }
                    if let Some(s) = score(i) {
                        if best.is_none_or(|(bs, _)| s > bs) {
                            best = Some((s, i));
                        }
                    }
                }
            }
            best.map(|(_, i)| i)
        };

    // --- Nucleo amministrativo ---
    let center_abs = p.center.unwrap_or([
        t.origin[0] as f64 + w as f64 / 2.0,
        t.origin[1] as f64 + h as f64 / 2.0,
    ]);
    let center_cell = t
        .idx_abs(center_abs[0], center_abs[1])
        .unwrap_or(n / 2 + w / 2);
    let mut nuclei: Vec<(Nucleus, usize)> = Vec::new();
    for nu in &cfg.nuclei {
        if let Some(i) = t.idx_abs(nu.pos[0], nu.pos[1]) {
            nuclei.push((
                Nucleus {
                    id: nu.id.clone(),
                    kind: nu.kind.clone(),
                    pos: [round2(nu.pos[0]), round2(nu.pos[1])],
                    y: t.ground_y(i),
                    weight: nu.weight.unwrap_or_else(|| default_weight(&nu.kind)),
                    auto: false,
                },
                i,
            ));
        }
    }
    let has = |nuclei: &Vec<(Nucleus, usize)>, k: &str| nuclei.iter().any(|(nu, _)| nu.kind == k);
    let mk = |id: &str, kind: &str, i: usize| {
        (
            Nucleus {
                id: id.into(),
                kind: kind.into(),
                pos: t.abs_of(i),
                y: t.ground_y(i),
                weight: default_weight(kind),
                auto: true,
            },
            i,
        )
    };
    if !has(&nuclei, "amministrativo") && (p.auto_nuclei || nuclei.is_empty()) {
        let i = best_near(center_cell, (r_city * 0.15).max(8.0), &|i| {
            Some(bsmooth(i) + 0.002 * (t.ground_y(i) - sea_level) as f64)
        })
        .unwrap_or(center_cell);
        nuclei.insert(0, mk("amministrativo", "amministrativo", i));
    }
    let main_k = nuclei
        .iter()
        .position(|(nu, _)| nu.kind == "amministrativo")
        .unwrap_or(0);
    let main_cell = nuclei[main_k].1;

    // Distanza di fatica dal nucleo principale
    let (d_main, _) = cost_distance(w, h, &[main_cell], (r_city * 1.6) as f32, step);
    let in_city = |i: usize| d_main[i] <= r_city as f32 && land(i);

    // --- Nuclei automatici ---
    if p.auto_nuclei {
        let far_from_all = |nuclei: &Vec<(Nucleus, usize)>, i: usize, min: f64| {
            nuclei.iter().all(|(_, c)| edist(*c, i) >= min)
        };
        let sep = r_city * 0.2;
        let src =
            |k: &[u8]| -> Vec<bool> { (0..n).map(|i| k.contains(&t.water_kind.data[i])).collect() };
        let (sea_d, _) = distance(w, h, &src(&[water::MARE]), None);
        let (riv_d, _) = distance(w, h, &src(&[water::FIUME, water::LAGO]), None);
        if !has(&nuclei, "porto") {
            for wd in [&sea_d, &riv_d] {
                let mut best: Option<(f32, usize)> = None;
                for i in 0..n {
                    if in_city(i)
                        && (2.0..=6.0).contains(&wd[i])
                        && !poi_mask[i]
                        && far_from_all(&nuclei, i, sep)
                        && bsmooth(i) > 0.25
                        && best.is_none_or(|(b, _)| d_main[i] < b)
                    {
                        best = Some((d_main[i], i));
                    }
                }
                if let Some((_, i)) = best {
                    nuclei.push(mk("porto", "porto", i));
                    break;
                }
            }
        }
        if !has(&nuclei, "religioso") {
            let mut best: Option<(f32, usize)> = None;
            for i in 0..n {
                if in_city(i)
                    && !poi_mask[i]
                    && d_main[i] <= (r_city * 0.6) as f32
                    && bsmooth(i) > 0.5
                    && far_from_all(&nuclei, i, r_city * 0.25)
                    && best.is_none_or(|(b, _)| t.ground_s[i] > b)
                {
                    best = Some((t.ground_s[i], i));
                }
            }
            if let Some((_, i)) = best {
                nuclei.push(mk("religioso", "religioso", i));
            }
        }
        if !has(&nuclei, "commerciale") {
            let (mx, mz) = ((main_cell % w) as f64, (main_cell / w) as f64);
            let ang = match nuclei.iter().find(|(nu, _)| nu.kind == "porto") {
                Some((_, c)) => libm::atan2((c / w) as f64 - mz, (c % w) as f64 - mx),
                None => rng.range_f64(0.0, std::f64::consts::TAU),
            };
            let d = r_city * 0.35;
            let (tx, tz) = (mx + d * libm::cos(ang), mz + d * libm::sin(ang));
            if tx >= 0.0 && tz >= 0.0 && tx < w as f64 && tz < h as f64 {
                let target = tz as usize * w + tx as usize;
                let nu2 = nuclei.clone();
                if let Some(i) = best_near(target, r_city * 0.15, &|i| {
                    (in_city(i) && far_from_all(&nu2, i, sep)).then(|| bsmooth(i))
                }) {
                    nuclei.push(mk("commerciale", "commerciale", i));
                }
            }
        }
        if !has(&nuclei, "artigiano") {
            let mut best: Option<(f64, usize)> = None;
            for i in 0..n {
                if in_city(i)
                    && !poi_mask[i]
                    && (3.0..=12.0).contains(&riv_d[i])
                    && far_from_all(&nuclei, i, r_city * 0.3)
                {
                    let s = bsmooth(i) - d_main[i] as f64 / r_city * 0.5;
                    if best.is_none_or(|(b, _)| s > b) {
                        best = Some((s, i));
                    }
                }
            }
            if best.is_none() {
                let mut cand: Option<(f64, usize)> = None;
                for i in 0..n {
                    let dm = d_main[i] as f64 / r_city;
                    if in_city(i)
                        && !poi_mask[i]
                        && (0.4..=0.7).contains(&dm)
                        && far_from_all(&nuclei, i, r_city * 0.35)
                    {
                        let s = bsmooth(i);
                        if cand.is_none_or(|(b, _)| s > b) {
                            cand = Some((s, i));
                        }
                    }
                }
                best = cand;
            }
            if let Some((_, i)) = best {
                nuclei.push(mk("artigiano", "artigiano", i));
            }
        }
    }

    // --- Piazze automatiche (mercato) ---
    let mut pois = cfg.pois.clone();
    let mut square_mask = vec![false; n];
    for (nu, c) in &nuclei {
        let Some(&[len, wid]) = p.squares.get(&nu.kind) else {
            continue;
        };
        let id = format!("piazza_{}", nu.id);
        if pois.iter().any(|q| q.id == id) {
            continue;
        }
        let (cx, cz) = ((c % w) as f64 + 0.5, (c / w) as f64 + 0.5);
        let (mx, mz) = ((main_cell % w) as f64 + 0.5, (main_cell / w) as f64 + 0.5);
        let ang = if *c == main_cell {
            0.0
        } else {
            libm::atan2(mz - cz, mx - cx)
        };
        let (ca, sa) = (libm::cos(ang), libm::sin(ang));
        // si rimpicciolisce finché il terreno lo consente
        for scale in [1.0, 0.85, 0.7, 0.55] {
            let (hl, hw) = (len * scale / 2.0, wid * scale / 2.0);
            let corners: Vec<[f64; 2]> = [(-hl, -hw), (hl, -hw), (hl, hw), (-hl, hw)]
                .iter()
                .map(|&(a, b)| [cx + a * ca - b * sa, cz + a * sa + b * ca])
                .collect();
            let mut m = vec![false; n];
            rasterize_polygon(w, h, &corners, &mut m);
            let cells: Vec<usize> = (0..n).filter(|&i| m[i]).collect();
            let good = cells
                .iter()
                .filter(|&&i| {
                    land(i)
                        && t.class.data[i] != class::SCOGLIERA
                        && !poi_mask[i]
                        && !square_mask[i]
                        && t.buildable.data[i] as f64 / 255.0 >= p.min_buildable
                })
                .count();
            if cells.len() >= 16 && good as f64 >= cells.len() as f64 * 0.9 {
                for &i in &cells {
                    square_mask[i] = true;
                }
                pois.push(PoiIn {
                    id,
                    kind: "piazza".into(),
                    polygon: corners
                        .iter()
                        .map(|q| {
                            [
                                round2(q[0] + t.origin[0] as f64),
                                round2(q[1] + t.origin[1] as f64),
                            ]
                        })
                        .collect(),
                });
                break;
            }
        }
    }

    // --- Quartieri: regioni di fatica dei nuclei ---
    let sources: Vec<usize> = nuclei.iter().map(|(_, c)| *c).collect();
    let (d_near, lab) = cost_distance(w, h, &sources, (r_city * 1.6) as f32, step);
    let dc = p.density.center.clamp(0.0, 1.0);
    let de = p.density.edge.clamp(0.0, dc);
    let gamma = p.density.gamma.max(0.1);
    let mut density = Raster::new(w, h, 0u8);
    let mut district = Raster::new(w, h, 255u8);
    let mut footprint_area = 0;
    let mut area = vec![0usize; nuclei.len()];
    let mut dsum = vec![0.0f64; nuclei.len()];
    for i in 0..n {
        if !in_city(i) || lab[i] == NONE {
            continue;
        }
        footprint_area += 1;
        let k = lab[i] as usize;
        district.data[i] = k.min(254) as u8;
        area[k] += 1;
        let r0 = d_main[i] as f64 / r_city;
        let mut d = de + (dc - de) * pow(1.0 - r0, gamma);
        if k != main_k {
            let rk = d_near[i] as f64 / (r_city * p.nucleus_radius.max(0.05));
            let bump = nuclei[k].0.weight * dc * pow(1.0 - rk.min(1.0), gamma);
            d = d.max(bump);
        }
        let b = t.buildable.data[i] as f64 / 255.0;
        d *= if b < p.min_buildable {
            0.0
        } else {
            0.35 + 0.65 * b
        };
        if poi_mask[i] || square_mask[i] {
            d = 0.0;
        }
        let v = (d.clamp(0.0, 1.0) * 255.0).round() as u8;
        density.data[i] = v;
        dsum[k] += v as f64 / 255.0;
    }

    let districts: Vec<District> = nuclei
        .iter()
        .enumerate()
        .map(|(k, (nu, _))| {
            let din = cfg
                .districts
                .iter()
                .find(|d| d.nucleus.as_deref() == Some(&nu.id) || d.id == nu.id);
            let id = din.map(|d| d.id.clone()).unwrap_or_else(|| nu.id.clone());
            let ov = overrides.get(&format!("district:{id}"));
            let dseed = ov
                .and_then(|o| o.get("seed"))
                .and_then(|s| s.as_u64())
                .or(din.and_then(|d| d.seed))
                .unwrap_or_else(|| derive_seed(seed, &["district", &id]));
            let form = ov
                .and_then(|o| o.get("form"))
                .and_then(|s| s.as_str())
                .map(|s| s.to_string())
                .or(din.and_then(|d| d.form.clone()))
                .unwrap_or_else(|| p.form.clone());
            District {
                kind: din
                    .and_then(|d| d.kind.clone())
                    .unwrap_or_else(|| nu.kind.clone()),
                nucleus: nu.id.clone(),
                form,
                seed: format!("{dseed:016x}"),
                area: area[k],
                mean_density: if area[k] > 0 {
                    round2(dsum[k] / area[k] as f64)
                } else {
                    0.0
                },
                id,
            }
        })
        .collect();

    // --- Porte ---
    let mut gates: Vec<Gate> = Vec::new();
    for g in &cfg.gates {
        if let Some(i) = t.idx_abs(g.pos[0], g.pos[1]) {
            gates.push(Gate {
                id: g.id.clone(),
                pos: [round2(g.pos[0]), round2(g.pos[1])],
                y: t.ground_y(i),
                auto: false,
            });
        }
    }
    if cfg.gates.is_empty() && p.gates_count > 0 {
        let theta0 = rng.range_f64(0.0, std::f64::consts::TAU);
        let (mx, mz) = ((main_cell % w) as f64 + 0.5, (main_cell / w) as f64 + 0.5);
        let mut cells: Vec<usize> = Vec::new();
        for k in 0..p.gates_count {
            let a = theta0 + std::f64::consts::TAU * k as f64 / p.gates_count as f64;
            let (ca, sa) = (libm::cos(a), libm::sin(a));
            let mut last = None;
            let mut beyond_sea = false;
            let mut s = 0.0;
            while s < r_city * 2.0 {
                let (x, z) = (mx + ca * s, mz + sa * s);
                if x < 0.0 || z < 0.0 || x >= w as f64 || z >= h as f64 {
                    break;
                }
                let i = z as usize * w + x as usize;
                if in_city(i) {
                    last = Some(i);
                    beyond_sea = false;
                } else if t.water_kind.data[i] == water::MARE && last.is_some() {
                    beyond_sea = true;
                }
                s += 1.0;
            }
            let Some(c) = last else { continue };
            if beyond_sea {
                continue; // costa: niente porta verso il mare
            }
            let snapped = best_near(c, 12.0, &|i| {
                in_city(i).then(|| bsmooth(i) - edist(i, c) * 0.01)
            })
            .unwrap_or(c);
            if cells.iter().all(|&o| edist(o, snapped) > r_city * 0.3) {
                cells.push(snapped);
            }
        }
        for (k, c) in cells.into_iter().enumerate() {
            gates.push(Gate {
                id: format!("porta_{}", k + 1),
                pos: t.abs_of(c),
                y: t.ground_y(c),
                auto: true,
            });
        }
    }

    UrbanResult {
        center: t.abs_of(main_cell),
        radius: r_city,
        nuclei: nuclei.into_iter().map(|(nu, _)| nu).collect(),
        districts,
        gates,
        pois,
        density,
        district,
        footprint_area,
    }
}
