//! Fase 4: edifici, atlante ed export su un progetto completo (terreno sintetico).

use ca_core::project::CityProject;
use ca_gen::pipeline::{self, AtlasOutput, BuildingsOutput, LotsOutput};
use ca_gen::{atlas, synth};
use ca_mca::chunk::Chunk;
use ca_mca::region::Region;
use ca_mca::rules::Rules;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn project(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("ca-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let terrain = base.join("terrain");
    let b = synth::generate(42, 384);
    b.save(&terrain).unwrap();
    let dir = base.join("citta");
    std::fs::create_dir_all(&dir).unwrap();
    let mut proj = pipeline::default_project("Prova Città", 7, "../terrain", &b);
    let urban = proj.steps.get_mut("urban").unwrap();
    urban["params"]["radius"] = serde_json::json!(150.0);
    proj.save(&dir).unwrap();
    dir
}

fn load<T: serde::de::DeserializeOwned>(dir: &Path, step: &str) -> T {
    serde_json::from_str(&std::fs::read_to_string(pipeline::output_path(dir, step)).unwrap())
        .unwrap()
}

#[test]
fn edifici_atlante_export() {
    let dir = project("f4");
    pipeline::run(&dir, "all").unwrap();
    let lo: LotsOutput = load(&dir, "lots");
    let bo: BuildingsOutput = load(&dir, "buildings");
    let b = &bo.data.buildings;
    assert!(b.len() > 20, "pochi edifici: {}", b.len());

    // ogni impronta sta nel suo lotto e non si sovrappone alle altre
    let tm: serde_json::Value = load(&dir, "terrain");
    let origin = [
        tm["data"]["origin"][0].as_i64().unwrap() as i32,
        tm["data"]["origin"][1].as_i64().unwrap() as i32,
    ];
    let w = tm["data"]["width"].as_u64().unwrap() as usize;
    let h = tm["data"]["depth"].as_u64().unwrap() as usize;
    let lot_r =
        ca_core::Raster::<u16>::load(&dir.join("generated").join("lots.lot.u16"), w, h).unwrap();
    let mut taken = BTreeSet::new();
    for e in b {
        let [x0, z0, x1, z1] = e.footprint;
        let cells = e.cells();
        assert!(
            x1 >= x0 + 4 && z1 >= z0 + 4 && cells.len() >= 25,
            "{}: impronta troppo piccola",
            e.id
        );
        assert_eq!(cells.len(), e.area as usize);
        for &(x, z) in &cells {
            assert!(x >= x0 && x <= x1 && z >= z0 && z <= z1);
            assert!(taken.insert((x, z)), "{} si sovrappone", e.id);
            let i = (z - origin[1]) as usize * w + (x - origin[0]) as usize;
            let li = lot_r.data[i] as usize;
            assert!(
                li > 0 && lo.data.lots[li - 1].id == e.lot,
                "{} fuori dal lotto",
                e.id
            );
        }
        // la porta è sul bordo dell'impronta
        assert!(
            cells.contains(&(e.door[0], e.door[1])),
            "{}: porta fuori",
            e.id
        );
        assert!(ca_gen::buildings::USES.contains(&e.r#use.as_str()));
        assert!(e.floors >= 1 && e.floor_list.len() == e.floors as usize);
        assert!(e.beds + e.guest_beds > 0, "{} senza letti", e.id);
        if e.r#use != "casa" {
            assert!(e.workplaces > 0, "{} ({}) senza postazioni", e.id, e.r#use);
        }
    }
    assert!(b.iter().any(|e| e.r#use == "locanda"), "nessuna locanda");
    assert!(b.iter().any(|e| e.r#use == "bottega"), "nessuna bottega");
    // le impronte seguono i lotti: non tutte rettangolari
    let irregular = b
        .iter()
        .filter(|e| (e.width * e.depth) as usize != e.cells().len())
        .count();
    assert!(
        irregular * 4 >= b.len(),
        "impronte quasi tutte rettangolari: {irregular} su {}",
        b.len()
    );

    // atlante: ID unici, uno per lotto ed edificio, e stabili tra due generazioni
    let ao: AtlasOutput = load(&dir, "atlas");
    let a1: atlas::Atlas = serde_json::from_str(
        &std::fs::read_to_string(dir.join("generated").join(pipeline::ATLAS_FILE)).unwrap(),
    )
    .unwrap();
    let ids: BTreeSet<&str> = a1.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids.len(), a1.entries.len(), "ID duplicati");
    assert_eq!(ao.data.settlement.id, "prova_citta");
    assert_eq!(a1.settlement.counts["edificio"], b.len());
    assert_eq!(a1.settlement.counts["lotto"], lo.data.lots.len());
    pipeline::run(&dir, "atlas").unwrap();
    let ao2: AtlasOutput = load(&dir, "atlas");
    let ch = ao2
        .data
        .changes
        .expect("confronto con l'atlante precedente");
    assert!(ch.added.is_empty() && ch.removed.is_empty() && ch.changed.is_empty());

    // export: serve un mondo; si crea quello sintetico e si rilegge
    let proj = CityProject::load(&dir).unwrap();
    let bundle = ca_core::bundle::TerrainBundle::load(&proj.terrain_dir(&dir)).unwrap();
    ca_gen::export::synth_world(&bundle, &dir.join("world").join("region")).unwrap();
    pipeline::run(&dir, "export").unwrap();
    let out = dir.join("export").join("region");
    let rules = Rules::defaults();
    let block = |x: i32, y: i32, z: i32| -> String {
        let (cx, cz) = (x.div_euclid(16), z.div_euclid(16));
        let r = Region::open(&out, cx.div_euclid(32), cz.div_euclid(32))
            .unwrap()
            .unwrap();
        let nbt = r
            .chunk_nbt(cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize)
            .unwrap()
            .unwrap();
        let c = Chunk::parse(&nbt, &rules).unwrap();
        c.block_name(x.rem_euclid(16) as usize, y, z.rem_euclid(16) as usize)
            .to_string()
    };
    // porta di un edificio e pavimento
    let e = &b[0];
    assert_eq!(
        block(e.door[0], e.base_y + 1, e.door[1]),
        "minecraft:oak_door"
    );
    let set: BTreeSet<(i32, i32)> = e.cells().into_iter().collect();
    let &(ix, iz) = set
        .iter()
        .find(|&&(x, z)| (-1..=1).all(|a| (-1..=1).all(|c| set.contains(&(x + a, z + c)))))
        .expect("una cella interna");
    assert_eq!(block(ix, e.base_y, iz), "minecraft:spruce_planks");
    // il soffitto chiude l'edificio e sopra c'è il tetto
    let top = e.base_y + e.height as i32;
    assert_eq!(block(ix, top, iz), "minecraft:spruce_planks");
    let (cx, cz) = *set.iter().next().unwrap();
    assert!(block(cx, top + 1, cz).starts_with("minecraft:spruce_"));
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}
