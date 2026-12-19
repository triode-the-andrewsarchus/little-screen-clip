//! A complete archive is self-contained. External photographs are added
//! explicitly in this session. No path in a layout or file is followed.
use super::super::data::media::{Exchange, Media};
use super::*;
use clip_optics::archive::{self, Samples};
use std::{path::Path, sync::atomic::AtomicBool};

pub(super) enum Load {
    Stack(Stack, bool),
    One {
        index: usize,
        frame: Arc<Frame>,
        pitch: Option<f64>,
    },
}

#[derive(Clone, Copy)]
pub(super) struct Request {
    pub array: Array,
    pub pitch: f64,
    pub selected: usize,
    pub sheet: bool,
    pub linear: bool,
}

impl Request {
    pub fn map_view(self, map: &Map, cancel: &AtomicBool) -> Result<Load, String> {
        let view = Frame::stokes(map.size, map.origin, map.simulation, cancel, |k| {
            let p = map.pixels[k];
            [p.i, p.q, p.u, p.v]
        })?;
        Ok(Load::One {
            index: self.selected,
            frame: Arc::new(view),
            pitch: map.pitch_mm,
        })
    }

    pub fn load(self, path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Load, String> {
        match path
            .extension()
            .and_then(|x| x.to_str())
            .and_then(Media::for_extension)
        {
            Some(Media::LightField) => Stack::decode(bytes, cancel).map(|s| Load::Stack(s, false)),
            Some(Media::Stokes) => self.map_view(&Map::decode(bytes)?, cancel),
            Some(_) => Err("Choose a registered photograph, Stokes map or light field.".into()),
            None => self.photograph(path, bytes, cancel),
        }
    }

    fn photograph(self, path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Load, String> {
        self.array.validate()?;
        let image = capture::Native::decode(&path.to_string_lossy(), bytes)?;
        let (w, h) = image.dimensions();
        let [cols, rows] = if self.sheet {
            self.array.count.map(|n| n as u32)
        } else {
            [1, 1]
        };
        if !w.is_multiple_of(cols) || !h.is_multiple_of(rows) {
            return Err("The contact sheet must divide exactly into the chosen rows and columns without borders.".into());
        }
        budget(
            [w / cols, h / rows],
            Samples::RadianceRgb32,
            self.array.views(),
        )?;
        let (width, height) = (w / cols, h / rows);
        let mut views = Vec::new();
        for y in 0..rows {
            for x in 0..cols {
                let view = Frame::rgb([width, height], cancel, |k| {
                    let u = x * width + k as u32 % width;
                    let v = y * height + k as u32 / width;
                    image.pixel(u, v, self.linear)
                })?;
                views.push(Arc::new(view));
            }
        }
        if self.sheet {
            Ok(Load::Stack(
                Stack::new(self.array, self.pitch, views)?,
                false,
            ))
        } else {
            Ok(Load::One {
                index: self.selected,
                frame: views.remove(0),
                pitch: None,
            })
        }
    }
}

fn budget([w, h]: [u32; 2], samples: Samples, n: usize) -> Result<(), String> {
    let capacity = (lightfield::MAX_BYTES - archive::MAX_PREFIX) / (samples.stride() * n);
    if u64::from(w) * u64::from(h) > capacity as u64 {
        return Err(format!(
            "These {n} views would exceed 768 MiB. Reduce their resolution or the array size."
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Demo {
    #[default]
    None,
    Calibrated,
    Edited,
}

/// Edits replace Arc handles. Any active camera keeps its exact original
/// stack, even when the next array is only partly filled.
#[derive(Clone)]
pub(super) struct Views {
    pub array: Array,
    pub pitch: f64,
    pub slots: Vec<Option<Arc<Frame>>>,
    pub complete: Result<Arc<Stack>, String>,
    pub demo: Demo,
    pub revision: u64,
}
impl Default for Views {
    fn default() -> Self {
        let array = Array::default();
        Self {
            array,
            pitch: 0.075,
            slots: vec![None; array.views()],
            complete: Err("Add a registered view at each position.".into()),
            demo: Demo::None,
            revision: 0,
        }
    }
}
impl Views {
    pub fn refresh(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.complete = self.build().map(Arc::new);
    }
    fn build(&self) -> Result<Stack, String> {
        self.array.validate()?;
        let frames = self.slots.iter().flatten().cloned().collect::<Vec<_>>();
        if frames.len() != self.array.views() {
            return Err(format!(
                "{} of {} views loaded. Add all views to refocus.",
                frames.len(),
                self.array.views()
            ));
        }
        Stack::new(self.array, self.pitch, frames)
    }

    pub fn install(&mut self, load: Load) -> Result<usize, String> {
        let index = match load {
            Load::Stack(stack, demo) => {
                self.array = stack.array();
                self.pitch = stack.pitch_mm();
                self.slots = stack.frames().iter().cloned().map(Some).collect();
                self.demo = if demo { Demo::Calibrated } else { Demo::None };
                let [w, h] = self.array.count;
                if demo { 0 } else { w * (h / 2) + w / 2 }
            }
            Load::One {
                index,
                frame,
                pitch,
            } => {
                self.insert(index, frame, pitch)?;
                self.slots.iter().position(Option::is_none).unwrap_or(index)
            }
        };
        self.refresh();
        Ok(index)
    }

    fn insert(&mut self, index: usize, view: Arc<Frame>, pitch: Option<f64>) -> Result<(), String> {
        self.array.validate()?;
        budget(view.size(), view.samples(), self.array.views())?;
        if index >= self.slots.len() {
            return Err("Choose a view in the current array.".into());
        }
        if self.demo != Demo::None {
            self.slots.fill(None);
        }
        let reference = self
            .slots
            .iter()
            .enumerate()
            .find_map(|(k, v)| if k == index { None } else { v.as_ref() });
        if let Some(first) = reference {
            if !view.compatible(first) {
                return Err(
                    "Match the other views’ dimensions, polarization origin and wavelengths."
                        .into(),
                );
            }
            if pitch.is_some_and(|v| (v - self.pitch).abs() > self.pitch * 1e-6) {
                return Err("This view has a different calibrated pixel pitch.".into());
            }
        } else if let Some(v) = pitch {
            self.pitch = v;
        }
        self.slots[index] = Some(view);
        self.demo = Demo::None;
        Ok(())
    }

    pub fn exchange(&self, ui: &mut Ui, save: &mut ToolExport) {
        let Ok(stack) = &self.complete else {
            return;
        };
        let source = stack.clone();
        let bytes = stack
            .header()
            .frame_bytes()
            .unwrap_or(lightfield::MAX_BYTES)
            * self.array.views()
            + archive::MAX_PREFIX;
        Media::LightField.offer(ui, save, "views.lsclight", bytes, move || source.encode());
    }
}

impl Lab {
    pub fn drop_file(&mut self, path: std::path::PathBuf) {
        self.opened = true;
        let request = self.request();
        self.loader.start(
            Some(path),
            "Open light field or view",
            lightfield::MAX_BYTES,
            move |p, b, c| request.load(p, b, c),
        );
    }

    pub fn open_demo(&mut self) {
        self.loader
            .generate(|cancel| lightfield::target(cancel).map(|s| Load::Stack(s, true)));
    }

    pub(super) fn request(&self) -> Request {
        Request {
            array: self.views.array,
            pitch: self.views.pitch,
            selected: self.selected,
            sheet: self.sheet,
            linear: self.linear,
        }
    }

    pub(super) fn imports(&mut self, ui: &mut Ui, map: Option<&Arc<Map>>) {
        let request = self.request();
        ui.horizontal_wrapped(|ui| {
            self.loader
                .button(ui, "Open file…", lightfield::MAX_BYTES, move |p, b, c| {
                    request.load(p, b, c)
                });
            self.loader.paste(ui, Media::LightField, |b| {
                Stack::decode(b, &false.into()).map(|s| Load::Stack(s, false))
            });
        });
        if let Some(map) = map
            && ui
                .add_enabled(
                    !self.loader.busy(),
                    egui::Button::new("Add active Stokes plane"),
                )
                .on_hover_text("Use the current photographic source, before the viewing analyzer.")
                .clicked()
        {
            let map = map.clone();
            self.loader
                .generate(move |cancel| request.map_view(&map, cancel));
        }
    }
}
