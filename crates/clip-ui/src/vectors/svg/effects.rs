//! Admit the shadow filters used by native diagram exporters. Keep the
//! foreground geometry and labels in the retained scene at every zoom.
use super::vg;
use usvg::filter::{Input, Kind};

pub(super) struct Pass {
    // A translated copy is behind the source. A plain blur replaces it.
    pub offset: Option<[f32; 2]>,
    sigma: f32,
    tint: Option<(usvg::Color, f32)>,
}

impl Pass {
    pub fn compile(group: &usvg::Group) -> Option<Self> {
        let [filter] = group.filters() else {
            return None;
        };
        let stages = filter.primitives();
        // Each pass composites through one clip. Differently cropped
        // intermediate results require the full SVG renderer.
        if stages.iter().any(|p| p.rect() != filter.rect()) {
            return None;
        }
        match stages {
            [one] => Self::single(group, one.kind()),
            [offset, blur, blend] if single_ink(group) => {
                let (Kind::Offset(shift), Kind::GaussianBlur(soft), Kind::Blend(over)) =
                    (offset.kind(), blur.kind(), blend.kind())
                else {
                    return None;
                };
                // Ditaa paints its source over an offset, blurred copy.
                let chain = *shift.input() == Input::SourceGraphic
                    && matches!(soft.input(), Input::Reference(id) if id == offset.result())
                    && matches!(over.input2(), Input::Reference(id) if id == blur.result())
                    && *over.input1() == Input::SourceGraphic
                    && over.mode() == usvg::BlendMode::Normal
                    && soft.std_dev_x() == soft.std_dev_y();
                chain.then_some(Self {
                    offset: Some([shift.dx(), shift.dy()]),
                    sigma: soft.std_dev_x().get(),
                    tint: None,
                })
            }
            _ => None,
        }
    }

    fn single(group: &usvg::Group, kind: &Kind) -> Option<Self> {
        match kind {
            Kind::DropShadow(s)
                if *s.input() == Input::SourceGraphic && s.std_dev_x() == s.std_dev_y() =>
            {
                Some(Self {
                    offset: Some([s.dx(), s.dy()]),
                    sigma: s.std_dev_x().get(),
                    tint: Some((s.color(), s.opacity().get())),
                })
            }
            Kind::GaussianBlur(b)
                if *b.input() == Input::SourceGraphic
                    && b.std_dev_x() == b.std_dev_y()
                    && single_ink(group) =>
            {
                Some(Self {
                    offset: None,
                    sigma: b.std_dev_x().get(),
                    tint: None,
                })
            }
            _ => None,
        }
    }

    fn blur(&self, transform: vg::Transform2D) -> vg::ImageFilter {
        // SVG deviations are in local units. The layer operates on the
        // current framebuffer, including the monitor scale and camera.
        let [a, b, c, d, _, _] = transform.0;
        vg::ImageFilter::GaussianBlur {
            sigma_x: self.sigma * a.hypot(c),
            sigma_y: self.sigma * b.hypot(d),
        }
    }

    pub fn layer(&self, transform: vg::Transform2D) -> vg::LayerEffects {
        let layer = vg::LayerEffects::new();
        let Some((color, alpha)) = self.tint else {
            return layer.with_filters(&[self.blur(transform)]);
        };
        let mut matrix = [0.; 20];
        matrix[4] = f32::from(color.red) / 255.;
        matrix[9] = f32::from(color.green) / 255.;
        matrix[14] = f32::from(color.blue) / 255.;
        matrix[18] = alpha;
        let ink = vg::ImageFilter::ColorMatrix { matrix };
        if self.sigma == 0.0 {
            layer.with_filters(&[ink])
        } else {
            layer.with_filters(&[self.blur(transform), ink])
        }
    }
}

// BlockDiag shadows are separate solid paths. Only alpha varies, so SVG
// linearRGB interpolation and the native sRGB layer agree. A multicolor
// blur must instead go through the color-aware fallback.
fn single_ink(group: &usvg::Group) -> bool {
    let [usvg::Node::Path(path)] = group.children() else {
        return false;
    };
    use usvg::Paint::Color;
    let fill = path.fill().map(|f| f.paint());
    let stroke = path.stroke().map(|s| s.paint());
    match (fill, stroke) {
        (Some(Color(a)), Some(Color(b))) => a == b,
        (Some(Color(_)), None) | (None, Some(Color(_))) | (None, None) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(filter: &str, stroke: &str) -> Result<std::sync::Arc<super::super::Scene>, String> {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="110" height="90">
            <defs><filter id="fx">{filter}</filter></defs>
            <g opacity="0.7" filter="url(#fx)">
              <path fill="black" stroke="{stroke}" d="M10 10 h60 v50 h-60 Z"/>
            </g></svg>"##
        );
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
        super::super::Scene::new(tree, Default::default())
    }

    #[test]
    fn separate_shadow_blurs_once_at_the_camera_scale() {
        let blur = r#"<feGaussianBlur in="SourceGraphic" stdDeviation="4"/>"#;
        let preview = scene(blur, "black").unwrap();
        let (&key, pass) = preview.workload.effects.iter().next().unwrap();
        assert!(preview.foldable_opacity.contains(&key));
        assert_eq!(pass.offset, None);
        let zoom = vg::Transform2D([2., 0., 0., 3., 20., 30.]);
        let vg::ImageFilter::GaussianBlur { sigma_x, sigma_y } = pass.blur(zoom) else {
            panic!("expected a blur");
        };
        assert_eq!([sigma_x, sigma_y], [8., 12.]);
        assert!(scene(blur, "red").is_err());
    }

    #[test]
    fn offset_blend_requires_the_original_above_its_own_blurred_copy() {
        let graph = r#"<feOffset in="SourceGraphic" dx="5" dy="3" result="shifted"/>
            <feGaussianBlur in="shifted" stdDeviation="3" result="soft"/>
            <feBlend in="SourceGraphic" in2="soft" mode="normal"/>"#;
        let preview = scene(graph, "none").unwrap();
        let pass = preview.workload.effects.values().next().unwrap();
        assert_eq!(pass.offset, Some([5., 3.]));
        assert!(preview.foldable_opacity.is_empty());
        assert!(scene(&graph.replace("normal", "multiply"), "none").is_err());
        assert!(scene(&graph.replace("in2=\"soft\"", "in2=\"shifted\""), "none").is_err());
    }
}
