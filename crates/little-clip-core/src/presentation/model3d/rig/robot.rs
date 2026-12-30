use super::super::{ModelFormat, printing};
use super::shapes::Builder;
use super::*;
use roxmltree::Node;
use std::{collections::HashMap, fs::File};

type Xml<'a> = Node<'a, 'a>;

pub(in super::super) fn robot(
    bytes: &[u8],
    format: ModelFormat,
    open: &mut dyn FnMut(&str) -> Option<File>,
    token: &AtomicBool,
) -> Result<Geometry> {
    if bytes.len() > MAX_BYTES {
        return Err("Robot source exceeds 32 MiB".into());
    }
    let document = printing::xml(bytes)?;
    let root = document.root_element();
    let mut builder = Builder::new(open, token);
    match (format, root.tag_name().name()) {
        (ModelFormat::Urdf, "robot") => model(&mut builder, root, false)?,
        (ModelFormat::Sdf, "sdf") => {
            for m in root.children().filter(|n| n.has_tag_name("model")).chain(
                root.children()
                    .filter(|n| n.has_tag_name("world"))
                    .flat_map(|w| w.children().filter(|n| n.has_tag_name("model"))),
            ) {
                model(&mut builder, m, true)?;
            }
        }
        _ => return Err("Missing robot or SDF model root".into()),
    }
    builder.finish()
}

pub(super) fn child<'a>(node: Xml<'a>, name: &str) -> Option<Xml<'a>> {
    node.children().find(|n| n.has_tag_name(name))
}

pub(super) fn field<'a>(node: Xml<'a>, name: &str) -> Option<&'a str> {
    node.attribute(name)
        .or_else(|| child(node, name)?.text())
        .map(str::trim)
}

pub(super) fn numbers<const N: usize>(text: &str) -> Result<[f32; N]> {
    let mut tokens = text.split_ascii_whitespace();
    let mut values = [0.; N];
    for x in &mut values {
        *x = number(tokens.next().ok_or("Missing robot dimension")?)?;
    }
    if tokens.next().is_some() {
        return Err("Too many coordinates".into());
    }
    Ok(values)
}

pub(super) fn vector(text: &str) -> Result<Vec3> {
    let [x, y, z] = numbers(text)?;
    Ok(Vec3::new(x, y, z))
}

pub(super) fn pose(node: Xml<'_>) -> Result<Transform> {
    let (position, angles) = if let Some(origin) = child(node, "origin") {
        (
            vector(origin.attribute("xyz").unwrap_or("0 0 0"))?,
            vector(origin.attribute("rpy").unwrap_or("0 0 0"))?,
        )
    } else if let Some(pose) = child(node, "pose") {
        if pose.attribute("relative_to").is_some_and(|s| !s.is_empty()) {
            return Err("Named SDF coordinate frames are unsupported".into());
        }
        let [x, y, z, roll, pitch, yaw] = numbers(pose.text().unwrap_or_default())?;
        let units = if matches!(pose.attribute("degrees"), Some("true" | "1")) {
            std::f32::consts::PI / 180.
        } else {
            1.
        };
        (Vec3::new(x, y, z), Vec3::new(roll, pitch, yaw).scale(units))
    } else {
        return Ok(Transform::IDENTITY);
    };
    Ok(translation(position)
        .compose(rotation(Z, angles.z))
        .compose(rotation(Y, angles.y))
        .compose(rotation(X, angles.x)))
}

fn endpoint<'a>(node: Xml<'a>, name: &str) -> Result<&'a str> {
    let endpoint = child(node, name).ok_or("Missing joint endpoint")?;
    endpoint
        .attribute("link")
        .or_else(|| endpoint.text())
        .map(str::trim)
        .ok_or_else(|| "Missing link reference".into())
}

#[derive(Default)]
struct Hierarchy<'a> {
    links: HashMap<&'a str, Xml<'a>>,
    order: Vec<&'a str>,
    parent: HashMap<&'a str, Xml<'a>>,
    children: HashMap<&'a str, Vec<&'a str>>,
    attached: std::collections::HashSet<&'a str>,
}

