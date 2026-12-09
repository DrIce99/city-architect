//! File region: 32x32 chunk, intestazione di 4 KiB con le posizioni, dati compressi.

use ca_core::{err, Result};
use std::io::Read;
use std::path::{Path, PathBuf};

pub struct Region {
    pub rx: i32,
    pub rz: i32,
    bytes: Vec<u8>,
    dir: PathBuf,
}

impl Region {
    pub fn path(dir: &Path, rx: i32, rz: i32) -> PathBuf {
        dir.join(format!("r.{rx}.{rz}.mca"))
    }

    /// `None` se il file non esiste (area mai generata).
    pub fn open(dir: &Path, rx: i32, rz: i32) -> Result<Option<Region>> {
        let p = Self::path(dir, rx, rz);
        if !p.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&p)?;
        Ok(Some(Region {
            rx,
            rz,
            bytes,
            dir: dir.to_path_buf(),
        }))
    }

    pub fn from_bytes(rx: i32, rz: i32, bytes: Vec<u8>) -> Region {
        Region {
            rx,
            rz,
            bytes,
            dir: PathBuf::new(),
        }
    }

    /// Dati NBT decompressi del chunk (coordinate locali 0..32), `None` se assente.
    pub fn chunk_nbt(&self, lx: usize, lz: usize) -> Result<Option<Vec<u8>>> {
        let b = &self.bytes;
        let i = 4 * (lx + lz * 32);
        if b.len() < 8192 {
            return Ok(None);
        }
        let off = ((b[i] as usize) << 16 | (b[i + 1] as usize) << 8 | b[i + 2] as usize) * 4096;
        if off == 0 || off + 5 > b.len() {
            return Ok(None);
        }
        let len = u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]]) as usize;
        let mut comp = b[off + 4];
        let raw: Vec<u8> = if comp & 0x80 != 0 {
            // chunk troppo grande, salvato a parte in c.X.Z.mcc
            comp &= 0x7f;
            let cx = self.rx * 32 + lx as i32;
            let cz = self.rz * 32 + lz as i32;
            std::fs::read(self.dir.join(format!("c.{cx}.{cz}.mcc")))?
        } else {
            if len < 1 || off + 4 + len > b.len() {
                return err(format!(
                    "chunk ({lx},{lz}) della region r.{}.{}: lunghezza non valida",
                    self.rx, self.rz
                ));
            }
            b[off + 5..off + 4 + len].to_vec()
        };
        let mut out = Vec::new();
        match comp {
            1 => {
                flate2::read::GzDecoder::new(&raw[..]).read_to_end(&mut out)?;
            }
            2 => {
                flate2::read::ZlibDecoder::new(&raw[..]).read_to_end(&mut out)?;
            }
            3 => out = raw,
            4 => return err("compressione LZ4 non supportata: imposta region-file-compression=deflate sul server"),
            c => return err(format!("compressione sconosciuta {c}")),
        }
        Ok(Some(out))
    }

    /// Dati grezzi del chunk così come sono nel file: (compressione, byte, timestamp).
    /// I chunk salvati a parte (.mcc) vengono riletti e restituiti decompressi (tipo 3).
    pub fn raw_chunk(&self, lx: usize, lz: usize) -> Result<Option<(u8, Vec<u8>, u32)>> {
        let b = &self.bytes;
        let i = 4 * (lx + lz * 32);
        if b.len() < 8192 {
            return Ok(None);
        }
        let off = ((b[i] as usize) << 16 | (b[i + 1] as usize) << 8 | b[i + 2] as usize) * 4096;
        if off == 0 || off + 5 > b.len() {
            return Ok(None);
        }
        let ts = u32::from_be_bytes([b[4096 + i], b[4097 + i], b[4098 + i], b[4099 + i]]);
        let len = u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]]) as usize;
        let comp = b[off + 4];
        if comp & 0x80 != 0 || comp == 4 {
            return Ok(self.chunk_nbt(lx, lz)?.map(|d| (3, d, ts)));
        }
        if len < 1 || off + 4 + len > b.len() {
            return err(format!("chunk ({lx},{lz}): lunghezza non valida"));
        }
        Ok(Some((comp, b[off + 5..off + 4 + len].to_vec(), ts)))
    }
}
