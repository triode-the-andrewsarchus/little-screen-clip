use egui::{Color32, ColorImage, Pos2, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Pixel(pub usize, pub usize);

impl Pixel {
    pub fn at(pos: Pos2, rect: Rect, [w, h]: [usize; 2]) -> Self {
        let t = pos - rect.min;
        Self(
            ((t.x as f64 * w as f64 / rect.width() as f64) as usize).min(w - 1),
            ((t.y as f64 * h as f64 / rect.height() as f64) as usize).min(h - 1),
        )
    }
    pub fn color(self, image: &ColorImage) -> Color32 {
        image.pixels[self.1 * image.size[0] + self.0]
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Region(pub Pixel, pub Pixel);
impl Region {
    pub fn bounds(self) -> (Pixel, Pixel) {
        let Self(Pixel(x, y), Pixel(u, v)) = self;
        (Pixel(x.min(u), y.min(v)), Pixel(x.max(u), y.max(v)))
    }
    pub fn size(self) -> [usize; 2] {
        let (Pixel(x, y), Pixel(u, v)) = self.bounds();
        [u - x + 1, v - y + 1]
    }
    pub fn distance(self) -> f64 {
        let [w, h] = self.size();
        ((w - 1) as f64).hypot((h - 1) as f64)
    }
    pub fn angle(self) -> Option<f64> {
        let Self(Pixel(x, y), Pixel(u, v)) = self;
        (self.0 != self.1).then(|| {
            (y as f64 - v as f64)
                .atan2(u as f64 - x as f64)
                .to_degrees()
        })
    }
    pub fn describe(self) -> String {
        let [w, h] = self.size();
        format!("{w} × {h} px")
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Sample {
    pub average: Color32,
    pub common: Color32,
    pub frequency: u32,
    pub count: u32,
}

pub(super) fn hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

impl Sample {
    pub fn calculate(image: &ColorImage, region: Region) -> Self {
        let (Pixel(left, top), Pixel(right, bottom)) = region.bounds();
        let [w, h] = region.size();
        let count = (w * h) as u32;
        let mut sums = [0_u64; 3];
        // A dense table caps memory at 64 MiB even on high-entropy 8K displays.
        let mut dense = if count >= 262144 {
            vec![0u32; 1 << 24]
        } else {
            Vec::new()
        };
        let mut sparse = std::collections::HashMap::new();
        let mut frequency = 0;
        let mut common = Color32::BLACK;
        for y in top..=bottom {
            let start = y * image.size[0];
            for &color in &image.pixels[start + left..=start + right] {
                let [r, g, b, _] = color.to_array();
                for (sum, c) in sums.iter_mut().zip([r, g, b]) {
                    *sum += u64::from(c);
                }
                let key = u32::from_be_bytes([0, r, g, b]);
                let hits = if dense.is_empty() {
                    sparse.entry(key).or_insert(0u32)
                } else {
                    &mut dense[key as usize]
                };
                *hits += 1;
                if *hits > frequency {
                    frequency = *hits;
                    common = color;
                }
            }
        }
        let n = u64::from(count);
        let [r, g, b] = sums.map(|x| ((x + n / 2) / n) as u8);
        Self {
            average: Color32::from_rgb(r, g, b),
            common,
            frequency,
            count,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_scaled_edges_and_measures_inclusive_pixels() {
        let rect = Rect::from_min_size(egui::pos2(10., 20.), egui::vec2(100., 50.));
        assert_eq!(Pixel::at(rect.center(), rect, [200, 100]), Pixel(100, 50));
        assert_eq!(Pixel::at(rect.max, rect, [200, 100]), Pixel(199, 99));
        let r = Region(Pixel(9, 2), Pixel(6, 6));
        assert_eq!(r.size(), [4, 5]);
        assert_eq!(r.distance(), 5.);
    }
    #[test]
    fn angle_counts_upwards_and_distinguishes_single_pixels() {
        let a = Pixel(5, 5);
        assert_eq!(Region(a, a).angle(), None);
        assert_eq!(Region(a, Pixel(8, 2)).angle(), Some(45.));
        assert_eq!(Region(a, Pixel(5, 8)).angle(), Some(-90.));
    }
    #[test]
    fn full_screen_histogram_agrees_with_small_region() {
        let mut image = ColorImage::filled([512, 512], Color32::GREEN);
        image.pixels[0] = Color32::RED;
        let sample = Sample::calculate(&image, Region(Pixel(511, 511), Pixel(0, 0)));
        assert_eq!(
            (sample.average, sample.common, sample.frequency),
            (Color32::GREEN, Color32::GREEN, 262143)
        );
    }
    #[test]
    fn reversed_region_uses_only_selected_columns_and_rounds_channels() {
        let (a, b, c) = (Color32::RED, Color32::BLUE, Color32::WHITE);
        let image = ColorImage::new([3, 2], vec![c, a, b, c, a, a]);
        let sample = Sample::calculate(&image, Region(Pixel(2, 1), Pixel(1, 0)));
        assert_eq!(sample.common, a);
        assert_eq!((sample.frequency, sample.count), (3, 4));
        assert_eq!(hex(sample.average), "#BF0040");
        let one = Sample::calculate(&image, Region(Pixel(2, 0), Pixel(2, 0)));
        assert_eq!((one.average, one.common), (b, b));
    }
}
