//! Modifica dei file region: lettura dei chunk, cambio di blocchi, riscrittura.
//!
//! Le sezioni si decodificano solo quando servono. Al salvataggio i chunk modificati
//! perdono le heightmap e la luce (`isLightOn: 0`): il gioco le ricalcola al caricamento.
//! I chunk non toccati si copiano così come sono. Le region si scrivono in un'altra
//! cartella: il mondo originale non si tocca mai.

use crate::region::Region;
use ca_core::{err, Result};
use fastnbt::{ByteArray, IntArray, LongArray, Value};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

/// DataVersion di Minecraft 1.21.1.
pub const DATA_VERSION: i32 = 3955;

/// Tag NBT con i compound ordinati: lo stesso contenuto dà sempre gli stessi byte.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    ByteArray(ByteArray),
    IntArray(IntArray),
    LongArray(LongArray),
    List(Vec<Tag>),
    Compound(BTreeMap<String, Tag>),
}

impl Tag {
    pub fn from_value(v: Value) -> Tag {
        match v {
            Value::Byte(x) => Tag::Byte(x),
            Value::Short(x) => Tag::Short(x),
            Value::Int(x) => Tag::Int(x),
            Value::Long(x) => Tag::Long(x),
            Value::Float(x) => Tag::Float(x),
            Value::Double(x) => Tag::Double(x),
            Value::String(x) => Tag::String(x),
            Value::ByteArray(x) => Tag::ByteArray(x),
            Value::IntArray(x) => Tag::IntArray(x),
            Value::LongArray(x) => Tag::LongArray(x),
            Value::List(x) => Tag::List(x.into_iter().map(Tag::from_value).collect()),
            Value::Compound(m) => Tag::Compound(
                m.into_iter()
                    .map(|(k, v)| (k, Tag::from_value(v)))
                    .collect(),
            ),
        }
    }
    pub fn get(&self, k: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(m) => m.get(k),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Tag::Byte(x) => Some(x as i64),
            Tag::Short(x) => Some(x as i64),
            Tag::Int(x) => Some(x as i64),
            Tag::Long(x) => Some(x),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Tag::String(s) => Some(s),
            _ => None,
        }
    }
    pub fn compound(m: Vec<(&str, Tag)>) -> Tag {
        Tag::Compound(m.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }
    pub fn str(s: &str) -> Tag {
        Tag::String(s.to_string())
    }
}

/// Stato di un blocco: nome e proprietà (es. `oak_door` con `half=lower`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockState {
    pub name: String,
    pub props: BTreeMap<String, String>,
}

impl BlockState {
    pub fn new(name: &str) -> Self {
        let name = if name.contains(':') {
            name.to_string()
        } else {
            format!("minecraft:{name}")
        };
        BlockState {
            name,
            props: BTreeMap::new(),
        }
    }
    pub fn with(mut self, k: &str, v: &str) -> Self {
        self.props.insert(k.into(), v.into());
        self
    }
    pub fn air() -> Self {
        BlockState::new("minecraft:air")
    }
    pub fn is_air(&self) -> bool {
        matches!(
            self.name.as_str(),
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        )
    }
    fn to_tag(&self) -> Tag {
        let mut m = BTreeMap::new();
        m.insert("Name".into(), Tag::String(self.name.clone()));
        if !self.props.is_empty() {
            m.insert(
                "Properties".into(),
                Tag::Compound(
                    self.props
                        .iter()
                        .map(|(k, v)| (k.clone(), Tag::String(v.clone())))
                        .collect(),
                ),
            );
        }
        Tag::Compound(m)
    }
    fn from_tag(t: &Tag) -> BlockState {
        let name = t
            .get("Name")
            .and_then(|n| n.as_str())
            .unwrap_or("minecraft:air");
        let mut b = BlockState::new(name);
        if let Some(Tag::Compound(p)) = t.get("Properties") {
            for (k, v) in p {
                if let Some(s) = v.as_str() {
                    b.props.insert(k.clone(), s.to_string());
                }
            }
        }
        b
    }
}

