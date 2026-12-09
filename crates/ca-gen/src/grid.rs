//! Operazioni su griglie: trasformate di distanza, filtri, componenti connesse.
//! Tutte deterministiche (ordine di scansione fisso).

pub const NONE: u32 = u32::MAX;

/// Distanza (in blocchi, approssimazione chamfer 3-4) dalla sorgente più vicina,
/// e indice della sorgente. Se `passable` è dato, la distanza si propaga solo lì.
pub fn distance(
    w: usize,
    h: usize,
    src: &[bool],
    passable: Option<&[bool]>,
) -> (Vec<f32>, Vec<u32>) {
    let n = w * h;
    let mut d = vec![f32::INFINITY; n];
    let mut lab = vec![NONE; n];
    for i in 0..n {
        if src[i] {
            d[i] = 0.0;
            lab[i] = i as u32;
        }
    }
    let ok = |i: usize| passable.is_none_or(|p| p[i]);
    const A: f32 = 1.0;
    const B: f32 = 4.0 / 3.0;
    // Con ostacoli servono più passate perché la distanza aggiri gli angoli.
    let rounds = if passable.is_some() { 3 } else { 1 };
    for _ in 0..rounds {
        // avanti
        for z in 0..h {
            for x in 0..w {
                let i = z * w + x;
                if !ok(i) {
                    continue;
                }
                let mut best = d[i];
                let mut bl = lab[i];
                let mut relax = |j: usize, c: f32| {
                    if d[j] + c < best {
                        best = d[j] + c;
                        bl = lab[j];
                    }
                };
                if x > 0 {
                    relax(i - 1, A);
                }
                if z > 0 {
                    relax(i - w, A);
                    if x > 0 {
                        relax(i - w - 1, B);
                    }
                    if x + 1 < w {
                        relax(i - w + 1, B);
                    }
                }
                d[i] = best;
                lab[i] = bl;
            }
        }
        // indietro
        for z in (0..h).rev() {
            for x in (0..w).rev() {
                let i = z * w + x;
                if !ok(i) {
                    continue;
                }
                let mut best = d[i];
                let mut bl = lab[i];
                let mut relax = |j: usize, c: f32| {
                    if d[j] + c < best {
                        best = d[j] + c;
                        bl = lab[j];
                    }
                };
                if x + 1 < w {
                    relax(i + 1, A);
                }
                if z + 1 < h {
                    relax(i + w, A);
                    if x + 1 < w {
                        relax(i + w + 1, B);
                    }
                    if x > 0 {
                        relax(i + w - 1, B);
                    }
                }
                d[i] = best;
                lab[i] = bl;
            }
        }
    }
    (d, lab)
}

/// Media su finestra quadrata di raggio `r`, ripetuta `passes` volte
/// (due passate approssimano una gaussiana). Ai bordi la finestra si restringe.
pub fn box_blur(w: usize, h: usize, v: &[f32], r: usize, passes: u32) -> Vec<f32> {
    let mut a = v.to_vec();
    if r == 0 {
        return a;
    }
    for _ in 0..passes {
        let ii = Integral::new(w, h, |i| a[i] as f64);
        for z in 0..h {
            for x in 0..w {
                a[z * w + x] = ii.mean(w, h, x, z, r) as f32;
            }
        }
    }
    a
}

/// Tabella delle somme (summed-area table) con una riga/colonna di zeri in testa.
pub struct Integral {
    w: usize,
    s: Vec<f64>,
}
impl Integral {
    pub fn new(w: usize, h: usize, v: impl Fn(usize) -> f64) -> Self {
        let mut s = vec![0.0f64; (w + 1) * (h + 1)];
        for z in 0..h {
            let mut row = 0.0;
            for x in 0..w {
                row += v(z * w + x);
                s[(z + 1) * (w + 1) + x + 1] = s[z * (w + 1) + x + 1] + row;
            }
        }
        Integral { w, s }
    }
    /// Somma sul rettangolo [x0, x1) x [z0, z1).
    pub fn sum(&self, x0: usize, z0: usize, x1: usize, z1: usize) -> f64 {
        let w1 = self.w + 1;
        self.s[z1 * w1 + x1] - self.s[z0 * w1 + x1] - self.s[z1 * w1 + x0] + self.s[z0 * w1 + x0]
    }
    /// Media in una finestra quadrata di raggio r centrata su (x, z), tagliata ai bordi.
    pub fn mean(&self, w: usize, h: usize, x: usize, z: usize, r: usize) -> f64 {
        let x0 = x.saturating_sub(r);
        let z0 = z.saturating_sub(r);
        let x1 = (x + r + 1).min(w);
        let z1 = (z + r + 1).min(h);
        self.sum(x0, z0, x1, z1) / ((x1 - x0) * (z1 - z0)) as f64
    }
}

/// Massimo in una finestra quadrata di raggio r (separabile, O(n) con deque).
pub fn max_filter(w: usize, h: usize, v: &[f32], r: usize) -> Vec<f32> {
    fn line(src: &[f32], dst: &mut [f32], r: usize) {
        let n = src.len();
        let mut q: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
        let mut next = 0;
        for i in 0..n {
            let hi = (i + r).min(n - 1);
            while next <= hi {
                while let Some(&b) = q.back() {
                    if src[b] <= src[next] {
                        q.pop_back();
                    } else {
                        break;
                    }
                }
                q.push_back(next);
                next += 1;
            }
            let lo = i.saturating_sub(r);
            while let Some(&f) = q.front() {
                if f < lo {
                    q.pop_front();
                } else {
                    break;
                }
            }
            dst[i] = src[*q.front().unwrap()];
        }
    }
    let mut tmp = vec![0.0f32; v.len()];
    for z in 0..h {
        line(&v[z * w..(z + 1) * w], &mut tmp[z * w..(z + 1) * w], r);
    }
    let mut out = vec![0.0f32; v.len()];
    let mut col = vec![0.0f32; h];
    let mut colo = vec![0.0f32; h];
    for x in 0..w {
        for z in 0..h {
            col[z] = tmp[z * w + x];
        }
        line(&col, &mut colo, r);
        for z in 0..h {
            out[z * w + x] = colo[z];
        }
    }
    out
}

