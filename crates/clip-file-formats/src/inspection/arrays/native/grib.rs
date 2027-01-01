//! Regular pressure-level fields with simple packing. Resolve the full
//! catalog before choosing a plane. Unsupported grids, tables and processing
//! templates stay together in the ecCodes reader, including their row order.
mod editions;
mod packing;
#[cfg(test)]
mod tests;

use super::{AtomicBool, Dataset, Ordering, Packet, Plane, Slice, select};
use crate::inspection::arrays::Weather;
use chrono::{Datelike, NaiveDateTime, TimeDelta, Timelike};
use packing::Packed;

// Only mappings shared by ECMWF GRIB1 table 128 and the GRIB2 meteorological
// discipline on isobaric levels. The same parameter on a special surface
// (e.g. 2 m air temperature) can have a different name and identifier.
type Parameter = (u8, [u8; 2], &'static str, &'static str, &'static str);
const PRESSURE_FIELDS: &[Parameter] = &[
    (130, [0, 0], "t", "Temperature", "K"),
    (3, [0, 2], "pt", "Potential temperature", "K"),
    (133, [1, 0], "q", "Specific humidity", "kg kg**-1"),
    (157, [1, 1], "r", "Relative humidity", "%"),
    (10, [2, 1], "ws", "Wind speed", "m s**-1"),
    (131, [2, 2], "u", "U component of wind", "m s**-1"),
    (132, [2, 3], "v", "V component of wind", "m s**-1"),
    (135, [2, 8], "w", "Vertical velocity", "Pa s**-1"),
    (138, [2, 12], "vo", "Vorticity (relative)", "s**-1"),
    (155, [2, 13], "d", "Divergence", "s**-1"),
    (129, [3, 4], "z", "Geopotential", "m**2 s**-2"),
    (156, [3, 5], "gh", "Geopotential height", "gpm"),
];

struct Forecast {
    parameter: &'static Parameter,
    center: &'static str,
    table: u8,
    date: NaiveDateTime,
    hours: u32,
    hpa: u32,
}

impl Forecast {
    fn dataset(&self, grid: &Grid, edition: u8) -> Option<Dataset> {
        let &(id, _, key, name, units) = self.parameter;
        let valid = self
            .date
            .checked_add_signed(TimeDelta::hours(self.hours.into()))?;
        if !(1..=9999).contains(&self.date.year())
            || valid.year() > 9999
            || !(1..=65534).contains(&self.hpa)
        {
            return None;
        }
        let time = valid.format("%Y%m%d %H%M UTC").to_string();
        let level = format!("isobaricInhPa {}", self.hpa);
        let version = if edition == 1 {
            "table2Version"
        } else {
            "tablesVersion"
        };
        let data_time = self.date.hour() * 100 + self.date.minute();
        let detail = format!(
            "name = {name}\nparamId = {id}\ngridType = regular_ll\ncentre = {}\n\
             dataDate = {}\ndataTime = {data_time}\nstepRange = {}\nstepUnits = 1\n\
             {version} = {}\nnumberOfPoints = {}",
            self.center,
            self.date.format("%Y%m%d"),
            self.hours,
            self.table,
            grid.count()?
        );
        Some(Dataset {
            name: format!("{key} · {level} · {time}"),
            shape: vec![grid.ny, grid.nx],
            axes: vec!["row".into(), "column".into()],
            dtype: name.into(),
            units: units.into(),
            weather: Some(Weather {
                variable: key.into(),
                level,
                time,
            }),
            detail,
            numeric: true,
            ..Default::default()
        })
    }
}

/// Coordinates in the message's integral angular units. Require matching
/// endpoints so implicit spacing, wrap and nonstandard scan orders fall back.
struct Grid {
    nx: usize,
    ny: usize,
    unit: i64,
    lon: i64,
    lat: i64,
    dx: i64,
    dy: i64,
}

impl Grid {
    fn count(&self) -> Option<usize> {
        self.nx
            .checked_mul(self.ny)
            .filter(|&n| (1..=4_000_000).contains(&n))
    }

    fn checked(mut self, scan: u8, end_lon: i64, end_lat: i64) -> Option<Self> {
        self.count()?;
        self.dy *= match scan {
            0 => -1,
            0x40 => 1,
            _ => return None,
        };
        let pole = 90 * self.unit;
        if self.dx == 0
            || self.dy == 0
            || self.lon < 0
            || end_lon >= 360 * self.unit
            || !(-pole..=pole).contains(&self.lat)
            || !(-pole..=pole).contains(&end_lat)
            || self.lon + (self.nx - 1) as i64 * self.dx != end_lon
            || self.lat + (self.ny - 1) as i64 * self.dy != end_lat
        {
            return None;
        }
        Some(self)
    }

    fn sample(&self, packed: Packed<'_>, slice: Slice, token: &AtomicBool) -> Option<Plane> {
        let mut lat = Vec::with_capacity(slice.width * slice.height);
        let mut lon = Vec::with_capacity(lat.capacity());
        let mut plane = slice.plane(token, |index| {
            let &[y, x] = index else { return None };
            lat.push(Some(
                (self.lat + y as i64 * self.dy) as f64 / self.unit as f64,
            ));
            lon.push(Some(
                (self.lon + x as i64 * self.dx) as f64 / self.unit as f64,
            ));
            packed.value(y * self.nx + x)
        })?;
        plane.lat = lat;
        plane.lon = lon;
        Some(plane)
    }
}

pub(super) fn read(
    mut bytes: &[u8],
    selection: Option<(usize, &[usize])>,
    cancel: &AtomicBool,
) -> Option<Packet> {
    let mut fields = Vec::new();
    let mut editions = 0;
    while !bytes.is_empty() {
        if fields.len() == 512 || cancel.load(Ordering::Relaxed) {
            return None;
        }
        let edition = *bytes.get(7)?;
        let (info, grid, packed) = editions::message(&mut bytes, edition)?;
        editions |= 1 << edition;
        fields.push((info.dataset(&grid, edition)?, (grid, packed)));
    }
    let (mut packet, selected) = select(fields, selection)?;
    let Some(super::Selection {
        source: (grid, packed),
        slice,
        ..
    }) = selected
    else {
        return Some(packet);
    };
    packet.title = match editions {
        2 => "GRIB 1",
        4 => "GRIB 2",
        6 => "GRIB 1/2",
        _ => return None,
    }
    .into();
    packet.info = "Valid times in UTC".into();
    packet.plane = Some(grid.sample(packed, slice, cancel)?);
    Some(packet)
}
