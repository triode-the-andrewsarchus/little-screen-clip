//! Read only the hydra (preset and sample tables) even for banks whose PCM
//! exceeds the inspector's complete snapshot budget.
use super::*;
use crate::audio::riff;
use std::{fs::File, ops::Range, os::unix::fs::FileExt, sync::atomic::AtomicBool};

/// Counts exclude table terminators. Bank and program describe the first patch.
pub struct Inventory {
    pub presets: usize,
    pub instruments: usize,
    pub samples: usize,
    pub regions: Option<usize>,
    pub first: Option<(String, u16, u16)>,
}

/// Inspect an open SoundFont without copying or decoding its PCM samples.
///
/// # Errors
/// Returns an error for malformed, oversized or missing tables or a cancelled read.
pub fn inventory(file: &File, cancel: &AtomicBool) -> Result<Inventory, String> {
    let (span, sdta) = list_spans(file, cancel)?;
    let len = span.end - span.start;
    if len > 12 << 20 {
        return Err("SoundFont tables exceed 12 MiB".into());
    }
    let mut data = vec![0; len as usize];
    file.read_exact_at(&mut data, span.start)
        .map_err(|e| e.to_string())?;
    let mut tables = BTreeMap::new();
    index_list(&data, 0..data.len(), &mut tables, &mut None)?;
    let pcm = samples(file, sdta, cancel)?;
    let bank = Bank {
        bytes: &data,
        tables,
        pcm,
        work: Cell::new(1_000_000),
    };
    bank.validate()?;
    let headers = bank.table(b"phdr", 38)?;
    let presets = headers.len() / 38 - 1;
    let first = if presets == 0 {
        None
    } else {
        Some((
            name(&headers[..20]),
            u16_at(headers, 22)?,
            u16_at(headers, 20)?,
        ))
    };
    Ok(Inventory {
        presets,
        first,
        instruments: bank.table(b"inst", 22)?.len() / 22 - 1,
        samples: bank.table(b"shdr", 46)?.len() / 46 - 1,
        regions: bank
            .presets()
            .ok()
            .map(|patches| patches.iter().map(|p| p.regions.len()).sum()),
    })
}

fn list_spans(file: &File, cancel: &AtomicBool) -> Result<(Range<u64>, Range<u64>), String> {
    let mut hydra = None;
    let mut sdta = None;
    riff::visit(file, b"sfbk", cancel, |tag, range| {
        if tag != b"LIST" || range.end - range.start < 4 {
            return Ok(());
        }
        let mut kind = [0; 4];
        file.read_exact_at(&mut kind, range.start)
            .map_err(|e| e.to_string())?;
        let slot = match &kind {
            b"pdta" => &mut hydra,
            b"sdta" => &mut sdta,
            _ => return Ok(()),
        };
        if slot.replace(range).is_some() {
            return Err("Duplicate SoundFont list".into());
        }
        Ok(())
    })?;
    Ok((
        hydra.ok_or("Missing SoundFont preset data")?,
        sdta.ok_or("Missing SoundFont samples")?,
    ))
}

fn samples(file: &File, span: Range<u64>, cancel: &AtomicBool) -> Result<Range<usize>, String> {
    let mut pcm = None;
    riff::children(file, span.start + 4..span.end, cancel, |tag, range| {
        if tag == b"smpl" {
            let length = usize::try_from(range.end - range.start).map_err(|e| e.to_string())?;
            // Bank::presets needs only the length for validating sample ranges.
            if pcm.replace(0..length).is_some() {
                return Err("Duplicate PCM table".into());
            }
        }
        Ok(())
    })?;
    pcm.ok_or_else(|| "Missing SoundFont PCM".into())
}

#[test]
fn hydra_counts_match_inspector_without_reading_sample_bytes() {
    let data = include_bytes!("../../../tests/fixtures/multisample/harbor.sf2");
    let file = tempfile::tempfile().unwrap();
    file.write_all_at(data, 0).unwrap();
    let summary = inventory(&file, &false.into()).unwrap();
    let full = parse(Arc::from(&data[..])).unwrap();
    assert_eq!(
        summary.regions,
        Some(full.instruments.iter().map(|p| p.regions.len()).sum())
    );
    assert_eq!(summary.first.unwrap().0, full.instruments[0].name);
    assert_eq!(summary.presets, full.instruments.len());
    assert!(summary.samples > 0);
    assert!(inventory(&file, &true.into()).is_err());
}
