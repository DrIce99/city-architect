//! Pacchetto del terreno: `terrain.json` + raster binari little-endian.
//!
//! Codifica delle quote: `valore = y - min_y`. Per `water` e `canopy` 0 significa "assente".

use crate::raster::Raster;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const TERRAIN_FORMAT: &str = "city-architect-terrain/1";
pub const TERRAIN_META: &str = "terrain.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LayerRef {
    pub file: String,
    pub dtype: String,
    pub encoding: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerrainMeta {
    pub format: String,
    /// Coordinate di blocco [x, z] dell'angolo nord-ovest (cella 0,0).
    pub origin: [i32; 2],
    /// Estensione in x (est) e in z (sud), in blocchi.
    pub width: usize,
    pub depth: usize,
    pub min_y: i32,
    pub max_y: i32,
    pub sea_level: i32,
    pub source: String,
    pub layers: BTreeMap<String, LayerRef>,
    /// Palette dei biomi: `biome.u8` contiene indici in questa lista.
    pub biomes: Vec<String>,
    #[serde(default)]
    pub missing_chunks: u32,
}

#[derive(Clone, Debug)]
pub struct TerrainBundle {
    pub meta: TerrainMeta,
    pub dir: PathBuf,
    pub ground: Raster<u16>,
    pub water: Raster<u16>,
    pub canopy: Raster<u16>,
    pub biome: Raster<u8>,
    /// 1 = dato presente, 0 = chunk mancante. Assente = tutto valido.
    pub valid: Option<Raster<u8>>,
}

pub fn standard_layers(with_valid: bool) -> BTreeMap<String, LayerRef> {
    let mut m = BTreeMap::new();
    let l = |f: &str, d: &str, e: &str| LayerRef {
        file: f.into(),
        dtype: d.into(),
        encoding: e.into(),
    };
    m.insert("ground".into(), l("ground.u16", "u16", "y - min_y"));
    m.insert(
        "water".into(),
        l(
            "water.u16",
            "u16",
            "y - min_y della superficie, 0 = asciutto",
        ),
    );
    m.insert(
        "canopy".into(),
        l(
            "canopy.u16",
            "u16",
            "y - min_y della chioma, 0 = niente alberi",
        ),
    );
    m.insert("biome".into(), l("biome.u8", "u8", "indice in biomes"));
    if with_valid {
        m.insert(
            "valid".into(),
            l("valid.u8", "u8", "1 = dato presente, 0 = chunk mancante"),
        );
    }
    m
}

impl TerrainBundle {
    pub fn load(dir: &Path) -> crate::Result<Self> {
        let text = std::fs::read_to_string(dir.join(TERRAIN_META))
            .map_err(|e| crate::Error::Msg(format!("{}: {e}", dir.join(TERRAIN_META).display())))?;
        let meta: TerrainMeta = serde_json::from_str(&text)?;
        if meta.format != TERRAIN_FORMAT {
            return crate::err(format!(
                "formato del terreno '{}' non supportato",
                meta.format
            ));
        }
        let (w, h) = (meta.width, meta.depth);
        let file = |name: &str| -> crate::Result<PathBuf> {
            match meta.layers.get(name) {
                Some(l) => Ok(dir.join(&l.file)),
                None => crate::err(format!("layer '{name}' mancante in terrain.json")),
            }
        };
        let ground = Raster::<u16>::load(&file("ground")?, w, h)?;
        let water = Raster::<u16>::load(&file("water")?, w, h)?;
        let canopy = Raster::<u16>::load(&file("canopy")?, w, h)?;
        let biome = Raster::<u8>::load(&file("biome")?, w, h)?;
        let valid = match meta.layers.get("valid") {
            Some(l) => Some(Raster::<u8>::load(&dir.join(&l.file), w, h)?),
            None => None,
        };
        Ok(TerrainBundle {
            meta,
            dir: dir.to_path_buf(),
            ground,
            water,
            canopy,
            biome,
            valid,
        })
    }

    pub fn save(&self, dir: &Path) -> crate::Result<()> {
        std::fs::create_dir_all(dir)?;
        crate::output::write_json(&dir.join(TERRAIN_META), &self.meta)?;
        let f = |n: &str| dir.join(&self.meta.layers[n].file);
        self.ground.save(&f("ground"))?;
        self.water.save(&f("water"))?;
        self.canopy.save(&f("canopy"))?;
        self.biome.save(&f("biome"))?;
        if let Some(v) = &self.valid {
            v.save(&f("valid"))?;
        }
        Ok(())
    }

    /// Hash del contenuto (meta + tutti i raster): cambia se cambia il terreno.
    pub fn content_hash(&self) -> String {
        let mut h = crate::hash::Fnv64::new();
        h.write(serde_json::to_string(&self.meta).unwrap().as_bytes());
        h.write(&self.ground.to_bytes());
        h.write(&self.water.to_bytes());
        h.write(&self.canopy.to_bytes());
        h.write(&self.biome.to_bytes());
        if let Some(v) = &self.valid {
            h.write(&v.to_bytes());
        }
        h.hex()
    }

    #[inline]
    pub fn ground_y(&self, i: usize) -> i32 {
        self.ground.data[i] as i32 + self.meta.min_y
    }
    #[inline]
    pub fn water_y(&self, i: usize) -> Option<i32> {
        let v = self.water.data[i];
        (v != 0).then(|| v as i32 + self.meta.min_y)
    }
    #[inline]
    pub fn is_valid(&self, i: usize) -> bool {
        self.valid.as_ref().is_none_or(|v| v.data[i] != 0)
    }
}
