//! Offline FIT activity records. Geometry and sensor measurements have independent gaps.
use super::{Document, Kind, MAX_BYTES, MAX_PATHS, MAX_POINTS, Point, RawFeature, clip, prepare};
use chrono::{DateTime, Utc};
use fitparser::{
    FitDataRecord, Value,
    de::{DecodeOption, FitDataMessage, FitObject, FitStreamProcessor},
    profile::MesgNum,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// A measurement reported by a FIT recorder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityMetric {
    /// Height in meters.
    Elevation,
    /// Pulse in beats per minute.
    HeartRate,
    /// Cadence in revolutions per minute.
    Cadence,
    /// Speed in meters per second.
    Speed,
}

/// One measurement series, reduced to at most 512 columns in record order.
pub struct ActivityPlot {
    /// Quantity represented by this series.
    pub metric: ActivityMetric,
    /// Minimum and maximum across all source readings.
    pub range: [f32; 2],
    /// Each column retains its extrema and whether all records supplied a reading.
    pub columns: Vec<Option<([f32; 2], bool)>>,
}

type Readings = [Option<f32>; 4];

fn plots(rows: &[Readings]) -> Vec<ActivityPlot> {
    use ActivityMetric::*;
    let mut plots = Vec::new();
    for (index, metric) in [Elevation, HeartRate, Cadence, Speed]
        .into_iter()
        .enumerate()
    {
        let mut range = [f32::INFINITY, f32::NEG_INFINITY];
        let mut columns = Vec::new();
        for chunk in rows.chunks(rows.len().div_ceil(512).max(1)) {
            let mut values = chunk.iter().filter_map(|row| row[index]);
            let bounds = values.next().map(|first| {
                let mut bounds = [first; 2];
                for value in values {
                    bounds[0] = bounds[0].min(value);
                    bounds[1] = bounds[1].max(value);
                }
                range[0] = range[0].min(bounds[0]);
                range[1] = range[1].max(bounds[1]);
                (bounds, chunk.iter().all(|row| row[index].is_some()))
            });
            columns.push(bounds);
        }
        if range[0].is_finite() {
            plots.push(ActivityPlot {
                metric,
                range,
                columns,
            });
        }
    }
    plots
}

pub(super) fn parse(bytes: &[u8], cancelled: &AtomicBool) -> Result<Document, String> {
    if !(14..=MAX_BYTES).contains(&bytes.len()) || !matches!(bytes[0], 12 | 14) {
        return Err("Invalid or oversized FIT file".into());
    }
    let mut processor = FitStreamProcessor::new();
    processor.add_option(DecodeOption::DropUnknownFields);
    let mut input = bytes;
    let mut activity = Activity::default();
    for _ in 0..400_000 {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Geography opening cancelled".into());
        }
        let (remaining, object) = processor
            .deserialize_next(input)
            .map_err(|e| e.to_string())?;
        match object {
            FitObject::Header(header) if remaining.len() != header.data_size() as usize + 2 => {
                return Err("Expected one complete FIT recording with its checksum".into());
            }
            FitObject::DefinitionMessage(def)
                if def.data_message_size() > 4096
                    || def.data_message_size()
                        < 1 + def.field_definitions().len()
                            + def.developer_field_definitions().len() =>
            {
                return Err("Invalid or oversized FIT message (4 KiB limit)".into());
            }
            FitObject::Header(_) | FitObject::DefinitionMessage(_) => {}
            FitObject::DataMessage(message) => activity.decode(&mut processor, message)?,
            FitObject::Crc(_) => return activity.finish(),
        }
        if remaining.len() < 2 {
            return Err("Truncated FIT data or missing checksum".into());
        }
        input = remaining;
    }
    Err("FIT exceeds the message limit".into())
}

// Avoid expanding unrelated fields. The profile decoder also expands basic speed
// and altitude to the enhanced fields, so prefer the latter if already supplied.
fn native_readings(message: &mut FitDataMessage) {
    let speed = message.fields().contains_key(&73);
    let elevation = message.fields().contains_key(&78);
    message.fields_mut().retain(|&id, value| match (id, value) {
        (2, Value::UInt16(_)) => !elevation,
        (7, Value::UInt16(_)) => true,
        (6, Value::UInt16(_)) => !speed,
        (0 | 1, Value::SInt32(_))
        | (3 | 4, Value::UInt8(_))
        | (73 | 78 | 253, Value::UInt32(_)) => true,
        _ => false,
    });
}

#[derive(Default)]
struct Activity {
    paths: Vec<Vec<Point>>,
    segment: Vec<Point>,
    rows: Vec<Readings>,
    sensors: super::Sensors,
    properties: Vec<(String, String)>,
    capture: Option<DateTime<Utc>>,
    range: Option<[DateTime<Utc>; 2]>,
}

