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
