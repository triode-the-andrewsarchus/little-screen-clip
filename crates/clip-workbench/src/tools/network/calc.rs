use super::{
    Ui,
    chart::{BLUE, GREEN},
    links::Links,
    rate,
};
use crate::tools::view::{number_size, value_slider};
use egui::{ComboBox, DragValue, RichText, TextEdit, vec2};
use ipnet::IpNet;

pub(super) struct Calculators {
    cidr: String,
    bytes: f64,
    byte_unit: usize,
    speed: f64,
    speed_unit: usize,
    latency: f64,
}
impl Default for Calculators {
    fn default() -> Self {
        Self {
            cidr: "192.0.2.42/24".into(),
            bytes: 1.,
            byte_unit: 5,
            speed: 100.,
            speed_unit: 1,
            latency: 25.,
        }
    }
}
fn subnet(text: &str) -> Option<Vec<(&'static str, String)>> {
    let net: IpNet = text.trim().parse().ok()?;
    let mut rows = vec![
        ("Network", net.trunc().to_string()),
        ("Netmask", net.netmask().to_string()),
        ("Last address", net.broadcast().to_string()),
    ];
    match net {
        IpNet::V4(n) => {
            let reserved = u64::from(n.prefix_len() < 31);
            let first = u32::from(n.network()) + reserved as u32;
            let last = u32::from(n.broadcast()) - reserved as u32;
            rows.push((
                "Host range",
                format!(
                    "{} – {}",
                    std::net::Ipv4Addr::from(first),
                    std::net::Ipv4Addr::from(last)
                ),
            ));
            rows.push((
                "Usable hosts",
                ((1u64 << (32 - n.prefix_len())) - 2 * reserved).to_string(),
            ));
            rows[2].0 = "Broadcast / last";
        }
        IpNet::V6(n) => rows.push(("Addresses", format!("2^{}", 128 - n.prefix_len()))),
    }
    Some(rows)
}
#[test]
fn includes_point_to_point_and_single_host_ranges() {
    for (prefix, count) in [(0, "4294967294"), (24, "254"), (31, "2"), (32, "1")] {
        assert_eq!(
            subnet(&format!("192.0.2.42/{prefix}"))
                .unwrap()
                .last()
                .unwrap()
                .1,
            count
        );
    }
    assert_eq!(subnet("::/0").unwrap().last().unwrap().1, "2^128");
    assert!(subnet("192.0.2.1/33").is_none());
}

const SIZES: &[(&str, f64)] = &[
    ("KB", 1e3),
    ("MB", 1e6),
    ("GB", 1e9),
    ("TB", 1e12),
    ("MiB", 1048576.),
    ("GiB", 1073741824.),
    ("TiB", 1099511627776.),
];
const RATES: &[(&str, f64)] = &[
    ("Kbps", 1e3),
    ("Mbps", 1e6),
    ("Gbps", 1e9),
    ("MB/s", 8e6),
    ("MiB/s", 8388608.),
];
const PRESETS: [u32; 8] = [100, 1000, 2500, 5000, 10000, 20000, 40000, 100000];

fn duration(seconds: f64) -> String {
    match seconds {
        t if t < 0.001 => "<1 ms".into(),
        t if t < 1. => format!("{:.0} ms", t * 1e3),
        t if t < 60. => format!("{t:.2} s"),
        _ => {
            let s = seconds.round() as u64;
            if s >= 3600 {
                format!("{} h {:02} m {:02} s", s / 3600, s / 60 % 60, s % 60)
            } else {
                format!("{} min {:02} s", s / 60, s % 60)
            }
        }
    }
}
fn units(
    ui: &mut Ui,
    label: &str,
    value: &mut f64,
    unit: &mut usize,
    choices: &[(&str, f64)],
) -> f64 {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add_sized(
            [78., 30.],
            DragValue::new(value).speed(0.1).range(0.001..=1e9),
        );
        ComboBox::from_id_salt(label)
            .width(76.)
            .selected_text(choices[*unit].0)
            .show_ui(ui, |ui| {
                for (i, (s, _)) in choices.iter().enumerate() {
                    ui.selectable_value(unit, i, *s);
                }
            });
    });
    *value * choices[*unit].1
}

impl Calculators {
    pub fn show(&mut self, ui: &mut Ui, links: &Links) {
        super::two_panels(ui, |i, ui| {
            if i == 0 {
                self.network(ui, links)
            } else {
                self.transfer(ui, links)
            }
        });
    }

