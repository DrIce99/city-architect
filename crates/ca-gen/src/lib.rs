//! Passi della pipeline di City Architect.
//!
//! Fase 1: `terrain` (analisi del terreno). Le fasi successive (`urban`, `roads`, `lots`)
//! si aggiungono qui con la stessa forma: parametri da `city.json`, output in `generated/`.

pub mod grid;
pub mod noise;
pub mod pipeline;
pub mod synth;
pub mod terrain;
