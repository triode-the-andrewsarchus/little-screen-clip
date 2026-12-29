use super::*;

pub(super) fn protracker(reader: &Reader<'_>, header: &[u8]) -> Option<TrackerPreview> {
    let occupied = usize::from(*header.get(950)?);
    let sequence = orders(header.get(952..952 + occupied)?, 128);
    let channels = match header.get(1080..1084)? {
        b"FLT8" => return None, // Split pattern storage.
        b"OCTA" | b"OKTA" | b"CD81" => 8,
        [digit, b'C', b'H', b'N'] => usize::from(digit - b'0'),
        [tens, ones, b'C', b'H'] => usize::from(tens - b'0') * 10 + usize::from(ones - b'0'),
        _ => 4,
    };
    let voices = header[20..950]
        .as_chunks::<30>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, sample)| sample[22..24] != [0, 0])
        .map(|(index, sample)| voice(index, "Sample", &sample[..22]))
        .collect();
    let choices = choices(&sequence, 0);
    let mut patterns = Vec::new();
    for index in choices {
        let mut excerpt = pattern(index, 64, channels);
        let stride = channels * 4;
        let bytes = reader.bytes(1084 + index * 64 * stride, MAX_ROWS * stride)?;
        for (row, bytes) in bytes.chunks_exact(stride).enumerate() {
            for (channel, event) in bytes
                .as_chunks::<4>()
                .0
                .iter()
                .take(MAX_CHANNELS)
                .enumerate()
            {
                let period = (u16::from(event[0] & 0x0f) << 8) | u16::from(event[1]);
                let instrument = (event[0] & 0xf0) | (event[2] >> 4);
                let note = if period == 0 {
                    String::new()
                } else {
                    period.to_string()
                };
                cell(&mut excerpt.rows, row, channel, note, instrument);
            }
        }
        patterns.push(excerpt);
    }
    Some(TrackerPreview {
        orders: sequence,
        patterns,
        voices,
    })
}

pub(super) fn fasttracker(reader: &Reader<'_>, header: &[u8]) -> Option<TrackerPreview> {
    if word(header, 58)? != 0x104 {
        return None;
    }
    let count = word(header, 70)?;
    let instruments = word(header, 72)?;
    let channels = word(header, 68)?;
    let order_count = word(header, 64)?;
    if count > 256 || !(1..=64).contains(&channels) || order_count > 256 || instruments > 256 {
        return None;
    }
    let sequence = orders(header.get(80..80 + order_count)?, count);
    let selected = choices(&sequence, count);
    let offset = 60_usize.checked_add(dword(header, 60)?)?;
    let (patterns, instrument_offset) = xm_patterns(reader, offset, count, channels, &selected)?;
    let voices = xm_voices(reader, instrument_offset, instruments)?;
    Some(TrackerPreview {
        orders: sequence,
        patterns,
        voices,
    })
}

fn xm_patterns(
    reader: &Reader<'_>,
    mut offset: usize,
    count: usize,
    channels: usize,
    selected: &[usize],
) -> Option<(Vec<TrackerPattern>, usize)> {
    let mut patterns = Vec::new();
    for index in 0..count {
        let record = reader.bytes(offset, 9)?;
        let record_size = dword(&record, 0)?;
        if record_size < 9 {
            return None;
        }
        let rows = word(&record, 5)?;
        let packed = word(&record, 7)?;
        let body = offset.checked_add(record_size)?;
        if selected.contains(&index) {
            let mut excerpt = pattern(index, rows, channels);
            if packed > 0 {
                let bytes = reader.bytes(body, packed)?;
                xm_rows(&bytes, channels, &mut excerpt.rows)?;
            }
            patterns.push(excerpt);
        }
        offset = body.checked_add(packed)?;
    }
    Some((patterns, offset))
}

fn xm_voices(
    reader: &Reader<'_>,
    mut offset: usize,
    instruments: usize,
) -> Option<Vec<TrackerVoice>> {
    let mut voices = Vec::new();
    for index in 0..instruments.min(MAX_VOICES) {
        let record = reader.bytes(offset, 29)?;
        let record_size = dword(&record, 0)?;
        if record_size < 29 {
            return None;
        }
        voices.push(voice(index, "Instrument", &record[4..26]));
        let samples = word(&record, 27)?;
        offset = xm_skip_samples(reader, offset, record_size, samples)?;
    }
    Some(voices)
}

