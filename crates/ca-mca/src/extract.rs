//! Dal mondo (file .mca) al pacchetto del terreno.

use crate::chunk::{scan_column, Chunk};
use crate::region::Region;
use crate::rules::Rules;
use ca_core::bundle::{standard_layers, TerrainBundle, TerrainMeta, TERRAIN_FORMAT};
use ca_core::{err, Raster, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Accetta la cartella del mondo, la sua `region/` o una cartella con i soli file .mca.
pub fn region_dir(src: &Path) -> PathBuf {
    let r = src.join("region");
    if r.is_dir() {
        r
    } else {
        src.to_path_buf()
    }
}

/// `bbox` = [x1, z1, x2, z2] in blocchi, estremi inclusi (l'ordine non conta).
pub fn extract(
    src: &Path,
    bbox: [i32; 4],
    sea_level: i32,
    rules: &Rules,
    mut log: impl FnMut(String),
) -> Result<TerrainBundle> {
    let (x0, x1) = (bbox[0].min(bbox[2]), bbox[0].max(bbox[2]));
    let (z0, z1) = (bbox[1].min(bbox[3]), bbox[1].max(bbox[3]));
    let w = (x1 - x0 + 1) as usize;
    let h = (z1 - z0 + 1) as usize;
    if w * h > 8192 * 8192 {
        return err("area troppo grande (massimo 8192x8192)");
    }
    let dir = region_dir(src);
    if !dir.is_dir() {
        return err(format!("cartella non trovata: {}", dir.display()));
    }

    let mut ground_y = vec![i32::MIN; w * h];
    let mut water_y = vec![None::<i32>; w * h];
    let mut canopy_y = vec![None::<i32>; w * h];
    let mut biome_i = vec![0u8; w * h];
    let mut valid = Raster::new(w, h, 0u8);
    let mut biomes: Vec<String> = Vec::new();
    let mut biome_ids: BTreeMap<String, u8> = BTreeMap::new();
    let mut min_y = i32::MAX;
    let (mut missing, mut total) = (0u32, 0u32);

    let (cx0, cx1) = (x0.div_euclid(16), x1.div_euclid(16));
    let (cz0, cz1) = (z0.div_euclid(16), z1.div_euclid(16));
    for rz in cz0.div_euclid(32)..=cz1.div_euclid(32) {
        for rx in cx0.div_euclid(32)..=cx1.div_euclid(32) {
            let region = Region::open(&dir, rx, rz)?;
            if region.is_none() {
                log(format!("  manca {}", Region::path(&dir, rx, rz).display()));
            }
            for cz in (rz * 32).max(cz0)..=(rz * 32 + 31).min(cz1) {
                for cx in (rx * 32).max(cx0)..=(rx * 32 + 31).min(cx1) {
                    total += 1;
                    let nbt = match &region {
                        Some(r) => r.chunk_nbt((cx - rx * 32) as usize, (cz - rz * 32) as usize)?,
                        None => None,
                    };
                    let chunk = match nbt {
                        Some(b) => Chunk::parse(&b, rules)?,
                        None => {
                            missing += 1;
                            continue;
                        }
                    };
                    if !chunk.full {
                        missing += 1;
                        continue;
                    }
                    min_y = min_y.min(chunk.min_y);
                    for lz in 0..16 {
                        for lx in 0..16 {
                            let (bx, bz) = (cx * 16 + lx as i32, cz * 16 + lz as i32);
                            if bx < x0 || bx > x1 || bz < z0 || bz > z1 {
                                continue;
                            }
                            let i = (bz - z0) as usize * w + (bx - x0) as usize;
                            let col = scan_column(&chunk, lx, lz);
                            ground_y[i] = col.ground;
                            water_y[i] = col.water;
                            canopy_y[i] = col.canopy;
                            valid.data[i] = 1;
                            let by = col.water.unwrap_or(col.ground);
                            if let Some(name) = chunk.biome(lx, by, lz) {
                                let id = match biome_ids.get(name) {
                                    Some(&id) => id,
                                    None => {
                                        let id = biomes.len().min(255) as u8;
                                        if biomes.len() < 256 {
                                            biomes.push(name.to_string());
                                        }
                                        biome_ids.insert(name.to_string(), id);
                                        id
                                    }
                                };
                                biome_i[i] = id;
                            }
                        }
                    }
                }
            }
            log(format!("  region r.{rx}.{rz} letta"));
        }
    }
    if min_y == i32::MAX {
        return err(
            "nessun chunk generato nell'area: pregenera l'area (es. con Chunky) e salva il mondo",
        );
    }
    let enc = |y: i32| (y - min_y).clamp(0, u16::MAX as i32) as u16;
    // Le celle mancanti prendono la quota del mare, così pendenze e viste restano leggibili.
    let ground = Raster::from_vec(
        w,
        h,
        ground_y
            .iter()
            .map(|&g| {
                if g == i32::MIN {
                    enc(sea_level)
                } else {
                    enc(g)
                }
            })
            .collect(),
    );
    let water = Raster::from_vec(
        w,
        h,
        water_y
            .iter()
            .map(|o| o.map(|y| enc(y).max(1)).unwrap_or(0))
            .collect(),
    );
    let canopy = Raster::from_vec(
        w,
        h,
        canopy_y
            .iter()
            .map(|o| o.map(|y| enc(y).max(1)).unwrap_or(0))
            .collect(),
    );
    let biome = Raster::from_vec(w, h, biome_i);
    let max_y = ground_y
        .iter()
        .chain(canopy_y.iter().flatten())
        .copied()
        .max()
        .unwrap_or(min_y);
    log(format!("  chunk letti: {} su {total}", total - missing));
    let meta = TerrainMeta {
        format: TERRAIN_FORMAT.into(),
        origin: [x0, z0],
        width: w,
        depth: h,
        min_y,
        max_y,
        sea_level,
        source: format!("mca {} bbox {x0},{z0},{x1},{z1}", dir.display()),
        layers: standard_layers(missing > 0),
        biomes,
        missing_chunks: missing,
    };
    Ok(TerrainBundle {
        meta,
        dir: PathBuf::new(),
        ground,
        water,
        canopy,
        biome,
        valid: (missing > 0).then_some(valid),
    })
}
