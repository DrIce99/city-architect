//! Mura: se ci sono, cosa proteggono, dove passano, porte e torri.
//!
//! Modi: `nessuna`, `centro` (il quartiere del nucleo amministrativo), `parziale` (alcuni
//! quartieri), `tutta` (tutta la città abbastanza densa), `auto` (sceglie dalla dimensione).
//! Le mura occupano spazio come le strade: una fascia spessa `thickness` lungo il bordo della
//! zona protetta, più una fascia libera interna (`clearance`, la via di ronda).
//! Dove un'arteria attraversa le mura nasce una porta; le altre strade vengono interrotte.
//! Sull'acqua le mura non si costruiscono: fiumi e laghi fanno da difesa.

use crate::ctx::TerrainCtx;
use crate::grid::{box_blur, components, distance, NONE};
use crate::lots::{rasterize_roads, trace_outline};
use crate::roads::{simplify, RoadEdge};
use crate::urban::{District, Nucleus};
use ca_core::output::round2;
use ca_core::Raster;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WallsParams {
    /// "auto" | "nessuna" | "centro" | "parziale" | "tutta"
    pub mode: String,
    /// Per `parziale`: id dei quartieri da proteggere. Vuoto = i quartieri più densi.
    pub districts: Vec<String>,
    /// Sotto questa densità (0-1) le celle restano fuori dalle mura (borghi esterni).
    pub min_density: f64,
    /// Spessore delle mura in blocchi.
    pub thickness: u32,
    /// Fascia libera interna lungo le mura (via di ronda), in blocchi.
    pub clearance: u32,
    /// Raggio di levigatura del tracciato: più alto = mura più tonde, meno rientranze.
    pub smooth: usize,
    /// Distanza tra le torri lungo le mura.
    pub tower_spacing: f64,
    /// Anche le strade secondarie hanno una porta (altrimenti solo le arterie).
    pub secondary_gates: bool,
    /// Entro questa distanza dall'acqua (oltre a mura e ronda) le mura non si costruiscono.
    pub water_margin: u32,
    /// Per `auto`: sotto quest'area (blocchi) niente mura, sopra `auto_partial_area` mura parziali.
    pub auto_min_area: usize,
    pub auto_partial_area: usize,
}
impl Default for WallsParams {
    fn default() -> Self {
        WallsParams {
            mode: "auto".into(),
            districts: vec![],
            min_density: 0.12,
            thickness: 3,
            clearance: 3,
            smooth: 8,
            tower_spacing: 28.0,
            secondary_gates: false,
            water_margin: 3,
            auto_min_area: 25_000,
            auto_partial_area: 200_000,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct WallsConfig {
    pub params: WallsParams,
}

pub struct WallsInput<'a> {
    pub nuclei: &'a [Nucleus],
    pub districts: &'a [District],
    pub density: &'a Raster<u8>,
    pub district: &'a Raster<u8>,
    pub footprint_area: usize,
    pub edges: &'a [RoadEdge],
}

/// Codici di `wall`.
pub mod cell {
    pub const NESSUNO: u8 = 0;
    pub const MURA: u8 = 1;
    pub const PORTA: u8 = 2;
    pub const RONDA: u8 = 3;
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WallGate {
    pub id: String,
    pub pos: [f64; 2],
    /// livello della strada che passa dalla porta
    pub level: String,
    pub width: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Walls {
    /// modo effettivo (con `auto` risolto)
    pub mode: String,
    pub protected: Vec<String>,
    pub protected_area: usize,
    /// lunghezza del tracciato, in blocchi
    pub length: f64,
    pub gates: Vec<WallGate>,
    pub towers: Vec<[f64; 2]>,
    /// tracciato chiuso [x, z]
    pub outline: Vec<[f64; 2]>,
}

pub struct WallsResult {
    pub walls: Walls,
    /// codici in `cell`
    pub wall: Raster<u8>,
}

pub fn resolve_mode(p: &WallsParams, footprint: usize) -> String {
    match p.mode.as_str() {
        "auto" => {
            if footprint < p.auto_min_area {
                "nessuna"
            } else if footprint < p.auto_partial_area {
                "tutta"
            } else {
                "parziale"
            }
        }
        .to_string(),
        m => m.to_string(),
    }
}

pub fn generate(t: &TerrainCtx, u: &WallsInput, cfg: &WallsConfig) -> WallsResult {
    let p = &cfg.params;
    let (w, h) = (t.w, t.h);
    let n = w * h;
    let mode = resolve_mode(p, u.footprint_area);
    let mut wall = Raster::new(w, h, cell::NESSUNO);
    let mut res = Walls {
        mode: mode.clone(),
        protected: vec![],
        protected_area: 0,
        length: 0.0,
        gates: vec![],
        towers: vec![],
        outline: vec![],
    };
    // quartieri protetti
    let main = u
        .nuclei
        .iter()
        .find(|nu| nu.kind == "amministrativo")
        .map(|nu| nu.id.clone());
    let main_k = u
        .districts
        .iter()
        .position(|d| Some(&d.nucleus) == main.as_ref())
        .unwrap_or(0);
    let protect: Vec<usize> = match mode.as_str() {
        "tutta" => (0..u.districts.len()).collect(),
        "centro" => vec![main_k],
        "parziale" if !p.districts.is_empty() => u
            .districts
            .iter()
            .enumerate()
            .filter(|(_, d)| p.districts.contains(&d.id))
            .map(|(k, _)| k)
            .collect(),
        "parziale" => {
            let mut m: Vec<f64> = u.districts.iter().map(|d| d.mean_density).collect();
            m.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let median = m.get(m.len() / 2).copied().unwrap_or(0.0);
            u.districts
                .iter()
                .enumerate()
                .filter(|&(k, d)| k == main_k || d.mean_density >= median)
                .map(|(k, _)| k)
                .collect()
        }
        _ => vec![],
    };
    if protect.is_empty() {
        res.mode = "nessuna".into();
        return WallsResult { walls: res, wall };
    }
    res.protected = protect.iter().map(|&k| u.districts[k].id.clone()).collect();
    let min_d = (p.min_density * 255.0).round() as u8;
    let raw: Vec<f32> = (0..n)
        .map(|i| {
            let k = u.district.data[i];
            (k != 255 && protect.contains(&(k as usize)) && u.density.data[i] >= min_d.max(1)) as u8
                as f32
        })
        .collect();
    // levigatura: niente rientranze strette, tracciato più tondo
    let blur = box_blur(w, h, &raw, p.smooth.max(1), 2);
    let mut mask: Vec<bool> = blur.iter().map(|&v| v >= 0.5).collect();
    // solo la parte più grande, senza buchi
    let (_, comps) = components(w, h, &mask);
    let Some(big) = comps.iter().max_by_key(|c| c.len()) else {
        res.mode = "nessuna".into();
        return WallsResult { walls: res, wall };
    };
    let mut keep = vec![false; n];
    for &c in big {
        keep[c as usize] = true;
    }
    let outside: Vec<bool> = keep.iter().map(|&b| !b).collect();
    let (_, holes) = components(w, h, &outside);
    for hole in holes {
        let border = hole.iter().any(|&c| {
            let (x, z) = (c as usize % w, c as usize / w);
            x == 0 || z == 0 || x + 1 == w || z + 1 == h
        });
        if !border {
            for c in hole {
                keep[c as usize] = true;
            }
        }
    }
    mask = keep;
    res.protected_area = mask.iter().filter(|&&b| b).count();
    if res.protected_area < 64 {
        res.mode = "nessuna".into();
        res.protected.clear();
        return WallsResult { walls: res, wall };
    }

    let th = p.thickness.max(1) as f32;
    let cl = p.clearance as f32;
    let roads = rasterize_roads(t, u.edges);
    // Le strade che corrono lungo il bordo restano fuori: le mura si costruiscono accanto,
    // non sopra. Le strade che entrano restano fuori per un tratto e la porta è più dentro.
    // Poi le strisce troppo sottili per mura e ronda si tolgono. Si ripete finché nessuna
    // strada corre dentro le mura per un lungo tratto.
    let max_w = u.edges.iter().map(|e| e.width).max().unwrap_or(3) as f32;
    let long_gate = (th * (max_w + 2.0) * 1.5) as usize;
    for round in 0..4 {
        let outside: Vec<bool> = mask.iter().map(|&b| !b).collect();
        let (d0, _) = distance(w, h, &outside, None);
        let in_band = |i: usize| mask[i] && roads.data[i] != 0 && d0[i] <= th + 1.0;
        let starts: Vec<usize> = if round == 0 {
            (0..n).filter(|&i| in_band(i)).collect()
        } else {
            // solo le strade che fanno porte troppo lunghe
            let band: Vec<bool> = (0..n).map(|i| in_band(i) && d0[i] <= th).collect();
            let (_, comps) = components(w, h, &band);
            comps
                .into_iter()
                .filter(|c| c.len() > long_gate)
                .flatten()
                .map(|c| c as usize)
                .collect()
        };
        if round > 0 && starts.is_empty() {
            break;
        }
        let reach = th + 10.0;
        let mut stack = starts;
        while let Some(i) = stack.pop() {
            if !mask[i] {
                continue;
            }
            mask[i] = false;
            let (x, z) = (i % w, i / w);
            let mut nb = Vec::with_capacity(4);
            if x > 0 {
                nb.push(i - 1);
            }
            if x + 1 < w {
                nb.push(i + 1);
            }
            if z > 0 {
                nb.push(i - w);
            }
            if z + 1 < h {
                nb.push(i + w);
            }
            for j in nb {
                if mask[j] && roads.data[j] != 0 && d0[j] <= reach {
                    stack.push(j);
                }
            }
        }
        // apertura: via le strisce più sottili di 2 x (mura + ronda)
        let r = th + cl;
        let outside: Vec<bool> = mask.iter().map(|&b| !b).collect();
        let (d1, _) = distance(w, h, &outside, None);
        let core: Vec<bool> = d1.iter().map(|&d| d > r).collect();
        let (d2, _) = distance(w, h, &core, None);
        for i in 0..n {
            mask[i] = mask[i] && d2[i] <= r + 0.5;
        }
        // tieni solo il pezzo più grande
        let (_, comps) = components(w, h, &mask);
        if let Some(big) = comps.iter().max_by_key(|c| c.len()) {
            let mut keep = vec![false; n];
            for &c in big {
                keep[c as usize] = true;
            }
            mask = keep;
        }
    }
    // fasce: mura e via di ronda, misurate dal bordo esterno
    let outside: Vec<bool> = mask.iter().map(|&b| !b).collect();
    let (d_out, _) = distance(w, h, &outside, None);
    for i in 0..n {
        // lungo fiumi, laghi e mare niente mura: l'acqua fa da difesa
        if !mask[i] || (t.water_dist.data[i] as f32) <= th + cl + p.water_margin as f32 {
            continue;
        }
        // la distanza conta dal centro della cella esterna: il primo anello vale 1
        let d = d_out[i];
        if d <= th {
            let lvl = roads.data[i];
            let gate = lvl == 1 || (p.secondary_gates && lvl == 2);
            wall.data[i] = if gate { cell::PORTA } else { cell::MURA };
        } else if d <= th + cl {
            wall.data[i] = cell::RONDA;
        }
    }
    // porte: gruppi connessi di celle PORTA
    let is_gate: Vec<bool> = wall.data.iter().map(|&c| c == cell::PORTA).collect();
    let (_, gcomps) = components(w, h, &is_gate);
    for g in gcomps {
        // frammenti (una strada che sfiora le mura di sbieco): restano mura
        if (g.len() as f32) < th * 2.0 {
            for &c in &g {
                wall.data[c as usize] = cell::MURA;
            }
            continue;
        }
        let m = g.len() as f64;
        let (sx, sz) = g.iter().fold((0.0, 0.0), |a, &c| {
            (a.0 + (c as usize % w) as f64, a.1 + (c as usize / w) as f64)
        });
        let lvl = g.iter().map(|&c| roads.data[c as usize]).min().unwrap_or(1);
        res.gates.push(WallGate {
            id: format!("porta_mura_{}", res.gates.len() + 1),
            pos: [
                round2(sx / m + t.origin[0] as f64 + 0.5),
                round2(sz / m + t.origin[1] as f64 + 0.5),
            ],
            level: crate::roads::LEVELS[(lvl.max(1) - 1) as usize].to_string(),
            width: (m / th as f64).round().max(1.0) as usize,
        });
    }

    // tracciato e torri
    let cells: Vec<u32> = (0..n).filter(|&i| mask[i]).map(|i| i as u32).collect();
    let ring = trace_outline(w, h, &cells, &|i| mask[i]);
    if ring.len() >= 3 {
        // a metà dello spessore, verso l'interno: basta il contorno a celle levigato
        let pts: Vec<[f64; 2]> = ring.iter().map(|v| [v[0] as f64, v[1] as f64]).collect();
        // anello chiuso: si semplifica in due metà, dal primo punto al più lontano e ritorno
        let far = (0..pts.len())
            .max_by(|&a, &b| {
                let da = (pts[a][0] - pts[0][0]).powi(2) + (pts[a][1] - pts[0][1]).powi(2);
                let db = (pts[b][0] - pts[0][0]).powi(2) + (pts[b][1] - pts[0][1]).powi(2);
                da.partial_cmp(&db).unwrap().then(b.cmp(&a))
            })
            .unwrap_or(0);
        let first: Vec<[f64; 2]> = pts[..=far].to_vec();
        let mut second: Vec<[f64; 2]> = pts[far..].to_vec();
        second.push(pts[0]);
        let mut poly: Vec<[f64; 2]> = simplify(&first, 1.5).iter().map(|&k| first[k]).collect();
        poly.pop();
        poly.extend(simplify(&second, 1.5).iter().map(|&k| second[k]));
        let mut length = 0.0;
        for s in poly.windows(2) {
            length += ((s[1][0] - s[0][0]).powi(2) + (s[1][1] - s[0][1]).powi(2)).sqrt();
        }
        res.length = round2(length);
        // torri a passo costante, non sull'acqua né sulle porte
        let step = p.tower_spacing.max(6.0);
        let mut next = 0.0;
        let mut acc = 0.0;
        for s in poly.windows(2) {
            let seg = ((s[1][0] - s[0][0]).powi(2) + (s[1][1] - s[0][1]).powi(2)).sqrt();
            while next <= acc + seg {
                let k = if seg > 0.0 { (next - acc) / seg } else { 0.0 };
                let (x, z) = (
                    s[0][0] + (s[1][0] - s[0][0]) * k,
                    s[0][1] + (s[1][1] - s[0][1]) * k,
                );
                next += step;
                // cella delle mura più vicina, verso l'interno
                let mut found = NONE;
                'f: for r in 0i32..=2 {
                    for dz in -r..=r {
                        for dx in -r..=r {
                            let (cx, cz) = (x as i32 + dx, z as i32 + dz);
                            if cx < 0 || cz < 0 || cx as usize >= w || cz as usize >= h {
                                continue;
                            }
                            let c = cz as usize * w + cx as usize;
                            if wall.data[c] == cell::MURA {
                                found = c as u32;
                                break 'f;
                            }
                        }
                    }
                }
                if found != NONE {
                    let near_gate = res.gates.iter().any(|g| {
                        (g.pos[0] - t.origin[0] as f64 - x).powi(2)
                            + (g.pos[1] - t.origin[1] as f64 - z).powi(2)
                            < (step * 0.35).powi(2)
                    });
                    if !near_gate {
                        res.towers.push([
                            round2(x + t.origin[0] as f64),
                            round2(z + t.origin[1] as f64),
                        ]);
                    }
                }
            }
            acc += seg;
        }
        res.outline = poly
            .iter()
            .map(|q| {
                [
                    round2(q[0] + t.origin[0] as f64),
                    round2(q[1] + t.origin[1] as f64),
                ]
            })
            .collect();
    }
    WallsResult { walls: res, wall }
}
