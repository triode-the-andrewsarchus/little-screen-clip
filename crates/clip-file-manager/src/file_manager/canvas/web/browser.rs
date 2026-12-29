//! Chromium's local debugging pipe carries commands and offscreen frames. No
//! listening port, shared browser profile, filesystem URLs or downloads.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use little_clip_core::{CommandRequest, process::command_available};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    process::{Child, Stdio},
    time::Instant,
};

const LIMIT: usize = 4 * 1024 * 1024;

struct Browser<'a> {
    child: Child,
    _profile: tempfile::TempDir,
    cancel: &'a AtomicBool,
    id: u64,
    session: Option<String>,
    buffer: Vec<u8>,
    address: String,
}

impl Drop for Browser<'_> {
    fn drop(&mut self) {
        use rustix::process::{Pid, Signal, kill_process_group};
        let _ = kill_process_group(Pid::from_child(&self.child), Signal::KILL);
        let _ = self.child.wait();
    }
}

impl<'a> Browser<'a> {
    fn start(cancel: &'a AtomicBool) -> io::Result<Self> {
        let exe = [
            "chromium",
            "chromium-browser",
            "google-chrome",
            "google-chrome-stable",
        ]
        .iter()
        .find_map(command_available)
        .ok_or_else(|| io::Error::other("Install Chromium to view pages inside a canvas."))?;
        let profile = tempfile::tempdir()?;
        // Remap the two owned pipes to Chromium's fds 3 and 4. All program
        // arguments are positional. The URL travels over the protocol only.
        let mut dir = std::ffi::OsString::from("--user-data-dir=");
        dir.push(profile.path());
        let child = CommandRequest::new("/bin/sh")
            .args([
                "-c",
                r#"exec "$@" 3<&0 4>&1 </dev/null >/dev/null"#,
                "canvas-browser",
            ])
            .arg(exe)
            .arg(dir)
            .env("XDG_CONFIG_HOME", profile.path())
            .env("XDG_CACHE_HOME", profile.path())
            .args([
                "--headless",
                "--remote-debugging-pipe",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-extensions",
                "--disable-sync",
                "--disable-background-networking",
                "--mute-audio",
                "--disable-notifications",
                "--block-new-web-contents",
                "--disable-dev-shm-usage",
                "about:blank",
            ])
            .own_process_group()
            .die_with_parent()
            .build_command()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Self {
            child,
            _profile: profile,
            cancel,
            id: 0,
            session: None,
            buffer: Vec::new(),
            address: String::new(),
        })
    }

    fn read_message(&mut self, deadline: Instant) -> io::Result<Value> {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        let out = self
            .child
            .stdout
            .as_mut()
            .ok_or_else(|| io::Error::other("No browser pipe"))?;
        let mut offset = 0;
        loop {
            if self.cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                return Err(io::Error::other("Browser stopped or timed out"));
            }
            if let Some(n) = self.buffer[offset..].iter().position(|&b| b == 0) {
                let end = offset + n;
                let msg = serde_json::from_slice(&self.buffer[..end])?;
                self.buffer.drain(..=end);
                return Ok(msg);
            }
            offset = self.buffer.len();
            if offset > LIMIT {
                return Err(io::Error::other("Browser frame too large"));
            }
            let mut fds = [PollFd::new(&*out, PollFlags::IN)];
            if poll(
                &mut fds,
                Some(&Timespec {
                    tv_sec: 0,
                    tv_nsec: 40_000_000,
                }),
            )? == 0
            {
                continue;
            }
            let mut bytes = [0; 16384];
            let n = out.read(&mut bytes)?;
            if n == 0 {
                return Err(io::Error::other("Chromium closed its page connection"));
            }
            self.buffer.extend_from_slice(&bytes[..n]);
        }
    }

    fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.id += 1;
        let mut msg = json!({"id":self.id,"method":method,"params":params});
        if let Some(id) = &self.session {
            msg["sessionId"] = json!(id);
        }
        let mut bytes = serde_json::to_vec(&msg)?;
        bytes.push(0);
        self.child
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::other("No browser input"))?
            .write_all(&bytes)?;
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            let mut response = self.read_message(until)?;
            if response["id"] == self.id {
                if response["error"]["message"] == "Not attached to an active page" {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                if response.get("error").is_some() {
                    return Err(io::Error::other(format!(
                        "Chromium could not complete {method}"
                    )));
                }
                return Ok(response["result"].take());
            }
            if response["method"] == "Page.frameNavigated" {
                let frame = &response["params"]["frame"];
                if frame.get("parentId").is_none()
                    && let Some(url) = frame["url"].as_str()
                {
                    self.address = url.chars().take(1024).collect();
                }
            }
        }
    }

    fn attach(&mut self, size: [u32; 2]) -> io::Result<()> {
        self.call("Browser.setDownloadBehavior", json!({"behavior":"deny"}))?;
        let target = self.call("Target.getTargets", json!({}))?;
        let page = target["targetInfos"]
            .as_array()
            .and_then(|targets| targets.iter().find(|t| t["type"] == "page"))
            .ok_or_else(|| io::Error::other("No browser page"))?;
        let attached = self.call(
            "Target.attachToTarget",
            json!({"targetId":page["targetId"],"flatten":true}),
        )?;
        self.session = Some(
            attached["sessionId"]
                .as_str()
                .ok_or_else(|| io::Error::other("No browser session"))?
                .to_owned(),
        );
        self.call("Page.enable", json!({}))?;
        self.call("Network.enable", json!({}))?;
        self.call(
            "Network.setBlockedURLs",
            json!({"urls":["file:*","chrome:*","chrome-extension:*","ftp:*","filesystem:*"]}),
        )?;
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width":size[0],"height":size[1],"deviceScaleFactor":1,"mobile":false}),
        )?;
        Ok(())
    }

    fn offline(&mut self, source: &str, size: [u32; 2]) -> io::Result<()> {
        self.attach(size)?;
        self.call(
            "Emulation.setScriptExecutionDisabled",
            json!({"value":true}),
        )?;
        self.call("Network.setBlockedURLs", json!({"urls":["*"]}))?;
        self.call(
            "Network.emulateNetworkConditions",
            json!({
                "offline":true, "latency":0, "downloadThroughput":0, "uploadThroughput":0
            }),
        )?;
        // Keep the source in a sandboxed, opaque-origin frame with no file URL.
        // Escape the outer attribute before inserting the original markup.
        let escaped = source
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let html = format!(
            r#"<!doctype html><meta http-equiv="x-dns-prefetch-control" content="off">
            <iframe sandbox referrerpolicy="no-referrer" style="position:fixed;inset:0;border:0;width:100%;height:100%"
            srcdoc="<!doctype html><meta http-equiv='Content-Security-Policy' content=&quot;default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'&quot;>{escaped}"></iframe>"#
        );
        // Navigation also works when script execution is disabled, unlike
        // rewriting a live document via Page.setDocumentContent.
        self.load_url(&format!(
            "data:text/html;charset=utf-8;base64,{}",
            STANDARD.encode(html)
        ))
    }

    fn navigate(&mut self, url: &str, size: [u32; 2]) -> io::Result<()> {
        self.attach(size)?;
        self.load_url(url)
    }

    fn load_url(&mut self, url: &str) -> io::Result<()> {
        let nav = self.call("Page.navigate", json!({"url":url}))?;
        if let Some(error) = nav["errorText"].as_str() {
            return Err(io::Error::other(error.to_owned()));
        }
        Ok(())
    }

    fn input(&mut self, action: Action) -> io::Result<()> {
        let Action { x, y, wheel } = action;
        if wheel != 0. {
            self.call(
                "Input.dispatchMouseEvent",
                json!({"type":"mouseWheel","x":x,"y":y,"deltaX":0,"deltaY":wheel}),
            )?;
        } else {
            for kind in ["mousePressed", "mouseReleased"] {
                self.call(
                    "Input.dispatchMouseEvent",
                    json!({"type":kind,"x":x,"y":y,"button":"left","clickCount":1}),
                )?;
            }
        }
        Ok(())
    }

    fn capture(&mut self) -> io::Result<Vec<u8>> {
        // Chromium can accept navigation before the new renderer is ready.
        // Retry only that transient error, including after a link click.
        let until = Instant::now() + Duration::from_secs(3);
        let result = loop {
            match self.call(
                "Page.captureScreenshot",
                json!({"format":"jpeg","quality":84,"optimizeForSpeed":true}),
            ) {
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < until =>
                {
                    std::thread::sleep(Duration::from_millis(50))
                }
                result => break result?,
            }
        };
        STANDARD
            .decode(result["data"].as_str().unwrap_or_default())
            .map_err(io::Error::other)
    }
}

