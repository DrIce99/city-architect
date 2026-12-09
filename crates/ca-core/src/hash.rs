//! Hash stabile (FNV-1a 64 bit) per riconoscere input cambiati.
//! Non è crittografico: serve solo a sapere se un passo va rigenerato.

#[derive(Clone, Debug)]
pub struct Fnv64(u64);

impl Default for Fnv64 {
    fn default() -> Self {
        Self::new()
    }
}

impl Fnv64 {
    pub fn new() -> Self {
        Fnv64(0xcbf2_9ce4_8422_2325)
    }
    pub fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    pub fn finish(&self) -> u64 {
        self.0
    }
    pub fn hex(&self) -> String {
        format!("fnv:{:016x}", self.0)
    }
}

pub fn hash_bytes(bytes: &[u8]) -> String {
    let mut h = Fnv64::new();
    h.write(bytes);
    h.hex()
}

/// Hash di un valore JSON in forma canonica (chiavi ordinate: serde_json usa BTreeMap).
pub fn hash_json(v: &serde_json::Value) -> String {
    hash_bytes(
        serde_json::to_string(v)
            .expect("JSON serializzabile")
            .as_bytes(),
    )
}
