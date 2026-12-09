//! Registro dei passi, stato (aggiornato / da rigenerare) ed esecuzione.

use crate::terrain::{analyze, TerrainParams, TerrainSummary};
use ca_core::bundle::TerrainBundle;
use ca_core::hash::hash_json;
use ca_core::output::{read_header, write_json, StepHeader};
use ca_core::project::{CityProject, GENERATED_DIR};
use ca_core::rng::derive_seed;
use ca_core::{err, Result, GENERATOR_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Passi in ordine. Ognuno dipende da quelli prima.
pub const STEPS: [&str; 4] = ["terrain", "urban", "roads", "lots"];

pub fn is_implemented(step: &str) -> bool {
    step == "terrain"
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

/// Parametri della fase 1 come letti da city.json (con i valori predefiniti per i campi assenti).
pub fn terrain_params(proj: &CityProject) -> Result<TerrainParams> {
    Ok(serde_json::from_value(proj.step_params("terrain"))?)
}

fn terrain_inputs(
    proj: &CityProject,
    bundle: &TerrainBundle,
) -> Result<(TerrainParams, BTreeMap<String, String>, String)> {
    let params = terrain_params(proj)?;
    let mut upstream = BTreeMap::new();
    upstream.insert("terrain_bundle".to_string(), bundle.content_hash());
    let h = hash_json(&json!({
        "generator": GENERATOR_VERSION,
        "params": serde_json::to_value(&params)?,
        "upstream": upstream,
    }));
    Ok((params, upstream, h))
}

pub fn status(dir: &Path) -> Result<Vec<StepStatus>> {
    let proj = CityProject::load(dir)?;
    let bundle = TerrainBundle::load(&proj.terrain_dir(dir))?;
    let mut out = Vec::new();
    let mut upstream_stale = false;
    for step in STEPS {
        let st = |s: &str, d: String| StepStatus {
            step: step.into(),
            state: s.into(),
            detail: d,
        };
        if !is_implemented(step) {
            out.push(st("non_implementato", "arriva nelle prossime fasi".into()));
            continue;
        }
        let expected = match step {
            "terrain" => terrain_inputs(&proj, &bundle)?.2,
            _ => unreachable!(),
        };
        let s = match read_header(&output_path(dir, step)) {
            None => st("mancante", "mai generato".into()),
            Some(h) if h.inputs_hash != expected => {
                st("da_rigenerare", "parametri o input cambiati".into())
            }
            Some(_) if upstream_stale => st("da_rigenerare", "un passo a monte è cambiato".into()),
            Some(h) => st("aggiornato", h.inputs_hash),
        };
        if s.state != "aggiornato" {
            upstream_stale = true;
        }
        out.push(s);
    }
    Ok(out)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LayerInfo {
    pub file: String,
    pub dtype: String,
    pub unit: String,
}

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
    let (params, upstream, inputs_hash) = terrain_inputs(&proj, &bundle)?;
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
        header: StepHeader {
            step: "terrain".into(),
            generator: GENERATOR_VERSION.into(),
            seed: format!("{:016x}", derive_seed(proj.seed, &["terrain"])),
            inputs_hash,
            upstream,
        },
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

/// Esegue un passo. `"all"` esegue in ordine i passi implementati non aggiornati.
/// Restituisce i passi effettivamente eseguiti.
pub fn run(dir: &Path, step: &str) -> Result<Vec<String>> {
    if step == "all" {
        let mut done = Vec::new();
        for s in status(dir)? {
            if s.state == "mancante" || s.state == "da_rigenerare" {
                run(dir, &s.step)?;
                done.push(s.step);
            }
        }
        return Ok(done);
    }
    match step {
        "terrain" => {
            run_terrain(dir)?;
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
    let cx = m.origin[0] + m.width as i32 / 2;
    let cz = m.origin[1] + m.depth as i32 / 2;
    let radius = (m.width.min(m.depth) as f64 * 0.4).round();
    let mut steps = BTreeMap::new();
    steps.insert(
        "terrain".into(),
        json!({ "params": TerrainParams::default() }),
    );
    steps.insert(
        "urban".into(),
        json!({
            "params": {
                "center": [cx, cz],
                "radius": radius,
                "density": { "center": 1.0, "edge": 0.15, "gamma": 1.6 },
                "form": "radiale"
            },
            "nuclei": [],
            "districts": [],
            "pois": [],
            "gates": []
        }),
    );
    steps.insert(
        "roads".into(),
        json!({
            "params": {
                "max_grade": { "arteria": 0.08, "secondaria": 0.15, "vicolo": 0.4 },
                "width": { "arteria": 5, "secondaria": 3, "vicolo": 2 }
            },
            "fixed": []
        }),
    );
    steps.insert(
        "lots".into(),
        json!({ "params": { "area_center": [40, 90], "area_edge": [120, 300], "min_frontage": 5 } }),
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
