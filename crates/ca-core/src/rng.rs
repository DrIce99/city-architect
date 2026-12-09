//! Generatore casuale deterministico (xoshiro256**), implementato qui per non
//! dipendere da crate esterne che potrebbero cambiare la sequenza tra versioni.

use crate::hash::Fnv64;

#[derive(Clone, Debug)]
pub struct Rng {
    s: [u64; 4],
}

fn splitmix64(x: &mut u64) -> u64 {
    *x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut x = seed;
        Rng {
            s: [
                splitmix64(&mut x),
                splitmix64(&mut x),
                splitmix64(&mut x),
                splitmix64(&mut x),
            ],
        }
    }
    pub fn next_u64(&mut self) -> u64 {
        let r = self.s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        r
    }
    /// Numero in [0, 1).
    pub fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }
    pub fn range_f64(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f64()
    }
    /// Intero in [0, n).
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            return 0;
        }
        ((self.next_u64() as u128 * n as u128) >> 64) as u64
    }
}

/// Seed derivato per passo e per quartiere:
/// `derive_seed(seed, &["lots", "porto"])`. Cambiare un quartiere non sposta gli altri.
pub fn derive_seed(base: u64, parts: &[&str]) -> u64 {
    let mut h = Fnv64::new();
    h.write(&base.to_le_bytes());
    for p in parts {
        h.write(p.as_bytes());
        h.write(&[0xFF]);
    }
    let mut x = h.finish();
    splitmix64(&mut x)
}

/// Hash di coordinate intere, per rumore e scelte locali senza stato.
#[inline]
pub fn hash2(seed: u64, x: i64, z: i64) -> u64 {
    let mut v = seed
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (z as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    splitmix64(&mut v)
}

/// Come `hash2` ma in [0, 1).
#[inline]
pub fn hash2_f64(seed: u64, x: i64, z: i64) -> f64 {
    (hash2(seed, x, z) >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
}
