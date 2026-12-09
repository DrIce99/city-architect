//! Quali blocchi sono "non suolo". Riconoscimento per nome, con jolly `*` all'inizio
//! e/o alla fine. Le liste si possono estendere con un file JSON (`--rules`).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Air,
    Water,
    Trunk,
    Leaves,
    Plant,
    Ground,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub air: Vec<String>,
    pub water: Vec<String>,
    pub trunk: Vec<String>,
    pub leaves: Vec<String>,
    pub plant: Vec<String>,
}

fn v(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

impl Rules {
    pub fn defaults() -> Rules {
        Rules {
            air: v(&["air", "cave_air", "void_air", "light"]),
            water: v(&[
                "water",
                "bubble_column",
                "ice",
                "packed_ice",
                "blue_ice",
                "frosted_ice",
                "kelp",
                "kelp_plant",
                "seagrass",
                "tall_seagrass",
                "sea_pickle",
            ]),
            trunk: v(&[
                "*_log",
                "*_wood",
                "*_stem",
                "*_hyphae",
                "mangrove_roots",
                "bamboo",
                "bamboo_sapling",
            ]),
            leaves: v(&[
                "*leaves*",
                "*_mushroom_block",
                "nether_wart_block",
                "warped_wart_block",
                "shroomlight",
            ]),
            plant: v(&[
                "short_grass",
                "grass",
                "tall_grass",
                "fern",
                "large_fern",
                "dead_bush",
                "bush",
                "short_dry_grass",
                "tall_dry_grass",
                "firefly_bush",
                "leaf_litter",
                "wildflowers",
                "snow",
                "*vine*",
                "*_sapling",
                "*_tulip",
                "dandelion",
                "poppy",
                "blue_orchid",
                "allium",
                "azure_bluet",
                "oxeye_daisy",
                "cornflower",
                "lily_of_the_valley",
                "wither_rose",
                "sunflower",
                "lilac",
                "rose_bush",
                "peony",
                "torchflower",
                "pitcher_plant",
                "pink_petals",
                "sweet_berry_bush",
                "sugar_cane",
                "cactus",
                "cactus_flower",
                "brown_mushroom",
                "red_mushroom",
                "lily_pad",
                "*_carpet",
                "glow_lichen",
                "hanging_roots",
                "cocoa",
                "azalea",
                "flowering_azalea",
                "big_dripleaf",
                "big_dripleaf_stem",
                "small_dripleaf",
                "spore_blossom",
                "pointed_dripstone",
                "*_flower",
                "*_bush",
                "*_grass",
                "*_petals",
                "*_roots",
            ]),
        }
    }

    pub fn extend(&mut self, other: Rules) {
        self.air.extend(other.air);
        self.water.extend(other.water);
        self.trunk.extend(other.trunk);
        self.leaves.extend(other.leaves);
        self.plant.extend(other.plant);
    }

    /// Classifica un blocco dal nome (con o senza namespace) e dalle proprietà.
    pub fn classify(&self, name: &str, waterlogged: bool) -> Kind {
        let short = name.rsplit(':').next().unwrap_or(name);
        let m = |list: &[String]| list.iter().any(|p| glob(p, short) || glob(p, name));
        if m(&self.air) {
            Kind::Air
        } else if m(&self.leaves) {
            Kind::Leaves
        } else if m(&self.trunk) {
            Kind::Trunk
        } else if m(&self.water) || (waterlogged && m(&self.plant)) {
            Kind::Water
        } else if m(&self.plant) {
            Kind::Plant
        } else {
            // compresi scale e lastre sommerse: sono suolo, l'acqua sopra la vede la colonna
            Kind::Ground
        }
    }
}

/// Jolly minimale: `*abc`, `abc*`, `*abc*`, `abc`.
pub fn glob(pat: &str, s: &str) -> bool {
    let (st, en) = (pat.starts_with('*'), pat.ends_with('*') && pat.len() > 1);
    let core = pat.trim_matches('*');
    match (st, en) {
        (true, true) => s.contains(core),
        (true, false) => s.ends_with(core),
        (false, true) => s.starts_with(core),
        (false, false) => s == core,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classifica() {
        let r = Rules::defaults();
        assert_eq!(r.classify("minecraft:oak_log", false), Kind::Trunk);
        assert_eq!(r.classify("minecraft:oak_leaves", false), Kind::Leaves);
        assert_eq!(r.classify("minecraft:grass_block", false), Kind::Ground);
        assert_eq!(r.classify("minecraft:short_grass", false), Kind::Plant);
        assert_eq!(r.classify("minecraft:water", false), Kind::Water);
        assert_eq!(r.classify("minecraft:seagrass", false), Kind::Water);
        assert_eq!(
            r.classify("terralith:some_leaves_variant", false),
            Kind::Leaves
        );
        assert_eq!(r.classify("minecraft:snow_block", false), Kind::Ground);
        assert_eq!(r.classify("minecraft:snow", false), Kind::Plant);
    }
}
