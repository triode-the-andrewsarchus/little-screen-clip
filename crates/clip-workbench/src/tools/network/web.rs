//! URL inspection stays local. Only explicit submissions in HTTP or TLS
//! initiate a connection.
mod http;
mod tls;

use super::*;
use egui::{Key, Label, RichText, TextEdit};
use url::Url;

#[derive(Default)]
pub(super) struct Web {
    request: http::Request,
    response: Job<http::Reply>,
    headers_visible: bool,
    formatted: bool,
    host: String,
    port: u16,
    tls: Job<tls::Connection>,
    url: String,
    encoded: bool,
}

impl Web {
    pub(super) fn leave(&mut self) {
        self.response.cancel();
        self.tls.cancel();
    }
}

// Blocking system resolution and TLS handshakes cannot be interrupted by a
// Rust cancellation token. Isolate each explicit request in a bounded child.
// Bodies, headers and URLs travel over stdin, never in the process list.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) enum Probe {
    Http(http::Request),
    Tls(String, u16),
    Dns(String, String, String),
}

pub(super) fn probe<T: serde::de::DeserializeOwned>(
    request: Probe,
    cancel: &AtomicBool,
) -> Result<T> {
    let bytes = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
    let output = CommandRequest::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .arg("--internal-network-probe")
        .stdin_bytes(bytes)
        .die_with_parent()
        .timeout(Duration::from_secs(26))
        .max_output_bytes(12 * 1024 * 1024)
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if output.stdout_truncated {
        return Err("Probe response too large".into());
    }
    serde_json::from_slice(&output.stdout).map_err(|e| format!("Network worker failed · {e}"))?
}

pub(crate) fn run_network_probe() {
    use std::io::Read;
    let input = std::io::stdin().lock().take(16 * 1024 * 1024);
    let out = std::io::stdout().lock();
    let _ = match serde_json::from_reader(input) {
        Ok(Probe::Http(req)) => serde_json::to_writer(out, &http::send(req)),
        Ok(Probe::Tls(host, port)) => serde_json::to_writer(out, &tls::certificate(host, port)),
        Ok(Probe::Dns(name, kind, server)) => serde_json::to_writer(
            out,
            &dns::lookup(&name, &kind, &server, &AtomicBool::new(false)),
        ),
        Err(e) => serde_json::to_writer(out, &Err::<(), _>(e.to_string())),
    };
}

type Fields = Vec<(String, String)>;

fn submitted(ui: &Ui, response: egui::Response) -> bool {
    response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

/// Keep row labels aligned even for long header names and query parameters.
fn fields(ui: &mut Ui, rows: &Fields) {
    let label_width = (ui.available_width() * 0.29).clamp(93., 208.);
    for (key, value) in rows {
        ui.horizontal(|ui| {
            view::aligned(
                ui,
                label_width,
                32.,
                Label::new(RichText::new(key).weak()).wrap(),
            );
            let width = (ui.available_width() - 91.).max(54.);
            let text = if value.is_empty() {
                RichText::new("Empty").italics().weak()
            } else {
                RichText::new(value).monospace()
            };
            view::aligned(ui, width, 32., Label::new(text).wrap().selectable(true));
            view::copy(ui, "Copy", value);
        });
    }
}

struct Parts {
    canonical: String,
    address: Fields,
    pairs: Fields,
}

fn inspect(text: &str, encoded: bool) -> Result<Parts> {
    let url = Url::parse(text.trim()).map_err(|e| e.to_string())?;
    let decode = |s: &str| {
        if encoded {
            s.to_owned()
        } else {
            percent_encoding::percent_decode_str(s)
                .decode_utf8_lossy()
                .into_owned()
        }
    };
    let mut address = vec![("Scheme".into(), url.scheme().into())];
    if let Some(host) = url.host_str() {
        address.push(("Host".into(), host.into()));
    }
    if let Some(port) = url.port_or_known_default() {
        let key = if url.port().is_none() {
            "Default port"
        } else {
            "Port"
        };
        address.push((key.into(), port.to_string()));
    }
    address.push(("Path".into(), decode(url.path())));
    if let Some(s) = url.fragment() {
        address.push(("Fragment".into(), decode(s)));
    }
    // Keep repeated pairs, flags and their original order. Only the form parser
    // treats a plus as a space. It is a literal character in the path.
    let pairs = if encoded {
        url.query()
            .unwrap_or("")
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|p| p.split_once('=').unwrap_or((p, "")))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    } else {
        url.query_pairs().into_owned().collect()
    };
    Ok(Parts {
        canonical: url.into(),
        address,
        pairs,
    })
}

impl Web {
    pub(super) fn url(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 107.).max(155.);
            ui.add(
                TextEdit::singleline(&mut self.url)
                    .char_limit(32 * 1024)
                    .desired_width(w)
                    .hint_text("Paste a URL to inspect locally"),
            );
            if ui.button("Clear").clicked() {
                self.url.clear();
            }
        });
        if self.url.trim().is_empty() {
            ui.add_space(8.);
            ui.weak("View the host, path and query parameters without opening the link.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.encoded, false, "Decoded");
            ui.selectable_value(&mut self.encoded, true, "Encoded");
        });
        ui.add_space(6.);
        let parts = match inspect(&self.url, self.encoded) {
            Ok(parts) => parts,
            Err(e) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Cannot parse this URL · {e}"),
                );
                ui.weak("Include the scheme, for example https://");
                return;
            }
        };
        view::panel(ui, |ui| {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 126.).max(110.);
                view::aligned(
                    ui,
                    width,
                    30.,
                    Label::new(RichText::new(&parts.canonical).monospace())
                        .wrap()
                        .selectable(true),
                );
                view::copy(ui, "Copy URL", &parts.canonical);
            });
        });
        ui.add_space(9.);
        two_panels(ui, |side, ui| {
            if side == 0 {
                ui.heading("Address");
                ui.separator();
                fields(ui, &parts.address);
            } else {
                ui.heading(format!("Query parameters  ·  {}", parts.pairs.len()));
                ui.separator();
                if parts.pairs.is_empty() {
                    ui.weak("This URL has no query parameters.");
                } else {
                    fields(ui, &parts.pairs);
                }
            }
        });
    }
}

#[test]
fn repeated_query_keys_survive_and_plus_handling_depends_on_the_component() {
    let input = "https://example.org/a%20b+c?q=1&q=a+b&flag&b=%2b#my%20notes";
    let p = inspect(input, false).unwrap();
    assert_eq!(p.address[3].1, "/a b+c");
    assert_eq!(p.address[4].1, "my notes");
    assert_eq!(p.pairs.len(), 4);
    assert_eq!(p.pairs[1], ("q".into(), "a b".into()));
    assert_eq!(p.pairs[2], ("flag".into(), "".into()));
    assert_eq!(p.pairs[3].1, "+");
    let p = inspect(input, true).unwrap();
    assert_eq!(p.address[3].1, "/a%20b+c");
    assert_eq!(p.pairs[1].1, "a+b");
    assert_eq!(p.pairs[3].1, "%2b");
}