impl Activity {
    fn decode(
        &mut self,
        processor: &mut FitStreamProcessor,
        mut message: FitDataMessage,
    ) -> Result<(), String> {
        let kind = MesgNum::from(message.global_message_number());
        match kind {
            MesgNum::Record => native_readings(&mut message),
            MesgNum::Session => message.fields_mut().retain(|&id, value| {
                matches!(
                    (id, value),
                    (5, Value::Enum(_)) | (11, Value::UInt16(_)) | (59, Value::UInt32(_))
                )
            }),
            MesgNum::FileId | MesgNum::DeviceInfo => {
                message.fields_mut().retain(|&id, value| {
                    let date = id == 253 || (kind == MesgNum::FileId && id == 4);
                    !date || matches!(value, Value::UInt32(_))
                });
            }
            MesgNum::Event => message
                .fields_mut()
                .retain(|&id, value| id <= 1 || (id == 253 && matches!(value, Value::UInt32(_)))),
            _ => return Ok(()),
        }
        let record = processor
            .decode_message(message)
            .map_err(|e| e.to_string())?;
        match kind {
            MesgNum::Record => self.record(&record)?,
            MesgNum::Session => self.session(&record),
            MesgNum::FileId | MesgNum::DeviceInfo => self.metadata(&record),
            MesgNum::Event
                if record.fields().iter().any(|f| {
                    f.name() == "event" && matches!(f.value(), Value::String(s) if s == "timer")
                }) =>
            {
                self.break_path()?
            }
            _ => {}
        }
        Ok(())
    }

    fn session(&mut self, record: &FitDataRecord) {
        for field in record.fields() {
            match (field.name(), field.value()) {
                ("sport", Value::String(s)) => self.sensors.sport(s),
                ("total_calories", Value::UInt16(n)) => self.sensors.calories.add(f64::from(*n)),
                ("total_moving_time", Value::Float64(t)) => self.sensors.moving_seconds.add(*t),
                _ => {}
            }
        }
    }

    fn metadata(&mut self, record: &FitDataRecord) {
        let source = if record.kind() == MesgNum::FileId {
            "File"
        } else {
            "Device"
        };
        for field in record.fields() {
            if self.properties.len() >= 64 {
                return;
            }
            let value = match field.value() {
                Value::Timestamp(time) => {
                    if field.name() == "time_created" {
                        self.capture = Some(time.to_utc());
                    }
                    time.to_utc().to_rfc3339()
                }
                Value::Array(_) | Value::Invalid => continue,
                _ => clip(&field.to_string(), 256),
            };
            let name = field.name().trim_start_matches("device_").replace('_', " ");
            let pair = (format!("{source} {name}"), value);
            if !self.properties.contains(&pair) {
                self.properties.push(pair);
            }
        }
    }

    fn break_path(&mut self) -> Result<(), String> {
        if !self.segment.is_empty() {
            if self.paths.len() >= MAX_PATHS {
                return Err("FIT exceeds the 4,096-segment limit".into());
            }
            self.paths.push(std::mem::take(&mut self.segment));
        }
        Ok(())
    }

    fn record(&mut self, record: &FitDataRecord) -> Result<(), String> {
        if self.rows.len() >= MAX_POINTS {
            return Err("FIT exceeds the 200,000-record limit".into());
        }
        let mut lat = None;
        let mut lon = None;
        let mut time = String::new();
        let mut values = [None; 4];
        const DEG: f64 = 180.0 / 2_147_483_648.0;
        for field in record.fields() {
            match (field.name(), field.value()) {
                ("position_lat", Value::SInt32(v)) => lat = Some(f64::from(*v) * DEG),
                ("position_long", Value::SInt32(v)) => lon = Some(f64::from(*v) * DEG),
                ("timestamp", Value::Timestamp(t)) => {
                    let t = t.to_utc();
                    time = t.to_rfc3339();
                    let [start, end] = self.range.get_or_insert([t; 2]);
                    *start = (*start).min(t);
                    *end = (*end).max(t);
                }
                ("enhanced_altitude", Value::Float64(v)) => values[0] = Some(*v as f32),
                ("heart_rate", Value::UInt8(v)) => values[1] = Some(f32::from(*v)),
                ("cadence", Value::UInt8(v)) => values[2] = Some(f32::from(*v)),
                ("enhanced_speed", Value::Float64(v)) => values[3] = Some(*v as f32),
                ("power", Value::UInt16(v)) => self.sensors.power.add(f64::from(*v)),
                _ => {}
            }
        }
        for (v, metric) in [
            (values[1], &mut self.sensors.heart),
            (values[2], &mut self.sensors.cadence),
            (values[3], &mut self.sensors.speed),
        ] {
            if let Some(n) = v {
                metric.add(f64::from(n));
            }
        }
        self.rows.push(values);
        let (Some(lat), Some(lon)) = (lat, lon) else {
            return self.break_path();
        };
        if !(-90.0..=90.0).contains(&lat) {
            return Err("Invalid FIT latitude".into());
        }
        self.segment.push(Point {
            lat,
            lon,
            time,
            elevation: values[0].map(f64::from),
            radiation: None,
        });
        Ok(())
    }

