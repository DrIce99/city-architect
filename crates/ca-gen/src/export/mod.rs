//! Esportazione nel mondo: scrive direttamente nei file region.
//!
//! Strade pavimentate e spianate (ponti sull'acqua), mura con torri e porte, terrazzamenti
//! sotto gli edifici e un guscio semplice per ogni edificio (muri, solai, finestre, porta,
//! scala a pioli, tetto a padiglione), con la forma dell'impronta. Il mondo di partenza non si tocca: le region modificate
//! vanno in una cartella a parte, da copiare nel mondo dopo un backup.

use crate::buildings::{cheb_depth, Building};
use crate::ctx::TerrainCtx;
use crate::lots::{kind, rasterize_roads_w};
use crate::roads::RoadEdge;
use crate::walls::{cell as wall_cell, Walls};
use ca_core::bundle::TerrainBundle;
use ca_core::rng::hash2;
use ca_core::{Raster, Result};
use ca_mca::edit::{BlockState, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExportParams {
    /// Cartella del mondo (o direttamente la sua cartella `region`) da cui leggere i chunk.
    /// Vuoto = `world` accanto a city.json.
    pub world: String,
    /// Dove scrivere le region modificate, relativo al progetto.
    pub output: String,
    /// Blocchi liberati sopra strade, mura ed edifici (alberi, terreno in eccesso).
    pub clear_height: i32,
    pub wall_height: i32,
    /// Quanto le torri superano le mura.
    pub tower_extra: i32,
    pub tower_size: i32,
    /// Altezza libera sotto l'arco delle porte.
    pub gate_clearance: i32,
    pub roads: bool,
    pub walls: bool,
    pub terraces: bool,
    pub buildings: bool,
    /// Materiali: chiave → blocco (es. "arteria": "minecraft:stone_bricks").
    pub materials: BTreeMap<String, String>,
}

impl Default for ExportParams {
    fn default() -> Self {
        let m: BTreeMap<String, String> = [
            ("arteria", "minecraft:stone_bricks"),
            ("secondaria", "minecraft:cobblestone"),
            ("vicolo", "minecraft:cobblestone"),
            ("vicolo_alt", "minecraft:mossy_cobblestone"),
            ("piazza", "minecraft:polished_andesite"),
            ("ronda", "minecraft:dirt_path"),
            ("ponte", "minecraft:spruce_planks"),
            ("riempimento", "minecraft:dirt"),
            ("contenimento", "minecraft:cobblestone"),
            ("mura", "minecraft:stone_bricks"),
            ("fondazione", "minecraft:cobblestone"),
            ("pavimento", "minecraft:spruce_planks"),
            ("muro_terra", "minecraft:cobblestone"),
            ("muro_terra_bottega", "minecraft:stone_bricks"),
            ("muro_piani", "minecraft:oak_planks"),
            ("angolo", "minecraft:stripped_spruce_log"),
            ("finestra", "minecraft:glass"),
            ("tetto", "minecraft:spruce_stairs"),
            ("colmo", "minecraft:spruce_planks"),
            ("porta", "minecraft:oak_door"),
            ("scala", "minecraft:ladder"),
            ("prato", "minecraft:grass_block"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        ExportParams {
            world: String::new(),
            output: "export/region".into(),
            clear_height: 40,
            wall_height: 8,
            tower_extra: 4,
            tower_size: 5,
            gate_clearance: 5,
            roads: true,
            walls: true,
            terraces: true,
            buildings: true,
            materials: m,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ExportConfig {
    pub params: ExportParams,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct ExportStats {
    pub road_cells: usize,
    pub bridge_cells: usize,
    pub wall_cells: usize,
    pub towers: usize,
    pub buildings: usize,
    pub blocks_set: u64,
    pub regions: Vec<String>,
    /// chunk che servivano ma non esistono nel mondo (non pregenerati): lì non si è scritto nulla
    pub missing_chunks: usize,
}

pub struct ExportInput<'a> {
    pub kind: &'a Raster<u8>,
    pub lot: &'a Raster<u16>,
    pub edges: &'a [RoadEdge],
    pub wall: &'a Raster<u8>,
    pub walls: &'a Walls,
    pub buildings: &'a [Building],
}

struct Mat<'a>(&'a BTreeMap<String, String>);
impl Mat<'_> {
    fn get(&self, k: &str) -> BlockState {
        let name = self
            .0
            .get(k)
            .cloned()
            .or_else(|| ExportParams::default().materials.get(k).cloned())
            .unwrap_or_else(|| "minecraft:stone".into());
        let b = BlockState::new(&name);
        // proprietà di base per i blocchi che le richiedono
        if b.name.ends_with("_log") || b.name.ends_with("_wood") {
            b.with("axis", "y")
        } else if b.name == "minecraft:grass_block" {
            b.with("snowy", "false")
        } else {
            b
        }
    }
}

/// Svuota la colonna sopra `y` fino a `y + h` (solo i blocchi non d'aria).
fn clear_above(wd: &mut World, x: i32, y: i32, z: i32, h: i32) -> Result<()> {
    let air = BlockState::air();
    for yy in y + 1..=y + h {
        if !wd.get(x, yy, z)?.is_air() {
            wd.set(x, yy, z, &air)?;
        }
    }
    Ok(())
}

fn fill(wd: &mut World, x: i32, y0: i32, y1: i32, z: i32, b: &BlockState) -> Result<()> {
    for y in y0..=y1 {
        wd.set(x, y, z, b)?;
    }
    Ok(())
}

pub fn export(
    t: &TerrainCtx,
    u: &ExportInput,
    cfg: &ExportConfig,
    wd: &mut World,
) -> Result<ExportStats> {
    let p = &cfg.params;
    let m = Mat(&p.materials);
    let (w, h) = (t.w, t.h);
    let (ox, oz) = (t.origin[0], t.origin[1]);
    let b = &t.bundle;
    let mut st = ExportStats::default();
    let (lvl, _) = rasterize_roads_w(t, u.edges);
    let ry = |i: usize| t.ground_s[i].round() as i32;
    let air = BlockState::air();

    // --- terrazzamenti sotto gli edifici: impronta + una cella, dentro il lotto ---
    if p.terraces {
        for bd in u.buildings {
            let inner_set: BTreeSet<(i32, i32)> = bd.cells().into_iter().collect();
            let mut ring: BTreeSet<(i32, i32)> = BTreeSet::new();
            for &(x, z) in &inner_set {
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        if !inner_set.contains(&(x + dx, z + dz)) {
                            ring.insert((x + dx, z + dz));
                        }
                    }
                }
            }
            for (ax, az) in inner_set.iter().chain(ring.iter()).copied() {
                {
                    let (cx, cz) = (ax - ox, az - oz);
                    if cx < 0 || cz < 0 || cx >= w as i32 || cz >= h as i32 {
                        continue;
                    }
                    let i = cz as usize * w + cx as usize;
                    let inner = inner_set.contains(&(ax, az));
                    if !inner && u.kind.data[i] != kind::LOTTO && u.kind.data[i] != kind::CORTILE {
                        continue;
                    }
                    let g = b.ground_y(i);
                    let y = bd.base_y;
                    if g < y {
                        // riempimento; sul bordo muro di contenimento
                        let f = if inner {
                            m.get("riempimento")
                        } else {
                            m.get("contenimento")
                        };
                        fill(wd, ax, g + 1, y - 1, az, &f)?;
                    }
                    let top = if inner || g < y - 1 {
                        m.get("contenimento")
                    } else {
                        m.get("prato")
                    };
                    let top = if inner { m.get("fondazione") } else { top };
                    wd.set(ax, y, az, &top)?;
                    clear_above(wd, ax, y, az, p.clear_height)?;
                }
            }
        }
    }

    // --- strade, piazze, via di ronda, ponti ---
    if p.roads {
        for i in 0..w * h {
            let k = u.kind.data[i];
            let wc = u.wall.data[i];
            let is_road = k == kind::STRADA
                || k == kind::PIAZZA
                || wc == wall_cell::RONDA
                || wc == wall_cell::PORTA;
            if !is_road || wc == wall_cell::MURA {
                continue;
            }
            let (x, z) = ((i % w) as i32 + ox, (i / w) as i32 + oz);
            let g = b.ground_y(i);
            let mut y = ry(i);
            let wet = b.water_y(i).filter(|&wy| wy >= g);
            let surf = if let Some(wy) = wet {
                y = y.max(wy + 1);
                st.bridge_cells += 1;
                m.get("ponte")
            } else if k == kind::PIAZZA {
                m.get("piazza")
            } else if wc == wall_cell::RONDA {
                m.get("ronda")
            } else {
                match lvl.data[i] {
                    1 => m.get("arteria"),
                    2 => m.get("secondaria"),
                    _ => {
                        if hash2(0x51ab, x as i64, z as i64) % 3 == 0 {
                            m.get("vicolo_alt")
                        } else {
                            m.get("vicolo")
                        }
                    }
                }
            };
            if wet.is_none() && g < y - 1 {
                fill(wd, x, g + 1, y - 1, z, &m.get("riempimento"))?;
            }
            wd.set(x, y, z, &surf)?;
            clear_above(wd, x, y, z, p.clear_height)?;
            st.road_cells += 1;
        }
    }

    // --- mura, porte, torri ---
    if p.walls && u.walls.mode != "nessuna" {
        let mat = m.get("mura");
        for i in 0..w * h {
            let wc = u.wall.data[i];
            if wc != wall_cell::MURA && wc != wall_cell::PORTA {
                continue;
            }
            let (x, z) = ((i % w) as i32 + ox, (i / w) as i32 + oz);
            let top = ry(i) + p.wall_height;
            if wc == wall_cell::MURA {
                let g = b.ground_y(i);
                fill(wd, x, g.min(ry(i)) - 2, top, z, &mat)?;
                // merlatura
                if (x + z).rem_euclid(2) == 0 {
                    wd.set(x, top + 1, z, &mat)?;
                }
                clear_above(wd, x, top + 1, z, p.clear_height)?;
                st.wall_cells += 1;
            } else {
                // arco sopra la strada
                let y = ry(i);
                for yy in y + 1..y + p.gate_clearance.max(3) {
                    wd.set(x, yy, z, &air)?;
                }
                fill(wd, x, y + p.gate_clearance.max(3), top, z, &mat)?;
            }
        }
        let half = p.tower_size.max(3) / 2;
        for tw in &u.walls.towers {
            let (tx, tz) = (tw[0].floor() as i32, tw[1].floor() as i32);
            let mut top = i32::MIN;
            let mut low = i32::MAX;
            let mut cells = Vec::new();
            for dz in -half..=half {
                for dx in -half..=half {
                    let (cx, cz) = (tx + dx - ox, tz + dz - oz);
                    if cx < 0 || cz < 0 || cx >= w as i32 || cz >= h as i32 {
                        continue;
                    }
                    let i = cz as usize * w + cx as usize;
                    if b.water_y(i).is_some() || u.kind.data[i] == kind::STRADA {
                        continue;
                    }
                    top = top.max(ry(i) + p.wall_height + p.tower_extra);
                    low = low.min(b.ground_y(i) - 2);
                    cells.push((tx + dx, tz + dz, dx.abs() == half || dz.abs() == half));
                }
            }
            if cells.is_empty() {
                continue;
            }
            for &(x, z, edge) in &cells {
                fill(wd, x, low, top, z, &mat)?;
                if edge && (x + z).rem_euclid(2) == 0 {
                    wd.set(x, top + 1, z, &mat)?;
                }
                clear_above(wd, x, top + 1, z, p.clear_height)?;
            }
            st.towers += 1;
        }
    }

    // --- gusci degli edifici ---
    if p.buildings {
        for bd in u.buildings {
            shell(wd, bd, &m, p, b)?;
            st.buildings += 1;
        }
    }
    st.blocks_set = wd.blocks_set;
    st.missing_chunks = wd.missing_chunks.len();
    Ok(st)
}

const DIRS: [(i32, i32); 4] = [(0, -1), (0, 1), (1, 0), (-1, 0)];

fn dir_name(d: (i32, i32)) -> &'static str {
    match d {
        (0, -1) => "north",
        (0, 1) => "south",
        (1, 0) => "east",
        _ => "west",
    }
}

/// Senso antiorario visto dall'alto (nord → ovest → sud → est).
fn ccw(d: (i32, i32)) -> (i32, i32) {
    (d.1, -d.0)
}

/// Forma di una scala come la calcola il gioco, guardando le scale vicine alla stessa quota.
fn stair_shape(f: &BTreeMap<(i32, i32), (i32, i32)>, c: (i32, i32), d: (i32, i32)) -> &'static str {
    let can_take = |face: (i32, i32)| f.get(&(c.0 + face.0, c.1 + face.1)) != Some(&d);
    if let Some(&d2) = f.get(&(c.0 + d.0, c.1 + d.1)) {
        if (d2.0 == 0) != (d.0 == 0) && can_take((-d2.0, -d2.1)) {
            return if d2 == ccw(d) {
                "outer_left"
            } else {
                "outer_right"
            };
        }
    }
    if let Some(&d3) = f.get(&(c.0 - d.0, c.1 - d.1)) {
        if (d3.0 == 0) != (d.0 == 0) && can_take(d3) {
            return if d3 == ccw(d) {
                "inner_left"
            } else {
                "inner_right"
            };
        }
    }
    "straight"
}

