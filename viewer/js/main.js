// Viewer di City Architect: vista dall'alto, layer dell'analisi, parametri.

import { getState, saveProject, runStep, getRaster } from "./api.js";
import { overlays, legendHtml, baseImage, CLASS_NAMES, WATER_NAMES } from "./layers.js";

const $ = (id) => document.getElementById(id);
const canvas = $("map");
const g = canvas.getContext("2d");

const S = {
  state: null,        // risposta di /api/state
  meta: null,         // terrain.json
  out: null,          // output del passo terrain
  terrain: {},        // ground, water, canopy, biome
  gen: {},            // raster generati per nome
  overlays: [],
  image: null,        // canvas fuori schermo con l'immagine composta
  view: { scale: 1, ox: 0, oy: 0 },
  editedParams: null, // copia modificabile di steps.terrain.params
};

// ---------- caricamento ----------

async function loadAll() {
  S.state = await getState();
  S.meta = S.state.terrain_meta;
  S.out = S.state.outputs.terrain || null;
  const m = S.meta;
  const t = {};
  for (const name of ["ground", "water", "canopy", "biome"]) {
    const l = m.layers[name];
    t[name] = await getRaster("terrain", l.file, l.dtype);
  }
  S.terrain = t;
  S.gen = {};
  if (S.out) {
    for (const [name, l] of Object.entries(S.out.data.layers)) {
      S.gen[name] = await getRaster("generated", l.file, l.dtype);
    }
  }
  S.overlays = overlays({ meta: m, out: S.out });
  renderSide();
  compose();
}

// ---------- pannello laterale ----------

function renderSide() {
  const p = S.state.project;
  $("title").textContent = p.name;
  $("subtitle").textContent = `seed ${p.seed} · ${S.meta.width}×${S.meta.depth} blocchi · origine ${S.meta.origin.join(", ")}`;

  const steps = $("steps");
  steps.innerHTML = "";
  const labels = { aggiornato: "aggiornato", da_rigenerare: "da rigenerare", mancante: "da generare", non_implementato: "non ancora disponibile" };
  for (const st of S.state.status) {
    const li = document.createElement("li");
    li.innerHTML = `<span class="name">${st.step}</span><span class="state ${st.state}">${labels[st.state] || st.state}</span>`;
    if (st.state !== "non_implementato") {
      const b = document.createElement("button");
      b.className = "small secondary";
      b.textContent = "Rigenera";
      b.onclick = () => run(st.step);
      li.appendChild(b);
    }
    steps.appendChild(li);
  }

  const sel = $("overlay");
  const prev = sel.value || (S.out ? "buildable" : "none");
  sel.innerHTML = S.overlays.map((o) => `<option value="${o.id}">${o.label}</option>`).join("");
  sel.value = S.overlays.some((o) => o.id === prev) ? prev : "none";
  $("legend").innerHTML = legendHtml(currentOverlay());

  renderParams();
  renderSummary();
}

function renderParams() {
  const saved = (S.state.project.steps.terrain || {}).params || {};
  const defaults = S.out ? S.out.data.params : {};
  S.editedParams = { ...defaults, ...saved };
  const form = $("params");
  form.innerHTML = "";
  for (const [k, v] of Object.entries(S.editedParams)) {
    if (typeof v !== "number") continue;
    const lab = document.createElement("label");
    lab.textContent = k;
    lab.htmlFor = "p_" + k;
    const inp = document.createElement("input");
    inp.type = "number";
    inp.step = Number.isInteger(v) ? "1" : "0.01";
    inp.id = "p_" + k;
    inp.value = v;
    inp.oninput = () => {
      const n = Number(inp.value);
      if (Number.isFinite(n)) S.editedParams[k] = n;
      inp.classList.toggle("changed", n !== v);
    };
    form.append(lab, inp);
  }
}

