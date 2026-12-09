// Viewer di City Architect: vista dall'alto, layer dei passi, strade, parametri.

import { getState, saveProject, runStep, getRaster } from "./api.js";
import { overlays, legendHtml, baseImage, CLASS_NAMES, WATER_NAMES, ROAD_STYLE } from "./layers.js";

const $ = (id) => document.getElementById(id);
const canvas = $("map");
const g = canvas.getContext("2d");

const S = {
  state: null,        // risposta di /api/state
  meta: null,         // terrain.json
  outs: {},           // output dei passi (null se mancano)
  terrain: {},        // ground, water, canopy, biome
  gen: {},            // raster generati per nome
  overlays: [],
  image: null,        // canvas fuori schermo con l'immagine composta
  view: { scale: 1, ox: 0, oy: 0 },
  edited: null,       // parametri in modifica del passo scelto
};

// ---------- caricamento ----------

async function loadAll() {
  S.state = await getState();
  S.meta = S.state.terrain_meta;
  S.outs = S.state.outputs || {};
  const m = S.meta;
  const t = {};
  for (const name of ["ground", "water", "canopy", "biome"]) {
    const l = m.layers[name];
    t[name] = await getRaster("terrain", l.file, l.dtype);
  }
  S.terrain = t;
  S.gen = {};
  for (const step of ["terrain", "urban", "walls", "lots", "buildings"]) {
    const o = S.outs[step];
    if (!o || !o.data.layers) continue;
    for (const [name, l] of Object.entries(o.data.layers)) {
      S.gen[name] = await getRaster("generated", l.file, l.dtype);
    }
  }
  S.wallImage = S.gen.wall ? wallImage(m.width, m.depth, S.gen.wall) : null;
  S.overlays = overlays({ meta: m, out: S.outs.terrain, urban: S.outs.urban, lots: S.outs.lots, buildings: S.outs.buildings });
  renderSide();
  compose();
}

// Mura come immagine: 1 mura, 2 porta, 3 via di ronda.
function wallImage(w, h, data) {
  const img = new Uint8ClampedArray(w * h * 4);
  const col = [null, [40, 40, 46, 255], [150, 70, 40, 255], [190, 170, 140, 170]];
  for (let i = 0; i < w * h; i++) {
    const c = col[data[i]];
    if (!c) continue;
    img.set(c, i * 4);
  }
  const off = document.createElement("canvas");
  off.width = w; off.height = h;
  off.getContext("2d").putImageData(new ImageData(img, w, h), 0, 0);
  return off;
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
  const prev = sel.value || (S.outs.buildings ? "building" : S.outs.lots ? "lot" : S.outs.urban ? "district" : S.outs.terrain ? "buildable" : "none");
  sel.innerHTML = S.overlays.map((o) => `<option value="${o.id}">${o.label}</option>`).join("");
  sel.value = S.overlays.some((o) => o.id === prev) ? prev : "none";

  renderParams();
  renderSummary();
}

// --- parametri: oggetti annidati appiattiti in campi ---

function resolvedParams(step) {
  const o = S.outs[step];
  if (!o) return {};
  return step === "terrain" ? o.data.params : (o.data.config || {}).params || {};
}

function deepMerge(a, b) {
  if (b === undefined) return structuredClone(a);
  if (a && b && typeof a === "object" && typeof b === "object" && !Array.isArray(a) && !Array.isArray(b)) {
    const out = structuredClone(a);
    for (const [k, v] of Object.entries(b)) out[k] = deepMerge(a[k], v);
    return out;
  }
  return structuredClone(b);
}

function flatten(obj, prefix = [], out = []) {
  for (const [k, v] of Object.entries(obj)) {
    const path = [...prefix, k];
    if (v && typeof v === "object" && !Array.isArray(v)) flatten(v, path, out);
    else if (Array.isArray(v) && v.every((x) => typeof x === "number")) v.forEach((x, i) => out.push([[...path, i], x]));
    else out.push([path, v]);
  }
  return out;
}

function setPath(obj, path, value) {
  let o = obj;
  for (let i = 0; i < path.length - 1; i++) {
    if (o[path[i]] === null || typeof o[path[i]] !== "object") o[path[i]] = typeof path[i + 1] === "number" ? [] : {};
    o = o[path[i]];
  }
  o[path[path.length - 1]] = value;
}

const CHOICES = { form: ["organico", "radiale", "ortogonale"] };