fn bits_for(n: usize) -> usize {
    let mut b = 0;
    while (1usize << b) < n {
        b += 1;
    }
    b.max(4)
}

struct Section {
    palette: Vec<BlockState>,
    lookup: BTreeMap<BlockState, u16>,
    idx: Vec<u16>,
}

impl Section {
    fn decode(t: Option<&Tag>) -> Section {
        let mut palette: Vec<BlockState> = Vec::new();
        let mut idx = vec![0u16; 4096];
        if let Some(bs) = t {
            if let Some(Tag::List(p)) = bs.get("palette") {
                palette = p.iter().map(BlockState::from_tag).collect();
            }
            if let Some(Tag::LongArray(data)) = bs.get("data") {
                let bits = bits_for(palette.len());
                let per = 64 / bits;
                let mask = (1u64 << bits) - 1;
                for (i, v) in idx.iter_mut().enumerate() {
                    let word = data.get(i / per).copied().unwrap_or(0) as u64;
                    *v = ((word >> ((i % per) * bits)) & mask) as u16;
                }
            }
        }
        if palette.is_empty() {
            palette.push(BlockState::air());
        }
        let lookup = palette
            .iter()
            .enumerate()
            .map(|(k, b)| (b.clone(), k as u16))
            .collect();
        Section {
            palette,
            lookup,
            idx,
        }
    }
    fn get(&self, i: usize) -> &BlockState {
        &self.palette[self.idx[i] as usize]
    }
    fn set(&mut self, i: usize, b: &BlockState) {
        let k = match self.lookup.get(b) {
            Some(&k) => k,
            None => {
                self.palette.push(b.clone());
                let k = (self.palette.len() - 1) as u16;
                self.lookup.insert(b.clone(), k);
                k
            }
        };
        self.idx[i] = k;
    }
    fn encode(&self) -> Tag {
        // solo le voci usate, nell'ordine di prima comparsa
        let mut remap = vec![u16::MAX; self.palette.len()];
        let mut pal: Vec<&BlockState> = Vec::new();
        for &v in &self.idx {
            if remap[v as usize] == u16::MAX {
                remap[v as usize] = pal.len() as u16;
                pal.push(&self.palette[v as usize]);
            }
        }
        let mut m = BTreeMap::new();
        m.insert(
            "palette".to_string(),
            Tag::List(pal.iter().map(|b| b.to_tag()).collect()),
        );
        if pal.len() > 1 {
            let bits = bits_for(pal.len());
            let per = 64 / bits;
            let mut data = vec![0i64; 4096_usize.div_ceil(per)];
            for (i, &v) in self.idx.iter().enumerate() {
                let val = remap[v as usize] as u64;
                data[i / per] |= (val << ((i % per) * bits)) as i64;
            }
            m.insert("data".to_string(), Tag::LongArray(LongArray::new(data)));
        }
        Tag::Compound(m)
    }
}

struct ChunkEdit {
    root: Tag,
    sections: BTreeMap<i32, Section>,
    changed: BTreeSet<(i32, i32, i32)>,
}

