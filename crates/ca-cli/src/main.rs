//! `cityarch`: riga di comando di City Architect.

mod serve;

use ca_core::bundle::TerrainBundle;
use ca_core::project::{CityProject, PROJECT_FILE};
use ca_gen::pipeline;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
cityarch - generatore di città per Minecraft

USO:
  cityarch synth <cartella> [--seed N] [--size N]
        Crea un terreno sintetico (colline, fiume, mare, boschi).
  cityarch synth-world <cartella terreno> -o <mondo>
        Scrive i file region (.mca) di un terreno: un mondo di prova per l'export.
  cityarch extract <mondo|cartella region> --bbox x1,z1,x2,z2 -o <cartella> [--sea-level N] [--rules file.json]
        Legge i file .mca e scrive il pacchetto del terreno. --rules aggiunge nomi di blocchi
        da trattare come aria, acqua, tronchi, foglie o piante (utile per le mod).
  cityarch new <progetto> --terrain <cartella terreno> [--name NOME] [--seed N]
        Crea un progetto con city.json di partenza.
  cityarch run <passo|all> [-p <progetto>]
        Rigenera un passo (terrain, urban, roads, walls, lots, buildings, atlas, export)
        o tutti quelli non aggiornati. Con 'all', export si salta se il mondo non è indicato.
  cityarch status [-p <progetto>]
        Mostra lo stato dei passi.
  cityarch serve [-p <progetto>] [--port N] [--viewer <cartella>]
        Apre il viewer su http://127.0.0.1:N (predefinito 8137).

Senza -p il progetto è la cartella corrente.
";

struct Args {
    pos: Vec<String>,
    opts: Vec<(String, String)>,
}

impl Args {
    fn parse(raw: Vec<String>) -> Args {
        let mut pos = Vec::new();
        let mut opts = Vec::new();
        let mut it = raw.into_iter();
        while let Some(a) = it.next() {
            if a.starts_with('-') && a.len() > 1 {
                let v = it.next().unwrap_or_default();
                opts.push((a, v));
            } else {
                pos.push(a);
            }
        }
        Args { pos, opts }
    }
    fn opt(&self, names: &[&str]) -> Option<&str> {
        self.opts
            .iter()
            .rev()
            .find(|(k, _)| names.contains(&k.as_str()))
            .map(|(_, v)| v.as_str())
    }
    fn num<T: std::str::FromStr>(&self, names: &[&str], default: T) -> Result<T, String> {
        match self.opt(names) {
            None => Ok(default),
            Some(v) => v
                .parse()
                .map_err(|_| format!("valore non valido per {}: '{v}'", names[0])),
        }
    }
    fn project(&self) -> PathBuf {
        PathBuf::from(self.opt(&["-p", "--project"]).unwrap_or("."))
    }
}

fn main() -> ExitCode {
    let mut raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() || matches!(raw[0].as_str(), "-h" | "--help" | "help") {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let cmd = raw.remove(0);
    let args = Args::parse(raw);
    let res = match cmd.as_str() {
        "synth" => cmd_synth(&args),
        "synth-world" => cmd_synth_world(&args),
        "extract" => cmd_extract(&args),
        "new" => cmd_new(&args),
        "run" => cmd_run(&args),
        "status" => cmd_status(&args),
        "serve" => serve::serve(
            &args.project(),
            args.num(&["--port"], 8137u16).unwrap_or(8137),
            args.opt(&["--viewer"]).map(PathBuf::from),
        ),
        other => Err(format!(
            "comando sconosciuto '{other}'. Usa 'cityarch help'."
        )),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("errore: {e}");
            ExitCode::FAILURE
        }
    }
}

fn s<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn cmd_synth(a: &Args) -> Result<(), String> {
    let dir = a.pos.first().ok_or("manca la cartella di destinazione")?;
    let seed: u64 = a.num(&["--seed"], 42)?;
    let size: usize = a.num(&["--size"], 1024)?;
    if !(64..=8192).contains(&size) {
        return Err("--size deve stare tra 64 e 8192".into());
    }
    let t = std::time::Instant::now();
    let b = ca_gen::synth::generate(seed, size);
    b.save(Path::new(dir)).map_err(s)?;
    println!(
        "terreno sintetico {size}x{size} (seed {seed}) scritto in {dir} in {:.2?}",
        t.elapsed()
    );
    Ok(())
}

