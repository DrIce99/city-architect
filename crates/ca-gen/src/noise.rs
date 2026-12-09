//! Rumore a valori su reticolo, deterministico (usato dal terreno sintetico).

use ca_core::rng::hash2_f64;

fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Rumore in [-1, 1] su reticolo unitario.
pub fn value(seed: u64, x: f64, z: f64) -> f64 {
    let x0 = libm::floor(x);
    let z0 = libm::floor(z);
    let (ix, iz) = (x0 as i64, z0 as i64);
    let (fx, fz) = (fade(x - x0), fade(z - z0));
    let v = |dx: i64, dz: i64| hash2_f64(seed, ix + dx, iz + dz) * 2.0 - 1.0;
    let a = v(0, 0) + (v(1, 0) - v(0, 0)) * fx;
    let b = v(0, 1) + (v(1, 1) - v(0, 1)) * fx;
    a + (b - a) * fz
}

/// Somma di ottave, normalizzata in circa [-1, 1].
pub fn fbm(seed: u64, x: f64, z: f64, octaves: u32) -> f64 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for o in 0..octaves {
        sum += amp * value(seed.wrapping_add(o as u64 * 0x9E37), x * freq, z * freq);
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}