/// Componenti 4-connesse delle celle con `mask` vero. Restituisce l'etichetta per cella
/// (NONE fuori maschera) e la lista delle celle per componente, in ordine di scansione.
pub fn components(w: usize, h: usize, mask: &[bool]) -> (Vec<u32>, Vec<Vec<u32>>) {
    let mut lab = vec![NONE; w * h];
    let mut comps: Vec<Vec<u32>> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for start in 0..w * h {
        if !mask[start] || lab[start] != NONE {
            continue;
        }
        let id = comps.len() as u32;
        let mut cells = Vec::new();
        lab[start] = id;
        stack.push(start);
        while let Some(i) = stack.pop() {
            cells.push(i as u32);
            let (x, z) = (i % w, i / w);
            let mut visit = |j: usize| {
                if mask[j] && lab[j] == NONE {
                    lab[j] = id;
                    stack.push(j);
                }
            };
            if x > 0 {
                visit(i - 1);
            }
            if x + 1 < w {
                visit(i + 1);
            }
            if z > 0 {
                visit(i - w);
            }
            if z + 1 < h {
                visit(i + w);
            }
        }
        cells.sort_unstable();
        comps.push(cells);
    }
    (lab, comps)
}

#[inline]
pub fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    if e1 <= e0 {
        return if x >= e1 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Chiave di coda deterministica: costo (f32 positivo, ordinabile come bit) poi indice.
#[inline]
pub fn heap_key(cost: f32, idx: usize) -> u64 {
    ((cost.max(0.0).to_bits() as u64) << 32) | idx as u64
}

pub const NEIGH8: [(i32, i32, f32); 8] = [
    (1, 0, 1.0),
    (-1, 0, 1.0),
    (0, 1, 1.0),
    (0, -1, 1.0),
    (1, 1, std::f32::consts::SQRT_2),
    (-1, 1, std::f32::consts::SQRT_2),
    (1, -1, std::f32::consts::SQRT_2),
    (-1, -1, std::f32::consts::SQRT_2),
];

/// Distanza di costo (Dijkstra, 8 vicini) da più sorgenti. `step(from, to, len)` dà il costo
/// del passo o `None` se non si passa. Restituisce costo minimo e sorgente (indice in `sources`).
pub fn cost_distance(
    w: usize,
    h: usize,
    sources: &[usize],
    max_cost: f32,
    step: impl Fn(usize, usize, f32) -> Option<f32>,
) -> (Vec<f32>, Vec<u32>) {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let n = w * h;
    let mut d = vec![f32::INFINITY; n];
    let mut lab = vec![NONE; n];
    let mut heap = BinaryHeap::new();
    for (k, &s) in sources.iter().enumerate() {
        if s < n && d[s] > 0.0 {
            d[s] = 0.0;
            lab[s] = k as u32;
            heap.push(Reverse(heap_key(0.0, s)));
        }
    }
    while let Some(Reverse(key)) = heap.pop() {
        let i = (key & 0xFFFF_FFFF) as usize;
        let c = f32::from_bits((key >> 32) as u32);
        if c > d[i] {
            continue;
        }
        let (x, z) = ((i % w) as i32, (i / w) as i32);
        for &(dx, dz, len) in &NEIGH8 {
            let (nx, nz) = (x + dx, z + dz);
            if nx < 0 || nz < 0 || nx >= w as i32 || nz >= h as i32 {
                continue;
            }
            let j = nz as usize * w + nx as usize;
            if let Some(sc) = step(i, j, len) {
                let nc = c + sc;
                if nc < d[j] && nc <= max_cost {
                    d[j] = nc;
                    lab[j] = lab[i];
                    heap.push(Reverse(heap_key(nc, j)));
                }
            }
        }
    }
    (d, lab)
}

/// Celle dentro un poligono (regola pari-dispari sui centri delle celle).
/// Coordinate del poligono relative all'origine del raster.
pub fn rasterize_polygon(w: usize, h: usize, poly: &[[f64; 2]], out: &mut [bool]) {
    if poly.len() < 3 {
        return;
    }
    let (mut z0, mut z1) = (f64::MAX, f64::MIN);
    for p in poly {
        z0 = z0.min(p[1]);
        z1 = z1.max(p[1]);
    }
    let za = z0.floor().max(0.0) as usize;
    let zb = (z1.ceil().max(0.0) as usize).min(h.saturating_sub(1));
    for z in za..=zb {
        let cz = z as f64 + 0.5;
        let mut xs: Vec<f64> = Vec::new();
        for k in 0..poly.len() {
            let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
            if (a[1] <= cz) != (b[1] <= cz) {
                xs.push(a[0] + (cz - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        for pair in xs.chunks(2) {
            if pair.len() < 2 {
                break;
            }
            let xa = (pair[0] - 0.5).ceil().max(0.0) as usize;
            let xb = (pair[1] - 0.5).floor();
            if xb < 0.0 {
                continue;
            }
            for x in xa..=(xb as usize).min(w - 1) {
                out[z * w + x] = true;
            }
        }
    }
}
