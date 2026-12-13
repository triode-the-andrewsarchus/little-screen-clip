use super::Ui;
use egui::{ComboBox, DragValue};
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
            byte_unit: 4,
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
fn units(
    ui: &mut Ui,
    label: &str,
    amount: &mut f64,
    unit: &mut usize,
    choices: &[(&str, f64)],
) -> f64 {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(DragValue::new(amount).speed(0.1).range(0.001..=1e9));
        ComboBox::from_id_salt(label)
            .selected_text(choices[*unit].0)
            .show_ui(ui, |ui| {
                for (i, (name, _)) in choices.iter().enumerate() {
                    ui.selectable_value(unit, i, *name);
                }
            });
    });
    *amount * choices[*unit].1
}
impl Calculators {
    pub fn show(&mut self, ui: &mut Ui) {
        ui.heading("Subnet");
        ui.horizontal(|ui| {
            ui.label("IPv4 or IPv6 CIDR");
            ui.text_edit_singleline(&mut self.cidr);
        });
        if let Some(rows) = subnet(&self.cidr) {
            egui::Grid::new("subnet").striped(true).show(ui, |ui| {
                for (label, value) in rows {
                    ui.strong(label);
                    ui.monospace(value);
                    ui.end_row();
                }
            });
        } else {
            ui.label("Enter an address and prefix, such as 2001:db8::1/64.");
        }
        ui.separator();
        ui.heading("Bandwidth and transfer time");
        let bytes = units(
            ui,
            "File size",
            &mut self.bytes,
            &mut self.byte_unit,
            &[
                ("KB", 1e3),
                ("MB", 1e6),
                ("GB", 1e9),
                ("MiB", 1048576.),
                ("GiB", 1073741824.),
                ("TiB", 1099511627776.),
            ],
        );
        let bps = units(
            ui,
            "Link speed",
            &mut self.speed,
            &mut self.speed_unit,
            &[
                ("Kbps", 1e3),
                ("Mbps", 1e6),
                ("Gbps", 1e9),
                ("MB/s", 8e6),
                ("MiB/s", 8388608.),
            ],
        );
        let seconds = bytes * 8. / bps;
        ui.monospace(format!(
            "{:.3} Mbps   ·   {:.3} MB/s   ·   {:.3} MiB/s",
            bps / 1e6,
            bps / 8e6,
            bps / 8388608.
        ));
        ui.strong(format!(
            "Ideal transfer   {} h  {} min  {:.3} s",
            (seconds / 3600.) as u64,
            (seconds / 60.) as u64 % 60,
            seconds % 60.
        ));
        ui.weak("Excludes protocol overhead and storage limits.");
        ui.separator();
        ui.heading("Bandwidth-delay product");
        ui.horizontal(|ui| {
            ui.label("Round trip");
            ui.add(
                DragValue::new(&mut self.latency)
                    .range(0.0..=60000.)
                    .suffix(" ms"),
            );
            ui.monospace(format!(
                "{:.0} bytes in flight at the selected link speed",
                bps * self.latency / 8000.
            ));
        });
    }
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
