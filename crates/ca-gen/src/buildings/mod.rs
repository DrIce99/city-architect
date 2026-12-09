//! Fase 4: un edificio per lotto.
//!
//! Per ogni lotto: l'impronta segue la forma del lotto, meno le distanze da strada e confini
//! (che dipendono dalla densità); il fronte è limitato a `max_width` con un taglio
//! perpendicolare alla strada e si tolgono punte e strisce più strette di `min_side`.
//! Poi numero di piani, uso (casa, bottega, locanda, fattoria) in base a quartiere e strada,
//! e da lì letti e postazioni di lavoro per piano.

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
    /// Rettangolo che contiene l'impronta [x0, z0, x1, z1], estremi compresi, coordinate assolute.
    pub footprint: [i32; 4],
    pub width: u32,
    pub depth: u32,
    /// Blocchi coperti dall'impronta.
    pub area: u32,
    /// Impronta vera, segue la forma del lotto: righe [z, x0, x1].
    pub rows: Vec<Row>,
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

/// Apertura morfologica con un quadrato k×k: restano solo le celle che stanno in almeno un
/// quadrato k×k tutto dentro `ok`. Toglie punte e strisce più strette di k, conserva il
/// contorno del lotto dove è abbastanza largo.
fn open_square(w: usize, h: usize, ok: &[bool], k: usize) -> Vec<bool> {
    let mut out = vec![false; w * h];
    if k == 0 || w < k || h < k {
        return out;
    }
    let sw = w + 1;
    let mut s = vec![0u32; sw * (h + 1)];
    for z in 0..h {
        for x in 0..w {
            s[(z + 1) * sw + x + 1] =
                u32::from(ok[z * w + x]) + s[z * sw + x + 1] + s[(z + 1) * sw + x] - s[z * sw + x];
        }
    }
    let full = (k * k) as u32;
    // differenze 2D per segnare l'unione dei quadrati validi
    let mut d = vec![0i32; sw * (h + 1)];
    for z in 0..=h - k {
        for x in 0..=w - k {
            let sum =
                s[(z + k) * sw + x + k] + s[z * sw + x] - s[z * sw + x + k] - s[(z + k) * sw + x];
            if sum == full {
                d[z * sw + x] += 1;
                d[z * sw + x + k] -= 1;
                d[(z + k) * sw + x] -= 1;
                d[(z + k) * sw + x + k] += 1;
            }
        }
    }
    for z in 0..h {
        let mut run = 0i32;
        for x in 0..w {
            run += d[z * sw + x];
            if z > 0 {
                // somma verticale cumulata nella riga sopra
                d[z * sw + x] = run + d[(z - 1) * sw + x];
            } else {
                d[z * sw + x] = run;
            }
            out[z * w + x] = d[z * sw + x] > 0;
        }
    }
    out
}

/// Componente 4-connessa più grande (a parità, la prima in ordine di scansione).
fn largest_component(w: usize, h: usize, mask: &[bool]) -> Vec<bool> {
    let (_, comps) = crate::grid::components(w, h, mask);
    let mut out = vec![false; w * h];
    if let Some(best) = comps
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.len().cmp(&b.1.len()).then(b.0.cmp(&a.0)))
        .map(|c| c.1)
    {
        for &c in best {
            out[c as usize] = true;
        }
    }
    out
}

/// Profondità di ogni cella della maschera: 1 sul bordo (un vicino su 8 fuori), poi +1 a
/// ogni anello verso l'interno. 0 fuori maschera.
pub fn cheb_depth(w: usize, h: usize, mask: &[bool]) -> Vec<u32> {
    let mut d = vec![0u32; w * h];
    let inm = |x: i32, z: i32| {
        x >= 0
            && z >= 0
            && (x as usize) < w
            && (z as usize) < h
            && mask[z as usize * w + x as usize]
    };
    let mut front: Vec<usize> = Vec::new();
    for c in (0..w * h).filter(|&c| mask[c]) {
        let (x, z) = ((c % w) as i32, (c / w) as i32);
        let edge = (-1..=1).any(|dz| (-1..=1).any(|dx| !inm(x + dx, z + dz)));
        if edge {
            d[c] = 1;
            front.push(c);
        }
    }
    let mut k = 1;
    while !front.is_empty() {
        k += 1;
        let mut next = Vec::new();
        for &c in &front {
            let (x, z) = ((c % w) as i32, (c / w) as i32);
            for dz in -1..=1 {
                for dx in -1..=1 {
                    if inm(x + dx, z + dz) {
                        let n = (z + dz) as usize * w + (x + dx) as usize;
                        if d[n] == 0 {
                            d[n] = k;
                            next.push(n);
                        }
                    }
                }
            }
        }
        next.sort_unstable();
        front = next;
    }
    d
}

