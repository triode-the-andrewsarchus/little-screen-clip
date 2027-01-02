//! One ARA document per disposable process. The GUI sends a full, bounded
//! audio source and requests just its visible region back. Archives travel
//! separately from regular plug-in settings.
use super::{Request, STATE_LIMIT};
use anyhow::{Result, bail, ensure};
use serde::Deserialize;
use std::{
    ffi::{CString, c_char},
    io::{Read, Write},
    os::unix::ffi::OsStrExt,
};

#[derive(Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub(super) struct Region {
    channels: usize,
    trim: usize,
    length: usize,
    archive: usize,
}

#[allow(unsafe_code)]
unsafe extern "C" {
    fn clip_ara_render(
        path: *const c_char,
        input: *const f32,
        rate: u32,
        channels: u32,
        frames: u32,
        trim: u32,
        length: u32,
        start: i64,
        bpm: f64,
        output: *mut f32,
        archive_in: *const u8,
        input_size: u32,
        archive_out: *mut u8,
        output_size: *mut u32,
        error: *mut c_char,
        error_capacity: u32,
    ) -> i32;
}

impl Region {
    fn validate(&self, req: &Request) -> Result<()> {
        ensure!(
            req.path.extension().is_some_and(|e| e == "clap"),
            "ARA requires a native CLAP plug-in"
        );
        ensure!(
            req.state.is_none()
                && req.parameters.is_empty()
                && req.midi.is_empty()
                && req.locks.is_empty(),
            "Unexpected data in ARA request"
        );
        ensure!(self.archive <= STATE_LIMIT, "ARA archive is too large");
        ensure!(
            (1..=2).contains(&self.channels) && req.frames <= (1 << 24) / self.channels,
            "ARA accepts up to 64 MiB of mono or stereo audio"
        );
        ensure!(
            self.trim < req.frames && self.length > 0 && self.length <= req.frames - self.trim,
            "Invalid ARA region"
        );
        ensure!(
            req.tempo.is_some_and(|b| (1.0..=1000.).contains(&b)),
            "ARA tempo must be in 1–1000 BPM"
        );
        Ok(())
    }
}

pub(super) fn process(
    req: &Request,
    reader: &mut impl Read,
    writer: &mut impl Write,
    started: &mut bool,
) -> Result<()> {
    let region = req.region.ok_or_else(|| anyhow::anyhow!("No ARA region"))?;
    region.validate(req)?;
    let path = CString::new(req.path.as_os_str().as_bytes())?;
    let mut archive = vec![0u8; region.archive];
    reader.read_exact(&mut archive)?;
    let mut input = vec![0f32; req.frames * region.channels];
    reader.read_exact(bytemuck::cast_slice_mut(&mut input))?;
    ensure!(input.iter().all(|v| v.is_finite()), "Non-finite ARA input");
    let mut output = vec![0f32; region.length * region.channels];
    let mut saved = vec![0; STATE_LIMIT];
    let mut size = STATE_LIMIT as u32;
    let mut error = [0u8; 512];
    // SAFETY: Region::validate bounds both interleaved frame products and
    // all u32 conversions. Owned, disjoint initialized buffers stay alive
    // and unmoved for this synchronous C ABI call. The shim bounds writes
    // by the supplied lengths, joins any processing thread, destroys its
    // ARA model and unloads the module before returning. As for the stream
    // adapter, the selected native module must honor the plug-in ABI. A
    // violation compromises this worker, so the host validates all replies.
    #[allow(unsafe_code)]
    let rc = unsafe {
        clip_ara_render(
            path.as_ptr(),
            input.as_ptr(),
            req.rate,
            region.channels as u32,
            req.frames as u32,
            region.trim as u32,
            region.length as u32,
            req.position,
            req.tempo.unwrap(),
            output.as_mut_ptr(),
            if archive.is_empty() {
                std::ptr::null()
            } else {
                archive.as_ptr()
            },
            archive.len() as u32,
            saved.as_mut_ptr(),
            &mut size,
            error.as_mut_ptr().cast(),
            error.len() as u32,
        )
    };
    if rc != 0 {
        let n = error.iter().position(|&b| b == 0).unwrap_or(error.len());
        bail!("ARA: {}", String::from_utf8_lossy(&error[..n]));
    }
    ensure!(
        size > 0 && size as usize <= saved.len() && output.iter().all(|v| v.is_finite()),
        "Invalid ARA result"
    );
    *started = true;
    writeln!(
        writer,
        "{}",
        serde_json::json!({"archive":size,"frames":region.length})
    )?;
    writer.write_all(&saved[..size as usize])?;
    writer.write_all(bytemuck::cast_slice(&output))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_bad_dimensions_before_reading_any_samples_or_loading_code() {
        let mut req:Request=serde_json::from_str(r#"{"path":"/plugin/e.clap","rate":48000,"frames":24,"tempo":115,"region":{"channels":2,"trim":4,"length":20,"archive":0}}"#).unwrap();
        let span = req.region.unwrap();
        assert!(span.validate(&req).is_ok());
        for bad in [
            Region { length: 0, ..span },
            Region {
                trim: usize::MAX,
                ..span
            },
            Region {
                archive: STATE_LIMIT + 1,
                ..span
            },
            Region {
                channels: 3,
                ..span
            },
            Region { length: 21, ..span },
        ] {
            assert!(bad.validate(&req).is_err());
        }
        req.frames = 1 << 24;
        assert!(span.validate(&req).is_err());
    }
}
