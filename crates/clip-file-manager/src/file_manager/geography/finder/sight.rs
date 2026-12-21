//! Search annotations in the Solar System camera's sky projection.
use super::{CONSTELLATIONS, Direction, Hit, NAMED_STARS, Target};
use crate::file_manager::geography::{gpu, solar::world::Backdrop};
use egui::{Align2, Color32, FontId, Pos2, Stroke, Vec2};
use std::sync::Arc;

pub(in crate::file_manager::geography) struct Sight {
    pub title: Arc<str>,
    pub target: Direction,
    constellation: Option<usize>,
    pub object: Option<Arc<super::sky::deep_sky::Object>>,
}

impl Sight {
    pub fn from_hit(hit: &Hit) -> Option<Self> {
        let (target, constellation) = match hit.target {
            Target::DeepSky(ref object) => return Some(Self::deep(object)),
            Target::Star(direction) => (direction, None),
            Target::Constellation(index) => (CONSTELLATIONS.get(index)?.2, Some(index)),
            _ => return None,
        };
        Some(Self {
            title: hit.label.clone(),
            target,
            constellation,
            object: None,
        })
    }

    pub fn deep(object: &Arc<super::sky::deep_sky::Object>) -> Self {
        Self {
            title: object.names[0].as_str().into(),
            target: object.direction(),
            constellation: None,
            object: Some(Arc::clone(object)),
        }
    }

    pub fn aperture(&self) -> f32 {
        if let Some(object) = &self.object {
            return (object.half_span() * 1.12).clamp(0.00008, 1.2);
        }
        if self.constellation.is_some() {
            0.70_f32.tan()
        } else {
            0.24_f32.tan()
        }
    }

    pub fn paint(&self, painter: &egui::Painter, response: &egui::Response, sky: &Backdrop) {
        if self.object.is_some() {
            return;
        }
        let rect = response.rect;
        let view = sky.star_view(rect);
        let project = |point| view.offset(point).map(|offset| rect.center() + offset);
        let fallback = sky
            .assets
            .as_ref()
            .is_none_or(|assets| assets.star_catalog().is_none());
        if fallback {
            paint_named_stars(painter, response, view);
        }
        if sky.constellations {
            for (index, (_, _, _, lines)) in CONSTELLATIONS.iter().enumerate() {
                let selected = self.constellation == Some(index);
                if !selected && !fallback {
                    continue;
                }
                let color = if selected {
                    Color32::from_rgb(124, 174, 210)
                } else {
                    Color32::from_rgb(40, 55, 73)
                };
                for &[a, b] in lines {
                    if let Some((a, b)) = project(a).zip(project(b))
                        && rect.intersects(egui::Rect::from_two_pos(a, b))
                    {
                        painter.line_segment([a, b], Stroke::new(1.0, color));
                    }
                }
            }
        }
        if let Some(pos) = project(self.target).filter(|&pos| rect.contains(pos)) {
            let color = Color32::from_rgb(120, 196, 253);
            if self.constellation.is_none() {
                painter.circle_stroke(pos, 8.0, Stroke::new(1.2, color));
            }
            painter.text(
                pos + Vec2::new(9.0, -8.0),
                Align2::LEFT_BOTTOM,
                self.title.as_ref(),
                FontId::proportional(14.0),
                color,
            );
        }
    }
}

fn paint_named_stars(painter: &egui::Painter, response: &egui::Response, view: gpu::StarView) {
    let rect = response.rect;
    let pointer = response.hover_pos();
    let mut nearest = None;
    for (name, _, magnitude, direction) in NAMED_STARS.iter() {
        let Some(pos) = view
            .offset(*direction)
            .map(|offset| rect.center() + offset)
            .filter(|&point| rect.contains(point))
        else {
            continue;
        };
        let brightness = (3.0 - magnitude).clamp(-3.0, 4.0);
        let light = (160.0 + brightness * 23.0) as u8;
        painter.circle_filled(
            pos,
            (1.4 + brightness * 0.22).clamp(0.6, 2.8),
            Color32::from_rgb(light, light, light.saturating_add(14)),
        );
        if let Some(distance) = pointer.map(|p: Pos2| p.distance_sq(pos))
            && distance < 25.0
            && nearest.is_none_or(|(best, _)| distance < best)
        {
            nearest = Some((distance, name));
        }
    }
    if let Some((_, name)) = nearest {
        egui::Tooltip::for_widget(response)
            .at_pointer()
            .show(|ui| ui.label(name));
    }
}