impl<'a> Hierarchy<'a> {
    fn new(node: Xml<'a>, limit: usize) -> Result<Self> {
        let mut links = HashMap::new();
        let mut order = Vec::new();
        for link in node.children().filter(|n| n.has_tag_name("link")) {
            let name = link.attribute("name").ok_or("Unnamed robot link")?;
            if name.is_empty() || name.len() > 512 || links.insert(name, link).is_some() {
                return Err("Invalid or duplicate link name".into());
            }
            order.push(name);
        }
        if links.len() > limit {
            return Err("Too many robot links".into());
        }
        let mut hierarchy = Self {
            links,
            order,
            ..Default::default()
        };
        hierarchy.connect(node)?;
        Ok(hierarchy)
    }
    fn connect(&mut self, node: Xml<'a>) -> Result<()> {
        for joint in node.children().filter(|n| n.has_tag_name("joint")) {
            let p = endpoint(joint, "parent")?;
            let c = endpoint(joint, "child")?;
            if (!self.links.contains_key(p) && p != "world")
                || !self.links.contains_key(c)
                || self.parent.insert(c, joint).is_some()
            {
                return Err("Ambiguous or missing joint endpoint".into());
            }
            if p != "world" || self.links.contains_key(p) {
                self.children.entry(p).or_default().push(c);
                self.attached.insert(c);
            }
        }
        Ok(())
    }
}
fn model(builder: &mut Builder<'_>, node: Xml<'_>, sdf: bool) -> Result<()> {
    let world = if sdf {
        pose(node)?
    } else {
        Transform::IDENTITY
    };
    let tree = Hierarchy::new(node, MAX_JOINTS - builder.rig.joints.len())?;
    builder
        .geometry
        .details
        .add("Model", node.attribute("name").unwrap_or("Untitled"));
    let mut stack = tree
        .order
        .into_iter()
        .rev()
        .filter(|name| !tree.attached.contains(name))
        .map(|name| (name, None, 0, world))
        .collect::<Vec<_>>();
    let mut visited = 0;
    while let Some((name, up, depth, base)) = stack.pop() {
        if builder.token.load(Ordering::Relaxed) {
            return Err("Robot preview cancelled".into());
        }
        let link = tree.links[name];
        let joint = tree.parent.get(name).copied();
        // SDF gives model-relative link transforms. URDF supplies the
        // joint origin directly in the parent frame.
        let (frame, rest) = if sdf {
            let frame = world.compose(pose(link)?);
            (
                frame,
                up.map_or(frame, |_| base.rigid_inverse().compose(frame)),
            )
        } else {
            let rest = joint.map(pose).transpose()?.unwrap_or(Transform::IDENTITY);
            (base.compose(rest), rest)
        };
        let mut j = Joint::new(name, up, depth, rest);
        if let Some(joint) = joint {
            configure(&mut j, joint, sdf)?;
        }
        describe_link(&mut j, link);
        builder.shapes(link, &mut j)?;
        let index = builder.rig.joints.len();
        builder.rig.joints.push(j);
        visited += 1;
        if let Some(descendants) = tree.children.get(name) {
            stack.extend(
                descendants
                    .iter()
                    .rev()
                    .map(|child| (*child, Some(index), depth + 1, frame)),
            );
        }
    }
    if visited != tree.links.len() {
        return Err("Cyclic robot links".into());
    }
    Ok(())
}

fn configure(j: &mut Joint, joint: Xml<'_>, sdf: bool) -> Result<()> {
    let kind = joint.attribute("type").unwrap_or("fixed");
    let name = joint.attribute("name").unwrap_or("Joint");
    j.description = format!("{name} · {kind}");
    if !matches!(kind, "revolute" | "continuous" | "prismatic") {
        if kind != "fixed" {
            j.description.push_str(" · rest pose")
        }
        return Ok(());
    }
    if sdf {
        j.pivot = pose(joint)?;
    }
    let axis = child(joint, "axis");
    let direction =
        axis.and_then(|node| field(node, "xyz"))
            .unwrap_or(if sdf { "0 0 1" } else { "1 0 0" });
    let v = vector(direction)?;
    if v.length() <= 1e-6 {
        return Err("Invalid robot joint axis".into());
    }
    j.axis = v.normalize();
    j.linear = kind == "prismatic";
    let [low, high] = limits(joint, axis, kind, j.linear)?;
    j.limits = Some([low, high]);
    j.description += &format!(
        " · axis {direction} · [{low}, {high}] {}",
        if j.linear { "m" } else { "rad" }
    );
    Ok(())
}

fn limits(joint: Xml<'_>, axis: Option<Xml<'_>>, kind: &str, linear: bool) -> Result<[f32; 2]> {
    let bounds = child(joint, "limit").or_else(|| child(axis?, "limit"));
    let limit = |name| bounds.and_then(|n| field(n, name)).map(number).transpose();
    let default = if linear { 1. } else { std::f32::consts::PI };
    let [low, high] = if kind == "continuous" {
        [-default, default]
    } else {
        [
            limit("lower")?.unwrap_or(-default),
            limit("upper")?.unwrap_or(default),
        ]
    };
    if low > high {
        return Err("Reversed joint limits".into());
    }
    Ok([low, high])
}

fn describe_link(j: &mut Joint, link: Xml<'_>) {
    if let Some(inertial) = child(link, "inertial") {
        if let Some(mass) =
            child(inertial, "mass").and_then(|n| n.attribute("value").or_else(|| n.text()))
        {
            j.description += &format!(" · {mass} kg");
        }
        if let Some(i) = child(inertial, "inertia") {
            for key in ["ixx", "iyy", "izz", "ixy", "ixz", "iyz"] {
                if let Some(v) = field(i, key) {
                    j.description += &format!(" · {key} {v}");
                }
            }
        }
    }
    for s in link.children().filter(|n| n.has_tag_name("sensor")).take(8) {
        j.description += &format!(" · {} sensor", s.attribute("type").unwrap_or("unknown"));
    }
    j.description
        .truncate(j.description.floor_char_boundary(1024));
    j.description.shrink_to_fit();
}