/// Righe dell'impronta: [z, x0, x1] in coordinate assolute, estremi compresi.
pub type Row = [i32; 3];

impl Building {
    /// Celle dell'impronta (x, z), assolute.
    pub fn cells(&self) -> Vec<(i32, i32)> {
        self.rows
            .iter()
            .flat_map(|r| (r[1]..=r[2]).map(move |x| (x, r[0])))
            .collect()
    }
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
        /// celle dell'impronta (indici globali), in ordine di scansione
        cells: Vec<usize>,
        /// rettangolo contenitore [x0, z0, x1, z1]
        rect: [usize; 4],
        /// cella della porta e direzione verso la strada
        door: usize,
        facing: (i32, i32),
        /// profondità interna massima (distanza di Chebyshev dal bordo)
        thick: u32,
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
        // asse del fronte: perpendicolare alla direzione verso la strada
        let (tx, tz) = (-lot.facing[1], lot.facing[0]);
        let mw = p.max_width.max(p.min_side as f64);
        let k = p.min_side.max(1);
        // impronta: il lotto meno gli arretramenti, con la sua forma; fronte limitato a
        // max_width con un taglio perpendicolare alla strada; via punte e strisce sottili
        let fit = |side: f64, front: f64| -> Option<Vec<bool>> {
            let mut ok: Vec<bool> = (0..lw * lh)
                .map(|c| {
                    let gi = (bz0 + c / lw) * w + bx0 + c % lw;
                    inside[c]
                        && d_side[c] as f64 > side
                        && d_road[gi] as f64 > front
                        && (d_road[gi] as f64) <= front + maxd + 0.5
                })
                .collect();
            let proj = |c: usize| (c % lw) as f64 * tx + (c / lw) as f64 * tz;
            let (mut lo, mut hi) = (f64::MAX, f64::MIN);
            for c in (0..lw * lh).filter(|&c| ok[c]) {
                lo = lo.min(proj(c));
                hi = hi.max(proj(c));
            }
            if hi - lo + 1.0 > mw {
                let mid = (lo + hi) / 2.0;
                for c in 0..lw * lh {
                    if ok[c] && (proj(c) - mid).abs() > mw / 2.0 {
                        ok[c] = false;
                    }
                }
            }
            let m = largest_component(lw, lh, &open_square(lw, lh, &ok, k));
            (m.iter().filter(|&&b| b).count() >= k * k).then_some(m)
        };
        let Some(mask) = fit(side, front).or_else(|| fit(0.0, front.min(1.0))) else {
            stats.empty_lots += 1;
            continue;
        };
        let at = |lx: i32, lz: i32| -> bool {
            lx >= 0
                && lz >= 0
                && (lx as usize) < lw
                && (lz as usize) < lh
                && mask[lz as usize * lw + lx as usize]
        };
        const DIRS: [(i32, i32); 4] = [(0, -1), (0, 1), (1, 0), (-1, 0)];
        // porta: cella di bordo che dà sulla strada, la più vicina alla strada e al centro del fronte
        let pref = if lot.facing[0].abs() >= lot.facing[1].abs() {
            (lot.facing[0].signum() as i32, 0)
        } else {
            (0, lot.facing[1].signum() as i32)
        };
        let fcen = {
            let v: Vec<f64> = (0..lw * lh)
                .filter(|&c| mask[c])
                .map(|c| (c % lw) as f64 * tx + (c / lw) as f64 * tz)
                .collect();
            v.iter().sum::<f64>() / v.len() as f64
        };
        let mut best: Option<(f64, usize, (i32, i32))> = None;
        for c in (0..lw * lh).filter(|&c| mask[c]) {
            let (lx, lz) = ((c % lw) as i32, (c / lw) as i32);
            let outs = DIRS.iter().filter(|d| !at(lx + d.0, lz + d.1)).count();
            if outs != 1 {
                continue; // niente porte negli angoli
            }
            for &(dx, dz) in &DIRS {
                if at(lx + dx, lz + dz) {
                    continue;
                }
                // dietro la porta una cella interna (non di muro)
                let (ix, iz) = (lx - dx, lz - dz);
                if !(-1..=1).all(|a| (-1..=1).all(|b| at(ix + a, iz + b))) {
                    continue;
                }
                let (gx, gz) = (bx0 as i32 + lx + dx, bz0 as i32 + lz + dz);
                if gx < 0 || gz < 0 || gx >= w as i32 || gz >= h as i32 {
                    continue;
                }
                let gi = gz as usize * w + gx as usize;
                let off = ((lx as f64 * tx + lz as f64 * tz) - fcen).abs();
                let score =
                    d_road[gi] as f64 * 4.0 + off + if (dx, dz) == pref { 0.0 } else { 6.0 };
                if best.is_none_or(|b| score < b.0) {
                    best = Some((score, c, (dx, dz)));
                }
            }
        }
        let Some((_, dc, facing)) = best else {
            stats.empty_lots += 1;
            continue;
        };
        // profondità interna (Chebyshev) per i piani
        let thick = cheb_depth(lw, lh, &mask).into_iter().max().unwrap_or(0);
        let cells: Vec<usize> = (0..lw * lh)
            .filter(|&c| mask[c])
            .map(|c| (bz0 + c / lw) * w + bx0 + c % lw)
            .collect();
        let (mut r0, mut r1, mut r2, mut r3) = (usize::MAX, usize::MAX, 0, 0);
        for &c in &cells {
            r0 = r0.min(c % w);
            r2 = r2.max(c % w);
            r1 = r1.min(c / w);
            r3 = r3.max(c / w);
        }
        let jit = hash2_f64(bseed, lot.anchor[0] as i64, lot.anchor[1] as i64);
        drafts.push(Draft {
            lot: li,
            cells,
            rect: [r0, r1, r2, r3],
            door: (bz0 + dc / lw) * w + bx0 + dc % lw,
            facing,
            thick,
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
            let size = d.cells.len() as f64 / 100.0;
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
        let area = d.cells.len() as u32;
        let use_ = uses[k];
        let mut floors = lerp(p.floors.edge, p.floors.center, d.dens) + (d.jit - 0.5);
        // corpo stretto (meno di 7 blocchi nel punto più largo): al massimo due piani
        if d.thick < 4 {
            floors = floors.min(2.0);
        }
        if use_ == "fattoria" {
            floors = floors.min(2.0);
        }
        let floors = (floors.round() as u32).clamp(1, p.max_floors.max(1));
        let (fx, fz) = d.facing;
        let door = [d.door % w, d.door / w];
        // quota: quella della strada davanti alla porta se il terreno lo consente,
        // altrimenti la mediana del suolo sotto l'impronta
        let mut ys: Vec<i32> = d.cells.iter().map(|&c| t.ground_y(c)).collect();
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
        // pavimento interno: celle non sul muro (tutti e 4 i vicini nell'impronta)
        let has = |c: usize| d.cells.binary_search(&c).is_ok();
        let interior = d
            .cells
            .iter()
            .filter(|&&c| {
                c % w > 0
                    && c % w + 1 < w
                    && has(c - 1)
                    && has(c + 1)
                    && c >= w
                    && has(c - w)
                    && has(c + w)
            })
            .count()
            .max(1) as f64;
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
                    (1 + (lot.area.saturating_sub(area as usize) as f64 / p.field_area) as u32)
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
        let (ox, oz) = (t.origin[0], t.origin[1]);
        let mut rows: Vec<Row> = Vec::new();
        for &c in &d.cells {
            raster.data[c] = (out.len() + 1).min(65535) as u16;
            let (x, z) = ((c % w) as i32 + ox, (c / w) as i32 + oz);
            match rows.last_mut() {
                Some(rw) if rw[0] == z && rw[2] + 1 == x => rw[2] = x,
                _ => rows.push([z, x, x]),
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
        stats.floor_area += (area * floors) as u64;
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
            area,
            rows,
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