function renderSummary() {
  const el = $("summary");
  if (!S.out) { el.textContent = "Analisi non ancora generata: premi Rigenera su terrain."; return; }
  const s = S.out.data.summary;
  const tot = Object.values(s.class_counts).reduce((a, b) => a + b, 0) || 1;
  let html = "<table>";
  for (const [k, n] of Object.entries(s.class_counts)) {
    html += `<tr><td>${k}</td><td class="n">${(n / tot * 100).toFixed(1)}%</td></tr>`;
  }
  html += "</table><br><table>";
  for (const b of s.water_bodies) {
    html += `<tr><td>${b.id}</td><td>${b.kind}</td><td class="n">${b.area} blocchi</td><td class="n">y ${b.level}</td></tr>`;
  }
  html += "</table><br><table>";
  for (const f of s.features) {
    html += `<tr><td>${f.id}</td><td class="n">${f.pos.map(Math.round).join(", ")}</td><td class="n">y ${Math.round(f.y)}</td></tr>`;
  }
  el.innerHTML = html + "</table>";
}

function msg(text, error = false) {
  const el = $("msg");
  el.textContent = text;
  el.classList.toggle("error", error);
}

async function run(step) {
  msg("Rigenero " + step + "…");
  try {
    const r = await runStep(step);
    await loadAll();
    msg(`Fatto in ${r.elapsed_ms} ms.`);
  } catch (e) {
    msg(e.message, true);
  }
}

$("saveRun").onclick = async () => {
  const p = structuredClone(S.state.project);
  p.steps.terrain = p.steps.terrain || {};
  p.steps.terrain.params = S.editedParams;
  $("saveRun").disabled = true;
  try {
    msg("Salvo city.json…");
    await saveProject(p);
    await run("terrain");
  } catch (e) {
    msg(e.message, true);
  } finally {
    $("saveRun").disabled = false;
  }
};
$("reset").onclick = () => { renderParams(); msg(""); };

// ---------- composizione dell'immagine ----------

function currentOverlay() {
  return S.overlays.find((o) => o.id === $("overlay").value) || S.overlays[0];
}

function compose() {
  const m = S.meta, w = m.width, h = m.depth, t = S.terrain;
  const opts = { contours: $("contours").checked, contourStep: Number($("contourStep").value) || 4, trees: $("trees").checked };
  const img = baseImage(w, h, t.ground, t.water, t.canopy, m.min_y, m.sea_level, opts);
  const ov = currentOverlay();
  if (ov && ov.layer) {
    const data = ov.src === "terrain" ? t[ov.layer] : S.gen[ov.layer];
    const a = Number($("opacity").value) / 100;
    if (data) {
      for (let i = 0; i < w * h; i++) {
        if (ov.skipWater && t.water[i] !== 0) continue;
        const c = ov.color(data[i]);
        if (!c) continue;
        const o = i * 4;
        img[o] = img[o] * (1 - a) + c[0] * a;
        img[o + 1] = img[o + 1] * (1 - a) + c[1] * a;
        img[o + 2] = img[o + 2] * (1 - a) + c[2] * a;
      }
    }
  }
  const off = document.createElement("canvas");
  off.width = w; off.height = h;
  off.getContext("2d").putImageData(new ImageData(img, w, h), 0, 0);
  S.image = off;
  $("legend").innerHTML = legendHtml(ov);
  draw();
}

for (const id of ["overlay", "opacity", "contours", "contourStep", "trees"]) $(id).addEventListener("input", compose);
$("features").addEventListener("input", draw);

// ---------- disegno, zoom e spostamento ----------

function resize() {
  const r = canvas.getBoundingClientRect();
  canvas.width = Math.round(r.width * devicePixelRatio);
  canvas.height = Math.round(r.height * devicePixelRatio);
  draw();
}

function fit() {
  if (!S.meta) return;
  const cw = canvas.width, ch = canvas.height;
  const s = Math.min(cw / S.meta.width, ch / S.meta.depth) * 0.95;
  S.view = { scale: s, ox: (cw - S.meta.width * s) / 2, oy: (ch - S.meta.depth * s) / 2 };
  draw();
}

function draw() {
  g.setTransform(1, 0, 0, 1, 0, 0);
  g.clearRect(0, 0, canvas.width, canvas.height);
  if (!S.image) return;
  const v = S.view;
  g.imageSmoothingEnabled = v.scale < 1;
  g.setTransform(v.scale, 0, 0, v.scale, v.ox, v.oy);
  g.drawImage(S.image, 0, 0);
  g.setTransform(1, 0, 0, 1, 0, 0);
  if ($("features").checked && S.out) drawFeatures();
}

