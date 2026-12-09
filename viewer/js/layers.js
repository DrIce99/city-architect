// Definizioni dei layer: colori e legende.

export const CLASS_NAMES = ["pianura", "collina", "ripido", "scogliera", "acqua"];
const CLASS_COLORS = [[167, 201, 112], [222, 196, 108], [201, 126, 74], [110, 70, 60], [70, 130, 200]];
export const WATER_NAMES = ["nessuna", "mare", "lago", "fiume", "stagno"];
const WATER_COLORS = [null, [28, 70, 160], [60, 140, 220], [80, 190, 235], [140, 210, 200]];

function lerp(a, b, t) { return a + (b - a) * t; }

// Rampa di colori: stops = [[t, [r,g,b]], ...] con t in [0,1].
export function ramp(stops) {
  return (t) => {
    t = Math.max(0, Math.min(1, t));
    for (let i = 1; i < stops.length; i++) {
      if (t <= stops[i][0]) {
        const [t0, c0] = stops[i - 1], [t1, c1] = stops[i];
        const k = (t - t0) / (t1 - t0 || 1);
        return [lerp(c0[0], c1[0], k), lerp(c0[1], c1[1], k), lerp(c0[2], c1[2], k)];
      }
    }
    return stops[stops.length - 1][1];
  };
}

const RED_GREEN = [[0, [178, 34, 34]], [0.5, [235, 200, 60]], [1, [40, 150, 70]]];
const GREEN_RED = [[0, [40, 150, 70]], [0.5, [235, 200, 60]], [1, [178, 34, 34]]];
const BLUES = [[0, [20, 60, 150]], [0.4, [90, 170, 220]], [1, [240, 245, 250]]];
const FOREST = [[0, [245, 245, 235]], [1, [20, 90, 40]]];
const DENSITY = [[0, [250, 240, 200]], [0.5, [240, 150, 60]], [1, [150, 30, 40]]];
const DISTRICT_COLORS = [[228, 120, 90], [90, 150, 225], [190, 110, 210], [235, 190, 70], [110, 190, 120], [90, 200, 200], [200, 140, 100], [160, 160, 220]];
export const KIND_NAMES = ["nessuno", "strada", "lotto", "cortile", "verde", "monumento", "piazza", "mura"];
const KIND_COLORS = [null, [70, 70, 70], [222, 170, 120], [150, 200, 140], [100, 170, 100], [170, 110, 200], [235, 205, 140], [35, 35, 40]];
export function lotColor(v) {
  // colore stabile per id
  let x = Math.imul(v ^ 0x9e3779b9, 0x85ebca6b) >>> 0;
  x = Math.imul(x ^ (x >>> 13), 0xc2b2ae35) >>> 0;
  return [150 + (x & 63) * 1.4, 120 + ((x >> 6) & 63) * 1.4, 100 + ((x >> 12) & 63) * 1.4];
}
export function districtColor(i) { return DISTRICT_COLORS[i % DISTRICT_COLORS.length]; }
export const ROAD_STYLE = {
  arteria: { color: "#8c1d18", casing: "#fff4e0", min: 2.5 },
  secondaria: { color: "#2b2b2b", casing: "#f4f1ea", min: 1.5 },
  vicolo: { color: "#6d6d6d", casing: null, min: 1 },
};

function cssRamp(stops) {
  return "linear-gradient(to right, " + stops.map(([t, c]) => `rgb(${c.join(",")}) ${t * 100}%`).join(", ") + ")";
}

function biomeColor(i) {
  // colore stabile per indice (angolo aureo)
  const h = (i * 137.508) % 360;
  const s = 0.45, l = 0.58;
  const k = (n) => (n + h / 30) % 12;
  const a = s * Math.min(l, 1 - l);
  const f = (n) => l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)));
  return [f(0) * 255, f(8) * 255, f(4) * 255];
}

