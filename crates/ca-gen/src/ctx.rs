//! Terreno + analisi della fase 1, caricati per i passi successivi.

use crate::grid::box_blur;
use crate::pipeline::{output_path, TerrainOutput};
use crate::terrain::{TerrainAnalysis, TerrainParams};
use ca_core::bundle::TerrainBundle;
use ca_core::project::{CityProject, GENERATED_DIR};
use ca_core::{err, Raster, Result};
use std::path::Path;

pub struct TerrainCtx {
    pub bundle: TerrainBundle,
    pub w: usize,
    pub h: usize,
    pub origin: [i32; 2],
    pub slope: Raster<u8>,
    pub class: Raster<u8>,
    pub water_kind: Raster<u8>,
    pub water_dist: Raster<u16>,
    pub buildable: Raster<u8>,
    /// Superficie levigata (suolo, o pelo dell'acqua), y assoluta: pendenze e quote delle strade.
    pub ground_s: Vec<f32>,
}

impl TerrainCtx {
    pub fn new(bundle: TerrainBundle, a: TerrainAnalysis, smoothing: u32) -> Self {
        let (w, h) = (bundle.meta.width, bundle.meta.depth);
        // superficie: sull'acqua conta il pelo dell'acqua (i ponti stanno lì sopra)
        let g: Vec<f32> = (0..w * h)
            .map(|i| {
                bundle
                    .water_y(i)
                    .unwrap_or(i32::MIN)
                    .max(bundle.ground_y(i)) as f32
            })
            .collect();
        let ground_s = box_blur(w, h, &g, smoothing.max(1) as usize, 1);
        TerrainCtx {
            origin: bundle.meta.origin,
            w,
            h,
            slope: a.slope,
            class: a.class,
            water_kind: a.water_kind,
            water_dist: a.water_dist,
            buildable: a.buildable,
            ground_s,
            bundle,
        }
    }

    /// Carica il terreno e i raster della fase 1 già generati.
    pub fn load(dir: &Path, proj: &CityProject) -> Result<(Self, TerrainOutput)> {
        let bundle = TerrainBundle::load(&proj.terrain_dir(dir))?;
        let text = std::fs::read_to_string(output_path(dir, "terrain")).map_err(|_| {
            ca_core::Error::Msg("manca l'analisi del terreno: esegui prima 'run terrain'".into())
        })?;
        let out: TerrainOutput = serde_json::from_str(&text)?;
        let (w, h) = (bundle.meta.width, bundle.meta.depth);
        if out.data.width != w || out.data.depth != h {
            return err("l'analisi del terreno non corrisponde al terreno: rigenera 'terrain'");
        }
        let gen = dir.join(GENERATED_DIR);
        let l8 = |n: &str| Raster::<u8>::load(&gen.join(&out.data.layers[n].file), w, h);
        let a = TerrainAnalysis {
            slope: l8("slope")?,
            class: l8("class")?,
            water_kind: l8("water_kind")?,
            water_dist: Raster::<u16>::load(&gen.join(&out.data.layers["water_dist"].file), w, h)?,
            flood: l8("flood")?,
            forest: l8("forest")?,
            buildable: l8("buildable")?,
            summary: out.data.summary.clone(),
        };
        let smoothing = out.data.params.smoothing;
        Ok((TerrainCtx::new(bundle, a, smoothing), out))
    }

    pub fn from_params(bundle: TerrainBundle, p: &TerrainParams) -> Self {
        let a = crate::terrain::analyze(&bundle, p);
        TerrainCtx::new(bundle, a, p.smoothing)
    }

    #[inline]
    pub fn idx_abs(&self, x: f64, z: f64) -> Option<usize> {
        let cx = (x - self.origin[0] as f64).floor();
        let cz = (z - self.origin[1] as f64).floor();
        if cx < 0.0 || cz < 0.0 || cx >= self.w as f64 || cz >= self.h as f64 {
            return None;
        }
        Some(cz as usize * self.w + cx as usize)
    }
    /// Centro della cella in coordinate assolute.
    #[inline]
    pub fn abs_of(&self, i: usize) -> [f64; 2] {
        [
            (i % self.w) as f64 + self.origin[0] as f64 + 0.5,
            (i / self.w) as f64 + self.origin[1] as f64 + 0.5,
        ]
    }
    #[inline]
    pub fn ground_y(&self, i: usize) -> i32 {
        self.bundle.ground_y(i)
    }
}