fn xm_skip_samples(
    reader: &Reader<'_>,
    offset: usize,
    record_size: usize,
    samples: usize,
) -> Option<usize> {
    if samples > 256 {
        return None;
    }
    if samples == 0 {
        return offset.checked_add(record_size);
    }
    let sample_size = dword(&reader.bytes(offset.checked_add(29)?, 4)?, 0)?;
    if record_size < 33 || sample_size < 40 {
        return None;
    }
    let start = offset.checked_add(record_size)?;
    let table_size = sample_size.checked_mul(samples)?;
    let sample_table = reader.bytes(start, table_size)?;
    let mut offset = start.checked_add(table_size)?;
    for sample in sample_table.chunks_exact(sample_size) {
        let data_length = dword(sample, 0)?;
        offset = offset.checked_add(data_length)?;
    }
    Some(offset)
}

fn xm_rows(mut bytes: &[u8], channels: usize, rows: &mut [Vec<TrackerCell>]) -> Option<()> {
    for row in 0..rows.len() {
        for channel in 0..channels {
            let first = next(&mut bytes, 1)?;
            let (note, instrument) = if first & 0x80 != 0 {
                let note = next(&mut bytes, usize::from(first & 1 != 0))?;
                let instrument = next(&mut bytes, usize::from(first & 2 != 0))?;
                next(&mut bytes, (first & 0x1c).count_ones() as usize)?;
                (note, instrument)
            } else {
                let instrument = next(&mut bytes, 1)?;
                next(&mut bytes, 3)?;
                (first, instrument)
            };
            let note = match note {
                1..=96 => pitch(note - 1),
                97 => "Off".into(),
                _ => String::new(),
            };
            cell(rows, row, channel, note, instrument);
        }
    }
    Some(())
}

fn selected_patterns(
    orders: Vec<u16>,
    count: usize,
    voices: Vec<TrackerVoice>,
    read: impl Fn(usize) -> Option<TrackerPattern>,
) -> Option<TrackerPreview> {
    let patterns = choices(&orders, count)
        .into_iter()
        .map(read)
        .collect::<Option<_>>()?;
    Some(TrackerPreview {
        orders,
        patterns,
        voices,
    })
}

// Both directory headers start with little-endian counts at byte 32.
// IT has an additional instrument table before the sample table.
fn directory_counts<const N: usize>(header: &[u8]) -> Option<[usize; N]> {
    let words = header.get(32..)?.as_chunks::<2>().0.first_chunk::<N>()?;
    Some(words.map(|bytes| usize::from(u16::from_le_bytes(bytes))))
}

pub(super) fn scream_tracker(reader: &Reader<'_>, header: &[u8]) -> Option<TrackerPreview> {
    let [order_count, samples, count] = directory_counts(header)?;
    let table = reader.bytes(96, order_count + 2 * (samples + count))?;
    let sequence = orders(&table[..order_count], count);
    let mut voices = Vec::new();
    for index in 0..samples.min(MAX_VOICES) {
        let offset = 16 * word(&table, order_count + 2 * index)?;
        if offset > 0 {
            let sample = reader.bytes(offset, 76)?;
            if sample[0] != 0 {
                voices.push(voice(index, "Instrument", &sample[48..76]));
            }
        }
    }
    selected_patterns(sequence, count, voices, |index| {
        let offset = 16 * word(&table, order_count + 2 * (samples + index))?;
        let mut excerpt = pattern(index, 64, 32);
        if offset > 0 {
            let size = word(&reader.bytes(offset, 2)?, 0)?;
            let bytes = reader.bytes(offset + 2, size)?;
            s3m_rows(&bytes, &mut excerpt.rows)?;
        }
        Some(excerpt)
    })
}

// Both S3M and IT use a zero command to end the current row.
fn next_event(bytes: &mut &[u8], row: &mut usize, limit: usize) -> Option<u8> {
    while *row < limit {
        let command = next(bytes, 1)?;
        if command != 0 {
            return Some(command);
        }
        *row += 1;
    }
    None
}

