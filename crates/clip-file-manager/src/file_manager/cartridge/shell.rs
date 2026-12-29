//! Normalized front views. The same case and label slot serve the tiny file
//! icon, the row strip and the larger inspection view.
use clip_file_formats::cartridge::Platform;
use egui::{
    Align2, Color32 as Color, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
    TextureHandle, pos2, vec2,
};

pub(super) fn paint(p: &Painter, area: Rect, system: Platform, art: Option<&TextureHandle>) {
    if area.width() < 3. || area.height() < 3. {
        return;
    }
    let ratio = match system {
        Platform::Nes => 0.9,
        Platform::Snes => 1.46,
        Platform::N64 => 1.58,
        Platform::Gba => 1.68,
        Platform::Ds => 0.94,
        Platform::Gb | Platform::Gbc => 0.88,
        Platform::Genesis => 1.6,
        Platform::MasterSystem => 1.5,
        Platform::GameGear => 1.05,
    };
    let height = (area.width() / ratio).min(area.height());
    let c = Case {
        p,
        bounds: Rect::from_center_size(area.center(), vec2(height * ratio, height)),
    };
    match system {
        Platform::Nes => c.nes(art),
        Platform::N64 => c.n64(art),
        Platform::Snes => c.snes(art),
        Platform::Gb | Platform::Gbc | Platform::Gba => c.game_boy(system, art),
        Platform::Ds => c.ds(art),
        _ => c.sega(system, art),
    }
}

struct Case<'a> {
    p: &'a Painter,
    bounds: Rect,
}
const DARK: Color = Color::from_rgb(34, 37, 47);
const BLACK: Color = Color::from_black_alpha(155);
const GLOW: Color = Color::from_rgba_unmultiplied_const(255, 255, 255, 85);

