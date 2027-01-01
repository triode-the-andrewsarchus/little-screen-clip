//! Pose-correct E57 projections. Seek once per sampled scan. Avoid walking an
//! entire multi-gigabyte compressed stream to produce a folder preview.
use super::*;
use e57::{CartesianCoordinate, E57Reader, PointCloud, RecordDataType};

fn point_count(scans: &[PointCloud]) -> Result<u64> {
    scans
        .iter()
        .try_fold(0u64, |sum, scan| sum.checked_add(scan.records))
        .ok_or_else(|| "Invalid E57 point count".to_owned())
}

pub(in super::super) fn counts(
    src: impl Read + Seek,
    token: &AtomicBool,
    out: &mut super::super::Inventory,
) -> Result<()> {
    let reader = open(src, true, token)?;
    let scans = reader.pointclouds();
    out.crs = reader.coordinate_metadata().map(str::to_owned);
    out.units = "m".into();
    out.points = Some(point_count(&scans)?);
    out.scans = Some(scans.len() as u64);
    Ok(())
}

pub(in super::super) fn scans(
    src: impl Read + Seek,
    preview: bool,
    token: &AtomicBool,
) -> Result<Geometry> {
    let mut reader = open(src, preview, token)?;
    let scans = reader.pointclouds();
    let mut sample = Samples::with_budget(preview);
    sample.cloud.count = point_count(&scans)?;
    let details = &mut sample.geometry.details;
    details.add(
        "Survey",
        format!(
            "{} points · {} scans · {} images",
            sample.cloud.count,
            scans.len(),
            reader.images().len()
        ),
    );
    if let Some(crs) = reader.coordinate_metadata() {
        details.add("Reference system", crs);
    }
    let n = scans.len().min(if preview { 32 } else { 128 });
    for i in 0..n {
        let index = i * scans.len() / n;
        let scan = &scans[index];
        if scan.records == 0 {
            continue;
        }
        let quota = (sample.cap - sample.cloud.sample_count()) / (n - i);
        sample.scan(&mut reader, scan, index, quota, token)?;
        if sample.epoch != crate::memory::pressure_epoch() && sample.cloud.sample_count() >= 12_000
        {
            break;
        }
    }
    let origin = sample.origin.ok_or("No valid E57 points in the sample")?;
    let details = &mut sample.geometry.details;
    details.add("Local origin", format!("{origin:.3} m"));
    details.add(
        "Coverage",
        format!(
            "{} scan prefixes · {} valid points",
            sample.cloud.stations.len(),
            sample.cloud.sample_count()
        ),
    );
    details.add("Survey ID", reader.guid());
    Ok(sample.complete())
}

impl Samples {
    fn scan(
        &mut self,
        reader: &mut E57Reader<impl Read + Seek>,
        scan: &PointCloud,
        index: usize,
        quota: usize,
        token: &AtomicBool,
    ) -> Result<()> {
        check_prototype(scan)?;
        let mut points = reader.pointcloud_simple(scan).map_err(err)?;
        points.intensity_to_color(false);
        let start = self.cloud.sample_count();
        let step = (scan.records.div_ceil(quota as u64)).clamp(1, 4) as usize;
        for (i, point) in points.take(step * quota).enumerate() {
            let p = point.map_err(err)?;
            if token.load(Ordering::Relaxed) {
                return Err("E57 read cancelled".into());
            }
            if !i.is_multiple_of(step) {
                continue;
            }
            if let CartesianCoordinate::Valid { x, y, z } = p.cartesian {
                let local = self.local(DVec3::new(x, y, z));
                let rgb = p
                    .color
                    .map(|c| [c.red, c.green, c.blue].map(|v| (v * 255.).round() as u16));
                let intensity = (p.intensity.unwrap_or_default() * 65535.).round() as u16;
                self.push_point(
                    local,
                    Attribute {
                        rgb,
                        intensity,
                        class: 0,
                    },
                )?;
            }
        }
        let end = self.cloud.sample_count();
        if end > start {
            self.cloud.has_intensity |= scan.has_intensity();
            let label = scan.name.as_deref().unwrap_or("Scan");
            let label = format!("{}  {:.80}", index + 1, label);
            let info = describe(scan);
            self.geometry.details.add(&label, &info);
            self.cloud.stations.push(Station {
                label,
                info,
                marks: start..end,
                has_rgb: self.cloud.attributes[start..end]
                    .iter()
                    .any(|a| a.rgb.is_some()),
                has_intensity: scan.has_intensity(),
            });
        }
        Ok(())
    }
}

// Constant fields expand to match the shortest variable-width stream. A
// constant-only prototype has no finite decoded length per packet.
fn check_prototype(scan: &PointCloud) -> Result<()> {
    if scan.prototype.len() > 64 || !(scan.has_cartesian() || scan.has_spherical()) {
        return Err("Unsupported E57 point layout".into());
    }
    let mut encoded = false;
    for record in &scan.prototype {
        match record.data_type {
            RecordDataType::Integer { min, max }
            | RecordDataType::ScaledInteger { min, max, .. } => {
                if max < min {
                    return Err("Invalid E57 field range".into());
                }
                encoded |= min < max;
            }
            _ => encoded = true,
        }
    }
    if !encoded {
        return Err("Constant-only E57 scan".into());
    }
    Ok(())
}

fn describe(scan: &PointCloud) -> String {
    let kind = if scan.has_cartesian() {
        "Cartesian"
    } else {
        "Spherical"
    };
    let mut info = format!("{} points · {kind}", scan.records);
    if scan.has_color() {
        info.push_str(" · RGB");
    }
    if scan.has_intensity() {
        info.push_str(" · intensity");
    }
    if let Some(model) = &scan.sensor_model {
        info.push_str(&format!(" · {model:.64}"));
    }
    if let Some(t) = &scan.transform {
        let p = &t.translation;
        info.push_str(&format!(
            " · station ({:.3}, {:.3}, {:.3}) m",
            p.x, p.y, p.z
        ));
    }
    if let Some(t) = &scan.acquisition_start {
        info.push_str(&format!(" · GPS {:.2} s", t.gps_time));
    }
    info
}

fn open(
    src: impl Read + Seek,
    preview: bool,
    token: &AtomicBool,
) -> Result<E57Reader<Limited<'_, impl Read + Seek>>> {
    let mut src = src;
    src.rewind().map_err(err)?;
    let header = e57::Header::read(&mut src).map_err(err)?;
    if header.xml_length > 8 << 20
        || header.phys_length != src.seek(SeekFrom::End(0)).map_err(err)?
    {
        return Err("Invalid E57 file size or excessive XML metadata".into());
    }
    src.rewind().map_err(err)?;
    E57Reader::new(Limited {
        source: src,
        remaining: if preview { 32 << 20 } else { 96 << 20 },
        token,
    })
    .map_err(err)
}
