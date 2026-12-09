//! Passi della pipeline di City Architect.
//!
//! Passi: `terrain`, `urban`, `roads`, `walls`, `lots`. Ognuno
//! legge i parametri da `city.json` e scrive in `generated/`.

pub mod ctx;
pub mod grid;
pub mod lots;
pub mod noise;
pub mod pipeline;
pub mod roads;
pub mod synth;
pub mod terrain;
pub mod urban;
pub mod walls;
