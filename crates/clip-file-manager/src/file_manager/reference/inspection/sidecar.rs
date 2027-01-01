use super::{Color32, Rect, Report, Ui, WorkbenchColors, pos2, vec2};
use clip_file_formats::inspection::sidecar::Photo;
use egui::{Label, TextureHandle, Vec2};

#[derive(Default)]
pub(super) struct State {
    compare: bool,
    hide_crop: bool,
    query: String,
    matches: Vec<usize>,
}

impl State {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        image: Option<&TextureHandle>,
        doc: &Report,
        photo: &Photo,
        c: WorkbenchColors,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(&doc.title);
            ui.label(&photo.original);
            if doc.limited {
                ui.colored_label(c.warning, "Partial settings");
            }
            if image.is_some() && photo.crop.is_some() {
                let mut show = !self.hide_crop;
                ui.checkbox(&mut show, "Show saved crop");
                self.hide_crop = !show;
            }
        });
        ui.horizontal_wrapped(|ui| {
            if photo.columns.len() > 1 {
                ui.selectable_value(&mut self.compare, false, "All fields");
                ui.selectable_value(&mut self.compare, true, "Compare");
            } else {
                self.compare = false
            }
            if self.compare {
                ui.weak("Values as recorded by each program. Scales and units can differ.");
            } else {
                let search = egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Search fields and values")
                    .desired_width(210.);
                if ui.add(search).changed() {
                    let term = self.query.to_lowercase();
                    self.matches = doc
                        .rows
                        .iter()
                        .enumerate()
                        .filter_map(|(i, row)| {
                            [&row.name, &row.value, &row.detail]
                                .iter()
                                .any(|s| s.to_lowercase().contains(&term))
                                .then_some(i)
                        })
                        .collect();
                }
                ui.weak(super::counted(self.count(doc) as u64, "field"));
            }
        });
        ui.separator();
        if self.compare {
            comparison(ui, photo, c);
            return;
        }
        if let Some(tex) = image {
            let size = ui.available_size();
            let wide = size.x >= 720.;
            let art = if wide {
                vec2(size.x * 0.45, size.y)
            } else {
                vec2(size.x, size.y * 0.4)
            };
            let (area, _) = ui.allocate_exact_size(art, egui::Sense::hover());
            preview(ui, area, tex, photo.crop.filter(|_| !self.hide_crop));
            if wide {
                let table = Rect::from_min_max(
                    area.right_top() + vec2(12., 0.),
                    pos2(area.left() + size.x, area.bottom()),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(table), |ui| {
                    self.fields(ui, doc, c)
                });
                return;
            }
        }
        self.fields(ui, doc, c)
    }

    fn count(&self, doc: &Report) -> usize {
        if self.query.is_empty() {
            doc.rows.len()
        } else {
            self.matches.len()
        }
    }

    fn fields(&self, ui: &mut Ui, doc: &Report, c: WorkbenchColors) {
        let height = ui.text_style_height(&egui::TextStyle::Body) + 8.;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, height, self.count(doc), |ui, rows| {
                for index in rows {
                    let i = if self.query.is_empty() {
                        index
                    } else {
                        self.matches[index]
                    };
                    let Some(row) = doc.rows.get(i) else { continue };
                    let (line, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), height),
                        egui::Sense::hover(),
                    );
                    if index % 2 == 1 {
                        ui.painter()
                            .rect_filled(line, 2., ui.visuals().faint_bg_color);
                    }
                    let split = line.left() + (line.width() * 0.4).min(186.);
                    let cell = |left, right| {
                        egui::UiBuilder::new()
                            .max_rect(Rect::from_min_max(
                                pos2(left, line.top()),
                                pos2(right, line.bottom()),
                            ))
                            .layout(egui::Layout::left_to_right(egui::Align::Center))
                    };
                    ui.scope_builder(cell(line.left() + 4., split), |ui| {
                        ui.add(
                            Label::new(egui::RichText::new(&row.name).color(c.text_secondary))
                                .truncate(),
                        )
                        .on_hover_text(&row.detail);
                    });
                    ui.scope_builder(cell(split + 8., line.right()), |ui| {
                        ui.add(Label::new(&row.value).truncate().selectable(true));
                    });
                }
            });
    }
}