// ctx: { meta (terrain.json), out (output terrain o null) }
export function overlays(ctx) {
  const list = [{ id: "none", label: "Solo rilievo" }];
  if (ctx.out) {
    list.push(
      { id: "class", label: "Classi del terreno", src: "generated", layer: "class",
        color: (v) => CLASS_COLORS[v] || null,
        legend: { type: "cat", items: CLASS_NAMES.map((n, i) => [n, CLASS_COLORS[i]]) },
        describe: (v) => CLASS_NAMES[v] || "sconosciuto" },
      { id: "buildable", label: "Edificabilità", src: "generated", layer: "buildable", skipWater: true,
        color: (v) => ramp(RED_GREEN)(v / 255),
        legend: { type: "ramp", css: cssRamp(RED_GREEN), labels: ["0", "0,5", "1"] },
        describe: (v) => (v / 255).toFixed(2) },
      { id: "slope", label: "Pendenza", src: "generated", layer: "slope", skipWater: true,
        color: (v) => ramp(GREEN_RED)(v / 50),
        legend: { type: "ramp", css: cssRamp(GREEN_RED), labels: ["0%", "25%", "≥50%"] },
        describe: (v) => v + "%" },
      { id: "water_kind", label: "Tipo d'acqua", src: "generated", layer: "water_kind",
        color: (v) => WATER_COLORS[v] || null,
        legend: { type: "cat", items: WATER_NAMES.slice(1).map((n, i) => [n, WATER_COLORS[i + 1]]) },
        describe: (v) => WATER_NAMES[v] || "?" },
      { id: "water_dist", label: "Distanza dall'acqua", src: "generated", layer: "water_dist",
        color: (v) => ramp(BLUES)(v / 200),
        legend: { type: "ramp", css: cssRamp(BLUES), labels: ["0", "100", "≥200 blocchi"] },
        describe: (v) => (v === 65535 ? "nessuna acqua" : v + " blocchi") },
      { id: "flood", label: "Quota sopra l'acqua", src: "generated", layer: "flood", skipWater: true,
        color: (v) => ramp(RED_GREEN)(v / 12),
        legend: { type: "ramp", css: cssRamp(RED_GREEN), labels: ["0", "6", "≥12 blocchi"] },
        describe: (v) => (v === 255 ? "≥255" : v + " blocchi") },
      { id: "forest", label: "Densità del bosco", src: "generated", layer: "forest", skipWater: true,
        color: (v) => (v === 0 ? null : ramp(FOREST)(v / 255)),
        legend: { type: "ramp", css: cssRamp(FOREST), labels: ["0%", "50%", "100%"] },
        describe: (v) => Math.round((v / 255) * 100) + "%" },
    );
  }
  if (ctx.urban) {
    const ds = ctx.urban.data.districts;
    list.push(
      { id: "density", label: "Densità urbana", src: "generated", layer: "density",
        color: (v) => (v === 0 ? null : ramp(DENSITY)(v / 255)),
        legend: { type: "ramp", css: cssRamp(DENSITY), labels: ["0", "0,5", "1"] },
        describe: (v) => (v / 255).toFixed(2) },
      { id: "district", label: "Quartieri", src: "generated", layer: "district",
        color: (v) => (v === 255 ? null : districtColor(v)),
        legend: { type: "cat", items: ds.map((d, i) => [`${d.id} (${d.form})`, districtColor(i)]) },
        describe: (v) => (v === 255 ? "fuori città" : ds[v] ? ds[v].id : "?") },
    );
  }
  if (ctx.buildings) {
    const bs = ctx.buildings.data.buildings;
    const USE_COLORS = { casa: [214, 160, 110], bottega: [200, 70, 60], locanda: [150, 60, 170], fattoria: [120, 160, 60] };
    list.push(
      { id: "building", label: "Edifici (uso)", src: "generated", layer: "building", edges: true,
        color: (v) => (v === 0 ? null : USE_COLORS[bs[v - 1] ? bs[v - 1].use : "casa"]),
        legend: { type: "cat", items: Object.entries(USE_COLORS) },
        describe: (v) => (v && bs[v - 1] ? `${bs[v - 1].id} ${bs[v - 1].use}` : "-") },
      { id: "floors", label: "Edifici (piani)", src: "generated", layer: "building", edges: true,
        color: (v) => {
          if (v === 0 || !bs[v - 1]) return null;
          const f = Math.min(bs[v - 1].floors, 5) / 5;
          return [255 - 150 * f, 230 - 170 * f, 160 - 120 * f];
        },
        legend: { type: "cat", items: [1, 2, 3, 4, 5].map((n) => [`${n} piani`, [255 - 30 * n, 230 - 34 * n, 160 - 24 * n]]) },
        describe: (v) => (v && bs[v - 1] ? `${bs[v - 1].floors} piani` : "-") },
    );
  }
  if (ctx.lots) {
    list.push(
      { id: "lot", label: "Lotti", src: "generated", layer: "lot", edges: true,
        color: (v) => (v === 0 ? null : lotColor(v)),
        legend: { type: "cat", items: [["lotto (colore a caso per lotto)", [200, 170, 140]]] },
        describe: (v) => (v ? "l" + v : "-") },
      { id: "kind", label: "Uso del suolo", src: "generated", layer: "kind",
        color: (v) => KIND_COLORS[v] || null,
        legend: { type: "cat", items: KIND_NAMES.map((n, i) => [n, KIND_COLORS[i]]).slice(1) },
        describe: (v) => KIND_NAMES[v] || "?" },
    );
  }
  const biomes = ctx.meta.biomes || [];
  list.push({ id: "biome", label: "Biomi", src: "terrain", layer: "biome",
    color: (v) => biomeColor(v),
    legend: { type: "cat", items: biomes.map((n, i) => [n.replace(/^minecraft:/, ""), biomeColor(i)]) },
    describe: (v) => biomes[v] || "?" });
  return list;
}

