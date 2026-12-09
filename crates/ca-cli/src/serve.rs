//! Server locale per il viewer. Nessun runtime asincrono: un ciclo su `tiny_http`.

use ca_core::bundle::TerrainBundle;
use ca_core::project::{CityProject, GENERATED_DIR};
use ca_gen::pipeline;
use serde_json::json;
use std::path::{Path, PathBuf};
use tiny_http::{Header, Method, Request, Response, Server};

const EMBEDDED: &[(&str, &str, &str)] = &[
    (
        "/",
        include_str!("../../../viewer/index.html"),
        "text/html; charset=utf-8",
    ),
    (
        "/css/viewer.css",
        include_str!("../../../viewer/css/viewer.css"),
        "text/css; charset=utf-8",
    ),
    (
        "/js/main.js",
        include_str!("../../../viewer/js/main.js"),
        "text/javascript; charset=utf-8",
    ),
    (
        "/js/layers.js",
        include_str!("../../../viewer/js/layers.js"),
        "text/javascript; charset=utf-8",
    ),
    (
        "/js/api.js",
        include_str!("../../../viewer/js/api.js"),
        "text/javascript; charset=utf-8",
    ),
];

pub fn serve(dir: &Path, port: u16, viewer_dir: Option<PathBuf>) -> Result<(), String> {
    CityProject::load(dir).map_err(|e| e.to_string())?;
    // Su Windows alcune porte sono riservate (Hyper-V, WSL, Docker) e il bind fallisce:
    // si provano le porte successive e infine una porta libera scelta dal sistema.
    let mut server = None;
    let mut errors = Vec::new();
    for p in (port..port.saturating_add(10)).chain(std::iter::once(0)) {
        let addr = format!("127.0.0.1:{p}");
        match Server::http(&addr) {
            Ok(s) => {
                server = Some(s);
                break;
            }
            Err(e) => errors.push(format!("  {addr}: {e}")),
        }
    }
    let server =
        server.ok_or_else(|| format!("impossibile aprire una porta:\n{}", errors.join("\n")))?;
    if !errors.is_empty() {
        eprintln!("porte non disponibili:\n{}", errors.join("\n"));
    }
    let addr = match server.server_addr() {
        tiny_http::ListenAddr::IP(a) => a.to_string(),
        #[allow(unreachable_patterns)]
        other => other.to_string(),
    };
    println!("viewer su http://{addr}  (lascia aperta questa finestra; Ctrl+C per fermare)");
    for req in server.incoming_requests() {
        if let Err(e) = handle(dir, viewer_dir.as_deref(), req) {
            eprintln!("errore nella risposta: {e}");
        }
    }
    Ok(())
}

fn header(k: &str, v: &str) -> Header {
    Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap()
}

fn json_resp(code: u16, v: serde_json::Value) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_data(serde_json::to_vec(&v).unwrap())
        .with_status_code(code)
        .with_header(header("Content-Type", "application/json; charset=utf-8"))
        .with_header(header("Cache-Control", "no-store"))
}

fn state(dir: &Path) -> Result<serde_json::Value, String> {
    let proj = CityProject::load(dir).map_err(|e| e.to_string())?;
    let terrain_meta: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(proj.terrain_dir(dir).join("terrain.json"))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let status = pipeline::status(dir).map_err(|e| e.to_string())?;
    let mut outputs = serde_json::Map::new();
    for step in pipeline::STEPS {
        let v: serde_json::Value = std::fs::read_to_string(pipeline::output_path(dir, step))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(serde_json::Value::Null);
        outputs.insert(step.to_string(), v);
    }
    Ok(
        json!({ "project": proj, "terrain_meta": terrain_meta, "status": status, "outputs": outputs }),
    )
}

/// Solo nomi di file semplici: niente cartelle, niente "..".
fn safe_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && name != ".." && name != "."
}

fn handle(dir: &Path, viewer_dir: Option<&Path>, mut req: Request) -> std::io::Result<()> {
    let url = req.url().split('?').next().unwrap_or("/").to_string();
    let method = req.method().clone();

    if method == Method::Get {
        if let Some(f) = url
            .strip_prefix("/files/terrain/")
            .or_else(|| url.strip_prefix("/files/generated/"))
        {
            if !safe_name(f) {
                return req.respond(json_resp(400, json!({"error": "nome non valido"})));
            }
            let base = if url.starts_with("/files/terrain/") {
                match CityProject::load(dir) {
                    Ok(p) => p.terrain_dir(dir),
                    Err(e) => return req.respond(json_resp(500, json!({"error": e.to_string()}))),
                }
            } else {
                dir.join(GENERATED_DIR)
            };
            return match std::fs::read(base.join(f)) {
                Ok(bytes) => req.respond(
                    Response::from_data(bytes)
                        .with_header(header("Content-Type", "application/octet-stream"))
                        .with_header(header("Cache-Control", "no-store")),
                ),
                Err(_) => req.respond(json_resp(404, json!({"error": "file non trovato"}))),
            };
        }
        if url == "/api/state" {
            return match state(dir) {
                Ok(v) => req.respond(json_resp(200, v)),
                Err(e) => req.respond(json_resp(500, json!({"error": e}))),
            };
        }
        // file del viewer
        if let Some(vd) = viewer_dir {
            let rel = if url == "/" {
                "index.html"
            } else {
                url.trim_start_matches('/')
            };
            if rel.split('/').all(safe_name) {
                if let Ok(bytes) = std::fs::read(vd.join(rel)) {
                    let ct = EMBEDDED
                        .iter()
                        .find(|e| e.0 == url)
                        .map(|e| e.2)
                        .unwrap_or("application/octet-stream");
                    return req.respond(
                        Response::from_data(bytes).with_header(header("Content-Type", ct)),
                    );
                }
            }
        }
        if let Some((_, body, ct)) = EMBEDDED.iter().find(|e| e.0 == url) {
            return req
                .respond(Response::from_string(*body).with_header(header("Content-Type", ct)));
        }
        return req.respond(json_resp(404, json!({"error": "non trovato"})));
    }

    if method == Method::Put && url == "/api/project" {
        let mut body = String::new();
        req.as_reader().read_to_string(&mut body)?;
        let res = (|| -> Result<(), String> {
            let proj: CityProject =
                serde_json::from_str(&body).map_err(|e| format!("city.json non valido: {e}"))?;
            TerrainBundle::load(&proj.terrain_dir(dir)).map_err(|e| e.to_string())?;
            proj.save(dir).map_err(|e| e.to_string())
        })();
        return match res.and_then(|_| state(dir)) {
            Ok(v) => req.respond(json_resp(200, v)),
            Err(e) => req.respond(json_resp(400, json!({"error": e}))),
        };
    }

    if method == Method::Post {
        if let Some(step) = url.strip_prefix("/api/run/") {
            let t = std::time::Instant::now();
            let res = pipeline::run(dir, step).map_err(|e| e.to_string());
            return match res {
                Ok(done) => {
                    println!("eseguiti {:?} in {:.2?}", done, t.elapsed());
                    match state(dir) {
                        Ok(mut v) => {
                            v["ran"] = json!(done);
                            v["elapsed_ms"] = json!(t.elapsed().as_millis() as u64);
                            req.respond(json_resp(200, v))
                        }
                        Err(e) => req.respond(json_resp(500, json!({"error": e}))),
                    }
                }
                Err(e) => req.respond(json_resp(400, json!({"error": e}))),
            };
        }
    }
    req.respond(json_resp(405, json!({"error": "metodo non supportato"})))
}