    fn network(&mut self, ui: &mut Ui, links: &Links) {
        ui.spacing_mut().item_spacing.y = 3.;
        ui.horizontal(|ui| {
            ui.heading("Subnet");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ComboBox::from_id_salt("local-network")
                    .selected_text("From interface")
                    .show_ui(ui, |ui| {
                        for (device, net) in links.addresses() {
                            ui.selectable_value(
                                &mut self.cidr,
                                net.to_string(),
                                format!("{device}    {net}"),
                            );
                        }
                    });
            });
        });
        ui.add_space(5.);
        ui.weak("IPv4 or IPv6 address / prefix");
        ui.add(
            TextEdit::singleline(&mut self.cidr)
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY),
        );
        let Ok(net) = self.cidr.trim().parse::<IpNet>() else {
            ui.weak("Include a prefix, e.g. 192.0.2.42/24 or 2001:db8::1/64.");
            return;
        };
        let prefix = prefix_control(ui, net);
        if prefix != net.prefix_len() {
            self.cidr = format!("{}/{prefix}", net.addr());
        }
        ui.add_space(5.);
        if let Some(rows) = subnet(&self.cidr) {
            let (label, value) = rows.last().unwrap();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(value)
                        .strong()
                        .size(24.)
                        .color(crate::tools::view::trace_color(ui, BLUE)),
                );
                ui.label(label.to_lowercase());
            });
            ui.separator();
            let maximum = (ui.available_width() - 146.).max(130.);
            egui::Grid::new("subnet-results")
                .min_col_width(132.)
                .min_row_height(35.)
                .max_col_width(maximum)
                .spacing([12., 3.])
                .striped(true)
                .show(ui, |ui| {
                    for (name, value) in &rows[..rows.len() - 1] {
                        ui.weak(*name);
                        let r = ui
                            .add(
                                egui::Label::new(RichText::new(value).monospace())
                                    .wrap()
                                    .sense(egui::Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Click to copy");
                        if r.clicked() {
                            ui.ctx().copy_text(value.clone());
                        }
                        ui.end_row();
                    }
                });
        }
    }

    fn set_rate(&mut self, mbps: u32) {
        self.speed_unit = if mbps >= 1000 { 2 } else { 1 };
        self.speed = mbps as f64 * 1e6 / RATES[self.speed_unit].1;
    }

    fn transfer(&mut self, ui: &mut Ui, links: &Links) {
        ui.spacing_mut().item_spacing.y = 3.;
        ui.horizontal(|ui| {
            ui.heading("Transfer time");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ComboBox::from_id_salt("rate-presets")
                    .selected_text("Link presets")
                    .show_ui(ui, |ui| {
                        for (dev, mbps) in links.speeds() {
                            if ui
                                .selectable_label(false, format!("{dev}    {}", rate(mbps)))
                                .clicked()
                            {
                                self.set_rate(mbps);
                            }
                        }
                        ui.separator();
                        for mbps in std::iter::once(10).chain(PRESETS) {
                            if ui.selectable_label(false, rate(mbps)).clicked() {
                                self.set_rate(mbps);
                            }
                        }
                    });
            });
        });
        ui.add_space(5.);
        let (bytes, bps) = ui
            .horizontal_wrapped(|ui| {
                (
                    units(ui, "File size", &mut self.bytes, &mut self.byte_unit, SIZES),
                    units(ui, "Speed", &mut self.speed, &mut self.speed_unit, RATES),
                )
            })
            .inner;
        ui.add_space(5.);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(duration(bytes * 8. / bps))
                    .size(25.)
                    .strong()
                    .color(crate::tools::view::trace_color(ui, GREEN)),
            );
            ui.weak("Ideal transfer time");
        });
        ui.monospace(format!(
            "{:.2} Mbps   ·   {:.2} MB/s   ·   {:.2} MiB/s",
            bps / 1e6,
            bps / 8e6,
            bps / 8388608.
        ));
        ui.weak("Excludes protocol overhead and storage limits.");
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("Compare links");
            ui.weak("Select a speed to use it");
        });
        ui.columns(2, |cols| {
            for (col, rates) in cols.iter_mut().zip(PRESETS.chunks(4)) {
                col.spacing_mut().item_spacing.y = 2.;
                for &mbps in rates {
                    let seconds = bytes * 8. / (mbps as f64 * 1e6);
                    let selected = (bps - mbps as f64 * 1e6).abs() < 0.001;
                    col.horizontal(|ui| {
                        if ui
                            .add_sized([104., 27.], egui::Button::selectable(selected, rate(mbps)))
                            .clicked()
                        {
                            self.set_rate(mbps);
                        }
                        ui.add(
                            egui::Label::new(RichText::new(duration(seconds)).monospace())
                                .truncate(),
                        )
                        .on_hover_text(format!("{seconds:.4} seconds"));
                    });
                }
            }
        });
        ui.separator();
        ui.strong("Bandwidth-delay product");
        ui.horizontal_wrapped(|ui| {
            ui.label("Round trip");
            ui.add(
                DragValue::new(&mut self.latency)
                    .min_size(number_size(ui, "88888 ms"))
                    .range(0.0..=60000.)
                    .suffix(" ms"),
            );
            let flight = bps * self.latency / 8000.;
            ui.strong(if flight < 10485.76 {
                format!("{flight:.0} bytes in flight")
            } else {
                format!("{:.2} MiB in flight", flight / 1048576.)
            })
            .on_hover_text(format!("{flight:.0} bytes"));
        });
    }
}

