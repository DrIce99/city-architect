//! Passi della pipeline di City Architect.
//!
//! Fase 1: `terrain` (analisi del terreno). Le fasi successive (`urban`, `roads`, `lots`)
//! si aggiungono qui con la stessa forma: parametri da `city.json`, output in `generated/`.

pub mod ctx;
pub mod grid;
pub mod lots;
pub mod noise;
pub mod pipeline;
pub mod roads;
pub mod synth;
pub mod terrain;
pub mod urban;
