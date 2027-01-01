use super::{Packet, Wire, ros};

pub(super) fn direct(name: &str) -> bool {
    matches!(
        name,
        "Vector3"
            | "Point"
            | "Quaternion"
            | "Pose"
            | "Transform"
            | "Twist"
            | "Wrench"
            | "Accel"
            | "PoseWithCovariance"
            | "TwistWithCovariance"
    )
}

pub(super) fn read(name: &str, r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    match name {
        "Vector3" | "Point" => vector(r, p, name),
        "Quaternion" => rotation(r, p, "Orientation"),
        "Pose" | "PoseWithCovariance" => pose(r, p, "Position"),
        "Transform" => pose(r, p, "Translation"),
        "Twist" | "TwistWithCovariance" => twist(r, p),
        "Wrench" => {
            vector(r, p, "Force (N)")?;
            vector(r, p, "Torque (N·m)")
        }
        "Accel" => {
            vector(r, p, "Acceleration (m/s²)")?;
            vector(r, p, "Angular acceleration (rad/s²)")
        }
        "Odometry" => {
            p.note(r.text()?);
            pose(r, p, "Position (m)")?;
            r.aligned(8, 36)?;
            twist(r, p)
        }
        _ => None,
    }
}
fn twist(r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    vector(r, p, "Velocity (m/s)")?;
    vector(r, p, "Angular velocity (rad/s)")
}
fn pose(r: &mut Wire<'_>, p: &mut Packet, label: &str) -> Option<()> {
    vector(r, p, label)?;
    rotation(r, p, &format!("{label} · q"))
}
pub(super) fn vector(r: &mut Wire<'_>, p: &mut Packet, label: &str) -> Option<()> {
    for axis in ["x", "y", "z"] {
        p.field(format!("{label} {axis}"), r.f64()?);
    }
    Some(())
}
fn rotation(r: &mut Wire<'_>, p: &mut Packet, label: &str) -> Option<()> {
    vector(r, p, label)?;
    p.field(format!("{label} w"), r.f64()?);
    Some(())
}
pub(super) fn imu(r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    rotation(r, p, "Orientation")?;
    r.aligned(8, 9)?;
    vector(r, p, "Angular velocity (rad/s)")?;
    r.aligned(8, 9)?;
    vector(r, p, "Acceleration (m/s²)")
}

pub(super) fn transforms(r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    let count = r.count(4096)?;
    p.field("Transforms", count as u32);
    for _ in 0..count.min(16) {
        ros::header(r, p)?;
        let child = r.text()?;
        p.note(child);
        pose(r, p, child)?;
    }
    Some(())
}

pub(super) fn joints(r: &mut Wire<'_>, p: &mut Packet, multi: bool) -> Option<()> {
    let count = r.count(4096)?;
    let names = (0..count).map(|_| r.text()).collect::<Option<Vec<_>>>()?;
    let groups = if multi {
        ["transform", "twist", "wrench"]
    } else {
        ["position", "velocity", "effort"]
    };
    for key in groups {
        let n = r.count(4096)?;
        if n != count && n != 0 {
            return None;
        }
        for name in &names[..n] {
            coordinate(r, p, name, key)?;
            if p.fields.len() >= 128 {
                return Some(());
            }
        }
    }
    p.note(&format!("{count} joints"));
    Some(())
}

pub(super) fn joy(r: &mut Wire<'_>, p: &mut Packet) -> Option<()> {
    for i in 0..r.count(256)? {
        p.field(format!("Axis {i}"), r.f32()?);
    }
    for i in 0..r.count(512)? {
        p.field(format!("Button {i}"), r.u32()? as i32);
    }
    Some(())
}

fn coordinate(r: &mut Wire<'_>, p: &mut Packet, name: &str, key: &str) -> Option<()> {
    match key {
        "transform" => pose(r, p, name)?,
        "twist" => {
            vector(r, p, &format!("{name} · linear"))?;
            vector(r, p, &format!("{name} · angular"))?;
        }
        "wrench" => {
            vector(r, p, &format!("{name} · force"))?;
            vector(r, p, &format!("{name} · torque"))?;
        }
        _ => p.field(format!("{name} · {key}"), r.f64()?),
    }
    Some(())
}
