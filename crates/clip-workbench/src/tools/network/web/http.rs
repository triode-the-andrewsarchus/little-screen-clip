use super::*;
use crate::tools::layout;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub(in crate::tools::network) struct Request {
    method: usize,
    url: String,
    headers: String,
    body: String,
}
const METHODS: [&str; 5] = ["GET", "HEAD", "POST", "PUT", "PATCH"];
const BODY_LIMIT: usize = 512 * 1024;

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Reply {
    status: u16,
    ms: u128,
    bytes: usize,
    source: String,
    headers: Fields,
    body: String,
    truncated: bool,
    formatted: Option<String>,
    binary: bool,
}
pub(super) fn send(req: Request) -> Result<Reply> {
    let start = Instant::now();
    let url = Url::parse(req.url.trim()).map_err(|e| e.to_string())?;
    if !matches!(url.scheme(), "https" | "http")
        || url.password().is_some()
        || !url.username().is_empty()
    {
        return Err("Use an HTTP(S) URL without embedded credentials.".into());
    }
    let method = *METHODS.get(req.method).ok_or("Unknown HTTP method")?;
    let request = req.build(&url, method)?;
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .build()
        .new_agent();
    let mut response = agent.run(request).map_err(|e| e.to_string())?;
    let headers = response
        .headers()
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect();
    use std::io::Read;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take((BODY_LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let truncated = bytes.len() > BODY_LIMIT;
    bytes.truncate(BODY_LIMIT);
    let binary = bytes.contains(&0) || std::str::from_utf8(&bytes).is_err();
    let body = String::from_utf8_lossy(&bytes).into_owned();
    let formatted = if truncated || binary {
        None
    } else {
        serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .filter(|v| v.is_object() || v.is_array())
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
    };
    Ok(Reply {
        status: response.status().as_u16(),
        ms: start.elapsed().as_millis(),
        bytes: bytes.len(),
        source: format!("{} {}", method, &url[..url::Position::AfterQuery]),
        headers,
        body,
        truncated,
        formatted,
        binary,
    })
}

impl Request {
    fn build(self, url: &Url, method: &str) -> Result<ureq::http::Request<String>> {
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(&url[..url::Position::AfterQuery]);
        for line in self.headers.lines().filter(|s| !s.trim().is_empty()) {
            let (key, value) = line
                .split_once(':')
                .ok_or("Separate header names and values with a colon")?;
            request = request.header(key.trim(), value.trim());
        }
        request
            .body(if self.method >= 2 {
                self.body
            } else {
                String::new()
            })
            .map_err(|e| e.to_string())
    }

    fn edit(&mut self, ui: &mut Ui, h: f32) {
        let payload = self.method >= 2;
        view::heading(ui, "Request headers", |ui| {
            if ui
                .add_enabled(!self.headers.is_empty(), egui::Button::new("Clear"))
                .clicked()
            {
                self.headers.clear();
            }
        });
        let header_height = if payload {
            h * 0.26
        } else {
            (h * 0.53).min(310.)
        };
        view::editor(
            ui,
            &mut self.headers,
            header_height,
            "Accept: application/json",
        );
        if payload {
            ui.add_space(6.);
            view::heading(ui, "Body", |ui| {
                if ui
                    .add_enabled(!self.body.is_empty(), egui::Button::new("Clear"))
                    .clicked()
                {
                    self.body.clear();
                }
            });
            view::editor(
                ui,
                &mut self.body,
                h - header_height - 150.,
                "Request content",
            );
        }
        ui.weak("One header per line. Redirects are shown without following them.");
    }
}

impl Reply {
    fn text(&self, pretty: bool) -> &str {
        self.formatted
            .as_deref()
            .filter(|_| pretty)
            .unwrap_or(&self.body)
    }

    fn show(&self, ui: &mut Ui, height: f32, headers: &mut bool, pretty: &mut bool) {
        ui.horizontal_wrapped(|ui| {
            let status = ureq::http::StatusCode::from_u16(self.status).unwrap_or_default();
            let color = if status.is_success() {
                ui.visuals().hyperlink_color
            } else if status.is_redirection() {
                ui.visuals().warn_fg_color
            } else {
                ui.visuals().error_fg_color
            };
            ui.label(
                RichText::new(status.to_string())
                    .strong()
                    .color(color)
                    .size(21.),
            );
            ui.separator();
            ui.monospace(format!("{} ms   ·   {} bytes", self.ms, self.bytes));
        });
        ui.add(Label::new(RichText::new(&self.source).weak()).truncate())
            .on_hover_text(&self.source);
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(headers, false, "Body");
            ui.selectable_value(headers, true, format!("Headers · {}", self.headers.len()));
            if *headers {
                view::copy_action(ui, "Copy headers", !self.headers.is_empty(), || {
                    self.headers
                        .iter()
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                });
            } else {
                if self.formatted.is_some() {
                    ui.toggle_value(pretty, "Format JSON");
                }
                view::copy(ui, "Copy text", self.text(*pretty));
            }
        });
        if *headers {
            fields(ui, &self.headers);
        } else if self.body.is_empty() {
            ui.weak("No response body.");
        } else {
            if self.truncated {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Only the first 512 KiB were captured.",
                );
            }
            if self.binary {
                ui.weak("Text preview · invalid UTF-8 is replaced.");
            }
            view::code(ui, self.text(*pretty), height - 155.);
        }
    }
}

