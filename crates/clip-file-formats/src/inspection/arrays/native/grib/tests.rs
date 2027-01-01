use super::*;
use crate::inspection::{arrays::sandboxed, fixture};
use std::io::Read;

fn sample(name: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    fixture(name).read_to_end(&mut bytes).unwrap();
    bytes
}

#[test]
fn pressure_catalog_and_coordinates_match_across_editions() {
    let first = sample("breeze.grib");
    let second = sample("breeze.grib2");
    let token = AtomicBool::new(false);
    for bytes in [&first, &second] {
        let packet = read(bytes, Some((0, &[])), &token).unwrap();
        assert_eq!(packet.items.len(), 12);
        assert_eq!(
            packet.items[0].name,
            "t · isobaricInhPa 500 · 20260315 0600 UTC"
        );
        assert_eq!(
            packet.items[11].name,
            "u · isobaricInhPa 850 · 20260315 1800 UTC"
        );
        let plane = packet.plane.unwrap();
        assert_eq!((plane.width, plane.height), (32, 18));
        assert_eq!(plane.values[0], Some(254.99835205078125));
        assert_eq!((plane.lat[0], plane.lon[31]), (Some(60.), Some(62.)));
        assert_eq!(plane.lat.last(), Some(&Some(26.)));
    }
    let all = [first, second.clone()].concat();
    let joined = read(&all, Some((23, &[])), &token).unwrap();
    assert_eq!(joined.title, "GRIB 1/2");
    assert_eq!(
        joined.plane.unwrap().values,
        read(&second, Some((11, &[])), &token)
            .unwrap()
            .plane
            .unwrap()
            .values
    );
}

#[test]
fn decline_partial_records_unknown_fields_bitmaps_and_nonstandard_scans() {
    for name in ["breeze.grib", "breeze.grib2"] {
        let mut bytes = sample(name);
        let mut tail = bytes.as_slice();
        editions::message(&mut tail, bytes[7]).unwrap();
        let end = bytes.len() - tail.len();
        bytes.truncate(end);
        for n in 0..end {
            assert!(
                read(&bytes[..n], Some((0, &[])), &false.into()).is_none(),
                "{name} {n}"
            );
        }
        assert!(read(&bytes, Some((0, &[])), &true.into()).is_none());
        assert!(read(&bytes, Some((0, &[2])), &false.into()).is_none());
        let offsets = if bytes[7] == 1 {
            [15, 16, 87, 102]
        } else {
            [169, 119, 108, 162]
        };
        for i in offsets {
            let mut other = bytes.clone();
            other[i] ^= 0x20;
            let mixed = [bytes.as_slice(), other.as_slice()].concat();
            assert!(
                read(&mixed, Some((0, &[])), &false.into()).is_none(),
                "{name} {i}"
            );
        }
    }
}

#[test]
fn next_year_forecast_with_northward_rows_preserves_order_and_rejects_local_tables() {
    let mut bytes = sample("breeze.grib2");
    let mut tail = bytes.as_slice();
    editions::message(&mut tail, 2).unwrap();
    bytes.truncate(bytes.len() - tail.len());
    let token = AtomicBool::new(false);
    // Dec 31 at 23:30 UTC, two hours ahead. Reverse the grid's latitude scan.
    bytes[30..34].copy_from_slice(&[12, 31, 23, 30]);
    bytes[130] = 2;
    bytes[83..87].copy_from_slice(&26_000_000u32.to_be_bytes());
    bytes[92..96].copy_from_slice(&60_000_000u32.to_be_bytes());
    bytes[108] = 0x40;
    let packet = read(&bytes, Some((0, &[])), &token).unwrap();
    assert_eq!(
        packet.items[0].name,
        "t · isobaricInhPa 500 · 20270101 0130 UTC"
    );
    let plane = packet.plane.unwrap();
    assert_eq!(plane.lat[0], Some(26.));
    assert_eq!(plane.lat.last(), Some(&Some(60.)));
    for (i, value) in [(25, 255), (26, 1), (27, 3), (31, 32), (34, 1)] {
        let mut joined = bytes.repeat(2);
        joined[bytes.len() + i] = value;
        assert!(read(&joined, Some((0, &[])), &token).is_none());
    }
}

#[test]
fn bit_offsets_padding_scales_and_constant_fields_are_checked() {
    for bits in 1..=32u8 {
        let expected = [0, 1, 0xabcdeu64 & ((1 << bits) - 1), (1 << bits) - 1, 0];
        let n = usize::from(bits) * expected.len();
        let mut data = vec![0u8; n.div_ceil(8)];
        for i in 0..n {
            let value = expected[i / usize::from(bits)];
            let shift = usize::from(bits) - 1 - i % usize::from(bits);
            data[i / 8] |= (((value >> shift) & 1) as u8) << (7 - i % 8);
        }
        let pad = (data.len() * 8 - n) as u8;
        let packed = Packed::new(&data, expected.len(), bits, pad, -4., 2, 1).unwrap();
        for (i, &v) in expected.iter().enumerate() {
            assert_eq!(packed.value(i), Some((-4. + v as f64 * 4.) * 0.1));
        }
        assert!(Packed::new(&data, expected.len(), bits, pad + 1, -4., 2, 1).is_none());
    }
    assert_eq!(
        Packed::new(&[], 64, 0, 0, 3.25, 0, 0).unwrap().value(12),
        Some(3.25)
    );
    assert!(Packed::new(&[], 64, 0, 0, f64::INFINITY, 0, 0).is_none());
}

#[test]
#[ignore = "requires bubblewrap and the ecCodes reader"]
fn native_grids_match_eccodes_for_every_fixture_plane() {
    let token = AtomicBool::new(false);
    for ext in ["grib", "grib2"] {
        let name = format!("breeze.{ext}");
        let file = fixture(&name);
        let bytes = sample(&name);
        for row in 0..12 {
            let mut native = read(&bytes, Some((row, &[])), &token).unwrap();
            let mut reference = sandboxed(&file, ext, row, &[], "read", &token).unwrap();
            assert_eq!(native.title, reference.title);
            assert_eq!(native.items.len(), reference.items.len());
            for (a, b) in native.items.iter().zip(&reference.items) {
                assert_eq!(
                    (
                        &a.name, &a.shape, &a.axes, &a.units, &a.dtype, &a.weather, &a.detail
                    ),
                    (
                        &b.name, &b.shape, &b.axes, &b.units, &b.dtype, &b.weather, &b.detail
                    )
                );
            }
            native.validate().unwrap();
            reference.validate().unwrap();
            let a = native.plane.unwrap();
            let b = reference.plane.unwrap();
            assert_eq!(a.lat, b.lat);
            assert_eq!(a.lon, b.lon);
            assert_eq!(a.values, b.values);
            assert_eq!(a.histogram, b.histogram);
            assert_eq!(a.rgba, b.rgba);
            assert_eq!(a.borders, b.borders);
        }
    }
}