impl ChunkEdit {
    fn section_tag(&self, sy: i32) -> Option<&Tag> {
        if let Some(Tag::List(list)) = self.root.get("sections") {
            for s in list {
                if s.get("Y").and_then(|y| y.as_i64()) == Some(sy as i64) {
                    return Some(s);
                }
            }
        }
        None
    }
    fn section(&mut self, sy: i32) -> &mut Section {
        if !self.sections.contains_key(&sy) {
            let s = Section::decode(self.section_tag(sy).and_then(|t| t.get("block_states")));
            self.sections.insert(sy, s);
        }
        self.sections.get_mut(&sy).unwrap()
    }
    fn finish(mut self) -> Tag {
        let edited: BTreeMap<i32, Tag> = self
            .sections
            .iter()
            .map(|(&y, s)| (y, s.encode()))
            .collect();
        let changed = std::mem::take(&mut self.changed);
        let Tag::Compound(root) = &mut self.root else {
            return self.root;
        };
        let mut list: Vec<Tag> = match root.remove("sections") {
            Some(Tag::List(l)) => l,
            _ => Vec::new(),
        };
        for (y, bs) in &edited {
            let pos = list
                .iter()
                .position(|s| s.get("Y").and_then(|v| v.as_i64()) == Some(*y as i64));
            match pos {
                Some(k) => {
                    if let Tag::Compound(m) = &mut list[k] {
                        m.insert("block_states".into(), bs.clone());
                    }
                }
                None => list.push(Tag::compound(vec![
                    ("Y", Tag::Byte(*y as i8)),
                    ("block_states", bs.clone()),
                    (
                        "biomes",
                        Tag::compound(vec![(
                            "palette",
                            Tag::List(vec![Tag::str("minecraft:plains")]),
                        )]),
                    ),
                ])),
            }
        }
        // luce da ricalcolare
        for s in list.iter_mut() {
            if let Tag::Compound(m) = s {
                m.remove("SkyLight");
                m.remove("BlockLight");
            }
        }
        list.sort_by_key(|s| s.get("Y").and_then(|v| v.as_i64()).unwrap_or(0));
        root.insert("sections".into(), Tag::List(list));
        root.insert("isLightOn".into(), Tag::Byte(0));
        // heightmap vuote: il gioco le ricalcola
        root.insert("Heightmaps".into(), Tag::Compound(BTreeMap::new()));
        // via i block entity (bauli, ecc.) dove i blocchi sono cambiati
        if let Some(Tag::List(be)) = root.get_mut("block_entities") {
            be.retain(|e| {
                let p = (
                    e.get("x").and_then(|v| v.as_i64()).unwrap_or(i64::MIN) as i32,
                    e.get("y").and_then(|v| v.as_i64()).unwrap_or(i64::MIN) as i32,
                    e.get("z").and_then(|v| v.as_i64()).unwrap_or(i64::MIN) as i32,
                );
                !changed.contains(&p)
            });
        }
        self.root
    }
}

/// Un chunk nuovo, generato da zero (solo per mondi di prova).
pub fn empty_chunk(cx: i32, cz: i32, min_sec: i32, max_sec: i32, biome: &str) -> Tag {
    let sections: Vec<Tag> = (min_sec..=max_sec)
        .map(|y| {
            Tag::compound(vec![
                ("Y", Tag::Byte(y as i8)),
                (
                    "block_states",
                    Tag::compound(vec![(
                        "palette",
                        Tag::List(vec![Tag::compound(vec![(
                            "Name",
                            Tag::str("minecraft:air"),
                        )])]),
                    )]),
                ),
                (
                    "biomes",
                    Tag::compound(vec![("palette", Tag::List(vec![Tag::str(biome)]))]),
                ),
            ])
        })
        .collect();
    Tag::compound(vec![
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("xPos", Tag::Int(cx)),
        ("zPos", Tag::Int(cz)),
        ("yPos", Tag::Int(min_sec)),
        ("Status", Tag::str("minecraft:full")),
        ("LastUpdate", Tag::Long(0)),
        ("InhabitedTime", Tag::Long(0)),
        ("isLightOn", Tag::Byte(0)),
        ("sections", Tag::List(sections)),
        ("block_entities", Tag::List(vec![])),
        ("Heightmaps", Tag::Compound(BTreeMap::new())),
        ("block_ticks", Tag::List(vec![])),
        ("fluid_ticks", Tag::List(vec![])),
        ("PostProcessing", Tag::List(vec![])),
        (
            "structures",
            Tag::compound(vec![
                ("References", Tag::Compound(BTreeMap::new())),
                ("starts", Tag::Compound(BTreeMap::new())),
            ]),
        ),
    ])
}

struct RegionEdit {
    src: Option<Region>,
    chunks: BTreeMap<(usize, usize), ChunkEdit>,
    missing: BTreeSet<(usize, usize)>,
}

