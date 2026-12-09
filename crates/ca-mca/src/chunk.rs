//! Chunk in formato 1.18+: heightmap, sezioni con palette di blocchi e biomi.

use crate::rules::{Kind, Rules};
use ca_core::{err, Result};
use fastnbt::LongArray;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct RawChunk {
    #[serde(rename = "xPos")]
    pub x_pos: i32,
    #[serde(rename = "zPos")]
    pub z_pos: i32,
    #[serde(rename = "yPos")]
    pub y_pos: Option<i32>,
    #[serde(rename = "Status")]
    pub status: Option<String>,
    #[serde(rename = "Heightmaps", default)]
    pub heightmaps: BTreeMap<String, LongArray>,
    #[serde(default)]
    pub sections: Vec<RawSection>,
}

#[derive(Deserialize)]
pub struct RawSection {
    #[serde(rename = "Y")]
    pub y: i8,
    pub block_states: Option<RawPaletted<RawBlock>>,
    pub biomes: Option<RawPaletted<String>>,
}

#[derive(Deserialize)]
pub struct RawPaletted<T> {
    pub palette: Vec<T>,
    pub data: Option<LongArray>,
}

#[derive(Deserialize)]
pub struct RawBlock {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Properties")]
    pub properties: Option<BTreeMap<String, String>>,
}

/// Valore `i` di un array impacchettato (le voci non attraversano i long, formato 1.16+).
pub fn unpack(data: &[i64], bits: usize, i: usize) -> usize {
    let per = 64 / bits;
    let word = data[i / per] as u64;
    ((word >> ((i % per) * bits)) & ((1u64 << bits) - 1)) as usize
}

fn ceil_log2(n: usize) -> usize {
    if n <= 1 {
        0
    } else {
        (usize::BITS - (n - 1).leading_zeros()) as usize
    }
}

/// Sezione pronta all'uso: tipo di ogni voce di palette e indici.
pub struct Section {
    pub y: i32,
    kinds: Vec<Kind>,
    names: Vec<String>,
    data: Option<Vec<i64>>,
    bits: usize,
    biomes: Vec<String>,
    biome_data: Option<Vec<i64>>,
    biome_bits: usize,
}

impl Section {
    fn block_index(&self, x: usize, y: usize, z: usize) -> usize {
        match &self.data {
            None => 0,
            Some(d) => {
                unpack(d, self.bits, (y * 16 + z) * 16 + x).min(self.kinds.len().saturating_sub(1))
            }
        }
    }
    pub fn kind(&self, x: usize, y: usize, z: usize) -> Kind {
        if self.kinds.is_empty() {
            return Kind::Air;
        }
        self.kinds[self.block_index(x, y, z)]
    }
    pub fn block_name(&self, x: usize, y: usize, z: usize) -> &str {
        if self.names.is_empty() {
            return "minecraft:air";
        }
        &self.names[self.block_index(x, y, z)]
    }
    pub fn biome(&self, x: usize, y: usize, z: usize) -> Option<&str> {
        if self.biomes.is_empty() {
            return None;
        }
        let i = match &self.biome_data {
            None => 0,
            Some(d) => unpack(d, self.biome_bits, ((y >> 2) * 4 + (z >> 2)) * 4 + (x >> 2)),
        };
        self.biomes.get(i).map(|s| s.as_str())
    }
}

pub struct Chunk {
    pub cx: i32,
    pub cz: i32,
    pub min_y: i32,
    /// Heightmap decodificate: 256 valori (z * 16 + x) = y del primo blocco libero - min_y.
    pub heightmaps: BTreeMap<String, Vec<u16>>,
    pub sections: Vec<Section>,
    pub full: bool,
}

