use super::{Packet, Wire, cloud, image, motion};

pub(super) fn decode(name: &str, mut r: Wire<'_>, edge: u32) -> Option<Packet> {
    let (package, name) = name.rsplit_once('/')?;
    let mut p = Packet::default();
    match package.trim_end_matches("/msg") {
        "turtlesim" => turtle(name, &mut r, &mut p)?,
        "std_msgs" | "geometry_msgs" | "sensor_msgs" | "diagnostic_msgs" | "tf" | "tf2_msgs"
        | "nav_msgs" | "rosgraph_msgs" | "rcl_interfaces" => standard(name, &mut r, &mut p, edge)?,
        _ => return None,
    }
    Some(p)
}

fn turtle(name: &str, r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    match name {
        "Pose" => {
            for field in ["x", "y", "Heading", "Velocity", "Angular velocity"] {
                p.field(field, r.f32()?);
            }
        }
        "Color" => {
            for field in ["Red", "Green", "Blue"] {
                p.field(field, r.byte()?);
            }
        }
        _ => return None,
    }
    Some(())
}

fn standard(name: &str, r: &mut Wire<'_>, p: &mut Packet, edge: u32) -> Option<()> {
    match name {
        "Log" if !r.ros1() => {
            r.timestamp()?;
            log(r, p)?;
        }
        "String" => p.note(r.text()?),
        "TFMessage" | "tfMessage" => motion::transforms(r, p)?,
        "Clock" => {
            let stamp = r.timestamp()?;
            p.field("Time (s)", stamp as f64 / 1e9);
        }
        _ if primitive(name, r, p).is_some() => {}
        _ if motion::direct(name) => motion::read(name, r, p)?,
        _ => sensor(name, r, p, edge)?,
    }
    Some(())
}

fn log(r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    p.field("Severity", r.byte()?);
    p.note(r.text()?);
    p.note(r.text()?);
    Some(())
}

fn sensor(name: &str, r: &mut Wire<'_>, p: &mut Packet, edge: u32) -> Option<()> {
    header(r, p)?;
    match name {
        "CompressedImage" => {
            let format = r.text()?;
            image::compressed(p, r.sequence()?, format, edge)?;
        }
        "Image" => image::raw(r, p, edge)?,
        "OccupancyGrid" => image::grid(r, p, edge)?,
        "LaserScan" => cloud::laser(r, p, edge)?,
        "PointCloud2" => cloud::organized(r, p, edge)?,
        "PointCloud" => cloud::legacy(r, p, edge)?,
        "Log" => log(r, p)?,
        "JointState" | "MultiDOFJointState" => motion::joints(r, p, name == "MultiDOFJointState")?,
        "Joy" => motion::joy(r, p)?,
        _ => measurement(name, r, p)?,
    }
    Some(())
}

pub(super) fn header(r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    if r.ros1() {
        r.u32()?;
    }
    let stamp = r.timestamp()?;
    if stamp > 0 {
        p.stamp.get_or_insert(stamp);
    }
    p.note(r.text()?);
    Some(())
}

fn primitive(name: &str, r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    let v = match name {
        "Bool" | "UInt8" | "Byte" | "Char" => r.byte()? as f64,
        "Int8" => r.byte()? as i8 as f64,
        "Int16" => r.u16()? as i16 as f64,
        "UInt16" => r.u16()? as f64,
        "Int32" => r.u32()? as i32 as f64,
        "UInt32" => r.u32()? as f64,
        "Int64" => r.u64()? as i64 as f64,
        "UInt64" => r.u64()? as f64,
        "Float32" => r.f32()? as f64,
        "Float64" => r.f64()?,
        _ => return None,
    };
    p.field("Value", v);
    Some(())
}

fn measurement(name: &str, r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    match name {
        "Imu" => motion::imu(r, p)?,
        "TransformStamped" => {
            p.note(r.text()?);
            motion::read("Transform", r, p)?;
        }
        "NavSatFix" => {
            r.byte()?;
            r.u16()?;
            for key in ["Latitude (°)", "Longitude (°)", "Altitude (m)"] {
                p.field(key, r.f64()?);
            }
        }
        "TimeReference" => {
            p.field("Time (s)", r.timestamp()? as f64 / 1e9);
            p.note(r.text()?);
        }
        "DiagnosticArray" => diagnostics(r, p)?,
        _ => reading(name, r, p)?,
    }
    Some(())
}

fn reading(name: &str, r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    match name {
        "FluidPressure" => p.field("Pressure (Pa)", r.f64()?),
        "Illuminance" => p.field("Illuminance (lx)", r.f64()?),
        "Temperature" => p.field("Temperature (°C)", r.f64()?),
        "RelativeHumidity" => p.field("Humidity (%)", 100. * r.f64()?),
        "MagneticField" => motion::vector(r, p, "Magnetic field (T)")?,
        "BatteryState" => battery(r, p)?,
        "Range" => {
            r.byte()?;
            r.aligned(4, 3)?;
            p.field("Range (m)", r.f32()?);
        }
        "CameraInfo" => {
            p.field("Height", r.u32()?);
            p.field("Width", r.u32()?);
            p.note(r.text()?);
        }
        _ => motion::read(name.strip_suffix("Stamped").unwrap_or(name), r, p)?,
    }
    Some(())
}

fn battery(r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    p.field("Voltage (V)", r.f32()?);
    p.field("Temperature (°C)", r.f32()?);
    p.field("Current (A)", r.f32()?);
    for key in ["Charge (Ah)", "Capacity (Ah)", "Design capacity (Ah)"] {
        p.field(key, r.f32()?);
    }
    p.field("Charge (%)", r.f32()? * 100.);
    Some(())
}
fn diagnostics(r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    let n = r.count(4096)?;
    p.field("Reports", n as u32);
    for _ in 0..n.min(32) {
        let level = r.byte()?;
        let name = r.text()?;
        p.field(name, level);
        p.note(name);
        p.note(r.text()?);
        r.text()?;
        for _ in 0..r.count(1024)? {
            let key = r.text()?;
            if let Ok(v) = r.text()?.parse::<f64>() {
                p.field(format!("{name} · {key}"), v);
            }
        }
    }
    Some(())
}
