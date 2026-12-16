use super::*;
pub(super) const BLUE: Color32 = Color32::from_rgb(37, 174, 216);
const GOLD: Color32 = Color32::from_rgb(230, 147, 46);
pub(super) fn chart(id: impl std::hash::Hash + std::fmt::Debug) -> Plot<'static> {
    Plot::new(id)
        .grid_spacing(38.0..=105.0)
        .grid_color(Color32::from_gray(128).gamma_multiply(0.52))
}
pub(super) fn labels(rows: Vec<usize>) -> impl Fn(&egui_plot::HoverPosition) -> Option<String> {
    move |pos| {
        let egui_plot::HoverPosition::NearDataPoint {
            plot_name,
            position,
            index,
        } = pos
        else {
            return None;
        };
        let title = if matches!(*plot_name, "Samples" | "Series" | "Values") {
            format!("Row {}", rows.get(*index)?)
        } else {
            plot_name.to_string()
        };
        Some(format!(
            "{title}\nx = {}\ny = {}",
            number(position.x),
            number(position.y)
        ))
    }
}
pub(super) fn series(
    ui: &mut Ui,
    plot: Plot<'_>,
    points: Vec<[f64; 2]>,
    mut ids: Vec<usize>,
    mode: usize,
    spacing: f64,
) {
    let plot = if mode < 2 {
        plot.label_formatter(labels(std::mem::take(&mut ids)))
    } else {
        plot
    };
    let blue = view::trace_color(ui, BLUE);
    plot.show(ui, |p| match mode {
        0 => p.points(Points::new("Samples", points).radius(5.5).color(blue)),
        1 => {
            if points.len() < 500 {
                p.points(
                    Points::new("Samples", points.clone())
                        .radius(3.5)
                        .color(blue),
                );
            }
            p.line(Line::new("Series", points).width(2.3).color(blue));
        }
        _ => {
            let w = spacing * 0.8;
            p.bar_chart(
                BarChart::new(
                    "Values",
                    points
                        .into_iter()
                        .zip(ids)
                        .map(|([x, y], row)| {
                            Bar::new(x, y)
                                .width(w)
                                .name(format!("Row {row} · x = {}", number(x)))
                        })
                        .collect(),
                )
                .color(blue),
            );
        }
    });
}
pub(super) fn statistics(
    ui: &mut Ui,
    names: &[String],
    sample: &Sample,
    selected: &mut usize,
    generation: u64,
) {
    let h = (ui.available_height() * 0.5).max(120.);
    let gap = (ui.available_width() / 44.).clamp(10., 55.);
    ScrollArea::both().max_height(h).show(ui, |ui| {
        egui::Grid::new("summary")
            .striped(true)
            .spacing([gap, 5.])
            .show(ui, |ui| {
                for title in [
                    "Field",
                    "Numeric",
                    "Missing",
                    "Min",
                    "Q1",
                    "Median",
                    "Q3",
                    "Max",
                    "Mean",
                    "Sample SD",
                ] {
                    ui.strong(title);
                }
                ui.end_row();
                for (i, name) in names.iter().enumerate() {
                    let col = &sample.columns[i];
                    let (numeric, missing, s) = (col.sorted.len(), col.missing, col.stats);
                    ui.selectable_value(selected, i, name);
                    ui.monospace(numeric.to_string());
                    ui.monospace(missing.to_string());
                    for v in s.unwrap_or([f64::NAN; 7]) {
                        ui.monospace(number(v));
                    }
                    ui.end_row();
                }
            });
    });
    ui.separator();
    let name = &names[*selected];
    let col = &sample.columns[*selected];
    if col.stats.is_some() {
        let (pts, ids) = col
            .values
            .iter()
            .enumerate()
            .filter_map(|(i, r)| Some(([(i + 1) as f64, (*r)?], i + 1)))
            .unzip();
        let plot = chart(("overview", generation, *selected))
            .height(ui.available_height().max(150.))
            .x_axis_label("Filtered row")
            .y_axis_label(name);
        series(ui, plot, pts, ids, 0, 1.);
    } else {
        let counts = &col.categories;
        ui.strong(format!("{name}  ·  {} distinct values", counts.len()));
        ScrollArea::vertical().show_rows(ui, 28., counts.len(), |ui, range| {
            for (label, n) in &counts[range] {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::ProgressBar::new(*n as f32 / sample.indices.len() as f32)
                            .desired_width(240.)
                            .show_percentage(),
                    );
                    ui.label(format!(
                        "{n}  ·  {}",
                        if label.is_empty() {
                            "(missing)"
                        } else {
                            label.as_str()
                        }
                    ));
                });
            }
        });
    }
}
pub(super) fn regression(
    ui: &mut Ui,
    plot: Plot<'_>,
    points: Vec<[f64; 2]>,
    quadratic: &mut bool,
    predict: &mut f64,
    residuals: &mut bool,
) {
    let (lo, hi) = points
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
            (a.min(p[0]), b.max(p[0]))
        });
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(quadratic, false, "Linear");
        ui.selectable_value(quadratic, true, "Quadratic");
        ui.checkbox(residuals, "Residuals")
            .on_hover_text("Show vertical errors for up to 1,000 evenly spaced rows");
        ui.separator();
        ui.label("Predict at X");
        ui.add(
            egui::DragValue::new(predict)
                .speed(((hi - lo) * 0.005).max(f64::MIN_POSITIVE))
                .custom_formatter(|v, _| number(v)),
        );
    });
    let Some(f) = fit(&points, *quadratic) else {
        ui.label("Need more distinct X values to fit this curve.");
        return;
    };
    let signed = |v: f64| {
        format!(
            "{}{}",
            if v.is_sign_negative() { "-" } else { "+" },
            number(v.abs())
        )
    };
    let equation = if !*quadratic {
        format!("y = {} {}x", number(f.a - f.b * f.mean), signed(f.b))
    } else {
        format!(
            "y = {} {}t {}t²   ·   t = x − ({})",
            number(f.a),
            signed(f.b),
            signed(f.c),
            number(f.mean)
        )
    };
    let y = f.predict(*predict);
    ui.horizontal_wrapped(|ui| {
        ui.monospace(&equation);
        view::copy(ui, "Copy", &equation);
        ui.separator();
        ui.strong(format!(
            "R² {}   ·   predicted Y {}",
            number(f.r2),
            number(y)
        ));
    });
    let curve = (0..=250)
        .map(|i| {
            let x = lo + (hi - lo) * i as f64 / 250.;
            [x, f.predict(x)]
        })
        .collect::<Vec<_>>();
    let blue = view::trace_color(ui, BLUE);
    let gold = view::trace_color(ui, GOLD);
    plot.height(ui.available_height().max(150.)).show(ui, |p| {
        if *residuals {
            for &[x, y] in points.iter().step_by(points.len().div_ceil(1000)) {
                p.line(
                    Line::new("", vec![[x, y], [x, f.predict(x)]])
                        .color(blue.gamma_multiply(0.65))
                        .width(1.3),
                );
            }
        }
        p.points(Points::new("Samples", points).radius(5.5).color(blue));
        p.line(Line::new("Fit", curve).width(2.5).color(gold));
        if (lo..=hi).contains(predict) {
            p.points(
                Points::new("Prediction", vec![[*predict, y]])
                    .radius(6.5)
                    .color(gold),
            );
        }
    });
}
pub(super) fn distribution(
    ui: &mut Ui,
    column: &Column,
    y: usize,
    name: &str,
    bins: &mut usize,
    generation: u64,
) {
    let v = &column.sorted;
    let Some(stats) = column.stats else {
        ui.label("Choose a numeric column");
        return;
    };
    let [min, _, _, _, max, ..] = stats;
    ui.horizontal(|ui| {
        ui.weak("Bins");
        ui.add_enabled(max != min, egui::Slider::new(bins, 2..=100));
        ui.weak(format!("{} numeric values", v.len()));
    });
    let w = if min == max {
        1.
    } else {
        (max - min) / *bins as f64
    };
    if !w.is_finite() || w == 0. {
        ui.label("Range too large or small to bin");
        return;
    }
    // Binary search the sorted sample so a drag only visits the bin edges.
    let mut start = 0;
    let count = if min == max { 1 } else { *bins };
    let counts: Vec<_> = (1..=count)
        .map(|i| {
            let end = if i == count {
                v.len()
            } else {
                v.partition_point(|&x| x < min + i as f64 * w)
            };
            let size = end - start;
            start = end;
            size
        })
        .collect();
    ui.columns(2, |cols| {
        let [l, r] = cols else {
            return;
        };
        let ink = view::trace_color(l, BLUE);
        chart(("hist", y, *bins, generation))
            .height(l.available_height().max(150.))
            .x_axis_label(name)
            .y_axis_label("Count")
            .show(l, |p| {
                p.bar_chart(
                    BarChart::new(
                        "Frequency",
                        counts
                            .iter()
                            .enumerate()
                            .map(|(i, &n)| {
                                Bar::new(
                                    if min == max {
                                        min
                                    } else {
                                        min + (i as f64 + 0.5) * w
                                    },
                                    n as f64,
                                )
                                .width(w)
                            })
                            .collect(),
                    )
                    .color(ink),
                )
            });
        view::panel(r, |ui| {
            box_plot(ui, stats);
            ScrollArea::vertical().show(ui, |ui| {
                for (k, v) in [
                    "Minimum",
                    "Q1",
                    "Median",
                    "Q3",
                    "Maximum",
                    "Mean",
                    "Sample SD",
                ]
                .into_iter()
                .zip(stats)
                {
                    view::field(ui, k, number(v));
                }
            });
        });
    });
}
fn box_plot(ui: &mut Ui, [min, q1, med, q3, max, ..]: [f64; 7]) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 75.), egui::Sense::hover());
    let rect = rect.shrink(10.);
    let at = |value: f64| {
        egui::pos2(
            if min == max {
                rect.center().x
            } else {
                egui::lerp(rect.x_range(), ((value - min) / (max - min)) as f32)
            },
            rect.center().y,
        )
    };
    let p = ui.painter();
    let blue = view::trace_color(ui, BLUE);
    p.line_segment([at(min), at(max)], (1.75, blue));
    for value in [min, max] {
        let a = at(value);
        p.vline(a.x, a.y - 12.0..=a.y + 12., (1.75, blue));
    }
    let v = egui::vec2(0., 20.);
    p.rect_filled(egui::Rect::from_two_pos(at(q1) - v, at(q3) + v), 4., blue);
    p.vline(at(med).x, rect.y_range(), (3., GOLD));
}

