//! Wrapped bit coordinates shared by WaveDrom registers and Mermaid packets.
//! Field identity is independent of the rows in which its pieces are drawn.
use super::*;
use canvas::View;
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Painter, Pos2};

pub(super) fn zoom(ui: &mut Ui, p: &AppPalette, view: &mut View) {
    if let Some(delta) = View::scale_controls(ui, p) {
        view.steps = if delta == 0 {
            0
        } else {
            (view.steps + delta).clamp(-18, 16)
        };
        view.manual = true;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hit {
    Resize(usize),
    Move(usize),
}

impl Hit {
    pub fn index(self) -> usize {
        match self {
            Self::Resize(i) | Self::Move(i) => i,
        }
    }
}

/// Both dimensions must be positive. A row always starts at a multiple
/// of columns, even with descending lanes or partial final rows.
pub(super) struct Shape {
    pub columns: usize,
    pub lanes: usize,
    pub low_left: bool,
    pub low_first: bool,
    pub minimum: Vec2,
}

pub(super) struct Grid {
    area: Rect,
    pub columns: usize,
    pub lanes: usize,
    step: f32,
    height: f32,
    low_left: bool,
    low_first: bool,
}

impl Grid {
    pub fn allocate(ui: &mut Ui, data: Shape, size: Vec2, view: &View) -> (Self, egui::Response) {
        let columns = data.columns;
        let fit = (size.x - 32.).max(1.) / columns as f32;
        let scale = if view.manual && view.steps == 0 {
            fit
        } else {
            fit.max(data.minimum.x) * 1.25f32.powi(view.steps.into())
        };
        let step = scale.min(2_000_000. / columns as f32);
        let height = ((size.y - 24.) / data.lanes as f32).clamp(data.minimum.y, 150.);
        let extent = vec2(step * columns as f32, height * data.lanes as f32);
        let (rect, response) =
            ui.allocate_exact_size((extent + vec2(32., 24.)).max(size), Sense::click_and_drag());
        let area = Rect::from_center_size(rect.center(), extent);
        (
            Self {
                area,
                columns,
                lanes: data.lanes,
                step,
                height,
                low_left: data.low_left,
                low_first: data.low_first,
            },
            response,
        )
    }

    fn row(&self, index: usize) -> usize {
        if self.low_first {
            index
        } else {
            self.lanes - 1 - index
        }
    }

    pub fn x(&self, boundary: usize) -> f32 {
        if self.low_left {
            self.area.left() + boundary as f32 * self.step
        } else {
            self.area.right() - boundary as f32 * self.step
        }
    }

    pub fn band(&self, lane: usize) -> Rect {
        let y = self.area.top() + (self.row(lane) as f32 + 0.5) * self.height;
        Rect::from_x_y_ranges(
            self.area.x_range(),
            y - self.height * 0.27..=y + self.height * 0.27,
        )
    }

    fn logical(&self, pos: Pos2) -> (usize, f32) {
        let row = (((pos.y - self.area.top()) / self.height) as usize).min(self.lanes - 1);
        let dx = if self.low_left {
            pos.x - self.area.left()
        } else {
            self.area.right() - pos.x
        };
        (
            self.row(row),
            (dx / self.step).clamp(0., self.columns as f32),
        )
    }

    pub fn closest(&self, pos: Pos2) -> usize {
        let (lane, fraction) = self.logical(pos);
        lane * self.columns + fraction.round() as usize
    }

    pub fn at(&self, pos: Pos2) -> Option<usize> {
        let (lane, x) = self.logical(pos);
        self.band(lane)
            .contains(pos)
            .then(|| lane * self.columns + (x as usize).min(self.columns - 1))
    }

    pub fn hit<T>(
        &self,
        fields: &[T],
        bits: impl Fn(&T) -> &Range<usize>,
        pos: Pos2,
        select_only: bool,
    ) -> Option<Hit> {
        let bit = self.at(pos)?;
        let index = fields.partition_point(|field| bits(field).end <= bit);
        let field = bits(fields.get(index)?);
        let (_, x) = self.logical(pos);
        let boundary = self.closest(pos);
        if !select_only && (x - x.round()).abs() * self.step < 6f32.min(self.step * 0.25) {
            if boundary == field.start && index > 0 {
                return Some(Hit::Resize(index - 1));
            }
            if boundary == field.end && index + 1 < fields.len() {
                return Some(Hit::Resize(index));
            }
        }
        Some(Hit::Move(index))
    }

    /// The visible part of an interval in one row.
    pub fn fragment(&self, lane: usize, range: Range<usize>) -> Option<Rect> {
        let first = lane * self.columns;
        let start = range.start.max(first);
        let end = range.end.min(first + self.columns);
        if start >= end {
            return None;
        }
        let band = self.band(lane);
        Some(Rect::from_two_pos(
            pos2(self.x(start - first), band.top()),
            pos2(self.x(end - first), band.bottom()),
        ))
    }

    /// A divider at a row wrap is reachable from either adjoining edge.
    pub fn handles(&self, bit: usize) -> impl Iterator<Item = (f32, Rect)> + '_ {
        let first = bit.saturating_sub(1) / self.columns;
        let last = (bit / self.columns).min(self.lanes - 1);
        (first..=last).map(move |lane| (self.x(bit - lane * self.columns), self.band(lane)))
    }

    pub fn grip(&self, paint: &Painter, bit: usize, color: egui::Color32) {
        for (x, band) in self.handles(bit) {
            paint.vline(x, band.expand(4.).y_range(), Stroke::new(3., color));
            paint.circle_filled(pos2(x, band.center().y), 5., color);
        }
    }
    pub fn ruler(
        &self,
        paint: &Painter,
        c: &WorkbenchColors,
        band: Rect,
        first: usize,
        offset: Option<i64>,
    ) {
        paint.rect_filled(band, 2., c.raised);
        paint.rect_stroke(band, 2., Stroke::new(1., c.border), StrokeKind::Inside);
        let stride = (34. / self.step).max(1.).log2().ceil().exp2() as usize;
        for bit in 0..self.columns {
            let x = self.x(bit);
            let center = (x + self.x(bit + 1)) * 0.5;
            if !paint.clip_rect().expand(18.).x_range().contains(center) {
                continue;
            }
            if let Some(offset) = offset
                && (first + bit).is_multiple_of(stride)
            {
                paint.text(
                    pos2(center, band.top() - 14.),
                    Align2::CENTER_CENTER,
                    (offset + (first + bit) as i64).to_string(),
                    FontId::monospace(12.),
                    c.text_secondary,
                );
            }
            if self.step >= 4. {
                let length = if bit.is_multiple_of(8) { 6. } else { 3. };
                let stroke = Stroke::new(1., c.text_secondary.gamma_multiply(0.6));
                paint.vline(x, band.top() - length..=band.top(), stroke);
                paint.vline(x, band.bottom()..=band.bottom() + length, stroke);
            }
        }
    }
}
