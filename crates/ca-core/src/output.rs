//! Intestazione comune degli output dei passi e scrittura JSON stabile.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StepHeader {
    pub step: String,
    pub generator: String,
    /// Seed derivato del passo, in esadecimale (64 bit non entrano esatti in JavaScript).
    pub seed: String,
    /// Hash di parametri del passo + `upstream`.
    pub inputs_hash: String,
    /// Hash degli input a monte (terreno o passi precedenti) usati in questa esecuzione.
    pub upstream: BTreeMap<String, String>,
}

/// Scrive JSON con indentazione e newline finale. Nessuna data: stessi dati, stessi byte.
pub fn write_json<T: Serialize>(path: &Path, v: &T) -> crate::Result<()> {
    let mut s = serde_json::to_string_pretty(v)?;
    s.push('\n');
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, s)?;
    Ok(())
}

/// Arrotonda a 0,01: i numeri nel JSON restano stabili e leggibili.
#[inline]
pub fn round2(v: f64) -> f64 {
    libm::round(v * 100.0) / 100.0
}

/// Legge solo l'intestazione di un output, se il file esiste.
pub fn read_header(path: &Path) -> Option<StepHeader> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}
