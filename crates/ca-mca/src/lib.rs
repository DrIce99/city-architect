//! Lettura dei file region `.mca` di Minecraft (Java Edition, formato 1.18+)
//! ed estrazione del pacchetto del terreno: suolo, acqua, chiome, biomi.

pub mod chunk;
pub mod edit;
pub mod extract;
pub mod region;
pub mod rules;
