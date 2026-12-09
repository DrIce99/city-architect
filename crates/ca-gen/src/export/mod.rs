//! Esportazione nel mondo: scrive direttamente nei file region.
//!
//! Strade pavimentate e spianate (ponti sull'acqua), mura con torri e porte, terrazzamenti
//! sotto gli edifici e un guscio semplice per ogni edificio (muri, solai, finestre, porta,
//! scala a pioli, tetto a capanna). Il mondo di partenza non si tocca: le region modificate
//! vanno in una cartella a parte, da copiare nel mondo dopo un backup.

use crate::buildings::Building;
use crate::ctx::TerrainCtx;
use crate::lots::{kind, rasterize_roads_w};
use crate::roads::RoadEdge;
use crate::walls::{cell as wall_cell, Walls};
use ca_core::bundle::TerrainBundle;
use ca_core::rng::hash2;
use ca_core::{Raster, Result};
use ca_mca::edit::{BlockState, World};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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

fn stairs(name: &str, facing: &str) -> BlockState {
    BlockState::new(name)
        .with("facing", facing)
        .with("half", "bottom")
        .with("shape", "straight")
        .with("waterlogged", "false")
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
            let [x0, z0, x1, z1] = bd.footprint;
            for az in z0 - 1..=z1 + 1 {
                for ax in x0 - 1..=x1 + 1 {
                    let (cx, cz) = (ax - ox, az - oz);
                    if cx < 0 || cz < 0 || cx >= w as i32 || cz >= h as i32 {
                        continue;
                    }
                    let i = cz as usize * w + cx as usize;
                    let inner = ax >= x0 && ax <= x1 && az >= z0 && az <= z1;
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

fn shell(
    wd: &mut World,
    bd: &Building,
    m: &Mat,
    p: &ExportParams,
    _b: &TerrainBundle,
) -> Result<()> {
    let [x0, z0, x1, z1] = bd.footprint;
    let y0 = bd.base_y;
    let fh = (bd.height / bd.floors.max(1)) as i32;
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
    // pavimento e volume libero
    for z in z0..=z1 {
        for x in x0..=x1 {
            wd.set(x, y0, z, &floor)?;
            for y in y0 + 1..=top + 1 {
                wd.set(x, y, z, &air)?;
            }
        }
    }
    let edge = |x: i32, z: i32| x == x0 || x == x1 || z == z0 || z == z1;
    let is_corner = |x: i32, z: i32| (x == x0 || x == x1) && (z == z0 || z == z1);
    // muri, solai, finestre
    for z in z0..=z1 {
        for x in x0..=x1 {
            for y in y0 + 1..=top {
                let level = (y - y0 - 1) / fh.max(1);
                let in_floor = (y - y0) % fh.max(1) == 0 && y < top;
                if edge(x, z) {
                    let along = if z == z0 || z == z1 { x - x0 } else { z - z0 };
                    let win = !is_corner(x, z)
                        && (y - y0) % fh.max(1) == 2
                        && along % 3 == 1
                        && !((x - dx).abs() <= 1 && (z - dz).abs() <= 1);
                    let blk = if is_corner(x, z) {
                        corner.clone()
                    } else if win {
                        window.clone()
                    } else if level == 0 {
                        ground_wall.clone()
                    } else {
                        upper.clone()
                    };
                    wd.set(x, y, z, &blk)?;
                } else if in_floor {
                    wd.set(x, y, z, &floor)?;
                }
            }
        }
    }
    // soffitto dell'ultimo piano
    for z in z0..=z1 {
        for x in x0..=x1 {
            wd.set(x, top, z, &floor)?;
        }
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
    // scala a pioli nell'angolo opposto alla porta, con il buco nei solai
    if bd.floors > 1 && x1 - x0 >= 3 && z1 - z0 >= 3 {
        let lx = if dx - x0 > x1 - dx { x0 + 1 } else { x1 - 1 };
        let (lz, lf) = if dz - z0 > z1 - dz {
            (z0 + 1, "south")
        } else {
            (z1 - 1, "north")
        };
        let ladder = m
            .get("scala")
            .with("facing", lf)
            .with("waterlogged", "false");
        for y in y0 + 1..top {
            wd.set(lx, y, lz, &ladder)?;
        }
    }
    // tetto a capanna lungo il lato lungo, con scale; le testate chiuse dal muro dei piani
    let along_x = x1 - x0 >= z1 - z0;
    let roof = m.get("tetto");
    let ridge = m.get("colmo");
    let roof_name = roof.name.clone();
    let (a0, a1) = if along_x { (z0, z1) } else { (x0, x1) };
    let mut k = 0;
    loop {
        let (lo, hi) = (a0 + k, a1 - k);
        if lo > hi {
            break;
        }
        let y = top + 1 + k;
        let span: Vec<i32> = if along_x {
            (x0..=x1).collect()
        } else {
            (z0..=z1).collect()
        };
        for &s in &span {
            let (cl, ch) = if along_x {
                ((s, lo), (s, hi))
            } else {
                ((lo, s), (hi, s))
            };
            if lo == hi {
                wd.set(cl.0, y, cl.1, &ridge)?;
            } else {
                let (fl, fh_) = if along_x {
                    ("south", "north")
                } else {
                    ("east", "west")
                };
                wd.set(cl.0, y, cl.1, &stairs(&roof_name, fl))?;
                wd.set(ch.0, y, ch.1, &stairs(&roof_name, fh_))?;
                if hi - lo == 1 {
                    // colmo doppio: niente buco in cima
                }
            }
        }
        // testate
        for c in lo + 1..hi {
            let (e0, e1) = if along_x {
                ((x0, c), (x1, c))
            } else {
                ((c, z0), (c, z1))
            };
            wd.set(e0.0, y, e0.1, &upper)?;
            wd.set(e1.0, y, e1.1, &upper)?;
        }
        k += 1;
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
