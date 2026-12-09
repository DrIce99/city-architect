//! Atlante: l'elenco di tutto ciò che la città contiene, con ID stabili e versioni.
//!
//! Formato `atlante/1`: un insediamento e una lista piatta di voci ordinate per ID, pronta da
//! caricare nel database del World Director. Gli ID non dipendono dall'ordine di generazione
//! ma da dove la cosa si trova: `<città>/<tipo>/<chiave>`, con chiave = nome (quartieri,
//! nuclei, porte, piazze) o coordinate (strade: estremi; lotti ed edifici: cella del fronte
//! da cui nasce il lotto; mura: posizione). Se un parametro cambia solo un quartiere, gli ID
//! degli altri restano uguali. Ogni voce ha `version` (versione del generatore) e `hash` del
//! suo contenuto, così il database sa cosa è cambiato.

use crate::buildings::Building;
use crate::lots::{Block, Lot};
use crate::roads::{RoadEdge, RoadNode};
use crate::urban::{District, Gate, Nucleus, PoiIn};
use crate::walls::Walls;
use ca_core::hash::hash_json;
use ca_core::GENERATOR_VERSION;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const ATLAS_FORMAT: &str = "atlante/1";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AtlasParams {
    /// ID dell'insediamento; vuoto = dal nome del progetto.
    pub id: String,
    /// "capitale" | "città" | "borgo" | "villaggio"
    pub kind: String,
    pub region: Option<String>,
    pub faction: Option<String>,
    pub culture: Option<String>,
    /// Stato iniziale delle voci.
    pub status: String,
    /// Includi gli isolati (servono poco a NPC ed economia).
    pub include_blocks: bool,
}
impl Default for AtlasParams {
    fn default() -> Self {
        AtlasParams {
            id: String::new(),
            kind: "città".into(),
            region: None,
            faction: None,
            culture: None,
            status: "pianificato".into(),
            include_blocks: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct AtlasConfig {
    pub params: AtlasParams,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub id: String,
    /// quartiere | nucleo | porta | strada | piazza | mura | porta_mura | torre | isolato | lotto | edificio
    pub r#type: String,
    pub name: Option<String>,
    pub parent: Option<String>,
    /// [x, y, z] del punto di riferimento (centro, porta, ...)
    pub pos: [f64; 3],
    /// [x0, z0, x1, z1]
    pub bbox: Option<[f64; 4]>,
    /// "nord" | "sud" | "est" | "ovest" dove ha senso
    pub orientation: Option<String>,
    pub status: String,
    pub version: String,
    /// hash del contenuto (tipo, padre, posizione, dati): cambia solo se la voce cambia
    pub hash: String,
    pub data: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Settlement {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub region: Option<String>,
    pub faction: Option<String>,
    pub culture: Option<String>,
    pub seed: String,
    pub center: [f64; 3],
    pub bbox: [f64; 4],
    pub capacity: Value,
    pub counts: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Atlas {
    pub format: String,
    pub generator: String,
    pub settlement: Settlement,
    pub entries: Vec<Entry>,
}

/// Differenze rispetto all'atlante precedente.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct AtlasChanges {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
    pub unchanged: usize,
}

pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        let c = match c {
            'à' | 'á' | 'â' | 'ä' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_string()
}

pub struct AtlasInput<'a> {
    pub name: &'a str,
    pub seed: u64,
    pub nuclei: &'a [Nucleus],
    pub districts: &'a [District],
    pub gates: &'a [Gate],
    pub pois: &'a [PoiIn],
    pub nodes: &'a [RoadNode],
    pub edges: &'a [RoadEdge],
    pub walls: &'a Walls,
    pub blocks: &'a [Block],
    pub lots: &'a [Lot],
    pub buildings: &'a [Building],
    /// quota del suolo in (x, z) assolute
    pub ground: &'a dyn Fn(f64, f64) -> i32,
}

fn key(x: f64, z: f64) -> String {
    format!("{}_{}", x.floor() as i64, z.floor() as i64)
}

fn bbox_of(pts: impl Iterator<Item = [f64; 2]>) -> Option<[f64; 4]> {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let mut any = false;
    for p in pts {
        any = true;
        b[0] = b[0].min(p[0]);
        b[1] = b[1].min(p[1]);
        b[2] = b[2].max(p[0]);
        b[3] = b[3].max(p[1]);
    }
    any.then_some(b)
}

#[allow(clippy::too_many_arguments)]
fn entry(
    status: &str,
    id: String,
    ty: &str,
    name: Option<String>,
    parent: Option<String>,
    pos: [f64; 3],
    bbox: Option<[f64; 4]>,
    orientation: Option<String>,
    data: Value,
) -> Entry {
    let hash = hash_json(&json!({
        "type": ty, "name": name, "parent": parent, "pos": pos, "bbox": bbox,
        "orientation": orientation, "data": data,
    }));
    Entry {
        id,
        r#type: ty.into(),
        name,
        parent,
        pos,
        bbox,
        orientation,
        status: status.into(),
        version: GENERATOR_VERSION.into(),
        hash,
        data,
    }
}

pub fn generate(u: &AtlasInput, cfg: &AtlasConfig) -> Atlas {
    let p = &cfg.params;
    let city = if p.id.is_empty() {
        slug(u.name)
    } else {
        slug(&p.id)
    };
    let city = if city.is_empty() {
        "citta".to_string()
    } else {
        city
    };
    let st = p.status.as_str();
    let g = u.ground;
    let mut e: Vec<Entry> = Vec::new();
    let did = |id: &str| format!("{city}/quartiere/{id}");
    let district_of = |d: &Option<String>| d.as_ref().map(|x| did(x));

    for d in u.districts {
        let nu = u.nuclei.iter().find(|n| n.id == d.nucleus);
        let pos = nu.map_or([0.0, 0.0, 0.0], |n| [n.pos[0], n.y as f64, n.pos[1]]);
        e.push(entry(
            st,
            did(&d.id),
            "quartiere",
            Some(d.id.clone()),
            Some(city.clone()),
            pos,
            None,
            None,
            json!({ "kind": d.kind, "form": d.form, "seed": d.seed, "area": d.area,
                    "mean_density": d.mean_density, "nucleus": format!("{city}/nucleo/{}", d.nucleus) }),
        ));
    }
    for n in u.nuclei {
        let parent = u
            .districts
            .iter()
            .find(|d| d.nucleus == n.id)
            .map(|d| did(&d.id));
        e.push(entry(
            st,
            format!("{city}/nucleo/{}", n.id),
            "nucleo",
            Some(n.id.clone()),
            parent,
            [n.pos[0], n.y as f64, n.pos[1]],
            None,
            None,
            json!({ "kind": n.kind, "weight": n.weight }),
        ));
    }
    for gt in u.gates {
        e.push(entry(
            st,
            format!("{city}/porta/{}", gt.id),
            "porta",
            Some(gt.id.clone()),
            Some(city.clone()),
            [gt.pos[0], gt.y as f64, gt.pos[1]],
            None,
            None,
            json!({}),
        ));
    }
    for q in u.pois {
        let bb = bbox_of(q.polygon.iter().copied());
        let c = bb.map_or([0.0, 0.0], |b| [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]);
        let ty = if q.kind == "piazza" {
            "piazza"
        } else {
            "monumento"
        };
        e.push(entry(
            st,
            format!("{city}/{ty}/{}", q.id),
            ty,
            Some(q.id.clone()),
            Some(city.clone()),
            [c[0], g(c[0], c[1]) as f64, c[1]],
            bb,
            None,
            json!({ "kind": q.kind, "polygon": q.polygon }),
        ));
    }
    let node_pos: BTreeMap<&str, [f64; 2]> =
        u.nodes.iter().map(|n| (n.id.as_str(), n.pos)).collect();
    let mut road_ids: BTreeSet<String> = BTreeSet::new();
    for r in u.edges {
        let (a, b) = (node_pos[r.a.as_str()], node_pos[r.b.as_str()]);
        let (ka, kb) = (key(a[0], a[1]), key(b[0], b[1]));
        let (k1, k2) = if ka <= kb { (ka, kb) } else { (kb, ka) };
        let mut id = format!("{city}/strada/{k1}-{k2}");
        // due strade tra gli stessi incroci (raro): si distinguono col punto di mezzo
        if road_ids.contains(&id) {
            let m = r.polyline[r.polyline.len() / 2];
            id = format!("{id}-{}", key(m[0], m[1]));
            let base = id.clone();
            let mut k = 2;
            while road_ids.contains(&id) {
                id = format!("{base}-{k}");
                k += 1;
            }
        }
        road_ids.insert(id.clone());
        let m = r.polyline[r.polyline.len() / 2];
        e.push(entry(
            st,
            id,
            "strada",
            None,
            district_of(&r.district).or(Some(city.clone())),
            [m[0], m[2], m[1]],
            bbox_of(r.polyline.iter().map(|q| [q[0], q[1]])),
            None,
            json!({ "level": r.level, "width": r.width, "length": r.length,
                    "max_grade": r.max_grade, "bridge": r.bridge, "polyline": r.polyline }),
        ));
    }
    if u.walls.mode != "nessuna" {
        let wid = format!("{city}/mura");
        let bb = bbox_of(u.walls.outline.iter().copied());
        let c = bb.map_or([0.0, 0.0], |b| [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]);
        e.push(entry(
            st,
            wid.clone(),
            "mura",
            None,
            Some(city.clone()),
            [c[0], g(c[0], c[1]) as f64, c[1]],
            bb,
            None,
            json!({ "mode": u.walls.mode, "protected": u.walls.protected.iter().map(|d| did(d)).collect::<Vec<_>>(),
                    "length": u.walls.length, "outline": u.walls.outline }),
        ));
        for gt in &u.walls.gates {
            e.push(entry(
                st,
                format!("{city}/porta_mura/{}", key(gt.pos[0], gt.pos[1])),
                "porta_mura",
                None,
                Some(wid.clone()),
                [gt.pos[0], g(gt.pos[0], gt.pos[1]) as f64, gt.pos[1]],
                None,
                None,
                json!({ "level": gt.level, "width": gt.width }),
            ));
        }
        for t in &u.walls.towers {
            e.push(entry(
                st,
                format!("{city}/torre/{}", key(t[0], t[1])),
                "torre",
                None,
                Some(wid.clone()),
                [t[0], g(t[0], t[1]) as f64, t[1]],
                None,
                None,
                json!({}),
            ));
        }
    }
    let block_id: BTreeMap<&str, String> = u
        .blocks
        .iter()
        .map(|b| {
            (
                b.id.as_str(),
                format!(
                    "{city}/isolato/{}",
                    key(b.anchor[0] as f64, b.anchor[1] as f64)
                ),
            )
        })
        .collect();
    if p.include_blocks {
        for b in u.blocks {
            let bb = bbox_of(b.polygon.iter().map(|v| [v[0] as f64, v[1] as f64]));
            let c = bb.map_or([0.0, 0.0], |q| [(q[0] + q[2]) / 2.0, (q[1] + q[3]) / 2.0]);
            e.push(entry(
                st,
                block_id[b.id.as_str()].clone(),
                "isolato",
                None,
                district_of(&b.district),
                [c[0], g(c[0], c[1]) as f64, c[1]],
                bb,
                None,
                json!({ "kind": b.kind, "area": b.area, "courtyard": b.courtyard, "density": b.density }),
            ));
        }
    }
    let lot_id: BTreeMap<&str, String> = u
        .lots
        .iter()
        .map(|l| {
            (
                l.id.as_str(),
                format!(
                    "{city}/lotto/{}",
                    key(l.anchor[0] as f64, l.anchor[1] as f64)
                ),
            )
        })
        .collect();
    let facing_name = |f: [f64; 2]| -> String {
        if f[0].abs() >= f[1].abs() {
            if f[0] >= 0.0 {
                "est"
            } else {
                "ovest"
            }
        } else if f[1] >= 0.0 {
            "sud"
        } else {
            "nord"
        }
        .to_string()
    };
    for l in u.lots {
        let bb = bbox_of(l.polygon.iter().map(|v| [v[0] as f64, v[1] as f64]));
        e.push(entry(
            st,
            lot_id[l.id.as_str()].clone(),
            "lotto",
            None,
            district_of(&l.district),
            [l.centroid[0], l.y_mean, l.centroid[1]],
            bb,
            Some(facing_name(l.facing)),
            json!({ "area": l.area, "frontage": l.frontage, "front": l.road_level,
                    "block": if p.include_blocks { block_id.get(l.block.as_str()).cloned() } else { None },
                    "y_min": l.y_min, "y_max": l.y_max, "slope_mean": l.slope_mean,
                    "density": l.density, "polygon": l.polygon }),
        ));
    }
    let lot_by_id: BTreeMap<&str, &Lot> = u.lots.iter().map(|l| (l.id.as_str(), l)).collect();
    let (mut beds, mut guest, mut work) = (0u32, 0u32, 0u32);
    for b in u.buildings {
        let lid = lot_id[b.lot.as_str()].clone();
        let l = lot_by_id[b.lot.as_str()];
        let [x0, z0, x1, z1] = b.footprint;
        beds += b.beds;
        guest += b.guest_beds;
        work += b.workplaces;
        e.push(entry(
            st,
            format!(
                "{city}/edificio/{}",
                key(l.anchor[0] as f64, l.anchor[1] as f64)
            ),
            "edificio",
            None,
            Some(lid),
            [
                b.door[0] as f64 + 0.5,
                b.base_y as f64 + 1.0,
                b.door[1] as f64 + 0.5,
            ],
            Some([x0 as f64, z0 as f64, x1 as f64 + 1.0, z1 as f64 + 1.0]),
            Some(b.facing.clone()),
            json!({ "use": b.r#use, "district": district_of(&b.district), "floors": b.floors,
                    "height": b.height, "base_y": b.base_y, "width": b.width, "depth": b.depth,
                    "door": b.door, "beds": b.beds, "guest_beds": b.guest_beds,
                    "workplaces": b.workplaces, "floor_list": b.floor_list }),
        ));
    }
    e.sort_by(|a, b| a.id.cmp(&b.id));
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for x in &e {
        *counts.entry(x.r#type.clone()).or_default() += 1;
    }
    let main = u
        .nuclei
        .iter()
        .find(|n| n.kind == "amministrativo")
        .or(u.nuclei.first());
    let center = main.map_or([0.0; 3], |n| [n.pos[0], n.y as f64, n.pos[1]]);
    let bbox = bbox_of(
        u.lots
            .iter()
            .flat_map(|l| l.polygon.iter().map(|v| [v[0] as f64, v[1] as f64]))
            .chain(
                u.edges
                    .iter()
                    .flat_map(|r| r.polyline.iter().map(|q| [q[0], q[1]])),
            ),
    )
    .unwrap_or([0.0; 4]);
    Atlas {
        format: ATLAS_FORMAT.into(),
        generator: format!("city-architect {GENERATOR_VERSION}"),
        settlement: Settlement {
            id: city.clone(),
            name: u.name.into(),
            kind: p.kind.clone(),
            region: p.region.clone(),
            faction: p.faction.clone(),
            culture: p.culture.clone(),
            seed: format!("{:016x}", u.seed),
            center,
            bbox,
            capacity: json!({ "beds": beds, "guest_beds": guest, "workplaces": work }),
            counts,
        },
        entries: e,
    }
}

/// Confronto con un atlante precedente (per ID e hash).
pub fn diff(old: &Atlas, new: &Atlas) -> AtlasChanges {
    let o: BTreeMap<&str, &str> = old
        .entries
        .iter()
        .map(|e| (e.id.as_str(), e.hash.as_str()))
        .collect();
    let n: BTreeMap<&str, &str> = new
        .entries
        .iter()
        .map(|e| (e.id.as_str(), e.hash.as_str()))
        .collect();
    let mut c = AtlasChanges::default();
    for (id, h) in &n {
        match o.get(id) {
            None => c.added.push(id.to_string()),
            Some(oh) if oh != h => c.changed.push(id.to_string()),
            Some(_) => c.unchanged += 1,
        }
    }
    for id in o.keys() {
        if !n.contains_key(id) {
            c.removed.push(id.to_string());
        }
    }
    c
}
