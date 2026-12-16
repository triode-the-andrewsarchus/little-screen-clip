use super::*;
use crate::tools::view::number_size;
use openssl::{
    asn1::Asn1Time,
    ssl::{HandshakeError, SslConnector, SslMethod},
    x509::{X509NameRef, X509Ref, X509VerifyResult},
};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Connection {
    endpoint: String,
    protocol: String,
    cipher: String,
    chain: Vec<Certificate>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Certificate {
    name: String,
    days: Option<i32>,
    fields: Fields,
}

fn name(value: &X509NameRef) -> String {
    value
        .entries()
        .map(|e| {
            let key = e.object().nid().short_name().unwrap_or("ID");
            let val = e
                .data()
                .to_string()
                .unwrap_or_else(|_| "Unknown".to_string());
            format!("{key}={val}")
        })
        .collect::<Vec<_>>()
        .join("  ·  ")
}

fn read_certificate(cert: &X509Ref) -> Result<Certificate> {
    let fingerprint = cert
        .digest(openssl::hash::MessageDigest::sha256())
        .map_err(|e| e.to_string())?;
    let days = Asn1Time::days_from_now(0)
        .and_then(|now| now.diff(cert.not_after()))
        .ok()
        .map(|t| t.days);
    let mut fields = vec![
        ("Subject".into(), name(cert.subject_name())),
        ("Issuer".into(), name(cert.issuer_name())),
        ("Valid from".into(), cert.not_before().to_string()),
        ("Expires".into(), cert.not_after().to_string()),
        ("SHA-256".into(), hex::encode(fingerprint)),
    ];
    if let Some(names) = cert.subject_alt_names() {
        let hosts = names.iter().filter_map(|s| s.dnsname()).collect::<Vec<_>>();
        if !hosts.is_empty() {
            fields.push(("DNS names".into(), hosts.join(", ")));
        }
    }
    let name = cert
        .subject_name()
        .entries_by_nid(openssl::nid::Nid::COMMONNAME)
        .find_map(|v| v.data().to_string().ok())
        .unwrap_or_else(|| "Certificate".to_string());
    Ok(Certificate { name, fields, days })
}

fn target(text: &str, port: u16) -> Result<(String, u16)> {
    let input = text.trim();
    if let Ok(ip) = input.parse::<IpAddr>() {
        return Ok((ip.to_string(), port));
    }
    let full = input.contains("://");
    let url = if full {
        Url::parse(input)
    } else {
        Url::parse(&format!("https://{input}"))
    }
    .map_err(|_| "Enter a hostname or HTTPS URL")?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return Err("Use a hostname or HTTPS URL without credentials.".into());
    }
    let host = match url.host().ok_or("Enter a hostname")? {
        url::Host::Ipv6(address) => address.to_string(),
        other => other.to_string(),
    };
    // URL normalization removes an explicit :443, including on a bare host.
    let explicit_default = input
        .split(['/', '?', '#'])
        .next()
        .is_some_and(|s| s.ends_with(":443"));
    let port = url
        .port()
        .unwrap_or(if full || explicit_default { 443 } else { port });
    if port == 0 {
        return Err("Use a port from 1 to 65535.".into());
    }
    Ok((host, port))
}

pub(super) fn certificate(host: String, port: u16) -> Result<Connection> {
    let timeout = Duration::from_secs(5);
    let stream = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("Cannot resolve {host} · {e}"))?
        .take(4)
        .find_map(|addr| TcpStream::connect_timeout(&addr, timeout).ok())
        .ok_or_else(|| format!("Cannot connect to {host} on port {port}"))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    let mut tls = SslConnector::builder(SslMethod::tls_client())
        .map_err(|e| e.to_string())?
        .build()
        .connect(&host, stream)
        .map_err(|e| match &e {
            HandshakeError::Failure(s) if s.ssl().verify_result() != X509VerifyResult::OK => {
                format!("{host} · {}", s.ssl().verify_result().error_string())
            }
            _ => format!("{host} · {e}"),
        })?;
    let ssl = tls.ssl();
    let chain = ssl
        .peer_cert_chain()
        .into_iter()
        .flatten()
        .map(read_certificate)
        .collect::<Result<Vec<_>>>()?;
    let endpoint = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let connection = Connection {
        endpoint,
        protocol: ssl.version_str().to_string(),
        cipher: ssl.current_cipher().map_or("—", |c| c.name()).into(),
        chain,
    };
    let _ = tls.shutdown();
    Ok(connection)
}