/// Keep row and column names attached even for large heatmaps. Only visible cells
/// are painted, using the same global scale as the original heatmap plot.
pub(super) fn heatmap(
    ui: &mut Ui,
    names: &[String],
    cols: &[usize],
    rows: &[&csv::StringRecord],
    sample: &Sample,
) {
    let (min, max) = sample
        .columns
        .iter()
        .filter_map(|c| c.stats)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
            (a.min(v[0]), b.max(v[4]))
        });
    let mut scale = 0.5;
    ui.horizontal_wrapped(|ui| {
        ui.weak("Scale");
        ui.monospace(number(min));
        let (bar, _) = ui.allocate_exact_size(egui::vec2(190., 16.), egui::Sense::hover());
        let width = bar.width() / 60.;
        for i in 0..60 {
            let rect = egui::Rect::from_min_size(
                bar.min + egui::vec2(width * i as f32, 0.),
                egui::vec2(width + 0.5, bar.height()),
            );
            ui.painter()
                .rect_filled(rect, 0., heat_color(i as f32 / 59.));
        }
        ui.monospace(number(max));
        ui.separator();
        ui.weak("—  Missing or non-numeric");
    });
    let width = ((ui.available_width() - 67.) / cols.len() as f32).clamp(113., 480.);
    let height = ui.available_height();
    ScrollArea::horizontal()
        .id_salt("heatmap_columns")
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(2., 2.);
            ui.horizontal(|ui| {
                ui.add_sized([52., 30.], egui::Label::new("#"));
                for &i in cols {
                    ui.add_sized(
                        [width - 2., 30.],
                        egui::Label::new(egui::RichText::new(&names[i]).strong()).truncate(),
                    );
                }
            });
            ScrollArea::vertical()
                .max_height((height - 40.).max(70.))
                .show_rows(ui, 34., rows.len(), |ui, range| {
                    for k in range {
                        ui.horizontal(|ui| {
                            ui.add_sized([52., 34.], egui::Label::new((k + 1).to_string()));
                            for &i in cols {
                                let Some(v) = sample.columns[i].values[k] else {
                                    ui.add_sized([width - 2., 34.], egui::Label::new("—"));
                                    continue;
                                };
                                if max > min {
                                    scale = ((v - min) / (max - min)) as f32;
                                }
                                let btn = egui::Button::new(
                                    egui::RichText::new(number(v))
                                        .monospace()
                                        .color(Color32::WHITE),
                                )
                                .fill(heat_color(scale))
                                .corner_radius(2.)
                                .truncate();
                                if ui
                                    .add_sized([width - 2., 34.], btn)
                                    .on_hover_text(format!(
                                        "Row {} · {}\n{}",
                                        k + 1,
                                        names[i],
                                        rows[k].get(i).unwrap_or_default()
                                    ))
                                    .clicked()
                                {
                                    ui.ctx().copy_text(rows[k][i].to_string());
                                }
                            }
                        });
                    }
                });
        });
}
fn heat_color(t: f32) -> Color32 {
    let mid = Color32::from_gray(62);
    let target = if t < 0.5 {
        Color32::from_rgb(26, 109, 151)
    } else {
        Color32::from_rgb(171, 75, 24)
    };
    mid.lerp_to_gamma(target, 2. * (t - 0.5).abs())
}
