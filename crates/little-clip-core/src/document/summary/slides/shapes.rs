//! Bounded subset of DrawingML. Skip formulas and unknown geometries rather
//! than substituting boxes for them. Local coordinates are normalized to 0..1.
use roxmltree::Node;
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn number(n: Node<'_, '_>, name: &str) -> Option<f32> {
    let value = n.attribute(name)?.parse::<f32>().ok()?;
    (value.abs() <= 1e9).then_some(value)
}

pub(super) fn extent(n: Node<'_, '_>) -> Option<[f32; 2]> {
    let (w, h) = (number(n, "cx")?, number(n, "cy")?);
    (w > 0. && h > 0.).then_some([w, h])
}

fn place(xfrm: Node<'_, '_>, parent: Transform) -> Option<Transform> {
    let off = child(xfrm, "off")?;
    let (x, y) = (number(off, "x")?, number(off, "y")?);
    let [w, h] = extent(child(xfrm, "ext")?)?;
    let angle = number(xfrm, "rot").unwrap_or_default() / 60_000.;
    let sign = |key: &str| {
        if xfrm.attribute(key) == Some("1") {
            -1.
        } else {
            1.
        }
    };
    let t = parent
        .pre_translate(x + w / 2., y + h / 2.)
        .pre_rotate(angle)
        .pre_scale(w * sign("flipH"), h * sign("flipV"))
        .pre_translate(-0.5, -0.5);
    let entries = [t.sx, t.sy, t.kx, t.ky, t.tx, t.ty];
    entries.iter().all(|n| n.abs() <= 16384.).then_some(t)
}

pub(super) fn group(node: Node<'_, '_>, parent: Transform) -> Option<Transform> {
    let xfrm = child(child(node, "grpSpPr")?, "xfrm")?;
    let origin = child(xfrm, "chOff")?;
    let [w, h] = extent(child(xfrm, "chExt")?)?;
    Some(
        place(xfrm, parent)?
            .pre_scale(1. / w, 1. / h)
            .pre_translate(-number(origin, "x")?, -number(origin, "y")?),
    )
}

pub(super) fn placement(node: Node<'_, '_>, parent: Transform) -> Option<Transform> {
    let properties = child(node, "spPr")?;
    place(child(properties, "xfrm")?, parent)
}

fn fill(n: Node<'_, '_>) -> Option<Color> {
    let rgb = child(child(n, "solidFill")?, "srgbClr")?;
    let hex = rgb.attribute("val").filter(|s| s.len() == 6)?;
    let (r, g, b, _) = crate::color::parse_hex_color_rgba_strict(hex)?;
    let alpha = child(rgb, "alpha")
        .and_then(|a| number(a, "val"))
        .unwrap_or(100_000.);
    Some(Color::from_rgba8(
        r,
        g,
        b,
        (alpha * 255. / 100_000.).round() as u8,
    ))
}

pub(super) fn background(scene: Node<'_, '_>) -> Option<Color> {
    fill(child(child(scene, "bg")?, "bgPr")?)
}

fn custom(path: Node<'_, '_>) -> Option<Path> {
    let (w, h) = (number(path, "w")?, number(path, "h")?);
    if w <= 0. || h <= 0. {
        return None;
    }
    let mut pen = PathBuilder::new();
    for (i, op) in path.children().filter(|n| n.is_element()).enumerate() {
        if i >= 128 {
            return None;
        }
        if op.has_tag_name("close") {
            pen.close();
            continue;
        }
        let pt = child(op, "pt")?;
        let (x, y) = (number(pt, "x")? / w, number(pt, "y")? / h);
        if x.abs() > 4. || y.abs() > 4. {
            return None;
        }
        match op.tag_name().name() {
            "moveTo" => pen.move_to(x, y),
            "lnTo" => pen.line_to(x, y),
            _ => return None,
        }
    }
    pen.finish()
}

fn geometry(n: Node<'_, '_>) -> Option<Path> {
    if let Some(geom) = child(n, "custGeom") {
        return custom(child(child(geom, "pathLst")?, "path")?);
    }
    let unit = Rect::from_xywh(0., 0., 1., 1.)?;
    match child(n, "prstGeom")?.attribute("prst")? {
        "rect" => Some(PathBuilder::from_rect(unit)),
        "ellipse" => PathBuilder::from_oval(unit),
        _ => None,
    }
}

pub(super) fn draw(frame: &mut Pixmap, node: Node<'_, '_>, t: Transform) -> Option<()> {
    let props = child(node, "spPr")?;
    let body = fill(props)?;
    let path = geometry(props)?.transform(placement(node, t)?)?;
    path.bounds().intersect(&Rect::from_xywh(
        0.,
        0.,
        frame.width() as f32,
        frame.height() as f32,
    )?)?;
    let mut paint = Paint::default();
    paint.set_color(body);
    frame.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    if let Some(line) = child(props, "ln")
        && let Some(ink) = fill(line)
        && let Some(width) = number(line, "w").filter(|w| *w > 0.)
    {
        let stroke = Stroke {
            width: (width * t.sx.abs()).clamp(0.5, 12.),
            ..Default::default()
        };
        paint.set_color(ink);
        frame.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    Some(())
}