/// Piani oltre i quali il tetto a padiglione si appiattisce.
const ROOF_CAP: u32 = 7;

fn shell(
    wd: &mut World,
    bd: &Building,
    m: &Mat,
    p: &ExportParams,
    _b: &TerrainBundle,
) -> Result<()> {
    let [x0, z0, x1, z1] = bd.footprint;
    let (lw, lh) = ((x1 - x0 + 1) as usize, (z1 - z0 + 1) as usize);
    let cells = bd.cells();
    let mut mask = vec![false; lw * lh];
    for &(x, z) in &cells {
        mask[(z - z0) as usize * lw + (x - x0) as usize] = true;
    }
    let li = |x: i32, z: i32| -> Option<usize> {
        (x >= x0 && x <= x1 && z >= z0 && z <= z1)
            .then(|| (z - z0) as usize * lw + (x - x0) as usize)
    };
    let inm = |x: i32, z: i32| li(x, z).is_some_and(|i| mask[i]);
    // profondità: 1 = muro (un vicino su 8 fuori), 2+ = interno
    let depth = cheb_depth(lw, lh, &mask);
    let dep = |x: i32, z: i32| li(x, z).map_or(0, |i| depth[i]);
    let is_wall = |x: i32, z: i32| dep(x, z) == 1;

    let y0 = bd.base_y;
    let fh = (bd.height / bd.floors.max(1)).max(1) as i32;
    let top = y0 + bd.height as i32;
    let air = BlockState::air();
    let ground_wall = if bd.r#use == "bottega" || bd.r#use == "locanda" {
        m.get("muro_terra_bottega")
    } else {
        m.get("muro_terra")
    };
    let upper = m.get("muro_piani");
    let corner = m.get("angolo");
    let floor = m.get("pavimento");
    let window = m.get("finestra");
    let (dx, dz) = (bd.door[0], bd.door[1]);
    let roof_top = top + ROOF_CAP as i32 + 1;

    // pilastri d'angolo: dove il muro gira e almeno un lato prosegue dritto per 2 blocchi
    let is_corner = |x: i32, z: i32| -> bool {
        if !is_wall(x, z) {
            return false;
        }
        let wn: Vec<(i32, i32)> = DIRS
            .iter()
            .copied()
            .filter(|d| is_wall(x + d.0, z + d.1))
            .collect();
        let straight = wn.len() == 2 && wn[0].0 == -wn[1].0 && wn[0].1 == -wn[1].1;
        if straight || wn.is_empty() {
            return false;
        }
        wn.iter()
            .any(|d| is_wall(x + 2 * d.0, z + 2 * d.1) && is_wall(x + 3 * d.0, z + 3 * d.1))
    };

    for &(x, z) in &cells {
        // pavimento e volume libero
        wd.set(x, y0, z, &floor)?;
        for y in y0 + 1..=roof_top {
            wd.set(x, y, z, &air)?;
        }
        let wall = is_wall(x, z);
        let post = is_corner(x, z);
        // lato esterno, se uno solo: lì le finestre
        let outs: Vec<(i32, i32)> = DIRS
            .iter()
            .copied()
            .filter(|d| !inm(x + d.0, z + d.1))
            .collect();
        for y in y0 + 1..top {
            let level = (y - y0 - 1) / fh;
            let in_floor = (y - y0) % fh == 0;
            if wall {
                let along = match outs.first() {
                    Some(d) if d.0 == 0 => x,
                    _ => z,
                };
                let win = !post
                    && outs.len() == 1
                    && (y - y0) % fh == 2
                    && along.rem_euclid(3) == 1
                    && !((x - dx).abs() <= 1 && (z - dz).abs() <= 1);
                let blk = if post {
                    &corner
                } else if win {
                    &window
                } else if level == 0 {
                    &ground_wall
                } else {
                    &upper
                };
                wd.set(x, y, z, blk)?;
            } else if in_floor {
                wd.set(x, y, z, &floor)?;
            }
        }
        // soffitto dell'ultimo piano
        wd.set(x, top, z, &floor)?;
    }

    // porta verso l'esterno
    let facing = match bd.facing.as_str() {
        "nord" => "north",
        "sud" => "south",
        "est" => "east",
        _ => "west",
    };
    let door = |half: &str| {
        m.get("porta")
            .with("facing", facing)
            .with("half", half)
            .with("hinge", "left")
            .with("open", "false")
            .with("powered", "false")
    };
    wd.set(dx, y0 + 1, dz, &door("lower"))?;
    wd.set(dx, y0 + 2, dz, &door("upper"))?;

    // scala a pioli contro un muro, la più lontana dalla porta, con il buco nei solai
    if bd.floors > 1 {
        let mut best: Option<(i32, (i32, i32), (i32, i32))> = None;
        for &(x, z) in &cells {
            if dep(x, z) < 2 || ((x - dx).abs() <= 2 && (z - dz).abs() <= 2) {
                continue;
            }
            for &d in &DIRS {
                if is_wall(x + d.0, z + d.1) && !is_corner(x + d.0, z + d.1) {
                    let far = (x - dx).abs() + (z - dz).abs();
                    if best.is_none_or(|b| far > b.0) {
                        // la scala guarda lontano dal muro
                        best = Some((far, (x, z), (-d.0, -d.1)));
                    }
                }
            }
        }
        if let Some((_, (lx, lz), lf)) = best {
            let ladder = m
                .get("scala")
                .with("facing", dir_name(lf))
                .with("waterlogged", "false");
            for y in y0 + 1..top {
                wd.set(lx, y, lz, &ladder)?;
            }
        }
    }

    // tetto a padiglione che segue l'impronta: ogni anello verso l'interno sale di uno;
    // oltre ROOF_CAP si appiattisce
    let roof = m.get("tetto");
    let ridge = m.get("colmo");
    let rd = |x: i32, z: i32| dep(x, z).min(ROOF_CAP);
    let mut by_level: BTreeMap<u32, BTreeMap<(i32, i32), (i32, i32)>> = BTreeMap::new();
    let mut ridges: Vec<(i32, i32, u32)> = Vec::new();
    for &(x, z) in &cells {
        let d = rd(x, z);
        let up = DIRS
            .iter()
            .copied()
            .find(|q| inm(x + q.0, z + q.1) && rd(x + q.0, z + q.1) > d)
            .or_else(|| {
                // angolo esterno: sale solo in diagonale, si prende il verso lungo z
                [(1, 1), (-1, 1), (1, -1), (-1, -1)]
                    .iter()
                    .find(|q| inm(x + q.0, z + q.1) && rd(x + q.0, z + q.1) > d)
                    .map(|q| (0, q.1))
            });
        match up {
            Some(f) => {
                by_level.entry(d).or_default().insert((x, z), f);
            }
            None => ridges.push((x, z, d)),
        }
    }
    for (d, lv) in &by_level {
        let y = top + *d as i32;
        for (&c, &f) in lv {
            let b = BlockState::new(&roof.name)
                .with("facing", dir_name(f))
                .with("half", "bottom")
                .with("shape", stair_shape(lv, c, f))
                .with("waterlogged", "false");
            wd.set(c.0, y, c.1, &b)?;
        }
    }
    for (x, z, d) in ridges {
        wd.set(x, top + d as i32, z, &ridge)?;
    }
    let _ = p;
    Ok(())
}