    fn finish(mut self) -> Result<Document, String> {
        self.break_path()?;
        let activity_plots = plots(&self.rows);
        if self.paths.is_empty() && activity_plots.is_empty() {
            return Err("No GPS positions or supported sensor readings in FIT recording".into());
        }
        self.properties
            .insert(0, ("Records".into(), self.rows.len().to_string()));
        let feature = RawFeature {
            name: "FIT activity".into(),
            kind: if self.paths.is_empty() {
                Kind::Empty
            } else {
                Kind::Line
            },
            paths: self.paths,
            properties: self.properties,
            time_range: self.range,
        };
        let mut notes = Vec::new();
        if !activity_plots.is_empty() {
            notes.push("Plots follow record order, including readings without a GPS fix.".into());
        }
        if self.rows.len() > 512 {
            notes.push("Plots show minimum and maximum readings per group of records.".into());
        }
        let mut document = prepare(String::new(), vec![feature], notes)?;
        document.capture_time = self.capture;
        document.activity_plots = activity_plots;
        document.track.sensors = self.sensors;
        Ok(document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic 48-record ride with a two-record GPS gap and a missing cadence.
    const RIDE: &[u8] = include_bytes!("../../tests/fixtures/geography/harbor.fit");

    #[test]
    fn fit_activity_keeps_device_identity_gps_gaps_and_sensor_readings() {
        let doc = Document::parse_named(
            std::path::Path::new("Ride.FIT"),
            RIDE,
            &AtomicBool::new(false),
        )
        .unwrap();
        let track = &doc.features[0];
        assert_eq!(doc.points, 46);
        assert_eq!(track.paths.len(), 2);
        assert_eq!(
            track.paths[0].last().unwrap().distance_m,
            track.paths[1][0].distance_m
        );
        assert!((track.paths[0][0].point.lon + 122.35).abs() < 1e-6);
        assert_eq!(track.elevation, Some([10.0, 40.0]));
        let [start, end] = doc.recorded_range().unwrap();
        assert_eq!(doc.capture_time, Some(start));
        assert_eq!((end - start).num_seconds(), 235);
        for (key, value) in [
            ("File type", "activity"),
            ("File manufacturer", "garmin"),
            ("Device serial number", "12345678"),
            ("Device type", "120"),
            ("Device timestamp", "2026-03-01T17:00:00+00:00"),
        ] {
            assert!(
                track.properties.contains(&(key.into(), value.into())),
                "{key}"
            );
        }
        let plots = &doc.activity_plots;
        assert_eq!(plots.len(), 4);
        assert_eq!(plots[1].range, [108.0, 158.0]);
        assert!(plots[1].columns[21].is_some());
        assert_eq!(plots[2].columns[30], None);
        assert_eq!(plots[3].columns[0], Some(([5.0; 2], true)));
    }

    #[test]
    fn fit_rejects_corrupt_headers_missing_or_invalid_checksums_and_cancellation() {
        let token = AtomicBool::new(false);
        for index in [0, 12, RIDE.len() - 1] {
            let mut data = RIDE.to_vec();
            data[index] ^= 1;
            assert!(parse(&data, &token).is_err());
        }
        assert!(parse(&RIDE[..RIDE.len() - 2], &token).is_err());
        assert!(parse(RIDE, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn indoor_activity_retains_sparse_peaks_without_inventing_locations() {
        let mut rows = vec![[None, Some(120.0), None, None]; 8192];
        rows[7][1] = Some(165.0);
        rows[9][1] = None;
        let doc = Activity {
            rows,
            ..Default::default()
        }
        .finish()
        .unwrap();
        assert_eq!(doc.geographic_bounds, None);
        assert_eq!(doc.activity_plots.len(), 1);
        let pulse = &doc.activity_plots[0];
        assert_eq!(pulse.metric, ActivityMetric::HeartRate);
        assert_eq!(pulse.columns.len(), 512);
        assert_eq!(pulse.columns[0], Some(([120.0, 165.0], false)));
    }
}