/// Mondo in modifica: legge da `src` (cartella region), scrive in un'altra cartella.
pub struct World {
    src: Option<PathBuf>,
    regions: BTreeMap<(i32, i32), RegionEdit>,
    /// crea i chunk che mancano (mondi di prova)
    pub create_missing: bool,
    pub min_y: i32,
    pub max_y: i32,
    pub blocks_set: u64,
    pub missing_chunks: BTreeSet<(i32, i32)>,
}

impl World {
    pub fn new(src: Option<&Path>) -> World {
        World {
            src: src.map(|p| p.to_path_buf()),
            regions: BTreeMap::new(),
            create_missing: false,
            min_y: -64,
            max_y: 319,
            blocks_set: 0,
            missing_chunks: BTreeSet::new(),
        }
    }

    fn chunk(&mut self, cx: i32, cz: i32) -> Result<Option<&mut ChunkEdit>> {
        let (rx, rz) = (cx.div_euclid(32), cz.div_euclid(32));
        let (lx, lz) = (cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize);
        if !self.regions.contains_key(&(rx, rz)) {
            let src = match &self.src {
                Some(d) => Region::open(d, rx, rz)?,
                None => None,
            };
            self.regions.insert(
                (rx, rz),
                RegionEdit {
                    src,
                    chunks: BTreeMap::new(),
                    missing: BTreeSet::new(),
                },
            );
        }
        let create = self.create_missing;
        let (min_sec, max_sec) = (self.min_y.div_euclid(16), self.max_y.div_euclid(16));
        let reg = self.regions.get_mut(&(rx, rz)).unwrap();
        if reg.missing.contains(&(lx, lz)) {
            return Ok(None);
        }
        if !reg.chunks.contains_key(&(lx, lz)) {
            let nbt = match &reg.src {
                Some(r) => r.chunk_nbt(lx, lz)?,
                None => None,
            };
            let root = match nbt {
                Some(bytes) => {
                    let v: Value = fastnbt::from_bytes(&bytes)
                        .map_err(|e| ca_core::Error::Msg(format!("chunk {cx},{cz}: {e}")))?;
                    Tag::from_value(v)
                }
                None if create => empty_chunk(cx, cz, min_sec, max_sec, "minecraft:plains"),
                None => {
                    reg.missing.insert((lx, lz));
                    self.missing_chunks.insert((cx, cz));
                    return Ok(None);
                }
            };
            reg.chunks.insert(
                (lx, lz),
                ChunkEdit {
                    root,
                    sections: BTreeMap::new(),
                    changed: BTreeSet::new(),
                },
            );
        }
        Ok(reg.chunks.get_mut(&(lx, lz)))
    }

    /// Blocco in (x, y, z); aria fuori dal mondo o nei chunk mancanti.
    pub fn get(&mut self, x: i32, y: i32, z: i32) -> Result<BlockState> {
        if y < self.min_y || y > self.max_y {
            return Ok(BlockState::air());
        }
        let Some(c) = self.chunk(x.div_euclid(16), z.div_euclid(16))? else {
            return Ok(BlockState::air());
        };
        let s = c.section(y.div_euclid(16));
        let i = (y.rem_euclid(16) as usize * 16 + z.rem_euclid(16) as usize) * 16
            + x.rem_euclid(16) as usize;
        Ok(s.get(i).clone())
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, b: &BlockState) -> Result<()> {
        if y < self.min_y || y > self.max_y {
            return Ok(());
        }
        let Some(c) = self.chunk(x.div_euclid(16), z.div_euclid(16))? else {
            return Ok(());
        };
        let s = c.section(y.div_euclid(16));
        let i = (y.rem_euclid(16) as usize * 16 + z.rem_euclid(16) as usize) * 16
            + x.rem_euclid(16) as usize;
        if s.get(i) != b {
            s.set(i, b);
            c.changed.insert((x, y, z));
            self.blocks_set += 1;
        }
        Ok(())
    }