impl Chunk {
    pub fn parse(nbt: &[u8], rules: &Rules) -> Result<Chunk> {
        let raw: RawChunk = fastnbt::from_bytes(nbt)
            .map_err(|e| ca_core::Error::Msg(format!("NBT del chunk: {e}")))?;
        let min_y = raw.y_pos.unwrap_or(-4) * 16;
        let full = raw
            .status
            .as_deref()
            .is_none_or(|s| s == "minecraft:full" || s == "full");
        let mut heightmaps = BTreeMap::new();
        for (name, arr) in &raw.heightmaps {
            let len = arr.len();
            if len == 0 {
                continue;
            }
            let bits = (1..=32usize).find(|&b| 256usize.div_ceil(64 / b) == len);
            let Some(bits) = bits else {
                return err(format!("heightmap {name}: lunghezza {len} inattesa"));
            };
            let v: Vec<u16> = (0..256).map(|i| unpack(arr, bits, i) as u16).collect();
            heightmaps.insert(name.clone(), v);
        }
        let mut sections = Vec::new();
        for s in raw.sections {
            let (kinds, names, data, bits) = match s.block_states {
                Some(bs) => {
                    let kinds = bs
                        .palette
                        .iter()
                        .map(|b| {
                            let wl = b
                                .properties
                                .as_ref()
                                .and_then(|p| p.get("waterlogged"))
                                .is_some_and(|v| v == "true");
                            rules.classify(&b.name, wl)
                        })
                        .collect();
                    let names = bs.palette.iter().map(|b| b.name.clone()).collect();
                    let bits = ceil_log2(bs.palette.len()).max(4);
                    (kinds, names, bs.data.map(|d| d.to_vec()), bits)
                }
                None => (vec![], vec![], None, 4),
            };
            let (biomes, biome_data, biome_bits) = match s.biomes {
                Some(b) => {
                    let bits = ceil_log2(b.palette.len()).max(1);
                    (b.palette, b.data.map(|d| d.to_vec()), bits)
                }
                None => (vec![], None, 1),
            };
            sections.push(Section {
                y: s.y as i32,
                kinds,
                names,
                data,
                bits,
                biomes,
                biome_data,
                biome_bits,
            });
        }
        sections.sort_by_key(|s| s.y);
        Ok(Chunk {
            cx: raw.x_pos,
            cz: raw.z_pos,
            min_y,
            heightmaps,
            sections,
            full,
        })
    }

    fn section(&self, y: i32) -> Option<&Section> {
        let sy = y.div_euclid(16);
        self.sections.iter().find(|s| s.y == sy)
    }

    pub fn kind(&self, x: usize, y: i32, z: usize) -> Kind {
        match self.section(y) {
            Some(s) => s.kind(x, y.rem_euclid(16) as usize, z),
            None => Kind::Air,
        }
    }

    pub fn block_name(&self, x: usize, y: i32, z: usize) -> &str {
        match self.section(y) {
            Some(s) => s.block_name(x, y.rem_euclid(16) as usize, z),
            None => "minecraft:air",
        }
    }

    pub fn biome(&self, x: usize, y: i32, z: usize) -> Option<&str> {
        self.section(y)
            .and_then(|s| s.biome(x, y.rem_euclid(16) as usize, z))
    }

    /// Y del blocco più alto da cui iniziare a scendere nella colonna.
    pub fn top_y(&self, x: usize, z: usize) -> i32 {
        for hm in ["WORLD_SURFACE", "MOTION_BLOCKING", "OCEAN_FLOOR"] {
            if let Some(v) = self.heightmaps.get(hm) {
                return v[z * 16 + x] as i32 - 1 + self.min_y;
            }
        }
        self.sections
            .last()
            .map(|s| s.y * 16 + 15)
            .unwrap_or(self.min_y)
    }
}

/// Risultato per colonna.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column {
    pub ground: i32,
    pub water: Option<i32>,
    pub canopy: Option<i32>,
}

/// Scende dalla cima della colonna saltando aria, piante, alberi e acqua fino al suolo.
pub fn scan_column(c: &Chunk, x: usize, z: usize) -> Column {
    let mut y = c.top_y(x, z);
    let mut water = None;
    let mut canopy = None;
    while y >= c.min_y {
        match c.kind(x, y, z) {
            Kind::Ground => {
                return Column {
                    ground: y,
                    water,
                    canopy,
                }
            }
            Kind::Water => {
                if water.is_none() {
                    water = Some(y);
                }
            }
            Kind::Leaves | Kind::Trunk => {
                if canopy.is_none() && water.is_none() {
                    canopy = Some(y);
                }
            }
            Kind::Air | Kind::Plant => {}
        }
        y -= 1;
    }
    Column {
        ground: c.min_y,
        water,
        canopy,
    }
}
