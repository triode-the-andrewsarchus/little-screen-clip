use super::{Star, dot, sky::catalog::Catalog, unit};
use egui::{Pos2, Rect, Vec2};

#[derive(Clone, Copy)]
pub(in crate::file_manager::geography) struct View {
    pub axes: [[f32; 3]; 3],
    pub focal: f32,
}

impl View {
    pub(in crate::file_manager::geography) fn ray(self, offset: Vec2) -> [f32; 3] {
        let [east, north, outward] = self.axes;
        let slope = offset / self.focal;
        unit(std::array::from_fn(|i| {
            east[i] * slope.x - north[i] * slope.y - outward[i]
        }))
    }

    pub(in crate::file_manager::geography) fn offset(self, direction: [f32; 3]) -> Option<Vec2> {
        let [x, y, z] = self.axes.map(|axis| dot(axis, direction));
        (z < 0.0).then(|| egui::vec2(x, -y) * (self.focal / -z))
    }

    pub(in crate::file_manager::geography) fn pick(
        self,
        catalog: &Catalog,
        rect: Rect,
        pointer: Pos2,
        exposed: impl Fn(Pos2) -> bool,
    ) -> Option<&Star> {
        self.pick_from(catalog, rect, pointer, None, 1.2, exposed)
    }

    pub(in crate::file_manager::geography) fn pick_from(
        self,
        catalog: &Catalog,
        rect: Rect,
        pointer: Pos2,
        eye: Option<[f32; 3]>,
        exposure: f32,
        exposed: impl Fn(Pos2) -> bool,
    ) -> Option<&Star> {
        if self.focal < 32.0 {
            return None;
        }
        let center = rect.center();
        let ray = self.ray(pointer - center);
        const PICK_RADIUS: f32 = 5.0;
        let range = eye.map_or(0., |p| dot(p, p).sqrt());
        let stars: Box<dyn Iterator<Item = &Star>> = match eye {
            Some(_) => Box::new(catalog.stars()),
            None => Box::new(catalog.nearby(ray, PICK_RADIUS / self.focal)),
        };
        stars
            .filter_map(|star| {
                let direction = star_direction(star.direction, star.distance_parsecs, eye);
                let point = center + self.offset(direction)?;
                let distance = pointer.distance_sq(point);
                if distance > PICK_RADIUS.powi(2) || !rect.contains(point) || !exposed(point) {
                    return None;
                }
                let range_squared = direction.iter().map(|value| value * value).sum::<f32>();
                let flux = 10.0_f32.powf(-0.4 * star.magnitude) / range_squared.max(0.001);
                let nearby = (0.1..345.).contains(&range)
                    && star
                        .distance_parsecs
                        .is_some_and(|pc| pc * range_squared.sqrt() < 2.33 * range);
                (nearby || flux * exposure >= 0.0006).then_some((star, distance, flux))
            })
            .min_by(|(_, da, fa), (_, db, fb)| da.total_cmp(db).then_with(|| fb.total_cmp(fa)))
            .map(|(star, _, _)| star)
    }
}

pub(in crate::file_manager::geography) fn star_direction(
    direction: [f32; 3],
    distance: Option<f32>,
    eye: Option<[f32; 3]>,
) -> [f32; 3] {
    match (distance, eye) {
        (Some(distance), Some(eye)) => std::array::from_fn(|i| direction[i] - eye[i] / distance),
        _ => direction,
    }
}

pub(in crate::file_manager::geography) fn show_name(ui: &mut egui::Ui, star: &Star) {
    ui.label(star.name.as_ref());
    if let Some(hip) = star.hip
        && !star.name.starts_with("HIP ")
    {
        ui.label(format!("HIP {hip}"));
    }
}
