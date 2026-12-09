//! Fase 2b: strade su tre livelli.
//!
//! 1. Arterie: dalle porte e dai nuclei al nucleo amministrativo, più un collegamento tra
//!    nuclei vicini. Percorsi a costo minimo: pendenza oltre il limite molto cara (nascono
//!    tornanti), fiumi attraversati con ponti, mare mai.
//! 2. Secondarie: punti distribuiti per quartiere secondo la forma (radiale, organico,
//!    ortogonale) con passo che dipende dalla densità; collegati col grafo di Gabriel e
//!    tracciati sul terreno.
//! 3. Vicoli: punti più fitti dove la densità è alta, pendenza ammessa più alta.

use crate::ctx::TerrainCtx;
use crate::grid::{heap_key, rasterize_polygon, NEIGH8, NONE};
use crate::terrain::{class, water};
use crate::urban::{District, Gate, Nucleus, PoiIn};
use ca_core::output::round2;
use ca_core::rng::hash2_f64;
use ca_core::{Raster, Rng};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const LEVELS: [&str; 3] = ["arteria", "secondaria", "vicolo"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PerLevel<T> {
    pub arteria: T,
    pub secondaria: T,
    pub vicolo: T,
}
impl<T: Clone> PerLevel<T> {
    pub fn get(&self, l: usize) -> T {
        match l {
            0 => self.arteria.clone(),
            1 => self.secondaria.clone(),
            _ => self.vicolo.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Spacing {
    /// Distanza tipica tra incroci al centro e in periferia, in blocchi.
    pub center: f64,
    pub edge: f64,
}
impl Default for Spacing {
    fn default() -> Self {
        Spacing {
            center: 18.0,
            edge: 45.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RoadsParams {
    /// Pendenza massima "comoda" per livello (dislivello / distanza).
    pub max_grade: PerLevel<f64>,
    /// Larghezza minima in blocchi (strade di periferia, poco importanti).
    pub width: PerLevel<u32>,
    /// Larghezza massima: la larghezza di ogni strada va da `width` a `width_max`
    /// secondo densità e lunghezza (le strade di attraversamento sono più larghe).
    pub width_max: PerLevel<u32>,
    /// Blocchi in più per le strade del quartiere commerciale (spazio per le bancarelle).
    pub market_width: u32,
    /// Costo per blocco di ponte; `null` = quel livello non attraversa l'acqua.
    pub bridge_cost: PerLevel<Option<f64>>,
    pub spacing: Spacing,
    /// Densità minima (0-1) per i vicoli.
    pub alley_min_density: f64,
    /// Passo dei vicoli rispetto alle secondarie.
    pub alley_spacing: f64,
    /// Quanto costa superare la pendenza massima (più alto = più tornanti).
    pub grade_penalty: f64,
    /// Frazione di collegamenti tolti in periferia (strade meno fitte, più cul-de-sac).
    pub prune: f64,
    /// Rotazione della griglia ortogonale in gradi; assente = casuale per quartiere.
    pub grid_angle: Option<f64>,
    /// Tolleranza della semplificazione dei tracciati, in blocchi.
    pub simplify: f64,
}
impl Default for RoadsParams {
    fn default() -> Self {
        RoadsParams {
            max_grade: PerLevel {
                arteria: 0.08,
                secondaria: 0.15,
                vicolo: 0.4,
            },
            width: PerLevel {
                arteria: 5,
                secondaria: 3,
                vicolo: 2,
            },
            width_max: PerLevel {
                arteria: 8,
                secondaria: 6,
                vicolo: 2,
            },
            market_width: 2,
            bridge_cost: PerLevel {
                arteria: Some(20.0),
                secondaria: Some(40.0),
                vicolo: None,
            },
            spacing: Spacing::default(),
            alley_min_density: 0.65,
            alley_spacing: 0.55,
            grade_penalty: 30.0,
            prune: 0.15,
            grid_angle: None,
            simplify: 0.75,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FixedRoad {
    pub id: String,
    #[serde(default = "default_level")]
    pub level: String,
    pub points: Vec<[f64; 2]>,
}
fn default_level() -> String {
    "arteria".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct RoadsConfig {
    pub params: RoadsParams,
    pub fixed: Vec<FixedRoad>,
}

/// Quello che serve dal passo urban.
pub struct UrbanInput<'a> {
    pub nuclei: &'a [Nucleus],
    pub gates: &'a [Gate],
    pub districts: &'a [District],
    pub pois: &'a [PoiIn],
    pub density: &'a Raster<u8>,
    pub district: &'a Raster<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RoadNode {
    pub id: String,
    pub pos: [f64; 2],
    pub y: f64,
    /// "porta" | "nucleo" | "incrocio"
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#ref: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RoadEdge {
    pub id: String,
    pub a: String,
    pub b: String,
    pub level: String,
    pub width: u32,
    pub district: Option<String>,
    pub length: f64,
    pub max_grade: f64,
    pub bridge: bool,
    /// [x, z, y] in coordinate assolute; y = quota del suolo levigato.
    pub polyline: Vec<[f64; 3]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LevelStats {
    pub count: usize,
    pub length: f64,
    pub bridges: usize,
}

pub struct RoadsResult {
    pub nodes: Vec<RoadNode>,
    pub edges: Vec<RoadEdge>,
    pub stats: BTreeMap<String, LevelStats>,
}

// ---------------------------------------------------------------------------
// Rete su griglia: nodi su celle, archi come liste di celle.

struct NetEdge {
    a: usize,
    b: usize,
    level: usize,
    cells: Vec<usize>,
}

struct Net {
    w: usize,
    node_cell: Vec<usize>,
    node_kind: Vec<(String, Option<String>)>,
    edges: Vec<Option<NetEdge>>,
    /// cella → nodo + 1 (0 = nessuno)
    node_at: Vec<u32>,
    /// cella → arco + 1 (0 = nessuno), e posizione nella lista di celle
    edge_at: Vec<u32>,
    edge_pos: Vec<u32>,
}

impl Net {
    fn new(w: usize, h: usize) -> Net {
        Net {
            w,
            node_cell: vec![],
            node_kind: vec![],
            edges: vec![],
            node_at: vec![0; w * h],
            edge_at: vec![0; w * h],
            edge_pos: vec![0; w * h],
        }
    }
    fn on_net(&self, c: usize) -> bool {
        self.node_at[c] != 0 || self.edge_at[c] != 0
    }
    fn node(&mut self, c: usize, kind: &str, r: Option<String>) -> usize {
        if self.node_at[c] != 0 {
            let k = self.node_at[c] as usize - 1;
            if kind != "incrocio" && self.node_kind[k].0 == "incrocio" {
                self.node_kind[k] = (kind.into(), r);
            }
            return k;
        }
        if self.edge_at[c] != 0 {
            return self.split(c, kind, r);
        }
        self.node_cell.push(c);
        self.node_kind.push((kind.into(), r));
        self.node_at[c] = self.node_cell.len() as u32;
        self.node_cell.len() - 1
    }
    fn mark(&mut self, e: usize) {
        let cells = self.edges[e].as_ref().unwrap().cells.clone();
        let last = cells.len() - 1;
        for (k, &c) in cells.iter().enumerate() {
            if k == 0 || k == last {
                continue;
            }
            self.edge_at[c] = e as u32 + 1;
            self.edge_pos[c] = k as u32;
        }
    }
    /// Spezza l'arco che passa per la cella `c` e mette lì un nodo.
    fn split(&mut self, c: usize, kind: &str, r: Option<String>) -> usize {
        let e = self.edge_at[c] as usize - 1;
        let pos = self.edge_pos[c] as usize;
        let old = self.edges[e].take().unwrap();
        self.node_cell.push(c);
        self.node_kind.push((kind.into(), r));
        let k = self.node_cell.len() - 1;
        self.node_at[c] = k as u32 + 1;
        self.edge_at[c] = 0;
        let first = NetEdge {
            a: old.a,
            b: k,
            level: old.level,
            cells: old.cells[..=pos].to_vec(),
        };
        let second = NetEdge {
            a: k,
            b: old.b,
            level: old.level,
            cells: old.cells[pos..].to_vec(),
        };
        self.edges[e] = Some(first);
        self.mark(e);
        self.edges.push(Some(second));
        let e2 = self.edges.len() - 1;
        self.mark(e2);
        k
    }
    fn add_edge(&mut self, a: usize, b: usize, level: usize, cells: Vec<usize>) {
        if a == b || cells.len() < 2 {
            return;
        }
        self.edges.push(Some(NetEdge { a, b, level, cells }));
        let e = self.edges.len() - 1;
        self.mark(e);
    }
    /// Contatto con la rete: la cella stessa o un vicino a 4.
    fn contact(&self, c: usize, h: usize) -> Option<usize> {
        if self.on_net(c) {
            return Some(c);
        }
        let w = self.w;
        let (x, z) = (c % w, c / w);
        let mut nb = vec![];
        if x > 0 {
            nb.push(c - 1);
        }
        if x + 1 < w {
            nb.push(c + 1);
        }
        if z > 0 {
            nb.push(c - w);
        }
        if z + 1 < h {
            nb.push(c + w);
        }
        nb.into_iter().find(|&j| self.on_net(j))
    }
    /// Aggiunge un percorso: da ogni estremo si avanza fino al primo contatto con la rete.
    /// Il tratto centrale che corre sulla rete esistente viene scartato.
    fn add_path(
        &mut self,
        path: &[usize],
        level: usize,
        h: usize,
        start_kind: (&str, Option<String>),
        end_kind: (&str, Option<String>),
    ) -> usize {
        if path.len() < 2 {
            return 0;
        }
        let w = self.w;
        let cheb = |a: usize, b: usize| {
            ((a % w) as i64 - (b % w) as i64)
                .abs()
                .max((a / w) as i64 - (b / w) as i64)
                .abs()
        };
        let first = path[0];
        let last = *path.last().unwrap();
        let start_on = self.on_net(first);
        let end_on = self.on_net(last);
        let mut added = 0;
        let a = self.node(first, start_kind.0, start_kind.1.clone());
        let mut fwd: Vec<usize> = vec![first];
        let mut hit_fwd = None;
        for &c in &path[1..] {
            // vicino a un estremo già sulla rete i contatti sono ovvi: si ignorano
            let near_start = cheb(c, first) <= if start_on { 2 } else { 1 };
            if !near_start && c != last {
                if let Some(j) = self.contact(c, h).filter(|&j| j != first) {
                    if j != c {
                        fwd.push(c);
                    }
                    fwd.push(j);
                    hit_fwd = Some(j);
                    break;
                }
            }
            fwd.push(c);
        }
        let Some(j) = hit_fwd else {
            // nessun contatto: un solo arco fino alla fine
            let b = self.node(last, end_kind.0, end_kind.1);
            self.add_edge(a, b, level, fwd);
            return 1;
        };
        if fwd.len() > 2 {
            let b = self.node(j, "incrocio", None);
            self.add_edge(a, b, level, fwd);
            added += 1;
        }
        // dalla fine
        let bnode = self.node(last, end_kind.0, end_kind.1);
        let mut back: Vec<usize> = vec![last];
        for &c in path[..path.len() - 1].iter().rev() {
            let near_end = cheb(c, last) <= if end_on { 2 } else { 1 };
            if !near_end {
                if let Some(j2) = self.contact(c, h).filter(|&j| j != last) {
                    if j2 != c {
                        back.push(c);
                    }
                    back.push(j2);
                    if back.len() > 2 {
                        let k = self.node(j2, "incrocio", None);
                        if k != bnode {
                            self.add_edge(bnode, k, level, back);
                            added += 1;
                        }
                    }
                    break;
                }
            }
            back.push(c);
        }
        added
    }
}

// ---------------------------------------------------------------------------

struct Router<'a> {
    t: &'a TerrainCtx,
    p: &'a RoadsParams,
    blocked: &'a [bool],
    in_city: &'a [bool],
}

impl Router<'_> {
    fn step(&self, level: usize, i: usize, j: usize, len: f32, net: &Net) -> Option<f32> {
        let t = self.t;
        if t.class.data[j] == class::SCONOSCIUTO
            || t.water_kind.data[j] == water::MARE
            || self.blocked[j]
        {
            return None;
        }
        if level > 0 && !self.in_city[j] {
            return None;
        }
        let maxg = self.p.max_grade.get(level).max(0.005) as f32;
        let g = (t.ground_s[j] - t.ground_s[i]).abs() / len;
        let ratio = g / maxg;
        let mut pen = 1.0 + 0.3 * ratio * ratio;
        if ratio > 1.0 {
            pen += self.p.grade_penalty as f32 * (ratio - 1.0) * (ratio - 1.0);
        }
        let mut c = len * pen;
        if t.water_kind.data[j] != water::NESSUNA {
            c += len * self.p.bridge_cost.get(level)? as f32;
        }
        if level == 0 {
            if !self.in_city[j] {
                c *= 1.5;
            }
            if net.on_net(j) {
                c *= 0.6; // le arterie si uniscono a quelle già tracciate
            }
        }
        Some(c)
    }

    /// A* tra due celle dentro una finestra. Restituisce celle e costo.
    fn route(
        &self,
        level: usize,
        from: usize,
        to: usize,
        margin: usize,
        net: &Net,
    ) -> Option<(Vec<usize>, f32)> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let (w, h) = (self.t.w, self.t.h);
        let (fx, fz, tx, tz) = (from % w, from / w, to % w, to / w);
        let x0 = fx.min(tx).saturating_sub(margin);
        let z0 = fz.min(tz).saturating_sub(margin);
        let x1 = (fx.max(tx) + margin).min(w - 1);
        let z1 = (fz.max(tz) + margin).min(h - 1);
        let ww = x1 - x0 + 1;
        let hh = z1 - z0 + 1;
        let loc = |c: usize| (c / w - z0) * ww + (c % w - x0);
        let glob = |l: usize| (l / ww + z0) * w + (l % ww + x0);
        let hmul = if level == 0 { 0.6f32 } else { 1.0 };
        let heur = |c: usize| {
            let dx = (c % w) as f32 - tx as f32;
            let dz = (c / w) as f32 - tz as f32;
            (dx * dx + dz * dz).sqrt() * hmul
        };
        let mut g = vec![f32::INFINITY; ww * hh];
        let mut prev = vec![NONE; ww * hh];
        let mut heap = BinaryHeap::new();
        g[loc(from)] = 0.0;
        heap.push(Reverse(heap_key(heur(from), loc(from))));
        let goal = loc(to);
        while let Some(Reverse(key)) = heap.pop() {
            let l = (key & 0xFFFF_FFFF) as usize;
            if l == goal {
                break;
            }
            let c = glob(l);
            let f = f32::from_bits((key >> 32) as u32);
            if f > g[l] + heur(c) + 1e-3 {
                continue;
            }
            let (x, z) = ((c % w) as i64, (c / w) as i64);
            for &(dx, dz, len) in &NEIGH8 {
                let (nx, nz) = (x + dx as i64, z + dz as i64);
                if nx < x0 as i64 || nz < z0 as i64 || nx > x1 as i64 || nz > z1 as i64 {
                    continue;
                }
                let j = nz as usize * w + nx as usize;
                let Some(sc) = self.step(level, c, j, len, net) else {
                    continue;
                };
                let lj = loc(j);
                let ng = g[l] + sc;
                if ng < g[lj] {
                    g[lj] = ng;
                    prev[lj] = l as u32;
                    heap.push(Reverse(heap_key(ng + heur(j), lj)));
                }
            }
        }
        if !g[goal].is_finite() {
            return None;
        }
        let mut path = vec![to];
        let mut l = goal;
        while prev[l] != NONE {
            l = prev[l] as usize;
            path.push(glob(l));
        }
        path.reverse();
        Some((path, g[goal]))
    }
}

/// Celle di una linea 8-connessa (Bresenham) da a a b, estremi inclusi.
fn line_cells(w: usize, a: usize, b: usize) -> Vec<usize> {
    let (mut x0, mut z0) = ((a % w) as i64, (a / w) as i64);
    let (x1, z1) = ((b % w) as i64, (b / w) as i64);
    let (dx, dz) = ((x1 - x0).abs(), -(z1 - z0).abs());
    let (sx, sz) = (if x0 < x1 { 1 } else { -1 }, if z0 < z1 { 1 } else { -1 });
    let mut err = dx + dz;
    let mut out = vec![a];
    while (x0, z0) != (x1, z1) {
        let e2 = 2 * err;
        if e2 >= dz {
            err += dz;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            z0 += sz;
        }
        out.push(z0 as usize * w + x0 as usize);
    }
    out
}

impl Router<'_> {
    /// Massima pendenza e celle d'acqua lungo una sequenza di celle.
    fn profile(&self, cells: &[usize]) -> (f32, usize) {
        let w = self.t.w;
        let mut g: f32 = 0.0;
        for k in 1..cells.len() {
            let (a, b) = (cells[k - 1], cells[k]);
            let len = if a % w != b % w && a / w != b / w {
                std::f32::consts::SQRT_2
            } else {
                1.0
            };
            g = g.max((self.t.ground_s[b] - self.t.ground_s[a]).abs() / len);
        }
        let water = cells
            .iter()
            .filter(|&&c| self.t.water_kind.data[c] != water::NESSUNA)
            .count();
        (g, water)
    }

    /// Raddrizza il percorso: tratti rettilinei dove il terreno lo permette
    /// (stessa acqua o meno, pendenza non peggiore del percorso o entro il limite del livello).
    fn straighten(&self, level: usize, path: &[usize], net: &Net) -> Vec<usize> {
        if path.len() < 3 {
            return path.to_vec();
        }
        let w = self.t.w;
        let maxg = self.p.max_grade.get(level) as f32;
        let mut out = vec![path[0]];
        let mut i = 0;
        while i < path.len() - 1 {
            let mut best = i + 1;
            let mut best_line = vec![path[i], path[i + 1]];
            for j in (i + 2)..path.len().min(i + 64) {
                let line = line_cells(w, path[i], path[j]);
                let passable = line
                    .windows(2)
                    .all(|p| self.step(level, p[0], p[1], 1.0, net).is_some());
                if !passable {
                    continue;
                }
                let (lg, lw) = self.profile(&line);
                let (pg, pw) = self.profile(&path[i..=j]);
                if lw <= pw && (lg <= maxg.max(pg) + 1e-4) {
                    best = j;
                    best_line = line;
                }
            }
            out.extend_from_slice(&best_line[1..]);
            i = best;
        }
        out
    }
}

/// Douglas-Peucker su punti 2D; restituisce gli indici tenuti.
pub(crate) fn simplify(pts: &[[f64; 2]], tol: f64) -> Vec<usize> {
    fn rec(pts: &[[f64; 2]], a: usize, b: usize, tol: f64, keep: &mut Vec<bool>) {
        if b <= a + 1 {
            return;
        }
        let (pa, pb) = (pts[a], pts[b]);
        let (dx, dz) = (pb[0] - pa[0], pb[1] - pa[1]);
        let len = (dx * dx + dz * dz).sqrt().max(1e-9);
        let mut best = (0.0, a);
        for (k, p) in pts.iter().enumerate().take(b).skip(a + 1) {
            let d = ((p[0] - pa[0]) * dz - (p[1] - pa[1]) * dx).abs() / len;
            if d > best.0 {
                best = (d, k);
            }
        }
        if best.0 > tol {
            keep[best.1] = true;
            rec(pts, a, best.1, tol, keep);
            rec(pts, best.1, b, tol, keep);
        }
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    *keep.last_mut().unwrap() = true;
    rec(pts, 0, pts.len() - 1, tol, &mut keep);
    (0..pts.len()).filter(|&k| keep[k]).collect()
}

struct Pt {
    cell: usize,
    x: f64,
    z: f64,
    spacing: f64,
    alley: bool,
    fixed: bool,
    /// quartiere (indice) per i punti generati, None per quelli sulla rete esistente
    district: Option<usize>,
}

fn is_structured(shapes: &[(String, f64, f64, f64)], a: &Pt) -> bool {
    a.district
        .is_some_and(|d| shapes[d].0 == "radiale" || shapes[d].0 == "ortogonale")
}

/// Nelle forme regolari si tengono solo i collegamenti allineati al disegno:
/// assi della griglia (ortogonale) o raggi e anelli (radiale), con 20 gradi di tolleranza.
fn fits_form(shapes: &[(String, f64, f64, f64)], a: &Pt, b: &Pt) -> bool {
    let (Some(da), Some(db)) = (a.district, b.district) else {
        return true;
    };
    if da != db {
        return true;
    }
    let (form, cx, cz, ang) = &shapes[da];
    let dir = libm::atan2(b.z - a.z, b.x - a.x);
    let ref_ang = match form.as_str() {
        "ortogonale" => *ang,
        "radiale" => libm::atan2((a.z + b.z) / 2.0 - cz, (a.x + b.x) / 2.0 - cx),
        _ => return true,
    };
    // differenza modulo 90 gradi
    let q = std::f64::consts::FRAC_PI_2;
    let mut d = (dir - ref_ang).rem_euclid(q);
    if d > q / 2.0 {
        d = q - d;
    }
    d <= 20f64.to_radians()
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub fn generate(t: &TerrainCtx, u: &UrbanInput, cfg: &RoadsConfig, seed: u64) -> RoadsResult {
    let p = &cfg.params;
    let (w, h) = (t.w, t.h);
    let n = w * h;
    let mut blocked = vec![false; n];
    // le piazze si attraversano; gli altri POI no
    for poi in u.pois.iter().filter(|q| q.kind != "piazza") {
        let rel: Vec<[f64; 2]> = poi
            .polygon
            .iter()
            .map(|q| [q[0] - t.origin[0] as f64, q[1] - t.origin[1] as f64])
            .collect();
        rasterize_polygon(w, h, &rel, &mut blocked);
    }
    let in_city: Vec<bool> = (0..n).map(|i| u.district.data[i] != 255).collect();
    let router = Router {
        t,
        p,
        blocked: &blocked,
        in_city: &in_city,
    };
    let mut net = Net::new(w, h);
    let spacing_at = |i: usize| {
        lerp(
            p.spacing.edge,
            p.spacing.center,
            u.density.data[i] as f64 / 255.0,
        )
        .max(6.0)
    };

    // --- Strade fisse da city.json ---
    for f in &cfg.fixed {
        let level = LEVELS.iter().position(|l| *l == f.level).unwrap_or(0);
        let cells: Vec<usize> = f
            .points
            .iter()
            .filter_map(|q| t.idx_abs(q[0], q[1]))
            .collect();
        for pair in cells.windows(2) {
            let mut seg = vec![pair[0]];
            let (ax, az, bx, bz) = (
                (pair[0] % w) as f64,
                (pair[0] / w) as f64,
                (pair[1] % w) as f64,
                (pair[1] / w) as f64,
            );
            let steps = (bx - ax).abs().max((bz - az).abs()).ceil() as usize;
            for s in 1..=steps {
                let k = s as f64 / steps as f64;
                let c = (lerp(az, bz, k).round() as usize) * w + lerp(ax, bx, k).round() as usize;
                if *seg.last().unwrap() != c {
                    seg.push(c);
                }
            }
            net.add_path(
                &seg,
                level,
                h,
                ("incrocio", None),
                ("incrocio", Some(f.id.clone())),
            );
        }
    }

    // --- Arterie ---
    let cell_of = |pos: [f64; 2]| t.idx_abs(pos[0], pos[1]);
    let main = u
        .nuclei
        .iter()
        .find(|n| n.kind == "amministrativo")
        .or(u.nuclei.first());
    if let Some(main) = main {
        if let Some(mc) = cell_of(main.pos) {
            net.node(mc, "nucleo", Some(main.id.clone()));
            let mut targets: Vec<(usize, &str, String)> = Vec::new();
            for g in u.gates {
                if let Some(c) = cell_of(g.pos) {
                    targets.push((c, "porta", g.id.clone()));
                }
            }
            for nu in u.nuclei.iter().filter(|n| n.id != main.id) {
                if let Some(c) = cell_of(nu.pos) {
                    targets.push((c, "nucleo", nu.id.clone()));
                }
            }
            for (c, kind, id) in &targets {
                let margin = (w.max(h) / 4).max(64);
                let r = router.route(0, *c, mc, margin, &net);
                if std::env::var("CA_DEBUG").is_ok() {
                    eprintln!("arteria {id}: {:?}", r.as_ref().map(|x| (x.0.len(), x.1)));
                }
                if let Some((path, _)) = r {
                    let path = router.straighten(0, &path, &net);
                    let k = net.add_path(
                        &path,
                        0,
                        h,
                        (kind, Some(id.clone())),
                        ("nucleo", Some(main.id.clone())),
                    );
                    if std::env::var("CA_DEBUG").is_ok() {
                        eprintln!("  archi {k}");
                    }
                }
            }
            // collegamento tra nuclei secondari vicini
            let sec: Vec<(usize, String)> = u
                .nuclei
                .iter()
                .filter(|n| n.id != main.id)
                .filter_map(|n| cell_of(n.pos).map(|c| (c, n.id.clone())))
                .collect();
            let d2 = |a: usize, b: usize| {
                let (dx, dz) = (
                    (a % w) as f64 - (b % w) as f64,
                    (a / w) as f64 - (b / w) as f64,
                );
                dx * dx + dz * dz
            };
            for (k, (c, id)) in sec.iter().enumerate() {
                let nearest = sec
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != k)
                    .min_by(|a, b| {
                        d2(*c, a.1 .0)
                            .partial_cmp(&d2(*c, b.1 .0))
                            .unwrap()
                            .then(a.0.cmp(&b.0))
                    });
                if let Some((j, (c2, id2))) = nearest {
                    if j > k
                        || sec
                            .iter()
                            .enumerate()
                            .filter(|(q, _)| *q != j)
                            .min_by(|a, b| {
                                d2(*c2, a.1 .0)
                                    .partial_cmp(&d2(*c2, b.1 .0))
                                    .unwrap()
                                    .then(a.0.cmp(&b.0))
                            })
                            .map(|x| x.0)
                            != Some(k)
                    {
                        if let Some((path, _)) = router.route(0, *c, *c2, 64, &net) {
                            let path = router.straighten(0, &path, &net);
                            net.add_path(
                                &path,
                                0,
                                h,
                                ("nucleo", Some(id.clone())),
                                ("nucleo", Some(id2.clone())),
                            );
                        }
                    }
                }
            }
        }
    }

    // --- Punti per le secondarie e i vicoli ---
    let mut pts: Vec<Pt> = Vec::new();
    // punti fissi lungo la rete già tracciata (arterie, strade fisse), ogni ~passo locale
    for e in net.edges.iter().flatten() {
        let mut acc = f64::INFINITY;
        for (k, &c) in e.cells.iter().enumerate() {
            let s = spacing_at(c);
            if k > 0 {
                let pc = e.cells[k - 1];
                let (dx, dz) = (
                    (c % w) as f64 - (pc % w) as f64,
                    (c / w) as f64 - (pc / w) as f64,
                );
                acc += (dx * dx + dz * dz).sqrt();
            }
            if acc >= s * 0.8 && in_city[c] {
                pts.push(Pt {
                    cell: c,
                    x: (c % w) as f64 + 0.5,
                    z: (c / w) as f64 + 0.5,
                    spacing: s,
                    alley: false,
                    fixed: true,
                    district: None,
                });
                acc = 0.0;
            }
        }
    }
    for &c in &net.node_cell {
        if in_city[c] && !pts.iter().any(|q| q.cell == c) {
            pts.push(Pt {
                cell: c,
                x: (c % w) as f64 + 0.5,
                z: (c / w) as f64 + 0.5,
                spacing: spacing_at(c),
                alley: false,
                fixed: true,
                district: None,
            });
        }
    }

    const B: f64 = 16.0;
    let bw = (w as f64 / B).ceil() as usize + 1;
    let bh = (h as f64 / B).ceil() as usize + 1;
    let mut buckets: Vec<Vec<usize>> = vec![vec![]; bw * bh];
    let bucket = |x: f64, z: f64| (z / B) as usize * bw + (x / B) as usize;
    for (k, q) in pts.iter().enumerate() {
        buckets[bucket(q.x, q.z)].push(k);
    }
    let free = |pts: &Vec<Pt>, buckets: &Vec<Vec<usize>>, x: f64, z: f64, r: f64| -> bool {
        let rb = (r / B).ceil() as i64;
        let (cx, cz) = ((x / B) as i64, (z / B) as i64);
        for bz in (cz - rb).max(0)..=(cz + rb).min(bh as i64 - 1) {
            for bx in (cx - rb).max(0)..=(cx + rb).min(bw as i64 - 1) {
                for &k in &buckets[bz as usize * bw + bx as usize] {
                    let q = &pts[k];
                    let rr = r.min(q.spacing.max(r * 0.5));
                    if (q.x - x).powi(2) + (q.z - z).powi(2) < rr * rr {
                        return false;
                    }
                }
            }
        }
        true
    };
    let usable = |i: usize| {
        in_city[i] && !blocked[i] && u.density.data[i] > 0 && t.water_kind.data[i] == water::NESSUNA
    };

    // forma, centro e angolo della griglia per quartiere (per tenere solo i collegamenti coerenti)
    let mut shapes: Vec<(String, f64, f64, f64)> =
        vec![(String::new(), 0.0, 0.0, 0.0); u.districts.len()];
    for (dk, d) in u.districts.iter().enumerate() {
        let dseed = u64::from_str_radix(&d.seed, 16).unwrap_or(dk as u64);
        let mut rng = Rng::new(dseed);
        let cells: Vec<usize> = (0..n)
            .filter(|&i| u.district.data[i] as usize == dk)
            .collect();
        if cells.is_empty() {
            continue;
        }
        let nucleus = u.nuclei.iter().find(|nu| nu.id == d.nucleus);
        let (ncx, ncz) = nucleus
            .map(|nu| {
                (
                    nu.pos[0] - t.origin[0] as f64,
                    nu.pos[1] - t.origin[1] as f64,
                )
            })
            .unwrap_or(((cells[0] % w) as f64, (cells[0] / w) as f64));
        // Candidati secondo la forma. `scale` < 1 infittisce (vicoli) mantenendo lo stesso disegno.
        let grid_ang = p
            .grid_angle
            .map(|g| g.to_radians())
            .unwrap_or_else(|| rng.range_f64(0.0, std::f64::consts::FRAC_PI_2));
        let gen_cand = |scale: f64, rng: &mut Rng, cells: &[usize]| -> Vec<(f64, f64)> {
            let mut cand: Vec<(f64, f64)> = Vec::new();
            match d.form.as_str() {
                "radiale" => {
                    let s0 = p.spacing.center.max(6.0) * scale;
                    let mut r = s0 * 0.8;
                    let maxr = (d.area as f64 / std::f64::consts::PI).sqrt() * 2.5;
                    while r < maxr {
                        let probe = t
                            .idx_abs(ncx + r + t.origin[0] as f64, ncz + t.origin[1] as f64)
                            .filter(|&i| in_city[i]);
                        let s = probe.map(spacing_at).unwrap_or(p.spacing.edge) * scale;
                        // raggi: numero costante per anello, scelto sul primo anello, raddoppiato quando
                        // l'arco diventa il doppio del passo (come nelle piante radiali storiche)
                        let k = ((std::f64::consts::TAU * r / s).round() as usize).max(6);
                        let k = k.next_power_of_two().max(8).min(256);
                        let k = if (std::f64::consts::TAU * r / k as f64) < s * 0.7 {
                            k / 2
                        } else {
                            k
                        };
                        for j in 0..k {
                            let a = std::f64::consts::TAU * j as f64 / k as f64;
                            cand.push((ncx + r * libm::cos(a), ncz + r * libm::sin(a)));
                        }
                        r += s.max(4.0);
                    }
                }
                "ortogonale" => {
                    let s = lerp(p.spacing.edge, p.spacing.center, d.mean_density).max(6.0) * scale;
                    let (ca, sa) = (libm::cos(grid_ang), libm::sin(grid_ang));
                    let ext = (w.max(h)) as f64;
                    let k = (ext / s).ceil() as i64;
                    for a in -k..=k {
                        for b in -k..=k {
                            let (u0, v0) = (a as f64 * s, b as f64 * s);
                            let (x, z) = (ncx + u0 * ca - v0 * sa, ncz + u0 * sa + v0 * ca);
                            if x >= 0.0
                                && z >= 0.0
                                && x < w as f64
                                && z < h as f64
                                && u.district.data[z as usize * w + x as usize] as usize == dk
                            {
                                cand.push((x, z));
                            }
                        }
                    }
                }
                _ => {
                    // organico: lanci casuali, accettati se lontani abbastanza
                    let smin = (p.spacing.center * scale).max(5.0);
                    let tries = (cells.len() as f64 / (smin * smin) * 6.0) as usize + 8;
                    for _ in 0..tries {
                        let c = cells[rng.below(cells.len() as u64) as usize];
                        cand.push(((c % w) as f64 + rng.f64(), (c / w) as f64 + rng.f64()));
                    }
                }
            }
            cand
        };
        let structured = d.form == "radiale" || d.form == "ortogonale";
        shapes[dk] = (d.form.clone(), ncx, ncz, grid_ang);
        let cand = gen_cand(1.0, &mut rng, &cells);
        let ncand = cand.len();
        let before = pts.len();
        for (x, z) in cand {
            if x < 0.0 || z < 0.0 || x >= w as f64 || z >= h as f64 {
                continue;
            }
            let c = z as usize * w + x as usize;
            if u.district.data[c] as usize != dk || !usable(c) {
                continue;
            }
            let s = spacing_at(c);
            // nelle forme regolari i punti sono già distanziati: si controlla solo la vicinanza
            // con altri punti (es. quelli sulle arterie)
            let r = if structured { s * 0.45 } else { s * 0.85 };
            if free(&pts, &buckets, x, z, r) {
                buckets[bucket(x, z)].push(pts.len());
                pts.push(Pt {
                    cell: c,
                    x,
                    z,
                    spacing: s,
                    alley: false,
                    fixed: false,
                    district: Some(dk),
                });
            }
        }
        if std::env::var("CA_DEBUG").is_ok() {
            eprintln!(
                "quartiere {} ({}): {} candidati, {} punti",
                d.id,
                d.form,
                ncand,
                pts.len() - before
            );
        }
        // vicoli: punti più fitti dove la densità è alta, con lo stesso disegno del quartiere
        let thr = (p.alley_min_density * 255.0) as u8;
        let dense: Vec<usize> = cells
            .iter()
            .copied()
            .filter(|&c| u.density.data[c] >= thr && usable(c))
            .collect();
        if !dense.is_empty() {
            for (x, z) in gen_cand(p.alley_spacing, &mut rng, &dense) {
                if x < 0.0 || z < 0.0 || x >= w as f64 || z >= h as f64 {
                    continue;
                }
                let c = z as usize * w + x as usize;
                if u.density.data[c] < thr || !usable(c) || u.district.data[c] as usize != dk {
                    continue;
                }
                let s = spacing_at(c) * p.alley_spacing;
                let r = if structured { s * 0.45 } else { s };
                if free(&pts, &buckets, x, z, r) {
                    buckets[bucket(x, z)].push(pts.len());
                    pts.push(Pt {
                        cell: c,
                        x,
                        z,
                        spacing: s,
                        alley: true,
                        fixed: false,
                        district: Some(dk),
                    });
                }
            }
        }
    }

    // --- Grafo di Gabriel tra punti vicini ---
    let mut cand_edges: Vec<(f64, usize, usize)> = Vec::new();
    let mut spare_edges: Vec<(f64, usize, usize)> = Vec::new();
    for (a, pa) in pts.iter().enumerate() {
        let r = 2.2 * pa.spacing.max(8.0);
        let rb = (r / B).ceil() as i64;
        let (cx, cz) = ((pa.x / B) as i64, (pa.z / B) as i64);
        for bz in (cz - rb).max(0)..=(cz + rb).min(bh as i64 - 1) {
            for bx in (cx - rb).max(0)..=(cx + rb).min(bw as i64 - 1) {
                for &b in &buckets[bz as usize * bw + bx as usize] {
                    if b <= a {
                        continue;
                    }
                    let pb = &pts[b];
                    let d2 = (pa.x - pb.x).powi(2) + (pa.z - pb.z).powi(2);
                    let lim = 2.2 * pa.spacing.max(pb.spacing);
                    if d2 > lim * lim || d2 < 1.0 || (pa.fixed && pb.fixed) {
                        continue;
                    }
                    // Forme regolari: grafo di Gabriel (nessun punto nel cerchio di diametro ab).
                    // Organico: grafo dei vicini relativi (nessun punto più vicino ad a e a b di
                    // quanto lo siano tra loro), che non contiene triangoli: maglie a 4-6 lati.
                    let organic = !is_structured(&shapes, pa) && !is_structured(&shapes, pb);
                    let (mx, mz) = ((pa.x + pb.x) / 2.0, (pa.z + pb.z) / 2.0);
                    let rr = if organic { d2 } else { d2 / 4.0 };
                    let rq = (rr.sqrt() / B).ceil() as i64;
                    let (qx, qz) = ((mx / B) as i64, (mz / B) as i64);
                    // per l'organico si controllano entrambe le condizioni: il grafo dei vicini
                    // relativi dà la maglia, gli archi solo-Gabriel servono a chiudere i vicoli ciechi
                    let (mut ok, mut gab_ok) = (true, true);
                    for zz in (qz - rq).max(0)..=(qz + rq).min(bh as i64 - 1) {
                        for xx in (qx - rq).max(0)..=(qx + rq).min(bw as i64 - 1) {
                            for &c in &buckets[zz as usize * bw + xx as usize] {
                                if c == a || c == b {
                                    continue;
                                }
                                let pc = &pts[c];
                                let in_circle = (pc.x - mx).powi(2) + (pc.z - mz).powi(2)
                                    <= d2 / 4.0 * (1.0 + 1e-6);
                                if in_circle {
                                    gab_ok = false;
                                }
                                let blocks = if organic {
                                    let da = (pc.x - pa.x).powi(2) + (pc.z - pa.z).powi(2);
                                    let db = (pc.x - pb.x).powi(2) + (pc.z - pb.z).powi(2);
                                    da.max(db) < d2 * (1.0 - 1e-9)
                                } else {
                                    in_circle
                                };
                                if blocks {
                                    ok = false;
                                }
                            }
                            if !ok && !gab_ok {
                                break;
                            }
                        }
                    }
                    if ok && fits_form(&shapes, pa, pb) {
                        cand_edges.push((d2.sqrt(), a, b));
                    } else if organic && gab_ok {
                        spare_edges.push((d2.sqrt(), a, b));
                    }
                }
            }
        }
    }
    cand_edges.sort_by(|x, y| {
        x.0.partial_cmp(&y.0)
            .unwrap()
            .then(x.1.cmp(&y.1))
            .then(x.2.cmp(&y.2))
    });

    // Albero ricoprente minimo: questi collegamenti non si tolgono mai.
    let mut parent: Vec<usize> = (0..pts.len()).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    // i punti fissi sono già collegati tra loro dalla rete
    let first_fixed = pts.iter().position(|q| q.fixed);
    if let Some(f0) = first_fixed {
        for k in 0..pts.len() {
            if pts[k].fixed {
                let (ra, rb) = (find(&mut parent, k), find(&mut parent, f0));
                parent[ra] = rb;
            }
        }
    }
    let mut prune_rng = Rng::new(ca_core::rng::derive_seed(seed, &["roads", "prune"]));
    let mut chosen: Vec<(usize, usize, usize)> = Vec::new(); // (livello, a, b)
    for &(_, a, b) in &cand_edges {
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        let tree = ra != rb;
        if tree {
            parent[ra] = rb;
        }
        let dens = (u.density.data[pts[a].cell].min(u.density.data[pts[b].cell])) as f64 / 255.0;
        let roll = prune_rng.f64();
        if !tree && roll < p.prune * (1.0 - 0.5 * dens) {
            continue;
        }
        let level = if pts[a].alley || pts[b].alley { 2 } else { 1 };
        chosen.push((level, a, b));
    }
    // Vicoli ciechi: un punto con un solo collegamento ne riceve un secondo (il più corto
    // tra quelli di Gabriel scartati) che formi almeno 70 gradi col primo. Chiude le maglie.
    spare_edges.sort_by(|x, y| {
        x.0.partial_cmp(&y.0)
            .unwrap()
            .then(x.1.cmp(&y.1))
            .then(x.2.cmp(&y.2))
    });
    let mut adj: Vec<Vec<usize>> = vec![vec![]; pts.len()];
    for &(_, a, b) in &chosen {
        adj[a].push(b);
        adj[b].push(a);
    }
    let mut spare_of: Vec<Vec<usize>> = vec![vec![]; pts.len()];
    for (k, &(_, a, b)) in spare_edges.iter().enumerate() {
        spare_of[a].push(k);
        spare_of[b].push(k);
    }
    for k in 0..pts.len() {
        if pts[k].fixed || adj[k].len() != 1 {
            continue;
        }
        let nb = adj[k][0];
        let (ux, uz) = (pts[nb].x - pts[k].x, pts[nb].z - pts[k].z);
        for &e in &spare_of[k] {
            let (_, a, b) = spare_edges[e];
            let o = if a == k { b } else { a };
            if adj[k].contains(&o) {
                continue;
            }
            let (vx, vz) = (pts[o].x - pts[k].x, pts[o].z - pts[k].z);
            let cos = (ux * vx + uz * vz)
                / ((ux * ux + uz * uz).sqrt() * (vx * vx + vz * vz).sqrt()).max(1e-9);
            if cos <= 70f64.to_radians().cos() {
                let level = if pts[k].alley || pts[o].alley { 2 } else { 1 };
                chosen.push((level, k, o));
                adj[k].push(o);
                adj[o].push(k);
                break;
            }
        }
    }
    if std::env::var("CA_DEBUG").is_ok() {
        let d1 = (0..pts.len())
            .filter(|&k| !pts[k].fixed && adj[k].len() == 1)
            .count();
        eprintln!(
            "punti {} archi {} riserva {} ancora ciechi {}",
            pts.len(),
            chosen.len(),
            spare_edges.len(),
            d1
        );
    }
    chosen.sort_by_key(|&(l, _, _)| l);

    for (level, a, b) in chosen {
        let (ca, cb) = (pts[a].cell, pts[b].cell);
        let dist = ((pts[a].x - pts[b].x).powi(2) + (pts[a].z - pts[b].z).powi(2)).sqrt();
        let margin = (dist * 0.6) as usize + 8;
        let Some((path, cost)) = router.route(level, ca, cb, margin, &net) else {
            continue;
        };
        if cost as f64 > dist * 4.0 {
            continue; // troppo tortuosa: meglio niente
        }
        let path = router.straighten(level, &path, &net);
        net.add_path(&path, level, h, ("incrocio", None), ("incrocio", None));
    }

    // --- Uscita ---
    let ground = |c: usize| round2(t.ground_s[c] as f64);
    let mut used = vec![false; net.node_cell.len()];
    for e in net.edges.iter().flatten() {
        used[e.a] = true;
        used[e.b] = true;
    }
    let mut node_id = vec![String::new(); net.node_cell.len()];
    let mut nodes = Vec::new();
    for (k, &c) in net.node_cell.iter().enumerate() {
        if !used[k] {
            continue;
        }
        node_id[k] = format!("n{}", nodes.len() + 1);
        let pos = t.abs_of(c);
        nodes.push(RoadNode {
            id: node_id[k].clone(),
            pos,
            y: ground(c),
            kind: net.node_kind[k].0.clone(),
            r#ref: net.node_kind[k].1.clone(),
        });
    }
    let mut edges = Vec::new();
    let mut stats: BTreeMap<String, LevelStats> = LEVELS
        .iter()
        .map(|l| {
            (
                l.to_string(),
                LevelStats {
                    count: 0,
                    length: 0.0,
                    bridges: 0,
                },
            )
        })
        .collect();
    for e in net.edges.iter().flatten() {
        let pts2: Vec<[f64; 2]> = e.cells.iter().map(|&c| t.abs_of(c)).collect();
        let keep = simplify(&pts2, p.simplify);
        let polyline: Vec<[f64; 3]> = keep
            .iter()
            .map(|&k| [pts2[k][0], pts2[k][1], ground(e.cells[k])])
            .collect();
        let mut length = 0.0;
        let mut maxg: f64 = 0.0;
        for k in 1..e.cells.len() {
            let (a, b) = (e.cells[k - 1], e.cells[k]);
            let (dx, dz) = (
                (a % w) as f64 - (b % w) as f64,
                (a / w) as f64 - (b / w) as f64,
            );
            length += (dx * dx + dz * dz).sqrt();
        }
        let span = 4;
        let mut k = 0;
        while k + span < e.cells.len() {
            let (a, b) = (e.cells[k], e.cells[k + span]);
            let (dx, dz) = (
                (a % w) as f64 - (b % w) as f64,
                (a / w) as f64 - (b / w) as f64,
            );
            let d = (dx * dx + dz * dz).sqrt().max(1.0);
            maxg = maxg.max((t.ground_s[b] - t.ground_s[a]).abs() as f64 / d);
            k += 1;
        }
        let bridge = e
            .cells
            .iter()
            .any(|&c| t.water_kind.data[c] != water::NESSUNA);
        let mid = e.cells[e.cells.len() / 2];
        let dist_k = (u.district.data[mid] != 255).then(|| u.district.data[mid] as usize);
        let district = dist_k
            .and_then(|k| u.districts.get(k))
            .map(|d| d.id.clone());
        // larghezza: densità media lungo il tracciato e, per le secondarie, lunghezza
        // (le strade lunghe attraversano il quartiere), più una piccola variazione
        let dens = e
            .cells
            .iter()
            .map(|&c| u.density.data[c] as f64)
            .sum::<f64>()
            / e.cells.len() as f64
            / 255.0;
        let jit = hash2_f64(seed ^ 0x57_1d_74, (mid % w) as i64, (mid / w) as i64) - 0.5;
        let f = match e.level {
            0 => dens + 0.2 * jit,
            _ => {
                0.55 * dens
                    + 0.45 * (length / (2.5 * p.spacing.center.max(1.0))).min(1.0)
                    + 0.3 * jit
            }
        }
        .clamp(0.0, 1.0);
        let (w0, w1) = (
            p.width.get(e.level),
            p.width_max.get(e.level).max(p.width.get(e.level)),
        );
        let mut width = lerp(w0 as f64, w1 as f64, f).round() as u32;
        let market = dist_k
            .and_then(|k| u.districts.get(k))
            .is_some_and(|d| d.kind == "commerciale");
        if market && e.level > 0 {
            width += p.market_width;
        }
        let level = LEVELS[e.level].to_string();
        let st = stats.get_mut(&level).unwrap();
        st.count += 1;
        st.length = round2(st.length + length);
        st.bridges += bridge as usize;
        edges.push(RoadEdge {
            id: format!("e{}", edges.len() + 1),
            a: node_id[e.a].clone(),
            b: node_id[e.b].clone(),
            width,
            level,
            district,
            length: round2(length),
            max_grade: round2(maxg),
            bridge,
            polyline,
        });
    }
    RoadsResult {
        nodes,
        edges,
        stats,
    }
}
