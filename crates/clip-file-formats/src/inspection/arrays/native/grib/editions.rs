//! Edition-specific section framing, regular grid coordinates and product
//! definitions. Fixed offsets below are relative to length-checked sections.
use super::{Forecast, Grid, PRESSURE_FIELDS, Packed};
use chrono::NaiveDate;

type Field<'a> = (Forecast, Grid, Packed<'a>);

fn unsigned(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |v, &b| (v << 8) | u32::from(b))
}

// GRIB scale factors and coordinates encode a sign bit and a magnitude.
fn signed(bytes: &[u8]) -> i64 {
    let n = i64::from(unsigned(bytes));
    let sign = 1i64 << (bytes.len() * 8 - 1);
    if n < sign { n } else { sign - n }
}

pub(super) fn message<'a>(bytes: &mut &'a [u8], edition: u8) -> Option<Field<'a>> {
    let input = *bytes;
    input.strip_prefix(b"GRIB")?;
    let (start, length) = match edition {
        1 => (8, unsigned(input.get(4..7)?)),
        // Meteorological products only. The fast reader's input cap is 16 MiB.
        2 if input.get(6..12)? == [0, 2, 0, 0, 0, 0] => (16, unsigned(input.get(12..16)?)),
        _ => return None,
    };
    let (record, rest) = input.split_at_checked(length as usize)?;
    let data = record.get(start..)?.strip_suffix(b"7777")?;
    *bytes = rest;
    if edition == 1 {
        first(data)
    } else {
        second(data)
    }
}

fn section1<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
    let len = unsigned(data.get(..3)?) as usize;
    let (part, rest) = data.split_at_checked(len)?;
    *data = rest;
    Some(part)
}

fn first(mut data: &[u8]) -> Option<Field<'_>> {
    let product = section1(&mut data)?;
    let forecast = forecast1(product)?;
    let grid = grid1(section1(&mut data)?.try_into().ok()?)?;
    let section = section1(&mut data)?;
    if !data.is_empty() || section.len() < 11 || section[3] > 15 {
        return None;
    }
    // The IBM short reference uses a base-16 exponent and a 24-bit fraction.
    let exp = i32::from(section[6] & 127) - 64;
    let sign = if section[6] & 128 == 0 { 1. } else { -1. };
    let reference = sign * f64::from(unsigned(&section[7..10])) * 2f64.powi(4 * exp - 24);
    let packed = Packed::new(
        &section[11..],
        grid.count()?,
        section[10],
        section[3],
        reference,
        signed(&section[4..6]),
        signed(&product[26..28]),
    )?;
    Some((forecast, grid, packed))
}

fn forecast1(p: &[u8]) -> Option<Forecast> {
    // ECMWF table 128, GDS present, no bitmap, pressure level in hPa.
    if !matches!(p.len(), 28 | 52)
        || p[3..5] != [128, 98]
        || p[7] != 128
        || p[9] != 100
        || p[17] != 1
        || p[19..21] != [0, 0]
        || !(1..=100).contains(&p[12])
        || (p.len() == 52 && p[40] != 1)
    {
        return None;
    }
    let year = (i32::from(p[24]) - 1) * 100 + i32::from(p[12]);
    let day = NaiveDate::from_ymd_opt(year, p[13].into(), p[14].into())?;
    Some(Forecast {
        parameter: PRESSURE_FIELDS.iter().find(|f| f.0 == p[8])?,
        center: "ecmf",
        table: p[3],
        date: day.and_hms_opt(p[15].into(), p[16].into(), 0)?,
        hours: p[18].into(),
        hpa: unsigned(&p[10..12]),
    })
}

fn grid1(g: &[u8; 32]) -> Option<Grid> {
    if g[3..6] != [0, 255, 0] || g[16] & 0x80 == 0 || g[23..25] == [255; 2] || g[25..27] == [255; 2]
    {
        return None;
    }
    Grid {
        nx: unsigned(&g[6..8]) as usize,
        ny: unsigned(&g[8..10]) as usize,
        unit: 1_000,
        lat: signed(&g[10..13]),
        lon: signed(&g[13..16]),
        dx: unsigned(&g[23..25]).into(),
        dy: unsigned(&g[25..27]).into(),
    }
    .checked(g[27], signed(&g[20..23]), signed(&g[17..20]))
}