fn cmd_synth_world(a: &Args) -> Result<(), String> {
    let src = a.pos.first().ok_or("manca la cartella del terreno")?;
    let out = a.opt(&["-o", "--out"]).ok_or("manca -o <mondo>")?;
    let t = std::time::Instant::now();
    let b = TerrainBundle::load(Path::new(src)).map_err(s)?;
    let region = Path::new(out).join("region");
    let files = ca_gen::export::synth_world(&b, &region).map_err(s)?;
    println!(
        "{} file region scritti in {} in {:.2?}",
        files.len(),
        region.display(),
        t.elapsed()
    );
    Ok(())
}

fn cmd_extract(a: &Args) -> Result<(), String> {
    let src = a
        .pos
        .first()
        .ok_or("manca la cartella del mondo o della region")?;
    let bbox = a.opt(&["--bbox"]).ok_or("manca --bbox x1,z1,x2,z2")?;
    let v: Vec<i32> = bbox
        .split(',')
        .map(|p| p.trim().parse::<i32>())
        .collect::<Result<_, _>>()
        .map_err(|_| "--bbox non valido")?;
    if v.len() != 4 {
        return Err("--bbox vuole 4 numeri: x1,z1,x2,z2".into());
    }
    let out = a.opt(&["-o", "--out"]).ok_or("manca -o <cartella>")?;
    let sea: i32 = a.num(&["--sea-level"], 63)?;
    let mut rules = ca_mca::rules::Rules::defaults();
    if let Some(rf) = a.opt(&["--rules"]) {
        let text = std::fs::read_to_string(rf).map_err(|e| format!("{rf}: {e}"))?;
        rules.extend(serde_json::from_str(&text).map_err(|e| format!("{rf}: {e}"))?);
    }
    let t = std::time::Instant::now();
    let bundle = ca_mca::extract::extract(
        Path::new(src),
        [v[0], v[1], v[2], v[3]],
        sea,
        &rules,
        |msg| println!("{msg}"),
    )
    .map_err(s)?;
    bundle.save(Path::new(out)).map_err(s)?;
    println!(
        "terreno {}x{} scritto in {out} in {:.2?} (chunk mancanti: {})",
        bundle.meta.width,
        bundle.meta.depth,
        t.elapsed(),
        bundle.meta.missing_chunks
    );
    Ok(())
}

fn cmd_new(a: &Args) -> Result<(), String> {
    let dir = PathBuf::from(a.pos.first().ok_or("manca la cartella del progetto")?);
    let terrain = a
        .opt(&["--terrain"])
        .ok_or("manca --terrain <cartella del terreno>")?;
    if dir.join(PROJECT_FILE).exists() {
        return Err(format!("{} esiste già", dir.join(PROJECT_FILE).display()));
    }
    std::fs::create_dir_all(&dir).map_err(s)?;
    let bundle = TerrainBundle::load(&dir.join(terrain)).map_err(|e| {
        format!(
            "{e}\n(il percorso di --terrain è relativo alla cartella del progetto: {})",
            dir.display()
        )
    })?;
    let name = a.opt(&["--name"]).unwrap_or("Nuova città");
    let seed: u64 = a.num(&["--seed"], 1)?;
    let proj = pipeline::default_project(name, seed, terrain, &bundle);
    proj.save(&dir).map_err(s)?;
    println!("creato {}", dir.join(PROJECT_FILE).display());
    Ok(())
}

fn cmd_run(a: &Args) -> Result<(), String> {
    let step = a.pos.first().ok_or("manca il passo (terrain o all)")?;
    let dir = a.project();
    let t = std::time::Instant::now();
    let done = pipeline::run(&dir, step).map_err(s)?;
    if done.is_empty() {
        println!("tutto aggiornato, niente da rigenerare");
    } else {
        println!("eseguiti: {} in {:.2?}", done.join(", "), t.elapsed());
    }
    print_status(&dir)
}

fn cmd_status(a: &Args) -> Result<(), String> {
    print_status(&a.project())
}

fn print_status(dir: &Path) -> Result<(), String> {
    let proj = CityProject::load(dir).map_err(s)?;
    println!("progetto: {} (seed {})", proj.name, proj.seed);
    for st in pipeline::status(dir).map_err(s)? {
        println!("  {:<10} {:<17} {}", st.step, st.state, st.detail);
    }
    Ok(())
}