impl Web {
    pub(in crate::tools::network) fn http(&mut self, ui: &mut Ui) {
        if self.response.poll(ui)
            && let Some(Ok(result)) = &self.response.result
        {
            self.headers_visible = result.body.is_empty();
            self.formatted = false;
        }
        let busy = self.response.task.is_some();
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("http_method")
                .width(93.)
                .selected_text(METHODS[self.request.method])
                .show_ui(ui, |ui| {
                    for (i, method) in METHODS.iter().enumerate() {
                        ui.selectable_value(&mut self.request.method, i, *method);
                    }
                });
            let w = (ui.available_width() - 114.).max(150.);
            let r = ui.add(
                TextEdit::singleline(&mut self.request.url)
                    .desired_width(w)
                    .char_limit(32 * 1024)
                    .hint_text("https://example.com/"),
            );
            let enabled = !busy && !self.request.url.trim().is_empty();
            if view::primary(ui, if busy { "Sending" } else { "Send" }, enabled)
                || enabled && submitted(ui, r)
            {
                let request = self.request.clone();
                self.response.start(move |c| probe(Probe::Http(request), c));
                ui.ctx().request_repaint();
            }
        });
        ui.add_space(8.);
        let h = (ui.clip_rect().bottom() - ui.cursor().top() - 4.).max(250.);
        let w = (ui.available_width() * 0.4).min(620.);
        layout::split(ui, h, w, |request, response| {
            self.request.edit(request, h);
            match &self.response.result {
                Some(Ok(result)) => {
                    result.show(response, h, &mut self.headers_visible, &mut self.formatted)
                }
                Some(Err(e)) => {
                    response.heading("Request failed");
                    response.colored_label(response.visuals().error_fg_color, e);
                }
                None if busy => view::notice(
                    response,
                    crate::Icon::Hourglass,
                    "Waiting for response",
                    "Request timeout is 15 seconds",
                ),
                None => view::notice(
                    response,
                    crate::Icon::Globe,
                    "Response",
                    "Enter a URL and press Enter or Send.",
                ),
            }
        });
    }
}

#[test]
fn loopback_http_reports_status_and_text() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let mut data = [0; 2048];
        let _ = conn.read(&mut data);
        conn.write_all(b"HTTP/1.1 404 Missing\r\nContent-Length: 3\r\n\r\nabc")
            .unwrap();
    });
    let reply = send(Request {
        url,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(reply.status, 404);
    assert_eq!(reply.body, "abc");
    server.join().unwrap();
}
