//! Fase 4: un edificio per lotto, per ora un parallelepipedo allineato agli assi.
//!
//! Per ogni lotto: impronta rettangolare dentro il lotto con distanze da strada e confini che
//! dipendono dalla densità, numero di piani, uso (casa, bottega, locanda, fattoria) in base a
//! quartiere e strada, e da lì letti e postazioni di lavoro per piano.
//! Le forme irregolari arriveranno dopo: qui contano i dati.

use crate::ctx::TerrainCtx;
use crate::grid::distance;
use crate::lots::{kind, CenterEdge, Lot};
use crate::urban::District;
use ca_core::rng::{derive_seed, hash2_f64};
use ca_core::Raster;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const USES: [&str; 4] = ["casa", "bottega", "locanda", "fattoria"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BuildingsParams {
    /// Distanza dalla strada, in blocchi (al centro e in periferia).
    pub front: CenterEdge,
    /// Distanza dai confini laterali e posteriori del lotto.
    pub side: CenterEdge,
    /// Profondità massima del corpo di fabbrica.
    pub max_depth: CenterEdge,
    /// Lato massimo sul fronte; oltre si accorcia restando centrato sul lotto.
    pub max_width: f64,
    /// Lato minimo dell'impronta: sotto, il lotto resta libero (orto, cortile).
    pub min_side: usize,
    /// Piani al centro e in periferia (si arrotonda con una piccola variazione).
    pub floors: CenterEdge,
    pub max_floors: u32,
    /// Altezza di un piano in blocchi (pavimento compreso).
    pub floor_height: u32,
    /// Probabilità di bottega per tipo di fronte (piazza, arteria, ...).
    pub shop_by_front: BTreeMap<String, f64>,
    /// Probabilità in più per tipo di quartiere.
    pub shop_by_district: BTreeMap<String, f64>,
    /// Una locanda ogni quanti edifici (almeno una per città).
    pub inn_every: usize,
    /// Fattorie: densità massima e area minima del lotto.
    pub farm_max_density: f64,
    pub farm_min_lot_area: usize,
    /// Blocchi di pavimento interno per letto (abitazione) e per letto della locanda.
    pub bed_area: f64,
    pub guest_bed_area: f64,
    /// Blocchi di pavimento per postazione di lavoro (bottega) e per la taverna.
    pub work_area: f64,
    pub tavern_area: f64,
    /// Blocchi di campo per postazione di lavoro in una fattoria.
    pub field_area: f64,
}

fn ce(center: f64, edge: f64) -> CenterEdge {
    CenterEdge { center, edge }
}

impl Default for BuildingsParams {
    fn default() -> Self {
        BuildingsParams {
            front: ce(0.0, 3.0),
            side: ce(0.0, 2.0),
            max_depth: ce(12.0, 10.0),
            max_width: 20.0,
            min_side: 5,
            floors: ce(3.6, 1.2),
            max_floors: 5,
            floor_height: 4,
            shop_by_front: BTreeMap::from([
                ("piazza".to_string(), 0.85),
                ("arteria".to_string(), 0.45),
                ("secondaria".to_string(), 0.2),
                ("vicolo".to_string(), 0.05),
                ("ronda".to_string(), 0.05),
            ]),
            shop_by_district: BTreeMap::from([
                ("commerciale".to_string(), 0.3),
                ("artigiano".to_string(), 0.2),
                ("porto".to_string(), 0.1),
            ]),
            inn_every: 60,
            farm_max_density: 0.2,
            farm_min_lot_area: 300,
            bed_area: 14.0,
            guest_bed_area: 8.0,
            work_area: 12.0,
            tavern_area: 30.0,
            field_area: 150.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct BuildingsConfig {
    pub params: BuildingsParams,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Floor {
    pub level: u32,
    /// "abitazione" | "bottega" | "taverna" | "camere" | "fienile"
    pub r#use: String,
    pub beds: u32,
    pub guest_beds: u32,
    pub workplaces: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Building {
    pub id: String,
    pub lot: String,
    pub district: Option<String>,
    /// "casa" | "bottega" | "locanda" | "fattoria"
    pub r#use: String,
    /// Impronta [x0, z0, x1, z1], estremi compresi, coordinate assolute.
    pub footprint: [i32; 4],
    pub width: u32,
    pub depth: u32,
    /// Lato della facciata: "nord" | "sud" | "est" | "ovest"
    pub facing: String,
    /// Cella della porta, sul bordo dell'impronta dal lato della strada [x, z].
    pub door: [i32; 2],
    /// Quota del pavimento del piano terra (y assoluta).
    pub base_y: i32,
    pub floors: u32,
    pub height: u32,
    pub beds: u32,
    pub guest_beds: u32,
    pub workplaces: u32,
    pub floor_list: Vec<Floor>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct BuildingsStats {
    pub buildings: usize,
    pub empty_lots: usize,
    pub by_use: BTreeMap<String, usize>,
    pub beds: u32,
    pub guest_beds: u32,
    pub workplaces: u32,
    pub floor_area: u64,
}

pub struct BuildingsInput<'a> {
    pub lots: &'a [Lot],
    pub districts: &'a [District],
    pub density: &'a Raster<u8>,
    pub district: &'a Raster<u8>,
    /// raster del passo lots
    pub lot: &'a Raster<u16>,
    pub kind: &'a Raster<u8>,
    /// porte della città e delle mura, [x, z] assolute (per le locande)
    pub gates: &'a [[f64; 2]],
}

pub struct BuildingsResult {
    pub buildings: Vec<Building>,
    pub stats: BuildingsStats,
    /// indice dell'edificio + 1, 0 = nessuno
    pub building: Raster<u16>,
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Rettangolo più grande fatto di celle `ok` (istogrammi per riga). Restituisce
/// (x0, z0, x1, z1) estremi compresi, in coordinate locali.
fn largest_rect(w: usize, h: usize, ok: &[bool]) -> Option<(usize, usize, usize, usize)> {
    let mut hist = vec![0usize; w];
    let mut best: Option<(usize, (usize, usize, usize, usize))> = None;
    for z in 0..h {
        for x in 0..w {
            hist[x] = if ok[z * w + x] { hist[x] + 1 } else { 0 };
        }
        let mut stack: Vec<usize> = Vec::new();
        for x in 0..=w {
            let cur = if x < w { hist[x] } else { 0 };
            while let Some(&top) = stack.last() {
                if hist[top] <= cur {
                    break;
                }
                stack.pop();
                let height = hist[top];
                let left = stack.last().map_or(0, |&l| l + 1);
                let area = height * (x - left);
                if area > 0 && best.is_none_or(|b| area > b.0) {
                    best = Some((area, (left, z + 1 - height, x - 1, z)));
                }
            }
            if x < w {
                stack.push(x);
            }
        }
    }
    best.map(|b| b.1)
}

pub fn generate(
    t: &TerrainCtx,
    u: &BuildingsInput,
    cfg: &BuildingsConfig,
    seed: u64,
) -> BuildingsResult {
    let p = &cfg.params;
    let (w, h) = (t.w, t.h);
    let n = w * h;
    let is_front = |k: u8| k == kind::STRADA || k == kind::PIAZZA;
    let road: Vec<bool> = u.kind.data.iter().map(|&k| is_front(k)).collect();
    let (d_road, _) = distance(w, h, &road, None);
    let mut out = Vec::new();
    let mut raster = Raster::new(w, h, 0u16);
    let mut stats = BuildingsStats::default();
    let bseed = derive_seed(seed, &["buildings"]);

    // celle per lotto, in ordine di scansione
    let mut cells: Vec<Vec<usize>> = vec![Vec::new(); u.lots.len()];
    for i in 0..n {
        let v = u.lot.data[i] as usize;
        if v > 0 && v <= u.lots.len() {
            cells[v - 1].push(i);
        }
    }
    struct Draft {
        lot: usize,
        rect: [usize; 4],
        facing: (i32, i32),
        dens: f64,
        jit: f64,
    }
    let mut drafts: Vec<Draft> = Vec::new();
    for (li, lot) in u.lots.iter().enumerate() {
        let g = &cells[li];
        if g.is_empty() {
            stats.empty_lots += 1;
            continue;
        }
        let dens = lot.density.clamp(0.0, 1.0);
        let front = lerp(p.front.edge, p.front.center, dens).max(0.0);
        let side = lerp(p.side.edge, p.side.center, dens).max(0.0);
        let maxd = lerp(p.max_depth.edge, p.max_depth.center, dens).max(p.min_side as f64);
        // finestra locale con un bordo di una cella
        let (mut x0, mut z0, mut x1, mut z1) = (usize::MAX, usize::MAX, 0, 0);
        for &c in g {
            x0 = x0.min(c % w);
            x1 = x1.max(c % w);
            z0 = z0.min(c / w);
            z1 = z1.max(c / w);
        }
        let (bx0, bz0) = (x0.saturating_sub(1), z0.saturating_sub(1));
        let (bx1, bz1) = ((x1 + 1).min(w - 1), (z1 + 1).min(h - 1));
        let (lw, lh) = (bx1 - bx0 + 1, bz1 - bz0 + 1);
        let mut inside = vec![false; lw * lh];
        let mut src = vec![false; lw * lh];
        for lz in 0..lh {
            for lx in 0..lw {
                let gi = (bz0 + lz) * w + bx0 + lx;
                let me = u.lot.data[gi] as usize == li + 1;
                inside[lz * lw + lx] = me;
                // confini: tutto ciò che non è il lotto né la strada
                src[lz * lw + lx] = !me && !road[gi];
            }
        }
        let (d_side, _) = distance(lw, lh, &src, None);
        let fit = |side: f64, front: f64| {
            let ok: Vec<bool> = (0..lw * lh)
                .map(|k| {
                    let gi = (bz0 + k / lw) * w + bx0 + k % lw;
                    inside[k]
                        && d_side[k] as f64 > side
                        && d_road[gi] as f64 > front
                        && (d_road[gi] as f64) <= front + maxd + 0.5
                })
                .collect();
            largest_rect(lw, lh, &ok)
        };
        let rect = fit(side, front)
            .filter(|r| r.2 + 1 - r.0 >= p.min_side && r.3 + 1 - r.1 >= p.min_side)
            .or_else(|| {
                fit(0.0, front.min(1.0))
                    .filter(|r| r.2 + 1 - r.0 >= p.min_side && r.3 + 1 - r.1 >= p.min_side)
            });
        let Some((rx0, rz0, rx1, rz1)) = rect else {
            stats.empty_lots += 1;
            continue;
        };
        let mut r = [bx0 + rx0, bz0 + rz0, bx0 + rx1, bz0 + rz1];
        // facciata verso la strada: asse dominante della direzione del lotto
        let facing = if lot.facing[0].abs() >= lot.facing[1].abs() {
            (lot.facing[0].signum() as i32, 0)
        } else {
            (0, lot.facing[1].signum() as i32)
        };
        // fronte troppo lungo: si accorcia restando centrato
        let mw = p.max_width.max(p.min_side as f64) as usize;
        if facing.0 == 0 && r[2] + 1 - r[0] > mw {
            let c = (r[0] + r[2]) / 2;
            r[0] = c - mw / 2;
            r[2] = r[0] + mw - 1;
        } else if facing.1 == 0 && r[3] + 1 - r[1] > mw {
            let c = (r[1] + r[3]) / 2;
            r[1] = c - mw / 2;
            r[3] = r[1] + mw - 1;
        }
        let jit = hash2_f64(bseed, lot.anchor[0] as i64, lot.anchor[1] as i64);
        drafts.push(Draft {
            lot: li,
            rect: r,
            facing,
            dens,
            jit,
        });
    }

    // usi
    let dist_kind = |lot: &Lot| -> String {
        lot.district
            .as_ref()
            .and_then(|id| u.districts.iter().find(|d| &d.id == id))
            .map(|d| d.kind.clone())
            .unwrap_or_default()
    };
    let mut uses: Vec<&str> = drafts
        .iter()
        .map(|d| {
            let lot = &u.lots[d.lot];
            if d.dens <= p.farm_max_density && lot.area >= p.farm_min_lot_area {
                return "fattoria";
            }
            let pr = p.shop_by_front.get(&lot.road_level).copied().unwrap_or(0.0)
                + p.shop_by_district
                    .get(&dist_kind(lot))
                    .copied()
                    .unwrap_or(0.0);
            // seconda estrazione indipendente dalla variazione dei piani
            let roll = hash2_f64(bseed ^ 0x5b09, lot.anchor[0] as i64, lot.anchor[1] as i64);
            if roll < pr {
                "bottega"
            } else {
                "casa"
            }
        })
        .collect();
    // locande: sulle strade principali, vicino a porte e piazze, le più grandi
    let n_inn = (drafts.len() / p.inn_every.max(1)).max(usize::from(!drafts.is_empty()));
    let mut cand: Vec<(f64, usize)> = drafts
        .iter()
        .enumerate()
        .filter(|(k, _)| uses[*k] != "fattoria")
        .map(|(k, d)| {
            let lot = &u.lots[d.lot];
            let front = match lot.road_level.as_str() {
                "piazza" => 3.0,
                "arteria" => 2.0,
                "secondaria" => 0.5,
                _ => 0.0,
            };
            let gate = u
                .gates
                .iter()
                .map(|g| {
                    ((g[0] - lot.centroid[0]).powi(2) + (g[1] - lot.centroid[1]).powi(2)).sqrt()
                })
                .fold(f64::MAX, f64::min);
            let near = if gate.is_finite() {
                2.0 * (1.0 - (gate / 120.0).min(1.0))
            } else {
                0.0
            };
            let size = ((d.rect[2] - d.rect[0] + 1) * (d.rect[3] - d.rect[1] + 1)) as f64 / 100.0;
            (front + near + size.min(2.0) + 0.3 * d.jit, k)
        })
        .collect();
    cand.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap().then(a.1.cmp(&b.1)));
    // non due locande vicine
    let mut inns: Vec<usize> = Vec::new();
    for &(_, k) in &cand {
        if inns.len() >= n_inn {
            break;
        }
        let c = u.lots[drafts[k].lot].centroid;
        let far = inns.iter().all(|&o| {
            let q = u.lots[drafts[o].lot].centroid;
            (c[0] - q[0]).powi(2) + (c[1] - q[1]).powi(2) > 60.0f64.powi(2)
        });
        if far {
            inns.push(k);
        }
    }
    for k in inns {
        uses[k] = "locanda";
    }

    for (k, d) in drafts.iter().enumerate() {
        let lot = &u.lots[d.lot];
        let r = d.rect;
        let (bw, bd) = ((r[2] - r[0] + 1) as u32, (r[3] - r[1] + 1) as u32);
        let use_ = uses[k];
        let mut floors = lerp(p.floors.edge, p.floors.center, d.dens) + (d.jit - 0.5);
        if bw.min(bd) < 7 {
            floors = floors.min(2.0);
        }
        if use_ == "fattoria" {
            floors = floors.min(2.0);
        }
        let floors = (floors.round() as u32).clamp(1, p.max_floors.max(1));
        // porta: al centro del lato sulla strada
        let (fx, fz) = d.facing;
        let door = if fx != 0 {
            let x = if fx > 0 { r[2] } else { r[0] };
            [x, (r[1] + r[3]) / 2]
        } else {
            let z = if fz > 0 { r[3] } else { r[1] };
            [(r[0] + r[2]) / 2, z]
        };
        // quota: quella della strada davanti alla porta se il terreno lo consente,
        // altrimenti la mediana del suolo sotto l'impronta
        let mut ys: Vec<i32> = Vec::new();
        for z in r[1]..=r[3] {
            for x in r[0]..=r[2] {
                ys.push(t.ground_y(z * w + x));
            }
        }
        ys.sort_unstable();
        let median = ys[ys.len() / 2];
        let ox = (door[0] as i32 + fx).clamp(0, w as i32 - 1) as usize;
        let oz = (door[1] as i32 + fz).clamp(0, h as i32 - 1) as usize;
        let road_y = t.ground_s[oz * w + ox].round() as i32;
        let base_y = if (road_y - median).abs() <= 2 {
            road_y
        } else {
            median
        };

        // letti e postazioni per piano
        let interior = (bw.saturating_sub(2) * bd.saturating_sub(2)).max(1) as f64;
        let mut fl = Vec::new();
        for level in 0..floors {
            let (u_, beds, guest, work) = match (use_, level) {
                ("casa", _) => ("abitazione", (interior / p.bed_area) as u32, 0, 0),
                ("bottega", 0) => (
                    "bottega",
                    if floors == 1 { 1 } else { 0 },
                    0,
                    ((interior / p.work_area) as u32).clamp(1, 6),
                ),
                ("bottega", _) => ("abitazione", (interior / p.bed_area) as u32, 0, 0),
                ("locanda", 0) => (
                    "taverna",
                    1,
                    if floors == 1 { 2 } else { 0 },
                    2 + (interior / p.tavern_area) as u32,
                ),
                ("locanda", _) => ("camere", 0, (interior / p.guest_bed_area) as u32, 0),
                ("fattoria", 0) => (
                    "abitazione",
                    (interior / p.bed_area) as u32,
                    0,
                    (1 + (lot.area.saturating_sub((bw * bd) as usize) as f64 / p.field_area)
                        as u32)
                        .min(6),
                ),
                (_, _) => ("fienile", 0, 0, 0),
            };
            fl.push(Floor {
                level,
                r#use: u_.into(),
                beds,
                guest_beds: guest,
                workplaces: work,
            });
        }
        // almeno un letto in ogni casa
        let beds: u32 = fl.iter().map(|f| f.beds).sum();
        if beds == 0 && use_ != "locanda" {
            let f = fl
                .iter_mut()
                .rev()
                .find(|f| f.r#use == "abitazione")
                .or(None);
            match f {
                Some(f) => f.beds = 1,
                None => fl[0].beds = 1,
            }
        }
        let beds: u32 = fl.iter().map(|f| f.beds).sum();
        let guest: u32 = fl.iter().map(|f| f.guest_beds).sum();
        let work: u32 = fl.iter().map(|f| f.workplaces).sum();
        let id = format!("ed{}", out.len() + 1);
        for z in r[1]..=r[3] {
            for x in r[0]..=r[2] {
                raster.data[z * w + x] = (out.len() + 1).min(65535) as u16;
            }
        }
        let side = match (fx, fz) {
            (1, _) => "est",
            (-1, _) => "ovest",
            (_, 1) => "sud",
            _ => "nord",
        };
        *stats.by_use.entry(use_.to_string()).or_default() += 1;
        stats.beds += beds;
        stats.guest_beds += guest;
        stats.workplaces += work;
        stats.floor_area += (bw * bd * floors) as u64;
        let (ox, oz) = (t.origin[0], t.origin[1]);
        out.push(Building {
            id,
            lot: lot.id.clone(),
            district: lot.district.clone(),
            r#use: use_.into(),
            footprint: [
                r[0] as i32 + ox,
                r[1] as i32 + oz,
                r[2] as i32 + ox,
                r[3] as i32 + oz,
            ],
            width: bw,
            depth: bd,
            facing: side.into(),
            door: [door[0] as i32 + ox, door[1] as i32 + oz],
            base_y,
            floors,
            height: floors * p.floor_height,
            beds,
            guest_beds: guest,
            workplaces: work,
            floor_list: fl,
        });
    }
    stats.buildings = out.len();
    BuildingsResult {
        buildings: out,
        stats,
        building: raster,
    }
}