    /// Imposta il bioma di tutte le sezioni di un chunk (mondi di prova).
    pub fn set_chunk_biome(&mut self, cx: i32, cz: i32, biome: &str) -> Result<()> {
        if let Some(c) = self.chunk(cx, cz)? {
            if let Some(Tag::List(list)) = match &mut c.root {
                Tag::Compound(m) => m.get_mut("sections"),
                _ => None,
            } {
                for s in list.iter_mut() {
                    if let Tag::Compound(m) = s {
                        m.insert(
                            "biomes".into(),
                            Tag::compound(vec![("palette", Tag::List(vec![Tag::str(biome)]))]),
                        );
                    }
                }
            }
        }
        Ok(())
    }

    /// Scrive le region toccate in `out`: chunk modificati riscritti, gli altri copiati.
    /// Restituisce i nomi dei file scritti.
    pub fn save(self, out: &Path) -> Result<Vec<String>> {
        std::fs::create_dir_all(out)?;
        let mut written = Vec::new();
        for ((rx, rz), reg) in self.regions {
            let any = reg.chunks.values().any(|c| !c.changed.is_empty());
            if !any {
                continue;
            }
            let mut payloads: Vec<Option<Vec<u8>>> = vec![None; 1024];
            let mut stamps = vec![0u32; 1024];
            for lz in 0..32 {
                for lx in 0..32 {
                    let k = lx + lz * 32;
                    if let Some(c) = reg.chunks.get(&(lx, lz)) {
                        if !c.changed.is_empty() || reg.src.is_none() {
                            continue; // dopo
                        }
                    }
                    if let Some(r) = &reg.src {
                        if let Some((comp, data, ts)) = r.raw_chunk(lx, lz)? {
                            let mut p = Vec::with_capacity(data.len() + 5);
                            p.extend_from_slice(&((data.len() + 1) as u32).to_be_bytes());
                            p.push(comp);
                            p.extend_from_slice(&data);
                            payloads[k] = Some(p);
                            stamps[k] = ts;
                        }
                    }
                }
            }
            for ((lx, lz), c) in reg.chunks {
                if c.changed.is_empty() && reg.src.is_some() {
                    continue;
                }
                let k = lx + lz * 32;
                let tag = c.finish();
                let raw = fastnbt::to_bytes(&tag)
                    .map_err(|e| ca_core::Error::Msg(format!("scrittura NBT: {e}")))?;
                let mut enc =
                    flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                enc.write_all(&raw)?;
                let data = enc.finish()?;
                if data.len() + 5 > 255 * 4096 {
                    return err(format!("chunk ({lx},{lz}) di r.{rx}.{rz} troppo grande"));
                }
                let mut p = Vec::with_capacity(data.len() + 5);
                p.extend_from_slice(&((data.len() + 1) as u32).to_be_bytes());
                p.push(2);
                p.extend_from_slice(&data);
                payloads[k] = Some(p);
                stamps[k] = 0;
            }
            let mut file = vec![0u8; 8192];
            for k in 0..1024 {
                let Some(p) = &payloads[k] else { continue };
                let sector = file.len() / 4096;
                let count = p.len().div_ceil(4096);
                file[4 * k] = (sector >> 16) as u8;
                file[4 * k + 1] = (sector >> 8) as u8;
                file[4 * k + 2] = sector as u8;
                file[4 * k + 3] = count as u8;
                file[4096 + 4 * k..4096 + 4 * k + 4].copy_from_slice(&stamps[k].to_be_bytes());
                file.extend_from_slice(p);
                file.resize(file.len().div_ceil(4096) * 4096, 0);
            }
            let name = format!("r.{rx}.{rz}.mca");
            std::fs::write(out.join(&name), &file)?;
            written.push(name);
        }
        Ok(written)
    }
}

// usati dai test per costruire array
pub fn long_array(v: Vec<i64>) -> LongArray {
    LongArray::new(v)
}
pub fn int_array(v: Vec<i32>) -> IntArray {
    IntArray::new(v)
}
pub fn byte_array(v: Vec<i8>) -> ByteArray {
    ByteArray::new(v)
}
