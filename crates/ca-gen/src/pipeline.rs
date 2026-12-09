//! Registro dei passi, stato (aggiornato / da rigenerare) ed esecuzione.
//!
//! Ogni passo ha un `inputs_hash` = hash(versione, configurazione del passo, hash a monte).
//! Lo stato si calcola a catena: se cambia il terreno cambia l'hash atteso di tutti i passi dopo.

use crate::atlas::{self, Atlas, AtlasChanges, AtlasConfig, AtlasInput};
use crate::buildings::{self, Building, BuildingsConfig, BuildingsInput, BuildingsStats};
use crate::ctx::TerrainCtx;
use crate::export::{self, ExportConfig, ExportInput, ExportStats};
use crate::lots::{self, Block, Lot, LotsConfig, LotsInput, LotsStats};
use crate::roads::{self, LevelStats, RoadEdge, RoadNode, RoadsConfig, UrbanInput};
use crate::terrain::{analyze, TerrainParams, TerrainSummary};
use crate::urban::{self, District, Gate, Nucleus, PoiIn, UrbanConfig};
use crate::walls::{self, Walls, WallsConfig, WallsInput};
use ca_core::bundle::TerrainBundle;
use ca_core::hash::hash_json;
use ca_core::output::{read_header, write_json, StepHeader};
use ca_core::project::{CityProject, GENERATED_DIR};
use ca_core::rng::derive_seed;
use ca_core::{err, Raster, Result, GENERATOR_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Passi in ordine. Ognuno dipende da quelli prima.
pub const STEPS: [&str; 8] = [
    "terrain",
    "urban",
    "roads",
    "walls",
    "lots",
    "buildings",
    "atlas",
    "export",
];

pub fn is_implemented(step: &str) -> bool {
    STEPS.contains(&step)
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct StepStatus {
    pub step: String,
    /// "aggiornato" | "da_rigenerare" | "mancante" | "non_implementato"
    pub state: String,
    pub detail: String,
}

pub fn output_path(dir: &Path, step: &str) -> PathBuf {
    dir.join(GENERATED_DIR).join(format!("{step}.json"))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LayerInfo {
    pub file: String,
    pub dtype: String,
    pub unit: String,
}

// ---------------------------------------------------------------------------
// Configurazioni risolte (con i valori predefiniti) e hash attesi

pub fn terrain_params(proj: &CityProject) -> Result<TerrainParams> {
    Ok(serde_json::from_value(proj.step_params("terrain"))?)
}
fn step_config<T: serde::de::DeserializeOwned + Default>(
    proj: &CityProject,
    step: &str,
) -> Result<T> {
    match proj.steps.get(step) {
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| ca_core::Error::Msg(format!("city.json, steps.{step}: {e}"))),
        None => Ok(T::default()),
    }
}
pub fn urban_config(proj: &CityProject) -> Result<UrbanConfig> {
    step_config(proj, "urban")
}
pub fn roads_config(proj: &CityProject) -> Result<RoadsConfig> {
    step_config(proj, "roads")
}
pub fn walls_config(proj: &CityProject) -> Result<WallsConfig> {
    step_config(proj, "walls")
}
pub fn buildings_config(proj: &CityProject) -> Result<BuildingsConfig> {
    step_config(proj, "buildings")
}
pub fn atlas_config(proj: &CityProject) -> Result<AtlasConfig> {
    step_config(proj, "atlas")
}
pub fn export_config(proj: &CityProject) -> Result<ExportConfig> {
    step_config(proj, "export")
}
pub fn lots_config(proj: &CityProject) -> Result<LotsConfig> {
    step_config(proj, "lots")
}

fn make_hash(config: serde_json::Value, upstream: &BTreeMap<String, String>) -> String {
    hash_json(&json!({ "generator": GENERATOR_VERSION, "config": config, "upstream": upstream }))
}

/// Hash attesi di ogni passo implementato, con i relativi `upstream`.
fn expected(
    proj: &CityProject,
    bundle: &TerrainBundle,
) -> Result<BTreeMap<&'static str, (String, BTreeMap<String, String>)>> {
    let mut out = BTreeMap::new();
    let mut up = BTreeMap::new();
    up.insert("terrain_bundle".to_string(), bundle.content_hash());
    let th = make_hash(serde_json::to_value(terrain_params(proj)?)?, &up);
    out.insert("terrain", (th.clone(), up));

    let mut up = BTreeMap::new();
    up.insert("terrain".to_string(), th.clone());
    let ucfg =
        json!({ "urban": urban_config(proj)?, "overrides": proj.overrides, "seed": proj.seed });
    let uh = make_hash(ucfg, &up);
    out.insert("urban", (uh.clone(), up));

    let mut up = BTreeMap::new();
    up.insert("terrain".to_string(), th);
    up.insert("urban".to_string(), uh);
    let rcfg = json!({ "roads": roads_config(proj)?, "seed": proj.seed });
    let rh = make_hash(rcfg, &up);
    out.insert("roads", (rh.clone(), up.clone()));

    let mut up = up;
    up.insert("roads".to_string(), rh);
    let wcfg = json!({ "walls": walls_config(proj)?, "seed": proj.seed });
    let wh = make_hash(wcfg, &up);
    out.insert("walls", (wh.clone(), up.clone()));

    let mut up = up;
    up.insert("walls".to_string(), wh);
    let lcfg = json!({ "lots": lots_config(proj)?, "seed": proj.seed });
    let lh = make_hash(lcfg, &up);
    out.insert("lots", (lh.clone(), up.clone()));

    let mut up = up;
    up.insert("lots".to_string(), lh);
    let bcfg = json!({ "buildings": buildings_config(proj)?, "seed": proj.seed });
    let bh = make_hash(bcfg, &up);
    out.insert("buildings", (bh.clone(), up.clone()));

    let mut up = up;
    up.insert("buildings".to_string(), bh);
    let acfg = json!({ "atlas": atlas_config(proj)?, "name": proj.name, "seed": proj.seed });
    let ah = make_hash(acfg, &up);
    out.insert("atlas", (ah.clone(), up.clone()));

    let ecfg = json!({ "export": export_config(proj)?, "seed": proj.seed });
    let eh = make_hash(ecfg, &up);
    out.insert("export", (eh, up));
    Ok(out)
}

pub fn status(dir: &Path) -> Result<Vec<StepStatus>> {
    let proj = CityProject::load(dir)?;
    let bundle = TerrainBundle::load(&proj.terrain_dir(dir))?;
    let exp = expected(&proj, &bundle)?;
    let mut out = Vec::new();
    for step in STEPS {
        let st = |s: &str, d: String| StepStatus {
            step: step.into(),
            state: s.into(),
            detail: d,
        };
        let Some((hash, _)) = exp.get(step) else {
            out.push(st("non_implementato", "arriva nelle prossime fasi".into()));
            continue;
        };
        out.push(match read_header(&output_path(dir, step)) {
            None => st("mancante", "mai generato".into()),
            Some(h) if &h.inputs_hash != hash => {
                st("da_rigenerare", "parametri o passi a monte cambiati".into())
            }
            Some(h) => st("aggiornato", h.inputs_hash),
        });
    }
    Ok(out)
}

fn header(
    step: &str,
    seed: u64,
    exp: &BTreeMap<&'static str, (String, BTreeMap<String, String>)>,
) -> StepHeader {
    let (h, up) = &exp[step];
    StepHeader {
        step: step.into(),
        generator: GENERATOR_VERSION.into(),
        seed: format!("{:016x}", derive_seed(seed, &[step])),
        inputs_hash: h.clone(),
        upstream: up.clone(),
    }
}

/// Un passo a monte deve essere aggiornato prima di usarlo.
fn require_fresh(
    dir: &Path,
    step: &str,
    exp: &BTreeMap<&'static str, (String, BTreeMap<String, String>)>,
) -> Result<()> {
    match read_header(&output_path(dir, step)) {
        Some(h) if h.inputs_hash == exp[step].0 => Ok(()),
        Some(_) => err(format!(
            "il passo '{step}' non è aggiornato: rigeneralo prima (o usa 'run all')"
        )),
        None => err(format!(
            "manca il passo '{step}': eseguilo prima (o usa 'run all')"
        )),
    }
}

// ---------------------------------------------------------------------------
// terrain

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TerrainOutputData {
    pub origin: [i32; 2],
    pub width: usize,
    pub depth: usize,
    pub params: TerrainParams,
    pub layers: BTreeMap<String, LayerInfo>,
    pub summary: TerrainSummary,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TerrainOutput {
    #[serde(flatten)]
    pub header: StepHeader,
    pub data: TerrainOutputData,
}

pub fn run_terrain(dir: &Path) -> Result<TerrainOutput> {
    let proj = CityProject::load(dir)?;
    let bundle = TerrainBundle::load(&proj.terrain_dir(dir))?;
    let exp = expected(&proj, &bundle)?;
    let params = terrain_params(&proj)?;
    let a = analyze(&bundle, &params);
    let gen = dir.join(GENERATED_DIR);
    std::fs::create_dir_all(&gen)?;
    let mut layers = BTreeMap::new();
    for (name, dtype, unit, bytes) in a.layers() {
        let file = format!("terrain.{name}.{dtype}");
        std::fs::write(gen.join(&file), bytes)?;
        layers.insert(
            name.to_string(),
            LayerInfo {
                file,
                dtype: dtype.into(),
                unit: unit.into(),
            },
        );
    }
    let out = TerrainOutput {
        header: header("terrain", proj.seed, &exp),
        data: TerrainOutputData {
            origin: bundle.meta.origin,
            width: bundle.meta.width,
            depth: bundle.meta.depth,
            params,
            layers,
            summary: a.summary,
        },
    };
    write_json(&output_path(dir, "terrain"), &out)?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// urban

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UrbanOutputData {
    pub config: UrbanConfig,
    pub center: [f64; 2],
    pub radius: f64,
    pub footprint_area: usize,
    pub nuclei: Vec<Nucleus>,
    pub districts: Vec<District>,
    pub gates: Vec<Gate>,
    pub pois: Vec<PoiIn>,
    pub layers: BTreeMap<String, LayerInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UrbanOutput {
    #[serde(flatten)]
    pub header: StepHeader,
    pub data: UrbanOutputData,
}

pub fn run_urban(dir: &Path) -> Result<UrbanOutput> {
    let proj = CityProject::load(dir)?;
    let (ctx, _) = TerrainCtx::load(dir, &proj)?;
    let exp = expected(&proj, &ctx.bundle)?;
    require_fresh(dir, "terrain", &exp)?;
    let cfg = urban_config(&proj)?;
    let r = urban::generate(&ctx, &cfg, proj.seed, &proj.overrides);
    let gen = dir.join(GENERATED_DIR);
    let mut layers = BTreeMap::new();
    for (name, unit, raster) in [
        ("density", "0-255 = densità 0-1", &r.density),
        (
            "district",
            "indice in districts, 255 = fuori città",
            &r.district,
        ),
    ] {
        let file = format!("urban.{name}.u8");
        raster.save(&gen.join(&file))?;
        layers.insert(
            name.to_string(),
            LayerInfo {
                file,
                dtype: "u8".into(),
                unit: unit.into(),
            },
        );
    }
    let out = UrbanOutput {
        header: header("urban", proj.seed, &exp),
        data: UrbanOutputData {
            config: cfg,
            center: r.center,
            radius: r.radius,
            footprint_area: r.footprint_area,
            nuclei: r.nuclei,
            districts: r.districts,
            gates: r.gates,
            pois: r.pois,
            layers,
        },
    };
    write_json(&output_path(dir, "urban"), &out)?;
    Ok(out)
}

fn load_urban(dir: &Path, w: usize, h: usize) -> Result<(UrbanOutput, Raster<u8>, Raster<u8>)> {
    let out: UrbanOutput =
        serde_json::from_str(&std::fs::read_to_string(output_path(dir, "urban"))?)?;
    let gen = dir.join(GENERATED_DIR);
    let d = Raster::<u8>::load(&gen.join(&out.data.layers["density"].file), w, h)?;
    let k = Raster::<u8>::load(&gen.join(&out.data.layers["district"].file), w, h)?;
    Ok((out, d, k))
}

// ---------------------------------------------------------------------------
// roads

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RoadsOutputData {
    pub config: RoadsConfig,
    pub stats: BTreeMap<String, LevelStats>,
    pub nodes: Vec<RoadNode>,
    pub edges: Vec<RoadEdge>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RoadsOutput {
    #[serde(flatten)]
    pub header: StepHeader,
    pub data: RoadsOutputData,
}

pub fn run_roads(dir: &Path) -> Result<RoadsOutput> {
    let proj = CityProject::load(dir)?;
    let (ctx, _) = TerrainCtx::load(dir, &proj)?;
    let exp = expected(&proj, &ctx.bundle)?;
    require_fresh(dir, "terrain", &exp)?;
    require_fresh(dir, "urban", &exp)?;
    let (u, density, district) = load_urban(dir, ctx.w, ctx.h)?;
    let cfg = roads_config(&proj)?;
    let ui = UrbanInput {
        nuclei: &u.data.nuclei,
        gates: &u.data.gates,
        districts: &u.data.districts,
        pois: &u.data.pois,
        density: &density,
        district: &district,
    };
    let r = roads::generate(&ctx, &ui, &cfg, proj.seed);
    let out = RoadsOutput {
        header: header("roads", proj.seed, &exp),
        data: RoadsOutputData {
            config: cfg,
            stats: r.stats,
            nodes: r.nodes,
            edges: r.edges,
        },
    };
    write_json(&output_path(dir, "roads"), &out)?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// walls

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WallsOutputData {
    pub config: WallsConfig,
    #[serde(flatten)]
    pub walls: Walls,
    pub layers: BTreeMap<String, LayerInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WallsOutput {
    #[serde(flatten)]
    pub header: StepHeader,
    pub data: WallsOutputData,
}

pub fn run_walls(dir: &Path) -> Result<WallsOutput> {
    let proj = CityProject::load(dir)?;
    let (ctx, _) = TerrainCtx::load(dir, &proj)?;
    let exp = expected(&proj, &ctx.bundle)?;
    for s in ["terrain", "urban", "roads"] {
        require_fresh(dir, s, &exp)?;
    }
    let (u, density, district) = load_urban(dir, ctx.w, ctx.h)?;
    let r: RoadsOutput =
        serde_json::from_str(&std::fs::read_to_string(output_path(dir, "roads"))?)?;
    let cfg = walls_config(&proj)?;
    let wi = WallsInput {
        nuclei: &u.data.nuclei,
        districts: &u.data.districts,
        density: &density,
        district: &district,
        footprint_area: u.data.footprint_area,
        edges: &r.data.edges,
    };
    let res = walls::generate(&ctx, &wi, &cfg);
    let gen = dir.join(GENERATED_DIR);
    res.wall.save(&gen.join("walls.wall.u8"))?;
    let mut layers = BTreeMap::new();
    layers.insert(
        "wall".into(),
        LayerInfo {
            file: "walls.wall.u8".into(),
            dtype: "u8".into(),
            unit: "0 nessuno, 1 mura, 2 porta, 3 via di ronda".into(),
        },
    );
    let out = WallsOutput {
        header: header("walls", proj.seed, &exp),
        data: WallsOutputData {
            config: cfg,
            walls: res.walls,
            layers,
        },
    };
    write_json(&output_path(dir, "walls"), &out)?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// lots

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LotsOutputData {
    pub config: LotsConfig,
    pub stats: LotsStats,
    pub layers: BTreeMap<String, LayerInfo>,
    pub blocks: Vec<Block>,
    pub lots: Vec<Lot>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LotsOutput {
    #[serde(flatten)]
    pub header: StepHeader,
    pub data: LotsOutputData,
}

pub fn run_lots(dir: &Path) -> Result<LotsOutput> {
    let proj = CityProject::load(dir)?;
    let (ctx, _) = TerrainCtx::load(dir, &proj)?;
    let exp = expected(&proj, &ctx.bundle)?;
    for s in ["terrain", "urban", "roads", "walls"] {
        require_fresh(dir, s, &exp)?;
    }
    let (u, density, district) = load_urban(dir, ctx.w, ctx.h)?;
    let r: RoadsOutput =
        serde_json::from_str(&std::fs::read_to_string(output_path(dir, "roads"))?)?;
    let wall = Raster::<u8>::load(&dir.join(GENERATED_DIR).join("walls.wall.u8"), ctx.w, ctx.h)?;
    let cfg = lots_config(&proj)?;
    let li = LotsInput {
        districts: &u.data.districts,
        pois: &u.data.pois,
        density: &density,
        district: &district,
        edges: &r.data.edges,
        wall: Some(&wall),
    };
    let res = lots::generate(&ctx, &li, &cfg);
    let gen = dir.join(GENERATED_DIR);
    let mut layers = BTreeMap::new();
    res.lot.save(&gen.join("lots.lot.u16"))?;
    layers.insert(
        "lot".into(),
        LayerInfo {
            file: "lots.lot.u16".into(),
            dtype: "u16".into(),
            unit: "indice in lots + 1, 0 = nessuno".into(),
        },
    );
    res.block.save(&gen.join("lots.block.u16"))?;
    layers.insert(
        "block".into(),
        LayerInfo {
            file: "lots.block.u16".into(),
            dtype: "u16".into(),
            unit: "indice in blocks + 1, 0 = nessuno".into(),
        },
    );
    res.kind.save(&gen.join("lots.kind.u8"))?;
    layers.insert(
        "kind".into(),
        LayerInfo {
            file: "lots.kind.u8".into(),
            dtype: "u8".into(),
            unit: "0 nessuno, 1 strada, 2 lotto, 3 cortile, 4 verde, 5 monumento, 6 piazza, 7 mura"
                .into(),
        },
    );
    let out = LotsOutput {
        header: header("lots", proj.seed, &exp),
        data: LotsOutputData {
            config: cfg,
            stats: res.stats,
            layers,
            blocks: res.blocks,
            lots: res.lots,
        },
    };
    write_json(&output_path(dir, "lots"), &out)?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// buildings

fn load_json<T: serde::de::DeserializeOwned>(dir: &Path, step: &str) -> Result<T> {
    Ok(serde_json::from_str(&std::fs::read_to_string(
        output_path(dir, step),
    )?)?)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BuildingsOutputData {
    pub config: BuildingsConfig,
    pub stats: BuildingsStats,
    pub layers: BTreeMap<String, LayerInfo>,
    pub buildings: Vec<Building>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BuildingsOutput {
    #[serde(flatten)]
    pub header: StepHeader,
    pub data: BuildingsOutputData,
}

pub fn run_buildings(dir: &Path) -> Result<BuildingsOutput> {
    let proj = CityProject::load(dir)?;
    let (ctx, _) = TerrainCtx::load(dir, &proj)?;
    let exp = expected(&proj, &ctx.bundle)?;
    for s in ["terrain", "urban", "roads", "walls", "lots"] {
        require_fresh(dir, s, &exp)?;
    }
    let (u, density, district) = load_urban(dir, ctx.w, ctx.h)?;
    let wo: WallsOutput = load_json(dir, "walls")?;
    let lo: LotsOutput = load_json(dir, "lots")?;
    let gen = dir.join(GENERATED_DIR);
    let lot = Raster::<u16>::load(&gen.join("lots.lot.u16"), ctx.w, ctx.h)?;
    let kind = Raster::<u8>::load(&gen.join("lots.kind.u8"), ctx.w, ctx.h)?;
    let gates: Vec<[f64; 2]> = u
        .data
        .gates
        .iter()
        .map(|g| g.pos)
        .chain(wo.data.walls.gates.iter().map(|g| g.pos))
        .collect();
    let cfg = buildings_config(&proj)?;
    let bi = BuildingsInput {
        lots: &lo.data.lots,
        districts: &u.data.districts,
        density: &density,
        district: &district,
        lot: &lot,
        kind: &kind,
        gates: &gates,
    };
    let res = buildings::generate(&ctx, &bi, &cfg, proj.seed);
    res.building.save(&gen.join("buildings.building.u16"))?;
    let mut layers = BTreeMap::new();
    layers.insert(
        "building".into(),
        LayerInfo {
            file: "buildings.building.u16".into(),
            dtype: "u16".into(),
            unit: "indice in buildings + 1, 0 = nessuno".into(),
        },
    );
    let out = BuildingsOutput {
        header: header("buildings", proj.seed, &exp),
        data: BuildingsOutputData {
            config: cfg,
            stats: res.stats,
            layers,
            buildings: res.buildings,
        },
    };
    write_json(&output_path(dir, "buildings"), &out)?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// atlas

/// Il file dell'atlante vero e proprio, da caricare nel database.
pub const ATLAS_FILE: &str = "atlante.json";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AtlasOutputData {
    pub config: AtlasConfig,
    pub file: String,
    pub settlement: atlas::Settlement,
    /// differenze rispetto all'atlante precedente (se c'era)
    pub changes: Option<AtlasChanges>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AtlasOutput {
    #[serde(flatten)]
    pub header: StepHeader,
    pub data: AtlasOutputData,
}

pub fn run_atlas(dir: &Path) -> Result<AtlasOutput> {
    let proj = CityProject::load(dir)?;
    let (ctx, _) = TerrainCtx::load(dir, &proj)?;
    let exp = expected(&proj, &ctx.bundle)?;
    for s in ["terrain", "urban", "roads", "walls", "lots", "buildings"] {
        require_fresh(dir, s, &exp)?;
    }
    let (u, _, _) = load_urban(dir, ctx.w, ctx.h)?;
    let r: RoadsOutput = load_json(dir, "roads")?;
    let wo: WallsOutput = load_json(dir, "walls")?;
    let lo: LotsOutput = load_json(dir, "lots")?;
    let bo: BuildingsOutput = load_json(dir, "buildings")?;
    let cfg = atlas_config(&proj)?;
    let ground = |x: f64, z: f64| {
        ctx.idx_abs(x, z)
            .map(|i| ctx.ground_y(i))
            .unwrap_or(ctx.bundle.meta.sea_level)
    };
    let ai = AtlasInput {
        name: &proj.name,
        seed: proj.seed,
        nuclei: &u.data.nuclei,
        districts: &u.data.districts,
        gates: &u.data.gates,
        pois: &u.data.pois,
        nodes: &r.data.nodes,
        edges: &r.data.edges,
        walls: &wo.data.walls,
        blocks: &lo.data.blocks,
        lots: &lo.data.lots,
        buildings: &bo.data.buildings,
        ground: &ground,
    };
    let a = atlas::generate(&ai, &cfg);
    let gen = dir.join(GENERATED_DIR);
    let path = gen.join(ATLAS_FILE);
    let changes = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<Atlas>(&t).ok())
        .map(|old| atlas::diff(&old, &a));
    write_json(&path, &a)?;
    let out = AtlasOutput {
        header: header("atlas", proj.seed, &exp),
        data: AtlasOutputData {
            config: cfg,
            file: ATLAS_FILE.into(),
            settlement: a.settlement,
            changes,
        },
    };
    write_json(&output_path(dir, "atlas"), &out)?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// export

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ExportOutputData {
    pub config: ExportConfig,
    pub world: String,
    pub output: String,
    pub stats: ExportStats,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ExportOutput {
    #[serde(flatten)]
    pub header: StepHeader,
    pub data: ExportOutputData,
}

/// Cartella `region` del mondo indicato (accetta sia il mondo sia la cartella region).
pub fn region_dir(dir: &Path, world: &str) -> PathBuf {
    let base = if world.is_empty() {
        dir.join("world")
    } else {
        let p = PathBuf::from(world);
        if p.is_absolute() {
            p
        } else {
            dir.join(p)
        }
    };
    if base.join("region").is_dir() {
        base.join("region")
    } else {
        base
    }
}

/// C'è un mondo da cui esportare?
pub fn export_ready(dir: &Path) -> Result<bool> {
    let proj = CityProject::load(dir)?;
    let cfg = export_config(&proj)?;
    let src = region_dir(dir, &cfg.params.world);
    Ok(std::fs::read_dir(&src)
        .map(|rd| {
            rd.flatten()
                .any(|e| e.file_name().to_string_lossy().ends_with(".mca"))
        })
        .unwrap_or(false))
}

pub fn run_export(dir: &Path) -> Result<ExportOutput> {
    let proj = CityProject::load(dir)?;
    let (ctx, _) = TerrainCtx::load(dir, &proj)?;
    let exp = expected(&proj, &ctx.bundle)?;
    for s in ["terrain", "urban", "roads", "walls", "lots", "buildings"] {
        require_fresh(dir, s, &exp)?;
    }
    let cfg = export_config(&proj)?;
    let src = region_dir(dir, &cfg.params.world);
    let has_mca = std::fs::read_dir(&src)
        .map(|rd| {
            rd.flatten()
                .any(|e| e.file_name().to_string_lossy().ends_with(".mca"))
        })
        .unwrap_or(false);
    if !has_mca {
        return err(format!(
            "nessun file .mca in {}: indica il mondo in steps.export.params.world \
             (la cartella del mondo o la sua cartella region)",
            src.display()
        ));
    }
    let r: RoadsOutput = load_json(dir, "roads")?;
    let wo: WallsOutput = load_json(dir, "walls")?;
    let bo: BuildingsOutput = load_json(dir, "buildings")?;
    let gen = dir.join(GENERATED_DIR);
    let kind = Raster::<u8>::load(&gen.join("lots.kind.u8"), ctx.w, ctx.h)?;
    let lot = Raster::<u16>::load(&gen.join("lots.lot.u16"), ctx.w, ctx.h)?;
    let wall = Raster::<u8>::load(&gen.join("walls.wall.u8"), ctx.w, ctx.h)?;
    let ei = ExportInput {
        kind: &kind,
        lot: &lot,
        edges: &r.data.edges,
        wall: &wall,
        walls: &wo.data.walls,
        buildings: &bo.data.buildings,
    };
    let mut world = ca_mca::edit::World::new(Some(&src));
    let mut stats = export::export(&ctx, &ei, &cfg, &mut world)?;
    let out_dir = dir.join(&cfg.params.output);
    if out_dir.exists() {
        // via le region di un export precedente
        for e in std::fs::read_dir(&out_dir)?.flatten() {
            if e.file_name().to_string_lossy().ends_with(".mca") {
                std::fs::remove_file(e.path())?;
            }
        }
    }
    stats.regions = world.save(&out_dir)?;
    let out = ExportOutput {
        header: header("export", proj.seed, &exp),
        data: ExportOutputData {
            world: src.display().to_string(),
            output: out_dir.display().to_string(),
            config: cfg,
            stats,
        },
    };
    write_json(&output_path(dir, "export"), &out)?;
    Ok(out)
}

// ---------------------------------------------------------------------------

/// Esegue un passo. `"all"` esegue in ordine i passi implementati non aggiornati
/// (ricalcolando lo stato dopo ognuno, così la catena si aggiorna).
pub fn run(dir: &Path, step: &str) -> Result<Vec<String>> {
    if step == "all" {
        let mut done = Vec::new();
        for s in STEPS {
            let st = status(dir)?;
            let me = st.iter().find(|x| x.step == s).unwrap();
            if me.state == "mancante" || me.state == "da_rigenerare" {
                if s == "export" && !export_ready(dir)? {
                    continue; // nessun mondo indicato: l'export si lancia a parte
                }
                run(dir, s)?;
                done.push(s.to_string());
            }
        }
        return Ok(done);
    }
    match step {
        "terrain" => {
            run_terrain(dir)?;
        }
        "urban" => {
            run_urban(dir)?;
        }
        "roads" => {
            run_roads(dir)?;
        }
        "walls" => {
            run_walls(dir)?;
        }
        "lots" => {
            run_lots(dir)?;
        }
        "buildings" => {
            run_buildings(dir)?;
        }
        "atlas" => {
            run_atlas(dir)?;
        }
        "export" => {
            run_export(dir)?;
        }
        s if STEPS.contains(&s) => return err(format!("il passo '{s}' non è ancora implementato")),
        s => {
            return err(format!(
                "passo sconosciuto '{s}' (validi: {}, all)",
                STEPS.join(", ")
            ))
        }
    }
    Ok(vec![step.to_string()])
}

/// city.json di partenza con i parametri predefiniti di ogni passo.
pub fn default_project(
    name: &str,
    seed: u64,
    terrain_path: &str,
    bundle: &TerrainBundle,
) -> CityProject {
    let m = &bundle.meta;
    let cx = m.origin[0] as f64 + m.width as f64 / 2.0;
    let cz = m.origin[1] as f64 + m.depth as f64 / 2.0;
    let radius = (m.width.min(m.depth) as f64 * 0.4).round();
    let mut urban = UrbanConfig::default();
    urban.params.center = Some([cx, cz]);
    urban.params.radius = radius;
    let mut steps = BTreeMap::new();
    steps.insert(
        "terrain".into(),
        json!({ "params": TerrainParams::default() }),
    );
    steps.insert("urban".into(), serde_json::to_value(urban).unwrap());
    steps.insert(
        "roads".into(),
        serde_json::to_value(RoadsConfig::default()).unwrap(),
    );
    steps.insert(
        "walls".into(),
        serde_json::to_value(WallsConfig::default()).unwrap(),
    );
    steps.insert(
        "lots".into(),
        serde_json::to_value(LotsConfig::default()).unwrap(),
    );
    steps.insert(
        "buildings".into(),
        serde_json::to_value(BuildingsConfig::default()).unwrap(),
    );
    steps.insert(
        "atlas".into(),
        serde_json::to_value(AtlasConfig::default()).unwrap(),
    );
    steps.insert(
        "export".into(),
        serde_json::to_value(ExportConfig::default()).unwrap(),
    );
    CityProject {
        format: ca_core::project::PROJECT_FORMAT.into(),
        name: name.into(),
        seed,
        culture: None,
        terrain: ca_core::project::TerrainRef {
            path: terrain_path.into(),
        },
        steps,
        overrides: BTreeMap::new(),
    }
}