fn section2<'a, const N: usize>(data: &mut &'a [u8], number: u8) -> Option<&'a [u8; N]> {
    let (part, rest) = data.split_first_chunk::<N>()?;
    if unsigned(&part[..4]) as usize != N || part[4] != number {
        return None;
    }
    *data = rest;
    Some(part)
}

fn second(mut data: &[u8]) -> Option<Field<'_>> {
    let origin = section2(&mut data, 1)?;
    let grid = grid2(section2(&mut data, 3)?)?;
    let forecast = forecast2(origin, section2(&mut data, 4)?)?;
    let packing = section2(&mut data, 5)?;
    if section2::<6>(&mut data, 6)?[5] != 255 {
        return None;
    }
    let packed = packing2(packing, data, grid.count()?)?;
    Some((forecast, grid, packed))
}

fn packing2<'a>(p: &[u8; 21], data: &'a [u8], count: usize) -> Option<Packed<'a>> {
    if unsigned(&p[5..9]) as usize != count
        || p[9..11] != [0, 0]
        || p[20] != 0
        || data.len() < 5
        || data[4] != 7
        || unsigned(&data[..4]) as usize != data.len()
    {
        return None;
    }
    let padding = (8 - count * usize::from(p[19]) % 8) % 8;
    Packed::new(
        &data[5..],
        count,
        p[19],
        padding as u8,
        f32::from_bits(unsigned(&p[11..15])).into(),
        signed(&p[15..17]),
        signed(&p[17..19]),
    )
}

fn center2(id: &[u8; 21]) -> Option<&'static str> {
    // A missing master table can give even standard parameters a local meaning.
    // Accept known master tables, no local overrides, analysis or forecast time.
    if !matches!(id[9..12], [1..=35, 0 | 255, 0 | 1]) || id[18] != 0 {
        return None;
    }
    Some(match unsigned(&id[5..7]) {
        7 => "kwbc",
        34 => "rjtd",
        74 => "egrr",
        78 => "edzw",
        98 => "ecmf",
        _ => return None,
    })
}

fn forecast2(id: &[u8; 21], p: &[u8; 34]) -> Option<Forecast> {
    // Product template 4.0, forecast in hours and a single pressure surface.
    if p[5..9] != [0; 4] || p[17] != 1 || p[22..24] != [100, 0] || p[28] != 255 || p[18] & 128 != 0
    {
        return None;
    }
    let day = NaiveDate::from_ymd_opt(unsigned(&id[12..14]) as i32, id[14].into(), id[15].into())?;
    let pa = unsigned(&p[24..28]);
    if !pa.is_multiple_of(100) {
        return None;
    }
    Some(Forecast {
        parameter: PRESSURE_FIELDS.iter().find(|f| f.1 == p[9..11])?,
        center: center2(id)?,
        table: id[9],
        date: day.and_hms_opt(id[16].into(), id[17].into(), 0)?,
        hours: unsigned(&p[18..22]),
        hpa: pa / 100,
    })
}

fn grid2(g: &[u8; 72]) -> Option<Grid> {
    // Template 3.0, regular rows in microdegrees with explicit increments.
    if g[5] != 0
        || g[10..14] != [0; 4]
        || g[38..42] != [0; 4]
        || g[54] & 0x30 != 0x30
        || g[63..67] == [255; 4]
        || g[67..71] == [255; 4]
    {
        return None;
    }
    let grid = Grid {
        nx: unsigned(&g[30..34]) as usize,
        ny: unsigned(&g[34..38]) as usize,
        unit: 1_000_000,
        lat: signed(&g[46..50]),
        lon: unsigned(&g[50..54]).into(),
        dx: unsigned(&g[63..67]).into(),
        dy: unsigned(&g[67..71]).into(),
    };
    if grid.count()? != unsigned(&g[6..10]) as usize {
        return None;
    }
    grid.checked(g[71], unsigned(&g[59..63]).into(), signed(&g[55..59]))
}