impl Connection {
    fn show(&self, ui: &mut Ui) {
        view::panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Verified")
                        .strong()
                        .color(ui.visuals().hyperlink_color),
                );
                ui.monospace(&self.endpoint);
                ui.separator();
                ui.strong(&self.protocol);
                ui.monospace(&self.cipher);
            });
        });
        ui.add_space(8.);
        for (i, cert) in self.chain.iter().enumerate() {
            let label = if i == 0 { "Server" } else { "Issuer" };
            let title = format!("{}   {label}   ·   {}", i + 1, cert.name);
            egui::CollapsingHeader::new(RichText::new(title).strong().size(18.))
                .id_salt(("tls", &self.endpoint, i))
                .default_open(i == 0)
                .show(ui, |ui| {
                    if let Some(days) = cert.days {
                        let text = match days {
                            0 => "Expires in less than a day".to_owned(),
                            1 => "Expires in one day".to_owned(),
                            _ => format!("Expires in {days} days"),
                        };
                        let color = if days < 14 {
                            ui.visuals().warn_fg_color
                        } else {
                            ui.visuals().weak_text_color()
                        };
                        ui.colored_label(color, text);
                    }
                    fields(ui, &cert.fields);
                });
            ui.separator();
        }
    }
}

impl Web {
    fn endpoint(&mut self, ui: &mut Ui) {
        if self.port == 0 {
            self.port = 443;
        }
        let busy = self.tls.task.is_some();
        ui.horizontal(|ui| {
            if busy {
                ui.disable();
            }
            let w = (ui.available_width() - 323.).max(120.);
            let r = ui.add(
                TextEdit::singleline(&mut self.host)
                    .desired_width(w)
                    .char_limit(4096)
                    .hint_text("Hostname or https:// address"),
            );
            if r.changed() || r.lost_focus() {
                if r.changed() {
                    self.tls.result = None;
                }
                if let Ok((host, port)) = target(&self.host, self.port) {
                    self.port = port;
                    if r.lost_focus() {
                        self.host = host;
                    }
                }
            }
            if ui
                .add(
                    egui::DragValue::new(&mut self.port)
                        .min_size(number_size(ui, "Port 88888"))
                        .range(1..=65535)
                        .prefix("Port "),
                )
                .changed()
            {
                self.tls.result = None;
            }
            let ready = !busy && !self.host.trim().is_empty();
            if view::primary(
                ui,
                if busy {
                    "Verifying…"
                } else {
                    "Verify certificate"
                },
                ready,
            ) || ready && submitted(ui, r)
            {
                match target(&self.host, self.port) {
                    Ok((host, port)) => {
                        self.host = host.clone();
                        self.port = port;
                        self.tls.result = None;
                        self.tls.start(move |c| probe(Probe::Tls(host, port), c));
                        ui.ctx().request_repaint();
                    }
                    Err(e) => self.tls.result = Some(Err(e)),
                }
            }
        });
    }

    pub(in crate::tools::network) fn tls(&mut self, ui: &mut Ui) {
        self.tls.poll(ui);
        self.endpoint(ui);
        ui.add_space(12.);
        match &self.tls.result {
            Some(Ok(connection)) => connection.show(ui),
            Some(Err(error)) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    "Could not verify this endpoint",
                );
                ui.label(error);
            }
            None if self.tls.task.is_some() => view::notice(
                ui,
                crate::Icon::Hourglass,
                "Checking certificate",
                "Waiting for the server to complete the TLS handshake",
            ),
            None => view::notice(
                ui,
                crate::Icon::Shield,
                "Check a server certificate",
                "Enter a host to verify its identity and inspect the chain, expiry and cipher.",
            ),
        }
    }
}

#[test]
fn endpoint_accepts_pasted_https_addresses_and_bare_ipv6() {
    assert_eq!(
        target("https://example.org:8443/path", 443).unwrap(),
        ("example.org".into(), 8443)
    );
    assert_eq!(target("::1", 9443).unwrap(), ("::1".into(), 9443));
    assert_eq!(target("[::1]:8443", 443).unwrap(), ("::1".into(), 8443));
    assert!(target("https://user@example.org/", 443).is_err());
    assert!(target("http://example.org", 443).is_err());
    assert_eq!(target("example.org:443", 9443).unwrap().1, 443);
    assert!(target("example.org:0", 443).is_err());
}
