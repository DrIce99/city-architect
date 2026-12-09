//! Scrive un file region minimale con un chunk noto e verifica l'estrazione.

use ca_mca::extract::extract;
use ca_mca::rules::Rules;
use fastnbt::LongArray;
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Write;

#[derive(Serialize)]
struct Chunk {
    #[serde(rename = "xPos")]
    x: i32,
    #[serde(rename = "zPos")]
    z: i32,
    #[serde(rename = "yPos")]
    y: i32,
    #[serde(rename = "Status")]
    status: String,
    #[serde(rename = "Heightmaps")]
    heightmaps: BTreeMap<String, LongArray>,
    sections: Vec<Section>,
}
#[derive(Serialize)]
struct Section {
    #[serde(rename = "Y")]
    y: i8,
    block_states: Paletted<Block>,
    biomes: Paletted<String>,
}
#[derive(Serialize)]
struct Paletted<T> {
    palette: Vec<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<LongArray>,
}
#[derive(Serialize)]
struct Block {
    #[serde(rename = "Name")]
    name: String,
}

fn pack(values: &[u64], bits: usize) -> Vec<i64> {
    let per = 64 / bits;
    let mut out = vec![0i64; values.len().div_ceil(per)];
    for (i, &v) in values.iter().enumerate() {
        out[i / per] |= (v << ((i % per) * bits)) as i64;
    }
    out
}

const PALETTE: [&str; 6] = [
    "minecraft:air",
    "minecraft:stone",
    "minecraft:water",
    "minecraft:oak_log",
    "minecraft:oak_leaves",
    "minecraft:short_grass",
];

/// Blocco del modello: x < 8 terra fino a y=64 (un albero in 2,2 e un ciuffo d'erba in 5,5),
/// x >= 8 fondale a y=55 e acqua fino a 62.
fn block(x: usize, y: i32, z: usize) -> u64 {
    if x < 8 {
        if y <= 64 {
            return 1;
        }
        if (x, z) == (2, 2) && (65..=69).contains(&y) {
            return 3;
        }
        if (1..=3).contains(&x) && (1..=3).contains(&z) && y == 70 {
            return 4;
        }
        if (x, z) == (5, 5) && y == 65 {
            return 5;
        }
        0
    } else if y <= 55 {
        1
    } else if y <= 62 {
        2
    } else {
        0
    }
}

fn make_chunk() -> Vec<u8> {
    let min_y = -64;
    let mut sections = Vec::new();
    for sy in -4i32..=5 {
        let mut idx = vec![0u64; 4096];
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    idx[(y * 16 + z) * 16 + x] = block(x, sy * 16 + y as i32, z);
                }
            }
        }
        sections.push(Section {
            y: sy as i8,
            block_states: Paletted {
                palette: PALETTE
                    .iter()
                    .map(|n| Block {
                        name: n.to_string(),
                    })
                    .collect(),
                data: Some(LongArray::new(pack(&idx, 4))),
            },
            biomes: Paletted {
                palette: vec!["minecraft:plains".into(), "minecraft:river".into()],
                data: Some(LongArray::new(pack(
                    &(0..64).map(|i| ((i % 4) >= 2) as u64).collect::<Vec<_>>(),
                    1,
                ))),
            },
        });
    }
    // WORLD_SURFACE: primo blocco libero sopra il blocco non-aria più alto
    let mut ws = vec![0u64; 256];
    for z in 0..16 {
        for x in 0..16 {
            let top = (min_y..96).rev().find(|&y| block(x, y, z) != 0).unwrap();
            ws[z * 16 + x] = (top + 1 - min_y) as u64;
        }
    }
    let mut hm = BTreeMap::new();
    hm.insert("WORLD_SURFACE".to_string(), LongArray::new(pack(&ws, 9)));
    let c = Chunk {
        x: 0,
        z: 0,
        y: -4,
        status: "minecraft:full".into(),
        heightmaps: hm,
        sections,
    };
    fastnbt::to_bytes(&c).unwrap()
}

fn make_region(nbt: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(nbt).unwrap();
    let comp = z.finish().unwrap();
    let mut payload = Vec::new();
    payload.extend_from_slice(&((comp.len() + 1) as u32).to_be_bytes());
    payload.push(2);
    payload.extend_from_slice(&comp);
    let sectors = payload.len().div_ceil(4096);
    payload.resize(sectors * 4096, 0);
    let mut region = vec![0u8; 8192];
    region[0..4].copy_from_slice(&[0, 0, 2, sectors as u8]);
    region.extend_from_slice(&payload);
    region
}

#[test]
fn estrae_suolo_acqua_alberi() {
    let dir = std::env::temp_dir().join(format!("ca_mca_test_{}", std::process::id()));
    let region_dir = dir.join("region");
    std::fs::create_dir_all(&region_dir).unwrap();
    std::fs::write(region_dir.join("r.0.0.mca"), make_region(&make_chunk())).unwrap();

    let b = extract(&dir, [0, 0, 15, 15], 63, &Rules::defaults(), |_| {}).unwrap();
    assert_eq!((b.meta.width, b.meta.depth, b.meta.min_y), (16, 16, -64));
    assert_eq!(b.meta.missing_chunks, 0);
    let at = |x: usize, z: usize| z * 16 + x;
    // terra: suolo a 64, sotto l'albero e sotto l'erba
    assert_eq!(b.ground_y(at(0, 0)), 64);
    assert_eq!(b.ground_y(at(2, 2)), 64);
    assert_eq!(b.ground_y(at(5, 5)), 64);
    assert_eq!(b.water_y(at(0, 0)), None);
    // chioma sopra l'albero
    assert_eq!(b.canopy.data[at(2, 2)] as i32 + b.meta.min_y, 70);
    assert_eq!(b.canopy.data[at(1, 3)] as i32 + b.meta.min_y, 70);
    assert_eq!(b.canopy.data[at(6, 6)], 0);
    // acqua: fondale a 55, superficie a 62
    assert_eq!(b.ground_y(at(12, 4)), 55);
    assert_eq!(b.water_y(at(12, 4)), Some(62));
    // biomi: palette in ordine di scoperta
    assert_eq!(b.meta.biomes, vec!["minecraft:plains", "minecraft:river"]);
    assert_eq!(b.biome.data[at(0, 0)], 0);
    assert_eq!(b.biome.data[at(12, 0)], 1);

    // area più grande del chunk: i chunk mancanti vengono contati e marcati
    let b2 = extract(&dir, [0, 0, 31, 15], 63, &Rules::defaults(), |_| {}).unwrap();
    assert_eq!(b2.meta.missing_chunks, 1);
    let v = b2.valid.as_ref().unwrap();
    assert_eq!(v.data[0], 1);
    assert_eq!(v.data[20], 0);
    std::fs::remove_dir_all(&dir).ok();
}