function renderParams() {
  const step = $("paramStep").value;
  const saved = ((S.state.project.steps[step] || {}).params) || {};
  S.edited = deepMerge(resolvedParams(step), saved);
  const form = $("params");
  form.innerHTML = "";
  let lastGroup = "";
  for (const [path, v] of flatten(S.edited)) {
    const group = path.length > 1 ? path.slice(0, -1).filter((x) => typeof x === "string").join(".") : "";
    if (group && group !== lastGroup) {
      const gdiv = document.createElement("div");
      gdiv.className = "group";
      gdiv.textContent = group;
      form.appendChild(gdiv);
    }
    lastGroup = group;
    const key = path[path.length - 1];
    const lab = document.createElement("label");
    lab.textContent = typeof key === "number" ? (path.length > 1 ? `${path[path.length - 2]}[${key}]` : key) : key;
    let inp;
    if (typeof v === "boolean") {
      inp = document.createElement("input");
      inp.type = "checkbox";
      inp.checked = v;
      inp.onchange = () => { setPath(S.edited, path, inp.checked); inp.classList.add("changed"); };
    } else if (typeof v === "string" && CHOICES[key]) {
      inp = document.createElement("select");
      inp.innerHTML = CHOICES[key].map((c) => `<option>${c}</option>`).join("");
      inp.value = v;
      inp.onchange = () => { setPath(S.edited, path, inp.value); inp.classList.add("changed"); };
    } else if (typeof v === "string") {
      inp = document.createElement("input");
      inp.value = v;
      inp.oninput = () => { setPath(S.edited, path, inp.value); inp.classList.add("changed"); };
    } else {
      // numero, o null (= automatico / non ammesso): campo vuoto
      inp = document.createElement("input");
      inp.type = "number";
      inp.step = "any";
      inp.placeholder = "auto";
      inp.value = v === null || v === undefined ? "" : v;
      inp.oninput = () => {
        const n = inp.value === "" ? null : Number(inp.value);
        if (n === null || Number.isFinite(n)) setPath(S.edited, path, n);
        inp.classList.toggle("changed", n !== v);
      };
    }
    lab.htmlFor = inp.id = "p_" + path.join("_");
    form.append(lab, inp);
  }
}
$("paramStep").addEventListener("change", renderParams);

function renderSummary() {
  const el = $("summary");
  const T = S.outs.terrain, U = S.outs.urban, R = S.outs.roads, L = S.outs.lots, W = S.outs.walls;
  const B = S.outs.buildings, A = S.outs.atlas, E = S.outs.export;
  if (!T) { el.textContent = "Analisi non ancora generata: premi Rigenera su terrain."; return; }
  let html = "";
  if (B) {
    const st = B.data.stats;
    html += `<b>Edifici</b>: ${st.buildings} (${st.empty_lots} lotti liberi)<table>`;
    for (const [u, n] of Object.entries(st.by_use)) html += `<tr><td>${u}</td><td class="n">${n}</td></tr>`;
    html += `<tr><td>letti</td><td class="n">${st.beds}</td></tr><tr><td>letti per ospiti</td><td class="n">${st.guest_beds}</td></tr>`;
    html += `<tr><td>postazioni di lavoro</td><td class="n">${st.workplaces}</td></tr></table><br>`;
  }
  if (A) {
    const se = A.data.settlement;
    html += `<b>Atlante</b>: <code>${se.id}</code>, ${Object.values(se.counts).reduce((a, b) => a + b, 0)} voci in <code>generated/${A.data.file}</code>`;
    const c = A.data.changes;
    if (c) html += `<br>rispetto al precedente: ${c.added.length} nuove, ${c.removed.length} tolte, ${c.changed.length} cambiate, ${c.unchanged} uguali`;
    html += "<br><br>";
  }
  if (E) {
    const st = E.data.stats;
    html += `<b>Export</b>: ${st.regions.length} region in <code>${E.data.output}</code>, ${st.blocks_set} blocchi`;
    if (st.missing_chunks) html += `, <b>${st.missing_chunks} chunk mancanti</b> (non pregenerati)`;
    html += "<br><br>";
  }
  if (L) {
    const st = L.data.stats;
    html += `<b>Lotti</b>: ${st.lots} lotti in ${st.blocks} isolati<table>`;
    html += `<tr><td>area dei lotti</td><td class="n">${st.lot_area}</td></tr><tr><td>cortili</td><td class="n">${st.courtyard_area}</td></tr>`;
    html += `<tr><td>verde</td><td class="n">${st.green_area}</td></tr><tr><td>strade</td><td class="n">${st.road_area}</td></tr>`;
    html += `<tr><td>piazze</td><td class="n">${st.square_area ?? 0}</td></tr><tr><td>mura</td><td class="n">${st.wall_area ?? 0}</td></tr></table><br>`;
  }
  if (W) {
    const d = W.data;
    const cfgMode = d.config && d.config.params ? d.config.params.mode : "";
    html += `<b>Mura</b>: ${d.mode}${cfgMode === "auto" ? " (scelta automatica)" : ""}`;
    if (d.mode !== "nessuna") {
      html += `<table><tr><td>proteggono</td><td>${d.protected.join(", ")}</td></tr>`;
      html += `<tr><td>lunghezza</td><td class="n">${Math.round(d.length)} blocchi</td></tr>`;
      html += `<tr><td>porte</td><td class="n">${d.gates.length}</td></tr><tr><td>torri</td><td class="n">${d.towers.length}</td></tr></table>`;
    }
    html += "<br>";
  }
  if (U) {
    html += `<b>Città</b>: raggio ${U.data.radius}, ${U.data.footprint_area} blocchi<table>`;
    for (const d of U.data.districts) html += `<tr><td>${d.id}</td><td>${d.form}</td><td class="n">${d.area}</td><td class="n">dens. ${d.mean_density}</td></tr>`;
    html += "</table><br>";
  }
  if (R) {
    html += "<b>Strade</b><table>";
    for (const [lv, st] of Object.entries(R.data.stats)) html += `<tr><td>${lv}</td><td class="n">${st.count}</td><td class="n">${Math.round(st.length)} blocchi</td><td class="n">${st.bridges} ponti</td></tr>`;
    html += "</table><br>";
  }
  const s = T.data.summary;
  const tot = Object.values(s.class_counts).reduce((a, b) => a + b, 0) || 1;
  html += "<b>Terreno</b><table>";
  for (const [k, n] of Object.entries(s.class_counts)) html += `<tr><td>${k}</td><td class="n">${(n / tot * 100).toFixed(1)}%</td></tr>`;
  html += "</table><table>";
  for (const b of s.water_bodies) html += `<tr><td>${b.id}</td><td>${b.kind}</td><td class="n">${b.area} blocchi</td><td class="n">y ${b.level}</td></tr>`;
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
    msg(r.ran && r.ran.length ? `Rigenerati: ${r.ran.join(", ")} in ${r.elapsed_ms} ms.` : "Tutto già aggiornato.");
  } catch (e) {
    msg(e.message, true);
  }
}