pub(super) fn run(
    destination: Destination,
    size: [u32; 2],
    actions: mpsc::Receiver<Action>,
    frames: mpsc::SyncSender<Frame>,
    ctx: egui::Context,
    token: &AtomicBool,
) -> io::Result<()> {
    let mut browser = Browser::start(token)?;
    let offline = matches!(destination, Destination::Offline(_));
    match destination {
        Destination::Web(url) => browser.navigate(url.as_str(), size)?,
        Destination::Offline(source) => browser.offline(&source, size)?,
    }
    let mut last = Vec::new();
    while !token.load(Ordering::Relaxed) {
        let jpeg = browser.capture()?;
        if jpeg != last {
            let image = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
                .map_err(io::Error::other)?
                .to_rgb8();
            if image.dimensions() != (size[0], size[1]) {
                return Err(io::Error::other("Page viewport changed"));
            }
            let pixels = ColorImage::from_rgb(size.map(|n| n as usize), image.as_raw());
            if frames
                .try_send(Frame {
                    pixels,
                    address: if offline {
                        "Offline layout · scroll only".into()
                    } else {
                        browser.address.clone()
                    },
                })
                .is_ok()
            {
                last = jpeg;
                ctx.request_repaint();
            }
        }
        match actions.recv_timeout(Duration::from_millis(200)) {
            Ok(action) => {
                for event in std::iter::once(action).chain(actions.try_iter().take(8)) {
                    if !offline || event.wheel != 0. {
                        browser.input(event)?;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a working sandboxed Chromium installation"]
fn offscreen_page_responds_to_click_and_scroll() {
    use image::GenericImageView;
    let cancel = AtomicBool::new(false);
    let mut browser = Browser::start(&cancel).unwrap();
    browser.navigate("data:text/html,<style>body{margin:0;background:red;height:600px}div{background:blue;height:200px}</style><div onclick=\"this.style.background='green'\"></div>",[320,180]).unwrap();
    let wait_for = |browser: &mut Browser<'_>, channel: usize| {
        for _ in 0..24 {
            let bytes = browser.capture().unwrap();
            let img = image::load_from_memory(&bytes).unwrap();
            let pixel = img.get_pixel(50, 50).0;
            if pixel[channel] > 100
                && pixel[(channel + 1) % 3] < 50
                && pixel[(channel + 2) % 3] < 50
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        panic!("Page did not paint the expected color");
    };
    wait_for(&mut browser, 2);
    browser
        .input(Action {
            x: 50.,
            y: 50.,
            wheel: 0.,
        })
        .unwrap();
    wait_for(&mut browser, 1);
    browser
        .input(Action {
            x: 50.,
            y: 50.,
            wheel: 270.,
        })
        .unwrap();
    wait_for(&mut browser, 0);
}

#[test]
#[ignore = "requires a working sandboxed Chromium installation"]
fn offline_layout_honors_css_but_disables_scripts_and_external_resources() {
    let cancel = AtomicBool::new(false);
    let mut browser = Browser::start(&cancel).unwrap();
    let source = r#"<body style="background:blue"><script>document.body.style.background="red"</script>
        <img src="https://example.invalid/image.png" onerror="document.body.style.background='red'">"#;
    browser.offline(source, [320, 180]).unwrap();
    for _ in 0..20 {
        let bytes = browser.capture().unwrap();
        let rgb = image::load_from_memory(&bytes).unwrap().to_rgb8();
        let [r, g, b] = rgb.get_pixel(90, 90).0;
        if b > 200 && r < 32 && g < 32 {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("Expected the inline blue background with script execution disabled");
}
