//! Fase 3: isolati e lotti.
//!
//! 1. Le strade si disegnano sulla griglia con la loro larghezza.
//! 2. Isolati = zone edificabili della città separate dalle strade.
//! 3. In ogni isolato, la fascia profonda `depth` lungo le strade si divide in lotti larghi
//!    circa `frontage` sul fronte strada; il resto è cortile interno.
//!    Fronte e profondità dipendono dalla densità (lotti stretti al centro, larghi in periferia)
//!    e dalla larghezza della strada su cui si affacciano (case più grandi sulle strade larghe).
//! 4. Piazze, mura e via di ronda occupano spazio come le strade.

use crate::ctx::TerrainCtx;
use crate::grid::{components, distance, rasterize_polygon, NONE};
use crate::roads::{RoadEdge, LEVELS};
use crate::terrain::{class, water};
use crate::urban::{District, PoiIn};
use crate::walls::cell as wall_cell;
use ca_core::output::round2;
use ca_core::rng::derive_seed;
use ca_core::{Raster, Rng};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CenterEdge {
    pub center: f64,
    pub edge: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LotsParams {
    /// Larghezza del lotto sul fronte strada, in blocchi (al centro e in periferia).
    pub frontage: CenterEdge,
    /// Profondità del lotto dalla strada.
    pub depth: CenterEdge,
    /// Lotti più piccoli (in blocchi) si fondono con un vicino.
    pub min_area: usize,
    /// Fronte minimo su strada, in blocchi.
    pub min_frontage: usize,
    /// Sotto questa densità non si fanno lotti (campagna).
    pub min_density: f64,
    /// Isolati più piccoli diventano verde.
    pub min_block_area: usize,
    /// Variazione casuale del fronte (0.2 = ±20%).
    pub jitter: f64,
    /// Quanto la larghezza della strada ingrandisce il lotto: fattore (larghezza / ref_width)^road_influence.
    /// 0 = la strada non conta.
    pub road_influence: f64,
    /// Larghezza di strada che non cambia il lotto.
    pub ref_width: f64,
    /// Larghezza "equivalente" di una piazza (per i lotti che vi si affacciano).
    pub square_width: f64,
}
impl Default for CenterEdge {
    fn default() -> Self {
        CenterEdge {
            center: 7.0,
            edge: 16.0,
        }
    }
}
impl Default for LotsParams {
    fn default() -> Self {
        LotsParams {
            frontage: CenterEdge {
                center: 7.0,
                edge: 16.0,
            },
            depth: CenterEdge {
                center: 12.0,
                edge: 24.0,
            },
            min_area: 24,
            min_frontage: 3,
            min_density: 0.05,
            min_block_area: 40,
            jitter: 0.2,
            road_influence: 0.6,
            ref_width: 4.0,
            square_width: 8.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct LotsConfig {
    pub params: LotsParams,
}

pub struct LotsInput<'a> {
    pub districts: &'a [District],
    pub pois: &'a [PoiIn],
    pub density: &'a Raster<u8>,
    pub district: &'a Raster<u8>,
    pub edges: &'a [RoadEdge],
    /// Raster del passo walls (codici in `walls::cell`), se c'è.
    pub wall: Option<&'a Raster<u8>>,
}

/// Codici di `kind`.
pub mod kind {
    pub const NESSUNO: u8 = 0;
    pub const STRADA: u8 = 1;
    pub const LOTTO: u8 = 2;
    pub const CORTILE: u8 = 3;
    pub const VERDE: u8 = 4;
    pub const MONUMENTO: u8 = 5;
    pub const PIAZZA: u8 = 6;
    pub const MURA: u8 = 7;
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Lot {
    pub id: String,
    /// Cella del fronte da cui è nato il lotto [x, z]: base dell'ID stabile nell'atlante.
    pub anchor: [i32; 2],
    pub block: String,
    pub district: Option<String>,
    pub area: usize,
    /// Blocchi di fronte su strada.
    pub frontage: usize,
    /// Livello della strada più importante su cui si affaccia.
    pub road_level: String,
    /// Direzione (unitaria) dal lotto verso la strada: dove guarda la facciata.
    pub facing: [f64; 2],
    pub centroid: [f64; 2],
    pub y_min: i32,
    pub y_max: i32,
    pub y_mean: f64,
    pub slope_mean: f64,
    pub density: f64,
    /// Contorno a blocchi, vertici agli angoli delle celle [x, z].
    pub polygon: Vec<[i32; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Block {
    pub id: String,
    /// Prima cella dell'isolato in ordine di scansione [x, z].
    pub anchor: [i32; 2],
    /// "isolato" | "verde"
    pub kind: String,
    pub district: Option<String>,
    pub area: usize,
    pub lots: usize,
    pub courtyard: usize,
    pub density: f64,
    pub polygon: Vec<[i32; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LotsStats {
    pub blocks: usize,
    pub lots: usize,
    pub lot_area: usize,
    pub courtyard_area: usize,
    pub green_area: usize,
    pub road_area: usize,
    pub square_area: usize,
    pub wall_area: usize,
}

pub struct LotsResult {
    pub blocks: Vec<Block>,
    pub lots: Vec<Lot>,
    pub stats: LotsStats,
    /// indice del lotto + 1, 0 = nessuno
    pub lot: Raster<u16>,
    /// indice dell'isolato + 1, 0 = nessuno
    pub block: Raster<u16>,
    pub kind: Raster<u8>,
}

/// Livello di strada per cella: 0 nessuna, 1 arteria, 2 secondaria, 3 vicolo.
pub fn rasterize_roads(t: &TerrainCtx, edges: &[RoadEdge]) -> Raster<u8> {
    rasterize_roads_w(t, edges).0
}

/// Come `rasterize_roads`, più la larghezza della strada più larga che copre la cella.
pub fn rasterize_roads_w(t: &TerrainCtx, edges: &[RoadEdge]) -> (Raster<u8>, Raster<u8>) {
    let (w, h) = (t.w, t.h);
    let mut r = Raster::new(w, h, 0u8);
    let mut wr = Raster::new(w, h, 0u8);
    let (ox, oz) = (t.origin[0] as f64, t.origin[1] as f64);
    for e in edges {
        let code = LEVELS.iter().position(|l| *l == e.level).unwrap_or(1) as u8 + 1;
        let half = e.width.max(1) as f64 / 2.0;
        for seg in e.polyline.windows(2) {
            let (ax, az, bx, bz) = (
                seg[0][0] - ox,
                seg[0][1] - oz,
                seg[1][0] - ox,
                seg[1][1] - oz,
            );
            let x0 = (ax.min(bx) - half - 1.0).floor().max(0.0) as usize;
            let z0 = (az.min(bz) - half - 1.0).floor().max(0.0) as usize;
            let x1 = ((ax.max(bx) + half + 1.0).ceil() as usize).min(w - 1);
            let z1 = ((az.max(bz) + half + 1.0).ceil() as usize).min(h - 1);
            let (dx, dz) = (bx - ax, bz - az);
            let l2 = (dx * dx + dz * dz).max(1e-9);
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let (px, pz) = (x as f64 + 0.5, z as f64 + 0.5);
                    let k = (((px - ax) * dx + (pz - az) * dz) / l2).clamp(0.0, 1.0);
                    let (qx, qz) = (ax + k * dx - px, az + k * dz - pz);
                    if qx * qx + qz * qz <= half * half {
                        let c = &mut r.data[z * w + x];
                        if *c == 0 || code < *c {
                            *c = code;
                        }
                        let ww = &mut wr.data[z * w + x];
                        *ww = (*ww).max(e.width.min(255) as u8);
                    }
                }
            }
        }
    }
    (r, wr)
}

/// Contorno esterno di un insieme di celle (4-connesso), vertici agli angoli delle celle,
/// coordinate relative. Vertici sui lati diritti tolti.
pub fn trace_outline(
    w: usize,
    h: usize,
    cells: &[u32],
    inside: &dyn Fn(usize) -> bool,
) -> Vec<[i32; 2]> {
    // lati di bordo orientati: interno a sinistra camminando (con z verso il basso)
    let mut out_edges: BTreeMap<(i32, i32), Vec<(i32, i32)>> = BTreeMap::new();
    let h_ok = |x: i32, z: i32| x >= 0 && z >= 0 && (x as usize) < w && (z as usize) < h;
    for &c in cells {
        let (x, z) = ((c as usize % w) as i32, (c as usize / w) as i32);
        let nb = |dx: i32, dz: i32| {
            let (nx, nz) = (x + dx, z + dz);
            h_ok(nx, nz) && inside(nz as usize * w + nx as usize)
        };
        if !nb(0, -1) {
            out_edges.entry((x + 1, z)).or_default().push((x, z)); // lato nord, verso ovest
        }
        if !nb(-1, 0) {
            out_edges.entry((x, z)).or_default().push((x, z + 1)); // lato ovest, verso sud
        }
        if !nb(0, 1) {
            out_edges
                .entry((x, z + 1))
                .or_default()
                .push((x + 1, z + 1)); // lato sud, verso est
        }
        if !nb(1, 0) {
            out_edges
                .entry((x + 1, z + 1))
                .or_default()
                .push((x + 1, z)); // lato est, verso nord
        }
    }
    let mut best: Vec<[i32; 2]> = Vec::new();
    let mut best_area = 0i64;
    while let Some((&start, _)) = out_edges.iter().find(|(_, v)| !v.is_empty()) {
        let mut ring = vec![start];
        let mut cur = start;
        let mut dir = (0, 0);
        loop {
            let list = out_edges.get_mut(&cur).unwrap();
            // a un vertice con più uscite si gira a destra per primi (tiene separati i pezzi)
            let pick = if list.len() > 1 {
                let right = (-dir.1, dir.0);
                list.iter()
                    .position(|&n| (n.0 - cur.0, n.1 - cur.1) == right)
                    .unwrap_or(0)
            } else {
                0
            };
            let next = list.remove(pick);
            dir = (next.0 - cur.0, next.1 - cur.1);
            cur = next;
            if cur == start {
                break;
            }
            ring.push(cur);
            if ring.len() > 4 * cells.len() + 8 {
                break;
            }
        }
        let area: i64 = (0..ring.len())
            .map(|i| {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                a.0 as i64 * b.1 as i64 - b.0 as i64 * a.1 as i64
            })
            .sum();
        if area.abs() > best_area {
            best_area = area.abs();
            best = ring.iter().map(|p| [p.0, p.1]).collect();
        }
    }
    // togli i vertici allineati
    let n = best.len();
    if n < 4 {
        return best;
    }
    (0..n)
        .filter(|&i| {
            let (a, b, c) = (best[(i + n - 1) % n], best[i], best[(i + 1) % n]);
            (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) != 0
        })
        .map(|i| best[i])
        .collect()
}

/// Su cosa si affaccia un lotto (`road_level`).
pub const FRONT_LEVELS: [&str; 5] = ["arteria", "secondaria", "vicolo", "piazza", "ronda"];

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub fn generate(t: &TerrainCtx, u: &LotsInput, cfg: &LotsConfig) -> LotsResult {
    let p = &cfg.params;
    let (w, h) = (t.w, t.h);
    let n = w * h;
    let (road_lvl, road_w) = rasterize_roads_w(t, u.edges);
    let mut poi = vec![false; n];
    let mut square = vec![false; n];
    for q in u.pois {
        let rel: Vec<[f64; 2]> = q
            .polygon
            .iter()
            .map(|v| [v[0] - t.origin[0] as f64, v[1] - t.origin[1] as f64])
            .collect();
        if q.kind == "piazza" {
            rasterize_polygon(w, h, &rel, &mut square);
        } else {
            rasterize_polygon(w, h, &rel, &mut poi);
        }
    }
    let wall_at = |i: usize| u.wall.map_or(wall_cell::NESSUNO, |r| r.data[i]);
    // livello di fronte per cella: 1 arteria, 2 secondaria, 3 vicolo, 4 piazza, 5 ronda
    let mut roads = Raster::new(w, h, 0u8);
    let mut width = vec![0f64; n];
    for i in 0..n {
        let wc = wall_at(i);
        if wc == wall_cell::MURA {
            continue; // le mura interrompono le strade
        }
        if square[i] {
            roads.data[i] = 4;
            width[i] = p.square_width;
        } else if road_lvl.data[i] != 0 {
            roads.data[i] = road_lvl.data[i];
            width[i] = road_w.data[i] as f64;
        } else if wc == wall_cell::RONDA || wc == wall_cell::PORTA {
            roads.data[i] = 5;
            width[i] = p.ref_width;
        }
    }
    // priorità del fronte: piazza, arteria, secondaria, vicolo, ronda
    let rank = |c: u8| [9u8, 1, 2, 3, 0, 4][c.min(5) as usize];
    let min_d = (p.min_density * 255.0).round() as u8;
    let region: Vec<bool> = (0..n)
        .map(|i| {
            u.district.data[i] != 255
                && roads.data[i] == 0
                && !poi[i]
                && wall_at(i) == wall_cell::NESSUNO
                && t.water_kind.data[i] == water::NESSUNA
                && t.class.data[i] != class::SCOGLIERA
                && t.class.data[i] != class::SCONOSCIUTO
                && u.density.data[i] >= min_d.max(1)
        })
        .collect();
    let is_road: Vec<bool> = roads.data.iter().map(|&c| c != 0).collect();
    let (road_dist, road_lab) = distance(w, h, &is_road, Some(&region));

    let mut kind_r = Raster::new(w, h, kind::NESSUNO);
    for i in 0..n {
        if wall_at(i) == wall_cell::MURA {
            kind_r.data[i] = kind::MURA;
        } else if square[i] {
            kind_r.data[i] = kind::PIAZZA;
        } else if is_road[i] {
            kind_r.data[i] = kind::STRADA;
        } else if poi[i] && u.district.data[i] != 255 {
            kind_r.data[i] = kind::MONUMENTO;
        }
    }
    let mut lot_r = Raster::new(w, h, 0u16);
    let mut block_r = Raster::new(w, h, 0u16);
    let (_, comps) = components(w, h, &region);
    let district_name = |i: usize| {
        u.districts
            .get(u.district.data[i] as usize)
            .map(|d| d.id.clone())
    };

    let mut blocks = Vec::new();
    let mut lots: Vec<Lot> = Vec::new();
    let mut lot_cells: Vec<Vec<u32>> = Vec::new();
    let mut stats = LotsStats {
        blocks: 0,
        lots: 0,
        lot_area: 0,
        courtyard_area: 0,
        green_area: 0,
        road_area: 0,
        square_area: 0,
        wall_area: 0,
    };
    for &k in &kind_r.data {
        match k {
            kind::STRADA => stats.road_area += 1,
            kind::PIAZZA => stats.square_area += 1,
            kind::MURA => stats.wall_area += 1,
            _ => {}
        }
    }

    let neighbors4 = |i: usize| {
        let (x, z) = (i % w, i / w);
        let mut v = [NONE; 4];
        if x > 0 {
            v[0] = (i - 1) as u32;
        }
        if x + 1 < w {
            v[1] = (i + 1) as u32;
        }
        if z > 0 {
            v[2] = (i - w) as u32;
        }
        if z + 1 < h {
            v[3] = (i + w) as u32;
        }
        v
    };

    for cells in &comps {
        let bid = blocks.len();
        let first = cells[0] as usize;
        let dens = cells
            .iter()
            .map(|&c| u.density.data[c as usize] as f64)
            .sum::<f64>()
            / cells.len() as f64
            / 255.0;
        for &c in cells {
            block_r.data[c as usize] = (bid + 1).min(65535) as u16;
        }
        let in_block = |i: usize| block_r.data[i] as usize == bid + 1;
        let polygon_rel = trace_outline(w, h, cells, &in_block);
        let polygon: Vec<[i32; 2]> = polygon_rel
            .iter()
            .map(|v| [v[0] + t.origin[0], v[1] + t.origin[1]])
            .collect();
        let frontage_cells: Vec<usize> = cells
            .iter()
            .map(|&c| c as usize)
            .filter(|&c| {
                neighbors4(c)
                    .iter()
                    .any(|&j| j != NONE && is_road[j as usize])
            })
            .collect();
        if cells.len() < p.min_block_area || frontage_cells.is_empty() {
            for &c in cells {
                kind_r.data[c as usize] = kind::VERDE;
            }
            stats.green_area += cells.len();
            blocks.push(Block {
                id: format!("b{}", bid + 1),
                anchor: [
                    (first % w) as i32 + t.origin[0],
                    (first / w) as i32 + t.origin[1],
                ],
                kind: "verde".into(),
                district: district_name(first),
                area: cells.len(),
                lots: 0,
                courtyard: 0,
                density: round2(dens),
                polygon,
            });
            continue;
        }
        // fronte e profondità dalla densità dell'isolato
        let dseed = u
            .districts
            .get(u.district.data[first] as usize)
            .and_then(|d| u64::from_str_radix(&d.seed, 16).ok())
            .unwrap_or(0);
        let mut rng = Rng::new(derive_seed(dseed, &["lots", &first.to_string()]));
        let front = lerp(p.frontage.edge, p.frontage.center, dens).max(3.0);
        let depth = lerp(p.depth.edge, p.depth.center, dens).max(3.0) as f32;

        // fattore della strada: case più grandi sulle strade larghe
        let road_factor = |c: usize| {
            let rw = neighbors4(c)
                .iter()
                .filter(|&&j| j != NONE && is_road[j as usize])
                .map(|&j| width[j as usize])
                .fold(0.0f64, f64::max)
                .max(1.0);
            libm::pow(rw / p.ref_width.max(1.0), p.road_influence).clamp(0.5, 2.5)
        };
        // semi lungo il fronte strada, distanziati di circa `front`; prima le strade larghe
        let mut order: Vec<(u32, usize)> = frontage_cells
            .iter()
            .map(|&c| ((road_factor(c) * 1000.0) as u32, c))
            .collect();
        order.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut seeds: Vec<usize> = Vec::new();
        let mut need: Vec<f64> = Vec::new();
        let mut seed_depth: Vec<f32> = Vec::new();
        for &(_, c) in &order {
            let (x, z) = ((c % w) as f64, (c / w) as f64);
            let ok = seeds.iter().zip(&need).all(|(&s, &r)| {
                let (sx, sz) = ((s % w) as f64, (s / w) as f64);
                (sx - x).powi(2) + (sz - z).powi(2) >= r * r
            });
            if ok {
                let rf = road_factor(c);
                seeds.push(c);
                need.push(front * rf * (1.0 + p.jitter * (rng.f64() * 2.0 - 1.0)));
                seed_depth.push(depth * rf as f32);
            }
        }
        // crescita dai semi dentro la fascia lungo la strada, per distanza in linea d'aria dal
        // seme (Voronoi): i confini tra lotti vicini escono perpendicolari alla strada
        let local: BTreeMap<u32, usize> = cells.iter().enumerate().map(|(k, &c)| (c, k)).collect();
        let mut label = vec![NONE; cells.len()];
        let mut heap = std::collections::BinaryHeap::new();
        let d2 = |a: usize, b: usize| {
            let (dx, dz) = (
                (a % w) as i64 - (b % w) as i64,
                (a / w) as i64 - (b / w) as i64,
            );
            (dx * dx + dz * dz) as u64
        };
        for (s, &c) in seeds.iter().enumerate() {
            heap.push(std::cmp::Reverse((0u64, c, s)));
        }
        while let Some(std::cmp::Reverse((_, c, s))) = heap.pop() {
            let lc = local[&(c as u32)];
            if label[lc] != NONE {
                continue;
            }
            label[lc] = s as u32;
            for j in neighbors4(c) {
                if j == NONE {
                    continue;
                }
                let Some(&lj) = local.get(&j) else { continue };
                if label[lj] == NONE && road_dist[j as usize] <= seed_depth[s] {
                    heap.push(std::cmp::Reverse((d2(j as usize, seeds[s]), j as usize, s)));
                }
            }
        }
        // celle per seme
        let mut groups: Vec<Vec<u32>> = vec![vec![]; seeds.len()];
        let mut court = 0;
        for (k, &c) in cells.iter().enumerate() {
            if label[k] == NONE {
                kind_r.data[c as usize] = kind::CORTILE;
                court += 1;
            } else {
                groups[label[k] as usize].push(c);
            }
        }
        // lotti troppo piccoli o con poco fronte: si fondono col vicino che tocca di più
        let front_of = |g: &[u32]| {
            g.iter()
                .filter(|&&c| {
                    neighbors4(c as usize)
                        .iter()
                        .any(|&j| j != NONE && is_road[j as usize])
                })
                .count()
        };
        let mut owner: Vec<usize> = (0..groups.len()).collect();
        let mut cell_group: BTreeMap<u32, usize> = BTreeMap::new();
        for (gi, g) in groups.iter().enumerate() {
            for &c in g {
                cell_group.insert(c, gi);
            }
        }
        fn root(o: &mut [usize], mut x: usize) -> usize {
            while o[x] != x {
                x = o[x];
            }
            x
        }
        for gi in 0..groups.len() {
            let g = &groups[gi];
            if g.is_empty() || (g.len() >= p.min_area && front_of(g) >= p.min_frontage) {
                continue;
            }
            let mut touch: BTreeMap<usize, usize> = BTreeMap::new();
            for &c in g {
                for j in neighbors4(c as usize) {
                    if let Some(&gj) = cell_group.get(&j) {
                        let r = root(&mut owner, gj);
                        if r != root(&mut owner, gi) {
                            *touch.entry(r).or_default() += 1;
                        }
                    }
                }
            }
            if let Some((&target, _)) = touch.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
            {
                let r = root(&mut owner, gi);
                owner[r] = target;
            }
        }
        let mut merged: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        for gi in 0..groups.len() {
            let r = root(&mut owner, gi);
            merged.entry(r).or_default().extend_from_slice(&groups[gi]);
        }
        let mut nl = 0;
        for (r, mut g) in merged {
            if g.is_empty() {
                continue;
            }
            g.sort_unstable();
            let lid = lots.len();
            for &c in &g {
                lot_r.data[c as usize] = (lid + 1).min(65535) as u16;
                kind_r.data[c as usize] = kind::LOTTO;
            }
            lot_cells.push(g.clone());
            let a = seeds[r];
            lots.push(Lot {
                id: format!("l{}", lid + 1),
                anchor: [(a % w) as i32 + t.origin[0], (a / w) as i32 + t.origin[1]],
                block: format!("b{}", bid + 1),
                district: None,
                area: g.len(),
                frontage: 0,
                road_level: String::new(),
                facing: [0.0, 0.0],
                centroid: [0.0, 0.0],
                y_min: 0,
                y_max: 0,
                y_mean: 0.0,
                slope_mean: 0.0,
                density: 0.0,
                polygon: vec![],
            });
            nl += 1;
        }
        stats.courtyard_area += court;
        blocks.push(Block {
            id: format!("b{}", bid + 1),
            anchor: [
                (first % w) as i32 + t.origin[0],
                (first / w) as i32 + t.origin[1],
            ],
            kind: "isolato".into(),
            district: district_name(first),
            area: cells.len(),
            lots: nl,
            courtyard: court,
            density: round2(dens),
            polygon,
        });
    }

    // attributi dei lotti
    for (lid, g) in lot_cells.iter().enumerate() {
        let inside = |i: usize| lot_r.data[i] as usize == lid + 1;
        let poly = trace_outline(w, h, g, &inside);
        let l = &mut lots[lid];
        l.polygon = poly
            .iter()
            .map(|v| [v[0] + t.origin[0], v[1] + t.origin[1]])
            .collect();
        let m = g.len() as f64;
        let (mut sx, mut sz, mut sy, mut ss, mut sd) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let (mut ymin, mut ymax) = (i32::MAX, i32::MIN);
        let (mut fx, mut fz) = (0.0f64, 0.0f64);
        let mut best_level = u8::MAX;
        let mut front = 0;
        for &c in g {
            let c = c as usize;
            let (x, z) = ((c % w) as f64, (c / w) as f64);
            sx += x;
            sz += z;
            let y = t.ground_y(c);
            sy += y as f64;
            ymin = ymin.min(y);
            ymax = ymax.max(y);
            ss += t.slope.data[c] as f64;
            sd += u.density.data[c] as f64;
            let mut on_front = false;
            for j in neighbors4(c) {
                if j != NONE && is_road[j as usize] {
                    on_front = true;
                    let lv = roads.data[j as usize];
                    if best_level == u8::MAX || rank(lv) < rank(best_level) {
                        best_level = lv;
                    }
                    fx += (j as usize % w) as f64 - x;
                    fz += (j as usize / w) as f64 - z;
                }
            }
            front += on_front as usize;
        }
        // se il lotto non tocca strade (non dovrebbe capitare) guarda verso la strada più vicina
        if front == 0 {
            if let Some(&c) = g.iter().min_by(|a, b| {
                road_dist[**a as usize]
                    .partial_cmp(&road_dist[**b as usize])
                    .unwrap()
            }) {
                let r = road_lab[c as usize];
                if r != NONE {
                    fx = (r as usize % w) as f64 - (c as usize % w) as f64;
                    fz = (r as usize / w) as f64 - (c as usize / w) as f64;
                    best_level = roads.data[r as usize];
                }
            }
        }
        let fl = (fx * fx + fz * fz).sqrt().max(1e-9);
        l.frontage = front;
        l.road_level = FRONT_LEVELS
            .get(best_level.wrapping_sub(1) as usize)
            .unwrap_or(&"secondaria")
            .to_string();
        l.facing = [round2(fx / fl), round2(fz / fl)];
        l.centroid = [
            round2(sx / m + t.origin[0] as f64 + 0.5),
            round2(sz / m + t.origin[1] as f64 + 0.5),
        ];
        l.y_min = ymin;
        l.y_max = ymax;
        l.y_mean = round2(sy / m);
        l.slope_mean = round2(ss / m);
        l.density = round2(sd / m / 255.0);
        l.district = district_name(g[0] as usize);
        stats.lot_area += g.len();
    }
    stats.blocks = blocks.iter().filter(|b| b.kind == "isolato").count();
    stats.lots = lots.len();
    LotsResult {
        blocks,
        lots,
        stats,
        lot: lot_r,
        block: block_r,
        kind: kind_r,
    }
}