function drawFeatures() {
  const v = S.view, [ox, oz] = S.meta.origin;
  g.font = `${12 * devicePixelRatio}px system-ui, sans-serif`;
  g.lineWidth = 2 * devicePixelRatio;
  for (const f of S.out.data.summary.features) {
    const sx = (f.pos[0] - ox) * v.scale + v.ox;
    const sy = (f.pos[1] - oz) * v.scale + v.oy;
    const r = 5 * devicePixelRatio;
    g.beginPath();
    if (f.kind === "cima") { g.moveTo(sx, sy - r); g.lineTo(sx + r, sy + r); g.lineTo(sx - r, sy + r); g.closePath(); }
    else g.rect(sx - r, sy - r, 2 * r, 2 * r);
    g.fillStyle = f.kind === "cima" ? "#7a3b1d" : "#1d5a7a";
    g.strokeStyle = "#fff";
    g.stroke(); g.fill();
    g.strokeText(f.id, sx + r + 3, sy + 4);
    g.fillStyle = "#111";
    g.fillText(f.id, sx + r + 3, sy + 4);
  }
}

let drag = null;
canvas.addEventListener("mousedown", (e) => { drag = { x: e.clientX, y: e.clientY, ox: S.view.ox, oy: S.view.oy }; canvas.classList.add("drag"); });
window.addEventListener("mouseup", () => { drag = null; canvas.classList.remove("drag"); });
window.addEventListener("mousemove", (e) => {
  if (drag) {
    S.view.ox = drag.ox + (e.clientX - drag.x) * devicePixelRatio;
    S.view.oy = drag.oy + (e.clientY - drag.y) * devicePixelRatio;
    draw();
  }
});
canvas.addEventListener("wheel", (e) => {
  e.preventDefault();
  const r = canvas.getBoundingClientRect();
  const mx = (e.clientX - r.left) * devicePixelRatio, my = (e.clientY - r.top) * devicePixelRatio;
  const k = Math.exp(-e.deltaY * 0.0015);
  const v = S.view;
  const ns = Math.max(0.05, Math.min(64, v.scale * k));
  v.ox = mx - (mx - v.ox) * (ns / v.scale);
  v.oy = my - (my - v.oy) * (ns / v.scale);
  v.scale = ns;
  draw();
}, { passive: false });
canvas.addEventListener("dblclick", fit);

canvas.addEventListener("mousemove", (e) => {
  if (!S.meta) return;
  const r = canvas.getBoundingClientRect();
  const v = S.view;
  const x = Math.floor(((e.clientX - r.left) * devicePixelRatio - v.ox) / v.scale);
  const z = Math.floor(((e.clientY - r.top) * devicePixelRatio - v.oy) / v.scale);
  const m = S.meta;
  if (x < 0 || z < 0 || x >= m.width || z >= m.depth) { $("hover").textContent = ""; return; }
  const i = z * m.width + x, t = S.terrain;
  const lines = [`x ${x + m.origin[0]}  z ${z + m.origin[1]}`, `suolo   y ${t.ground[i] + m.min_y}`];
  if (t.water[i]) lines.push(`acqua   y ${t.water[i] + m.min_y} (prof. ${t.water[i] - t.ground[i]})`);
  if (t.canopy[i]) lines.push(`chioma  y ${t.canopy[i] + m.min_y}`);
  lines.push(`bioma   ${(m.biomes[t.biome[i]] || "?").replace(/^minecraft:/, "")}`);
  const G = S.gen;
  if (G.class) {
    lines.push(`classe  ${CLASS_NAMES[G.class[i]] || "sconosciuto"}`);
    lines.push(`pendenza ${G.slope[i]}%`);
    lines.push(`edificabilità ${(G.buildable[i] / 255).toFixed(2)}`);
    if (G.water_kind[i]) lines.push(`acqua: ${WATER_NAMES[G.water_kind[i]]}`);
    else lines.push(`dall'acqua ${G.water_dist[i] === 65535 ? "-" : G.water_dist[i] + " blocchi"}, ${G.flood[i]} sopra`);
    lines.push(`bosco   ${Math.round(G.forest[i] / 2.55)}%`);
  }
  $("hover").textContent = lines.join("\n");
});
canvas.addEventListener("mouseleave", () => { $("hover").textContent = ""; });

window.addEventListener("resize", resize);

// ---------- avvio ----------

(async () => {
  try {
    resize();
    await loadAll();
    fit();
  } catch (e) {
    msg("Errore: " + e.message, true);
  }
})();
