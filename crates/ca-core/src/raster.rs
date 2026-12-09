//! Griglia 2D generica. Indice = z * w + x, con x verso est e z verso sud
//! (come in Minecraft). Le coordinate sono relative all'origine del terreno.

use std::io::{Read, Write};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Raster<T> {
    pub w: usize,
    pub h: usize,
    pub data: Vec<T>,
}

impl<T: Copy> Raster<T> {
    pub fn new(w: usize, h: usize, fill: T) -> Self {
        Raster {
            w,
            h,
            data: vec![fill; w * h],
        }
    }
    pub fn from_vec(w: usize, h: usize, data: Vec<T>) -> Self {
        assert_eq!(data.len(), w * h, "dimensioni del raster non coerenti");
        Raster { w, h, data }
    }
    #[inline]
    pub fn idx(&self, x: usize, z: usize) -> usize {
        z * self.w + x
    }
    #[inline]
    pub fn get(&self, x: usize, z: usize) -> T {
        self.data[z * self.w + x]
    }
    #[inline]
    pub fn set(&mut self, x: usize, z: usize, v: T) {
        let i = z * self.w + x;
        self.data[i] = v;
    }
    /// Lettura con coordinate fuori dai bordi riportate sul bordo.
    #[inline]
    pub fn get_clamped(&self, x: isize, z: isize) -> T {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let z = z.clamp(0, self.h as isize - 1) as usize;
        self.data[z * self.w + x]
    }
    pub fn map<U: Copy>(&self, f: impl Fn(T) -> U) -> Raster<U> {
        Raster {
            w: self.w,
            h: self.h,
            data: self.data.iter().map(|&v| f(v)).collect(),
        }
    }
    pub fn len(&self) -> usize {
        self.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

/// Tipi che si possono salvare come raster binario little-endian.
pub trait Pixel: Copy {
    const DTYPE: &'static str;
    const SIZE: usize;
    fn write_le(self, out: &mut Vec<u8>);
    fn read_le(b: &[u8]) -> Self;
}
impl Pixel for u8 {
    const DTYPE: &'static str = "u8";
    const SIZE: usize = 1;
    fn write_le(self, out: &mut Vec<u8>) {
        out.push(self)
    }
    fn read_le(b: &[u8]) -> Self {
        b[0]
    }
}
impl Pixel for u16 {
    const DTYPE: &'static str = "u16";
    const SIZE: usize = 2;
    fn write_le(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes())
    }
    fn read_le(b: &[u8]) -> Self {
        u16::from_le_bytes([b[0], b[1]])
    }
}

impl<T: Pixel> Raster<T> {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.data.len() * T::SIZE);
        for &v in &self.data {
            v.write_le(&mut out);
        }
        out
    }
    pub fn from_bytes(w: usize, h: usize, bytes: &[u8]) -> crate::Result<Self> {
        if bytes.len() != w * h * T::SIZE {
            return crate::err(format!(
                "raster {}: attesi {} byte, trovati {}",
                T::DTYPE,
                w * h * T::SIZE,
                bytes.len()
            ));
        }
        Ok(Raster {
            w,
            h,
            data: bytes.chunks_exact(T::SIZE).map(T::read_le).collect(),
        })
    }
    pub fn save(&self, path: &Path) -> crate::Result<()> {
        let mut f = std::fs::File::create(path)?;
        f.write_all(&self.to_bytes())?;
        Ok(())
    }
    pub fn load(path: &Path, w: usize, h: usize) -> crate::Result<Self> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(|e| crate::Error::Msg(format!("{}: {e}", path.display())))?
            .read_to_end(&mut bytes)?;
        Self::from_bytes(w, h, &bytes)
    }
}
