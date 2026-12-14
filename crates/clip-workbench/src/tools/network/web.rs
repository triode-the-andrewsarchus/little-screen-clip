use super::*;
use egui::TextEdit;
use openssl::ssl::{SslConnector, SslMethod};
use std::net::{TcpStream, ToSocketAddrs};
use url::Url;
#[derive(Default)]
pub(super) struct Web {
    request: Request,
    http: Job<Reply>,
    host: String,
    port: u16,
    tls: Job<Fields>,
    url: String,
}
type Fields = Vec<(String, String)>;
#[derive(Default, Clone)]
struct Request {
    method: usize,
    url: String,
    headers: String,
    body: String,
}
const METHODS: [&str; 5] = ["GET", "HEAD", "POST", "PUT", "PATCH"];
struct Reply {
    summary: String,
    headers: Fields,
    body: String,
}
fn send(req: Request) -> Result<Reply> {
    let start = Instant::now();
    let url = Url::parse(req.url.trim()).map_err(|e| e.to_string())?;
    if !matches!(url.scheme(), "https" | "http")
        || url.password().is_some()
        || !url.username().is_empty()
    {
        return Err("Use an HTTP(S) URL without embedded credentials.".into());
    }
    let mut request = ureq::http::Request::builder()
        .method(METHODS[req.method])
        .uri(&url[..url::Position::AfterQuery]);
    for line in req.headers.lines().filter(|s| !s.trim().is_empty()) {
        let (key, value) = line
            .split_once(':')
            .ok_or("Separate header names and values with a colon")?;
        request = request.header(key.trim(), value.trim());
    }
    let request = request
        .body(if req.method >= 2 {
            req.body
        } else {
            String::new()
        })
        .map_err(|e| e.to_string())?;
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
        .take(524289)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let truncated = bytes.len() > 524288;
    bytes.truncate(524288);
    let summary = format!(
        "{}   ·   {} ms   ·   {} bytes{}   ·   {}",
        response.status(),
        start.elapsed().as_millis(),
        bytes.len(),
        if truncated { " (truncated)" } else { "" },
        url
    );
    let body = String::from_utf8_lossy(&bytes).into_owned();
    Ok(Reply {
        summary,
        headers,
        body,
    })
}
fn certificate(host: String, port: u16) -> Result<Fields> {
    let timeout = Duration::from_secs(5);
    let stream = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .take(4)
        .find_map(|addr| TcpStream::connect_timeout(&addr, timeout).ok())
        .ok_or("No connection to this endpoint")?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    let tls = SslConnector::builder(SslMethod::tls_client())
        .map_err(|e| e.to_string())?
        .build()
        .connect(&host, stream)
        .map_err(|e| e.to_string())?;
    let ssl = tls.ssl();
    let mut rows = vec![
        ("Verified endpoint".into(), format!("{host}:{port}")),
        ("Protocol".into(), ssl.version_str().into()),
        (
            "Cipher".into(),
            ssl.current_cipher().map_or("—", |c| c.name()).into(),
        ),
    ];
    for (i, cert) in ssl.peer_cert_chain().into_iter().flatten().enumerate() {
        let fingerprint = cert
            .digest(openssl::hash::MessageDigest::sha256())
            .map_err(|e| e.to_string())?;
        rows.extend([
            (
                format!("Certificate {}", i + 1),
                format!("{:?}", cert.subject_name()),
            ),
            ("Issuer".into(), format!("{:?}", cert.issuer_name())),
            ("Valid from".into(), cert.not_before().to_string()),
            ("Expires".into(), cert.not_after().to_string()),
            ("SHA-256".into(), hex::encode(fingerprint)),
        ]);
        if let Some(names) = cert.subject_alt_names() {
            rows.push((
                "DNS names".into(),
                names
                    .iter()
                    .filter_map(|s| s.dnsname())
                    .collect::<Vec<_>>()
                    .join(", "),
            ));
        }
    }
    Ok(rows)
}
fn fields(ui: &mut Ui, rows: &Fields) {
    egui::Grid::new(ui.next_auto_id())
        .striped(true)
        .max_col_width(ui.available_width() * 0.7)
        .show(ui, |ui| {
            for (k, v) in rows {
                ui.strong(k);
                ui.monospace(v);
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(v.clone());
                }
                ui.end_row();
            }
        });
}
fn inspect(text: &str) -> Result<Fields> {
    let url = Url::parse(text.trim()).map_err(|e| e.to_string())?;
    let mut rows = vec![
        ("Canonical".into(), url.to_string()),
        ("Scheme".into(), url.scheme().to_string()),
        ("Host".into(), url.host_str().unwrap_or("—").into()),
        (
            "Port".into(),
            url.port_or_known_default()
                .map_or("—".into(), |p| p.to_string()),
        ),
        (
            "Path".into(),
            percent_encoding::percent_decode_str(url.path())
                .decode_utf8_lossy()
                .into_owned(),
        ),
        ("Fragment".into(), url.fragment().unwrap_or("—").into()),
    ];
    rows.extend(
        url.query_pairs()
            .map(|(k, v)| (format!("Query · {k}"), v.into_owned())),
    );
    Ok(rows)
}
impl Web {
    pub(super) fn http(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, m) in METHODS.iter().enumerate() {
                ui.selectable_value(&mut self.request.method, i, *m);
            }
            ui.weak("Redirects shown · response preview up to 512 KiB");
        });
        ui.horizontal(|ui| {
            let r = ui.add(
                TextEdit::singleline(&mut self.request.url)
                    .desired_width(ui.available_width() - 95.)
                    .hint_text("https://example.com/"),
            );
            if (ui.button("Send").clicked()
                || r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                && self.http.task.is_none()
            {
                let request = self.request.clone();
                self.http.result = None;
                self.http.start(move |_| send(request));
            }
        });
        ui.columns(2, |c| {
            let ui = &mut c[0];
            ui.strong("Request headers");
            ui.add(
                TextEdit::multiline(&mut self.request.headers)
                    .hint_text("Accept: application/json")
                    .desired_width(f32::INFINITY)
                    .desired_rows(5),
            );
            if self.request.method >= 2 {
                ui.strong("Body");
                ui.add(
                    TextEdit::multiline(&mut self.request.body)
                        .desired_width(f32::INFINITY)
                        .desired_rows(10),
                );
            }
            let ui = &mut c[1];
            self.http.poll(ui);
            self.http.status(ui);
            if let Some(Ok(r)) = &self.http.result {
                ui.strong(&r.summary);
                ui.collapsing("Response headers", |ui| fields(ui, &r.headers));
                if ui.button("Copy body").clicked() {
                    ui.ctx().copy_text(r.body.clone());
                }
                if r.body.chars().nth(32000).is_some(){ui.weak("Showing the first 32,000 characters. Copy includes the full captured body.");}
                ui.monospace(r.body.chars().take(32000).collect::<String>());
            }
        });
    }
    pub(super) fn tls(&mut self, ui: &mut Ui) {
        if self.port == 0 {
            self.port = 443;
        }
        ui.horizontal_wrapped(|ui| {
            let r = ui.add(TextEdit::singleline(&mut self.host).hint_text("Server hostname"));
            ui.add(
                egui::DragValue::new(&mut self.port)
                    .range(1..=65535)
                    .prefix("Port "),
            );
            if self.tls.task.is_none()
                && (ui.button("Verify certificate").clicked()
                    || r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                let (host, port) = (self.host.trim().to_owned(), self.port);
                self.tls.result = None;
                self.tls.start(move |_| certificate(host, port));
            }
        });
        self.tls.poll(ui);
        self.tls.status(ui);
        if let Some(Ok(rows)) = &self.tls.result {
            fields(ui, rows);
        }
    }
    pub(super) fn url(&mut self, ui: &mut Ui) {
        ui.add(
            TextEdit::singleline(&mut self.url)
                .desired_width(f32::INFINITY)
                .hint_text("Paste a URL to inspect locally"),
        );
        if self.url.is_empty() {
            return;
        }
        match inspect(&self.url) {
            Ok(rows) => fields(ui, &rows),
            Err(e) => {
                ui.label(e);
            }
        }
    }
}
#[test]
fn repeated_query_keys_survive() {
    let rows = inspect("https://example.org/a%20b?q=1&q=a+b").unwrap();
    assert_eq!(rows[4].1, "/a b");
    assert_eq!(rows[7].1, "a b");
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
    assert!(reply.summary.starts_with("404"));
    assert_eq!(reply.body, "abc");
    server.join().unwrap();
}
