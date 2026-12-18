//! Framing for binary optical assets with calibration metadata. Checksums
//! cover the original JSON bytes, so decoding never depends on how a sender
//! formatted a number or ordered object keys.
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) const BLOCK: usize = 128 * 1024;

const PREFIX: usize = 12;
pub(crate) const DIGEST: u64 = 32;

pub(crate) struct Format {
    pub signature: &'static [u8; 8],
    pub max_header: usize,
}

impl Format {
    pub fn prefix(&self, value: &impl Serialize) -> Result<Vec<u8>, String> {
        let mut prefix = Vec::from(*self.signature);
        prefix.extend_from_slice(&[0; 4]);
        serde_json::to_writer(&mut prefix, value).map_err(|e| e.to_string())?;
        let n = prefix.len() - PREFIX;
        if n > self.max_header {
            return Err("The optical file metadata exceeds its format limit.".into());
        }
        prefix[8..PREFIX].copy_from_slice(&(n as u32).to_le_bytes());
        Ok(prefix)
    }

    pub fn parse<T: DeserializeOwned>(
        &self,
        input: &mut impl Read,
        length: u64,
    ) -> Result<(T, Vec<u8>), String> {
        let mut fixed = [0; PREFIX];
        input.read_exact(&mut fixed).map_err(|e| e.to_string())?;
        let n = u32::from_le_bytes([fixed[8], fixed[9], fixed[10], fixed[11]]) as usize;
        if &fixed[..8] != self.signature
            || n > self.max_header
            || (n + PREFIX) as u64 + DIGEST > length
        {
            return Err("Unrecognized or incomplete optical file header.".into());
        }
        let mut bytes = Vec::from(fixed);
        bytes.resize(PREFIX + n, 0);
        input
            .read_exact(&mut bytes[PREFIX..])
            .map_err(|e| e.to_string())?;
        let value = serde_json::from_slice(&bytes[PREFIX..])
            .map_err(|e| format!("Invalid optical settings · {e}"))?;
        Ok((value, bytes))
    }
}

/// Verify the trailing digest after reading the declared payload exactly.
pub(crate) fn verify(hash: Sha256, input: &mut impl Read) -> Result<(), String> {
    let mut expected = [0; DIGEST as usize];
    input.read_exact(&mut expected).map_err(|e| e.to_string())?;
    if expected != hash.finalize()[..] {
        return Err("Optical file checksum failed. The settings or samples have changed.".into());
    }
    Ok(())
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled optical transfer.".into())
    } else {
        Ok(())
    }
}

type Emit<'a> = dyn FnMut(&[u8]) -> Result<(), String> + 'a;

/// Include the original prefix in the digest. Permit borrowed data even
/// for large source frames, limiting the distance between cancel checks.
pub(crate) fn write(
    output: &mut impl Write,
    prefix: &[u8],
    cancel: &AtomicBool,
    payload: impl FnOnce(&mut Emit<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let mut hash = Sha256::new();
    let mut put = |bytes: &[u8]| {
        for block in bytes.chunks(BLOCK) {
            check(cancel)?;
            hash.update(block);
            output.write_all(block).map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    put(prefix)?;
    payload(&mut put)?;
    check(cancel)?;
    output
        .write_all(&hash.finalize())
        .map_err(|e| e.to_string())
}

pub(crate) struct Reader<'a, R> {
    input: &'a mut R,
    hash: Sha256,
    cancel: &'a AtomicBool,
    scratch: Vec<u8>,
}

impl<'a, R: Read> Reader<'a, R> {
    pub(crate) fn new(
        input: &'a mut R,
        prefix: &[u8],
        cancel: &'a AtomicBool,
    ) -> Result<Self, String> {
        check(cancel)?;
        Ok(Self {
            input,
            hash: Sha256::new().chain_update(prefix),
            cancel,
            scratch: vec![0; BLOCK],
        })
    }

    pub(crate) fn read(
        &mut self,
        bytes: usize,
        mut accept: impl FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        for offset in (0..bytes).step_by(BLOCK) {
            check(self.cancel)?;
            let chunk = &mut self.scratch[..BLOCK.min(bytes - offset)];
            self.input.read_exact(chunk).map_err(|e| e.to_string())?;
            self.hash.update(&*chunk);
            accept(chunk)?;
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<(), String> {
        verify(self.hash, self.input)?;
        check(self.cancel)
    }
}
