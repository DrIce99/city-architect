//! `city.json`: tutto ciò che decide l'utente. Gli output generati stanno in `generated/`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const PROJECT_FORMAT: &str = "city-architect/1";
pub const PROJECT_FILE: &str = "city.json";
pub const GENERATED_DIR: &str = "generated";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CityProject {
    pub format: String,
    pub name: String,
    /// Seed del progetto. Tenerlo sotto 2^53 perché il viewer (JavaScript) lo legga esatto.
    pub seed: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub culture: Option<String>,
    pub terrain: TerrainRef,
    /// Configurazione per passo: `{"terrain": {"params": {...}}, "urban": {...}, ...}`.
    /// I campi che il codice non conosce ancora vengono conservati.
    #[serde(default)]
    pub steps: BTreeMap<String, Value>,
    /// Modifiche per quartiere, es. `"district:porto": {"seed": 99}`.
    #[serde(default)]
    pub overrides: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerrainRef {
    /// Cartella del pacchetto del terreno, relativa a city.json.
    pub path: String,
}

impl CityProject {
    pub fn load(dir: &Path) -> crate::Result<Self> {
        let p = dir.join(PROJECT_FILE);
        let text = std::fs::read_to_string(&p)
            .map_err(|e| crate::Error::Msg(format!("{}: {e}", p.display())))?;
        let proj: CityProject = serde_json::from_str(&text)?;
        if proj.format != PROJECT_FORMAT {
            return crate::err(format!(
                "formato '{}' non supportato (atteso {PROJECT_FORMAT})",
                proj.format
            ));
        }
        Ok(proj)
    }
    pub fn save(&self, dir: &Path) -> crate::Result<()> {
        crate::output::write_json(&dir.join(PROJECT_FILE), self)
    }
    pub fn terrain_dir(&self, project_dir: &Path) -> PathBuf {
        project_dir.join(&self.terrain.path)
    }
    /// `steps[step].params`, oppure `{}`.
    pub fn step_params(&self, step: &str) -> Value {
        self.steps
            .get(step)
            .and_then(|s| s.get("params"))
            .cloned()
            .unwrap_or(Value::Object(Default::default()))
    }
}