impl Case<'_> {
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        self.bounds.min + self.bounds.size() * vec2(x / 100., y / 100.)
    }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_max(self.pt(x, y), self.pt(x + w, y + h))
    }
    fn line(&self, x: f32, y: f32, w: f32, color: Color) {
        self.p.line_segment(
            [self.pt(x, y), self.pt(x + w, y)],
            Stroke::new((self.bounds.height() / 88.).max(0.6), color),
        );
    }
    fn panel(&self, b: Rect, color: Color, round: f32) {
        let radius = round * self.bounds.height() / 100.;
        self.p.rect_filled(b, radius, color);
        self.p.rect_stroke(
            b,
            radius,
            Stroke::new((self.bounds.height() / 95.).max(0.6), BLACK),
            StrokeKind::Inside,
        );
    }
    fn silhouette(&self, points: &[(f32, f32)], color: Color) {
        self.p.add(Shape::convex_polygon(
            points.iter().map(|&(x, y)| self.pt(x, y)).collect(),
            color,
            Stroke::new(0.9_f32, BLACK),
        ));
    }
    fn grip(&self, x: f32, y: f32, w: f32, n: u8) {
        if self.bounds.height() < 26. {
            return;
        }
        for i in 0..n {
            let y = y + 4. * f32::from(i);
            self.line(x, y, w, BLACK);
            self.line(x, y + 1.5, w, GLOW);
        }
    }
    fn arrow(&self, y: f32) {
        self.silhouette(&[(45., y), (55., y), (50., y + 6.)], BLACK);
    }
    fn screws(&self, x: f32, y: f32) {
        if self.bounds.height() < 32. {
            return;
        }
        for x in [x, 100. - x] {
            let r = self.bounds.height() * 0.028;
            self.p.circle_filled(self.pt(x, y + 0.9), r, GLOW);
            self.p.circle_filled(self.pt(x, y), r, BLACK);
            self.p.circle_filled(self.pt(x, y), r * 0.4, DARK);
        }
    }
    fn brand(&self, word: &str, y: f32) {
        let size = self.bounds.height() * 0.07;
        if size >= 6.5 {
            self.p.text(
                self.pt(50., y),
                Align2::CENTER_CENTER,
                word,
                FontId::proportional(size),
                GLOW,
            );
        }
    }
    fn label(&self, area: Rect, art: Option<&TextureHandle>, sky: Color) {
        let painter = self.p.with_clip_rect(area.intersect(self.p.clip_rect()));
        if let Some(texture) = art {
            let image = texture.resolution_vec2();
            let scale = (area.width() / image.x).min(area.height() / image.y);
            let fit = Rect::from_center_size(area.center(), image * scale);
            painter.rect_filled(area, 0., DARK);
            painter.image(
                texture.id(),
                fit,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color::WHITE,
            );
        } else {
            // A generic two-ink landscape, independent of any game's artwork.
            painter.rect_filled(area, 0., sky);
            let point = |x, y| area.min + area.size() * vec2(x, y);
            painter.circle_filled(
                point(0.64, 0.38),
                area.width().min(area.height()) * 0.225,
                Color::from_rgb(255, 221, 142),
            );
            for (x, y, w, color) in [
                (0.45, 0.45, 0.64, Color::from_rgb(58, 71, 111)),
                (0.78, 0.55, 0.58, DARK),
                (0.12, 0.62, 0.58, DARK),
            ] {
                painter.add(Shape::convex_polygon(
                    vec![point(x - w, 1.), point(x, y), point(x + w, 1.)],
                    color,
                    Stroke::NONE,
                ));
            }
            painter.rect_filled(Rect::from_min_max(point(0., 0.89), area.max), 0., DARK);
        }
        painter.rect_stroke(area, 0., Stroke::new(0.75_f32, BLACK), StrokeKind::Inside);
    }
    fn nes(&self, art: Option<&TextureHandle>) {
        let body = Color::from_rgb(159, 160, 168);
        self.panel(self.bounds, body, 2.);
        self.line(3., 2., 94., GLOW);
        self.panel(self.rect(9., 0., 17., 99.), Color::from_gray(124), 0.);
        self.grip(10., 3., 15., 11);
        self.label(
            self.rect(31., 1., 63., 68.),
            art,
            Color::from_rgb(221, 75, 65),
        );
        self.panel(self.rect(27., 80., 49., 20.), Color::from_gray(128), 2.);
        self.arrow(86.);
        self.screws(5., 74.);
    }
    fn snes(&self, art: Option<&TextureHandle>) {
        let body = Color::from_rgb(182, 182, 194);
        self.panel(self.rect(3., 5., 94., 95.), body, 3.);
        self.panel(self.rect(0., 0., 100., 69.), body, 5.);
        for x in [2., 83.] {
            self.grip(x, 12., 15., 12);
        }
        self.label(
            self.rect(20., 1., 60., 59.),
            art,
            Color::from_rgb(122, 107, 193),
        );
        self.panel(self.rect(23., 73., 54., 25.), Color::from_gray(143), 2.);
        self.screws(10., 84.);
        self.arrow(80.);
    }
    fn n64(&self, art: Option<&TextureHandle>) {
        let body = Color::from_rgb(139, 144, 151);
        self.panel(self.rect(6., 28., 88., 72.), body, 2.);
        self.silhouette(
            &[
                (0., 24.),
                (10., 14.),
                (25., 6.),
                (40., 2.),
                (50., 1.),
                (60., 2.),
                (75., 6.),
                (90., 14.),
                (100., 24.),
                (100., 88.),
                (0., 88.),
            ],
            body,
        );
        self.panel(self.rect(16., 14., 68., 71.), Color::from_gray(108), 7.);
        self.label(
            self.rect(19., 18., 62., 63.),
            art,
            Color::from_rgb(34, 149, 157),
        );
        self.screws(8., 77.);
        self.grip(4., 32., 8., 6);
        self.grip(88., 32., 8., 6);
        self.arrow(90.);
    }
    fn game_boy(&self, platform: Platform, art: Option<&TextureHandle>) {
        let (body, word, sky) = match platform {
            Platform::Gb => (
                Color::from_rgb(162, 166, 167),
                "GAME BOY",
                Color::from_rgb(132, 164, 74),
            ),
            Platform::Gbc => (
                Color::from_rgb(39, 80, 88),
                "GAME BOY COLOR",
                Color::from_rgb(210, 74, 132),
            ),
            _ => (
                Color::from_rgb(54, 53, 73),
                "GAME BOY ADVANCE",
                Color::from_rgb(71, 114, 206),
            ),
        };
        if platform == Platform::Gba {
            self.panel(self.rect(5., 5., 90., 95.), body, 3.);
            self.panel(self.rect(0., 0., 100., 24.), body, 4.);
        } else {
            self.panel(self.bounds, body, 4.);
            self.grip(2., 5., 96., 5);
        }
        self.panel(self.rect(13., 4., 74., 16.), BLACK, 8.);
        self.brand(word, 12.);
        self.label(self.rect(11., 24., 78., 60.), art, sky);
        self.arrow(89.);
    }
    fn ds(&self, art: Option<&TextureHandle>) {
        self.silhouette(
            &[(0., 0.), (81., 0.), (100., 18.), (100., 99.), (0., 99.)],
            DARK,
        );
        self.panel(self.rect(6., 18., 88., 72.), Color::from_gray(230), 2.);
        self.label(
            self.rect(16., 24., 73., 58.),
            art,
            Color::from_rgb(58, 143, 218),
        );
        self.p.rect_filled(
            self.rect(10., 23., 3., 61.),
            0.,
            Color::from_rgb(195, 62, 70),
        );
        self.brand("DS", 9.);
        self.arrow(91.);
    }
    fn sega(&self, system: Platform, art: Option<&TextureHandle>) {
        if system == Platform::Genesis {
            self.panel(self.rect(4., 4., 92., 96.), DARK, 5.);
            self.panel(self.rect(0., 0., 100., 60.), DARK, 13.);
            self.grip(4., 14., 92., 9);
            self.label(
                self.rect(14., 2., 72., 70.),
                art,
                Color::from_rgb(51, 144, 188),
            );
            self.screws(10., 82.);
        } else {
            self.panel(self.bounds, DARK, 4.);
            self.grip(3., 6., 94., 4);
            self.label(
                self.rect(7., 23., 86., 55.),
                art,
                Color::from_rgb(196, 61, 73),
            );
        }
        self.arrow(86.);
    }
}