/// Mondo di prova: scrive in `out` i file region del terreno (pietra, terra, erba, acqua, alberi).
pub fn synth_world(bundle: &TerrainBundle, out: &Path) -> Result<Vec<String>> {
    let m = &bundle.meta;
    let mut wd = World::new(None);
    wd.create_missing = true;
    let (w, h) = (m.width, m.depth);
    let (ox, oz) = (m.origin[0], m.origin[1]);
    let stone = BlockState::new("stone");
    let dirt = BlockState::new("dirt");
    let grass = BlockState::new("grass_block").with("snowy", "false");
    let sand = BlockState::new("sand");
    let water = BlockState::new("water").with("level", "0");
    let log = BlockState::new("oak_log").with("axis", "y");
    let leaves = BlockState::new("oak_leaves")
        .with("distance", "1")
        .with("persistent", "true")
        .with("waterlogged", "false");
    for z in 0..h {
        for x in 0..w {
            let i = z * w + x;
            let (ax, az) = (x as i32 + ox, z as i32 + oz);
            let g = bundle.ground_y(i);
            fill(&mut wd, ax, g - 6, g - 4, az, &stone)?;
            fill(&mut wd, ax, g - 3, g - 1, az, &dirt)?;
            let wy = bundle.water_y(i);
            wd.set(ax, g, az, if wy.is_some() { &sand } else { &grass })?;
            if let Some(wy) = wy {
                fill(&mut wd, ax, g + 1, wy, az, &water)?;
            }
            let c = bundle.canopy.data[i];
            if c != 0 && wy.is_none() {
                let cy = c as i32 + m.min_y;
                wd.set(ax, cy, az, &leaves)?;
                wd.set(ax, cy - 1, az, &leaves)?;
                if hash2(0x7ee, ax as i64, az as i64) % 9 == 0 {
                    fill(&mut wd, ax, g + 1, cy - 1, az, &log)?;
                }
            }
        }
    }
    // biomi per chunk, dal centro del chunk
    let (cx0, cz0) = (ox.div_euclid(16), oz.div_euclid(16));
    let (cx1, cz1) = (
        (ox + w as i32 - 1).div_euclid(16),
        (oz + h as i32 - 1).div_euclid(16),
    );
    for cz in cz0..=cz1 {
        for cx in cx0..=cx1 {
            let (x, z) = (cx * 16 + 8 - ox, cz * 16 + 8 - oz);
            if x < 0 || z < 0 || x >= w as i32 || z >= h as i32 {
                continue;
            }
            let bi = bundle.biome.data[z as usize * w + x as usize] as usize;
            if let Some(name) = m.biomes.get(bi) {
                wd.set_chunk_biome(cx, cz, name)?;
            }
        }
    }
    wd.save(out)
}