fn comparison(ui: &mut Ui, photo: &Photo, c: WorkbenchColors) {
    egui::ScrollArea::both().show(ui, |ui| {
        egui::Grid::new("recorded-photo-values")
            .striped(true)
            .max_col_width(225.)
            .min_col_width(120.)
            .show(ui, |ui| {
                ui.strong("Property");
                for column in &photo.columns {
                    ui.strong(column);
                }
                ui.end_row();
                for (name, values) in &photo.comparison {
                    ui.label(name);
                    for column in 0..photo.columns.len() {
                        match values.get(column).filter(|s| !s.is_empty()) {
                            Some(value) => {
                                ui.add(Label::new(value).selectable(true));
                            }
                            None => {
                                ui.colored_label(c.text_secondary, "—");
                            }
                        }
                    }
                    ui.end_row();
                }
            });
    });
}

fn preview(ui: &Ui, area: Rect, texture: &TextureHandle, crop: Option<[f32; 4]>) {
    let size = texture.resolution_vec2();
    let image = Rect::from_center_size(area.center(), size * (area.size() / size).min_elem());
    let painter = ui.painter_at(area);
    painter.image(
        texture.id(),
        image,
        Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(1.)),
        Color32::WHITE,
    );
    let Some([x, y, right, bottom]) = crop else {
        return;
    };
    let r = Rect::from_min_max(
        image.lerp_inside(vec2(x, y)),
        image.lerp_inside(vec2(right, bottom)),
    );
    for mask in [
        Rect::from_min_max(image.min, pos2(image.right(), r.top())),
        Rect::from_min_max(pos2(image.left(), r.bottom()), image.max),
        Rect::from_min_max(pos2(image.left(), r.top()), r.left_bottom()),
        Rect::from_min_max(r.right_top(), pos2(image.right(), r.bottom())),
    ] {
        painter.rect_filled(mask, 0., Color32::from_black_alpha(145));
    }
    painter.rect_stroke(r, 0., (1.5, Color32::WHITE), egui::StrokeKind::Inside);
}

#[test]
fn a_photo_and_its_field_comparison_fit_narrow_and_wide_readers() {
    let mut doc = super::fixture("harbor.xmp");
    let super::Visual::Photo(photo) = &mut doc.visual else {
        panic!()
    };
    photo.columns.push("EXIF".into());
    let super::Visual::Photo(photo) = &doc.visual else {
        panic!()
    };
    let ctx = egui::Context::default();
    let texture = ctx.load_texture(
        "sidecar photo",
        egui::ColorImage::filled([120, 80], Color32::GRAY),
        Default::default(),
    );
    let mut state = State::default();
    let colors = WorkbenchColors::from_palette(&Default::default());
    for width in [340., 900.] {
        for compare in [true, false] {
            state.compare = compare;
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 480.))),
                    ..Default::default()
                },
                |ui| {
                    state.show(ui, Some(&texture), &doc, photo, colors);
                },
            )
            .drop_without_applying_deltas();
            assert_eq!(state.compare, compare);
        }
    }
}

#[test]
fn standalone_sidecar_rows_are_aligned_with_readable_column_widths() {
    let doc = super::fixture("harbor.xmp");
    let ctx = egui::Context::default();
    let state = State::default();
    let colors = WorkbenchColors::from_palette(&Default::default());
    let out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1100., 500.))),
            ..Default::default()
        },
        |ui| state.fields(ui, &doc, colors),
    );
    let find = |name: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == name => Some(t.pos),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    let first = find("Rating");
    let second = find("Exposure2012");
    let value = find("Blue");
    assert_eq!(first.x, second.x);
    assert!(first.x < 20. && value.x - first.x <= 210. && value.x > first.x + 100.);
    assert!(first.y < value.y && value.y < second.y);
    out.drop_without_applying_deltas();
}