$("saveRun").onclick = async () => {
  const step = $("paramStep").value;
  const p = structuredClone(S.state.project);
  p.steps[step] = p.steps[step] || {};
  p.steps[step].params = S.edited;
  $("saveRun").disabled = true;
  try {
    msg("Salvo city.json…");
    await saveProject(p);
    await run("all");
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
        let k = 1;
        if (ov.edges) {
          const x = i % w;
          if ((x < w - 1 && data[i + 1] !== data[i]) || (i + w < w * h && data[i + w] !== data[i])) k = 0.55;
        }
        img[o] = (img[o] * (1 - a) + c[0] * a) * k;
        img[o + 1] = (img[o + 1] * (1 - a) + c[1] * a) * k;
        img[o + 2] = (img[o + 2] * (1 - a) + c[2] * a) * k;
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
for (const id of ["features", "roads", "walls", "nuclei"]) $(id).addEventListener("input", draw);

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

const toScreen = (x, z) => [(x - S.meta.origin[0]) * S.view.scale + S.view.ox, (z - S.meta.origin[1]) * S.view.scale + S.view.oy];

function draw() {
  g.setTransform(1, 0, 0, 1, 0, 0);
  g.clearRect(0, 0, canvas.width, canvas.height);
  if (!S.image) return;
  const v = S.view;
  g.imageSmoothingEnabled = v.scale < 1;
  g.setTransform(v.scale, 0, 0, v.scale, v.ox, v.oy);
  g.drawImage(S.image, 0, 0);
  g.setTransform(1, 0, 0, 1, 0, 0);
  if ($("roads").checked && S.outs.roads) drawRoads();
  if ($("walls").checked) drawWalls();
  if ($("features").checked && S.outs.terrain) drawFeatures();
  if ($("nuclei").checked && S.outs.urban) drawNuclei();
}

function drawRoads() {
  const edges = S.outs.roads.data.edges;
  g.lineCap = "round";
  g.lineJoin = "round";
  // dal livello più minuto al più importante, così le arterie restano sopra
  for (const level of ["vicolo", "secondaria", "arteria"]) {
    const st = ROAD_STYLE[level];
    for (const pass of ["casing", "fill"]) {
      if (pass === "casing" && !st.casing) continue;
      for (const e of edges) {
        if (e.level !== level) continue;
        const wpx = Math.max(st.min, e.width * S.view.scale);
        g.beginPath();
        e.polyline.forEach((p, i) => { const [sx, sy] = toScreen(p[0], p[1]); if (i) g.lineTo(sx, sy); else g.moveTo(sx, sy); });
        if (pass === "casing") { g.strokeStyle = e.bridge ? "#1d4f91" : st.casing; g.lineWidth = wpx + 2 * devicePixelRatio; }
        else { g.strokeStyle = st.color; g.lineWidth = wpx; }
        g.stroke();
      }
    }
  }
}

function drawWalls() {
  const v = S.view;
  // piazze (sopra le strade che le attraversano)
  if (S.outs.urban) {
    for (const q of S.outs.urban.data.pois) {
      if (q.kind !== "piazza") continue;
      g.beginPath();
      q.polygon.forEach((p, i) => { const [sx, sy] = toScreen(p[0], p[1]); if (i) g.lineTo(sx, sy); else g.moveTo(sx, sy); });
      g.closePath();
      g.fillStyle = "#e9cf94";
      g.strokeStyle = "#8a6a2a";
      g.lineWidth = 1.5 * devicePixelRatio;
      g.fill(); g.stroke();
    }
  }
  if (!S.wallImage || !S.outs.walls) return;
  g.imageSmoothingEnabled = false;
  g.setTransform(v.scale, 0, 0, v.scale, v.ox, v.oy);
  g.drawImage(S.wallImage, 0, 0);
  g.setTransform(1, 0, 0, 1, 0, 0);
  const W = S.outs.walls.data;
  const r = Math.max(3 * devicePixelRatio, 3 * v.scale);
  g.fillStyle = "#2a2a30";
  g.strokeStyle = "#f4f1ea";
  g.lineWidth = 1.5 * devicePixelRatio;
  for (const t of W.towers) {
    const [sx, sy] = toScreen(t[0], t[1]);
    g.beginPath(); g.rect(sx - r, sy - r, 2 * r, 2 * r); g.fill(); g.stroke();
  }
}

function marker(sx, sy, shape, fill, label) {
  const r = 6 * devicePixelRatio;
  g.beginPath();
  if (shape === "tri") { g.moveTo(sx, sy - r); g.lineTo(sx + r, sy + r); g.lineTo(sx - r, sy + r); g.closePath(); }
  else if (shape === "sq") g.rect(sx - r, sy - r, 2 * r, 2 * r);
  else g.arc(sx, sy, r, 0, Math.PI * 2);
  g.fillStyle = fill;
  g.strokeStyle = "#fff";
  g.lineWidth = 2 * devicePixelRatio;
  g.stroke(); g.fill();
  g.font = `600 ${12 * devicePixelRatio}px system-ui, sans-serif`;
  g.strokeText(label, sx + r + 3, sy + 4);
  g.fillStyle = "#111";
  g.fillText(label, sx + r + 3, sy + 4);
}

function drawFeatures() {
  for (const f of S.outs.terrain.data.summary.features) {
    const [sx, sy] = toScreen(f.pos[0], f.pos[1]);
    marker(sx, sy, f.kind === "cima" ? "tri" : "sq", f.kind === "cima" ? "#7a3b1d" : "#1d5a7a", f.id);
  }
}

function drawNuclei() {
  const U = S.outs.urban.data;
  for (const gt of U.gates) { const [sx, sy] = toScreen(gt.pos[0], gt.pos[1]); marker(sx, sy, "sq", "#7b2d8e", gt.id); }
  for (const n of U.nuclei) { const [sx, sy] = toScreen(n.pos[0], n.pos[1]); marker(sx, sy, "dot", n.auto ? "#e0a800" : "#d9480f", n.id + (n.auto ? "" : " ✎")); }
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
  if (G.district && S.outs.urban) {
    const d = G.district[i];
    if (d !== 255) {
      const ds = S.outs.urban.data.districts[d];
      lines.push(`quartiere ${ds ? ds.id : d}  densità ${(G.density[i] / 255).toFixed(2)}`);
    } else lines.push("fuori città");
  }
  if (G.lot && S.outs.lots) {
    const id = G.lot[i];
    const l = id ? S.outs.lots.data.lots[id - 1] : null;
    if (l) {
      lines.push(`lotto ${l.id} (isolato ${l.block}): ${l.area} blocchi, fronte ${l.frontage}`);
      lines.push(`  su ${l.road_level}, quota ${l.y_min}-${l.y_max}, pendenza ${l.slope_mean}%`);
    }
  }
  if (G.building && S.outs.buildings && G.building[i]) {
    const b = S.outs.buildings.data.buildings[G.building[i] - 1];
    if (b) {
      lines.push(`edificio ${b.id}: ${b.use}, ${b.width}x${b.depth}, ${b.floors} piani, facciata a ${b.facing}`);
      lines.push(`  letti ${b.beds}${b.guest_beds ? " + " + b.guest_beds + " ospiti" : ""}, postazioni ${b.workplaces}, quota ${b.base_y}`);
    }
  }
  if (G.wall && G.wall[i]) lines.push(["", "mura", "porta nelle mura", "via di ronda"][G.wall[i]]);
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