fn prefix_control(ui: &mut Ui, net: IpNet) -> u8 {
    let (bits, presets): (u8, &[u8]) = match net {
        IpNet::V4(_) => (32, &[8, 16, 20, 24, 28, 30, 31, 32]),
        IpNet::V6(_) => (128, &[32, 48, 56, 64, 96, 112, 127, 128]),
    };
    let mut prefix = net.prefix_len();
    ui.horizontal(|ui| {
        ui.label("Prefix");
        ui.spacing_mut().slider_width = (ui.available_width() - 85.).max(80.);
        value_slider(
            ui,
            "/888",
            &mut prefix,
            if bits == 32 { 24 } else { 64 },
            |val| egui::Slider::new(val, 0..=bits).prefix("/"),
        );
    });
    ui.horizontal_wrapped(|ui| {
        for &p in presets {
            ui.selectable_value(&mut prefix, p, format!("/{p}"));
        }
    });
    ui.add_space(5.);
    ui.horizontal(|ui| {
        ui.colored_label(
            crate::tools::view::trace_color(ui, BLUE),
            format!("● Network   {prefix} bits"),
        );
        ui.colored_label(
            crate::tools::view::trace_color(ui, GREEN),
            format!("● Host   {} bits", bits - prefix),
        );
    });
    let address = match net {
        IpNet::V4(v) => u32::from(v.addr()) as u128,
        IpNet::V6(v) => u128::from(v.addr()),
    };
    let height = if bits == 32 { 24. } else { 16. };
    let (r, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), height * f32::from(bits / 32)),
        egui::Sense::click_and_drag(),
    );
    if let Some(pos) = response.interact_pointer_pos() {
        prefix = prefix_at(pos, r, bits);
    }
    let w = (r.width() - 12.) / 32.;
    for i in 0..bits {
        let col = i % 32;
        let x = r.left() + f32::from(col) * w + f32::from(col / 8) * 4.;
        let y = r.top() + f32::from(i / 32) * height;
        let cell = egui::Rect::from_min_size(egui::pos2(x, y), vec2(w - 1.5, height - 1.5));
        ui.painter()
            .rect_filled(cell, 2., if i < prefix { BLUE } else { GREEN });
        if w > 10. {
            ui.painter().text(
                cell.center(),
                egui::Align2::CENTER_CENTER,
                (address >> (bits - i - 1)) & 1,
                egui::FontId::monospace(12.),
                egui::Color32::from_gray(12),
            );
        }
    }
    if let Some(pos) = response.hover_pos() {
        let n = prefix_at(pos, r, bits);
        response
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text(format!(
                "Set /{n}   ·   {n} network, {} host bits",
                bits - n
            ));
    }

    prefix
}

#[test]
fn negotiated_presets_and_binary_units_use_bit_rates() {
    let mut calc = Calculators::default();
    calc.set_rate(2500);
    assert_eq!(calc.speed, 2.5);
    let size = calc.bytes * SIZES[calc.byte_unit].1;
    let speed = calc.speed * RATES[calc.speed_unit].1;
    assert_eq!(duration(size * 8. / speed), "3.44 s");
    assert_eq!(duration(size * 8. / 40e9), "215 ms");
    assert_eq!(duration(3661.), "1 h 01 m 01 s");
    assert_eq!(duration(0.00045), "<1 ms");
}

fn prefix_at(pos: egui::Pos2, rect: egui::Rect, bits: u8) -> u8 {
    let row =
        (((pos.y - rect.top()) / rect.height() * f32::from(bits / 32)) as u8).min(bits / 32 - 1);
    let col = (((pos.x - rect.left()) / rect.width() * 32.).round() as u8).min(32);
    row * 32 + col
}
#[test]
fn prefix_drag_handles_all_ipv6_rows_and_extremes() {
    let r = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(320., 64.));
    assert_eq!(prefix_at(r.left_top(), r, 128), 0);
    assert_eq!(prefix_at(egui::pos2(160., 20.), r, 128), 48);
    assert_eq!(prefix_at(r.right_bottom(), r, 128), 128);
    assert_eq!(prefix_at(egui::pos2(240., 32.), r, 32), 24);
}