fn s3m_rows(mut bytes: &[u8], rows: &mut [Vec<TrackerCell>]) -> Option<()> {
    let mut row = 0;
    while let Some(command) = next_event(&mut bytes, &mut row, rows.len()) {
        if command & 32 != 0 {
            let note = next(&mut bytes, 1)?;
            let instrument = next(&mut bytes, 1)?;
            let pitch_name = match note {
                254 => "Cut".into(),
                255 => String::new(),
                note if note & 0xf < 12 => pitch((note >> 4) * 12 + (note & 0xf)),
                _ => String::new(),
            };
            cell(rows, row, usize::from(command & 31), pitch_name, instrument);
        }
        next(
            &mut bytes,
            usize::from(command & 64 != 0) + 2 * usize::from(command & 128 != 0),
        )?;
    }
    Some(())
}

pub(super) fn impulse_tracker(reader: &Reader<'_>, header: &[u8]) -> Option<TrackerPreview> {
    let [order_count, instruments, samples, count] = directory_counts(header)?;
    let table = reader.bytes(192, order_count + 4 * (instruments + samples + count))?;
    let sequence = orders(&table[..order_count], count);
    let instrument_list = it_voices(
        reader,
        &table,
        order_count,
        instruments,
        "Instrument",
        b"IMPI",
        32,
    )?;
    let sample_list = it_voices(
        reader,
        &table,
        order_count + 4 * instruments,
        samples,
        "Sample",
        b"IMPS",
        20,
    )?;
    let voices = instrument_list.into_iter().chain(sample_list).collect();
    selected_patterns(sequence, count, voices, |index| {
        let offset = dword(&table, order_count + 4 * (instruments + samples + index))?;
        if offset == 0 {
            return Some(pattern(index, 64, 64));
        }
        let record = reader.bytes(offset, 8)?;
        let body = reader.bytes(offset.checked_add(8)?, word(&record, 0)?)?;
        let mut excerpt = pattern(index, word(&record, 2)?, 64);
        it_rows(&body, &mut excerpt.rows)?;
        Some(excerpt)
    })
}

fn it_voices(
    reader: &Reader<'_>,
    table: &[u8],
    start: usize,
    count: usize,
    kind: &'static str,
    magic: &[u8; 4],
    name: usize,
) -> Option<Vec<TrackerVoice>> {
    let mut voices = Vec::new();
    for index in 0..count.min(MAX_VOICES) {
        let offset = dword(table, start + index * 4)?;
        if offset > 0 {
            let bytes = reader.bytes(offset, name + 26)?;
            if bytes.starts_with(magic) {
                voices.push(voice(index, kind, &bytes[name..]));
            }
        }
    }
    Some(voices)
}

fn it_rows(mut bytes: &[u8], rows: &mut [Vec<TrackerCell>]) -> Option<()> {
    let mut masks = [0; 64];
    let mut notes = [255; 64];
    let mut instruments = [0; 64];
    let mut row = 0;
    while let Some(command) = next_event(&mut bytes, &mut row, rows.len()) {
        let channel = usize::from(command.wrapping_sub(1) & 63);
        if command & 128 != 0 {
            masks[channel] = next(&mut bytes, 1)?;
        }
        let mask = masks[channel];
        if mask & 1 != 0 {
            notes[channel] = next(&mut bytes, 1)?;
        }
        if mask & 2 != 0 {
            instruments[channel] = next(&mut bytes, 1)?;
        }
        next(
            &mut bytes,
            usize::from(mask & 4 != 0) + 2 * usize::from(mask & 8 != 0),
        )?;
        let note = match (mask & 0x11 != 0, notes[channel]) {
            (true, 0..=119) => pitch(notes[channel]),
            (true, 253) => "Fade".into(),
            (true, 254) => "Cut".into(),
            (true, 255) => "Off".into(),
            _ => String::new(),
        };
        let instrument = if mask & 0x22 != 0 {
            instruments[channel]
        } else {
            0
        };
        cell(rows, row, channel, note, instrument);
    }
    Some(())
}