export function legendHtml(ov) {
  if (!ov || !ov.legend) return "";
  const lg = ov.legend;
  if (lg.type === "cat") {
    return lg.items.map(([n, c]) =>
      `<div class="legend-item"><span class="swatch" style="background:rgb(${c.map(Math.round).join(",")})"></span>${n}</div>`).join("");
  }
  return `<div class="ramp" style="background:${lg.css}"></div><div class="ramp-labels">${lg.labels.map((l) => `<span>${l}</span>`).join("")}</div>`;
}

// Colore del rilievo: tinta per quota + ombreggiatura da nord-ovest.
export function baseImage(w, h, ground, water, canopy, minY, sea, opts) {
  const img = new Uint8ClampedArray(w * h * 4);
  const hy = (i) => ground[i] + minY;
  const tint = ramp([[0, [120, 160, 90]], [0.25, [170, 190, 120]], [0.55, [200, 180, 130]], [0.8, [170, 150, 130]], [1, [245, 245, 245]]]);
  const step = Math.max(1, opts.contourStep | 0);
  for (let z = 0; z < h; z++) {
    for (let x = 0; x < w; x++) {
      const i = z * w + x;
      const xl = x > 0 ? i - 1 : i, xr = x < w - 1 ? i + 1 : i;
      const zu = z > 0 ? i - w : i, zd = z < h - 1 ? i + w : i;
      const dx = (hy(xr) - hy(xl)) / 2, dz = (hy(zd) - hy(zu)) / 2;
      // luce da nord-ovest
      const shade = Math.max(0.35, Math.min(1.25, 1 + (-dx - dz) * 0.18));
      let c;
      if (water[i] !== 0) {
        const depth = (water[i] - ground[i]);
        const t = Math.min(1, depth / 12);
        c = [lerp(110, 30, t), lerp(170, 80, t), lerp(225, 170, t)];
      } else {
        c = tint((hy(i) - sea) / 120);
        c = [c[0] * shade, c[1] * shade, c[2] * shade];
        if (opts.trees && canopy[i] !== 0) c = [c[0] * 0.55, c[1] * 0.75, c[2] * 0.55];
      }
      if (opts.contours && water[i] === 0) {
        const lv = Math.floor(hy(i) / step);
        if ((x < w - 1 && Math.floor(hy(i + 1) / step) !== lv) || (z < h - 1 && Math.floor(hy(i + w) / step) !== lv)) {
          c = [c[0] * 0.72, c[1] * 0.72, c[2] * 0.72];
        }
      }
      const o = i * 4;
      img[o] = c[0]; img[o + 1] = c[1]; img[o + 2] = c[2]; img[o + 3] = 255;
    }
  }
  return img;
}
