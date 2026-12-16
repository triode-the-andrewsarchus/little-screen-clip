//! Winit 0.30 forwards file drops on X11 only. Listen for copy-only URI offers
//! on the workbench surface, leaving display reads to eframe.
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::{
    io::Read,
    os::{fd::AsFd, unix::net::UnixStream},
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
    backend::{Backend, ObjectId},
    delegate_noop, event_created_child,
    protocol::{
        wl_data_device,
        wl_data_device_manager::{self, DndAction},
        wl_data_offer, wl_registry, wl_seat, wl_surface,
    },
};

const MIME: &str = "text/uri-list";
type Offer = wl_data_offer::WlDataOffer;

pub(super) struct Target {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
    wake: Option<mpsc::Sender<bool>>,
    dispatcher: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Target {
    fn drop(&mut self) {
        self.retire();
        // The worker borrows the host display. Stop it before eframe tears down.
        self.wake.take();
        if let Some(worker) = self.dispatcher.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Default)]
struct State {
    surface: Option<ObjectId>,
    active: bool,
    manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    seats: Vec<wl_seat::WlSeat>,
    uris: Vec<ObjectId>,
    incoming: Option<Offer>,
    transfer: Option<Transfer>,
}

struct Transfer {
    offer: Offer,
    reader: UnixStream,
    bytes: Vec<u8>,
    deadline: Instant,
}

impl Target {
    pub(super) fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = cc.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(window) = cc.window_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: eframe owns this display and surface until after app teardown.
        // We only borrow the connection and compare the surface identity.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        // SAFETY: the window handle identifies a live wl_surface on that display.
        let surface = unsafe {
            ObjectId::from_ptr(
                wl_surface::WlSurface::interface(),
                window.surface.as_ptr().cast(),
            )
            .ok()?
        };
        let connection = Connection::from_backend(backend);
        let queue = connection.new_event_queue();
        connection.display().get_registry(&queue.handle(), ());
        connection.flush().ok()?;
        let (wake, signals) = mpsc::channel();
        let backend = connection.backend().clone();
        let ctx = cc.egui_ctx.clone();
        let dispatcher = std::thread::Builder::new()
            .name("wayland-drop".into())
            .spawn(move || {
                let mut active = false;
                loop {
                    let timeout = if active {
                        Duration::from_millis(40)
                    } else {
                        Duration::MAX
                    };
                    match signals.recv_timeout(timeout) {
                        Ok(enabled) => active = enabled,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            // Only winit reads the socket. Dispatch already buffered messages
                            // from our private libwayland queue without scheduling idle frames.
                            match backend.dispatch_inner_queue() {
                                Ok(0) => {}
                                Ok(_) => ctx.request_repaint(),
                                Err(_) => break,
                            }
                        }
                    }
                }
            })
            .ok()?;
        Some(Self {
            wake: Some(wake),
            dispatcher: Some(dispatcher),
            connection,
            queue,
            state: State {
                surface: Some(surface),
                ..Default::default()
            },
        })
    }

    /// A transfer belongs to the page that accepted the offer.
    pub(super) fn retire(&mut self) {
        if let Some(offer) = self.state.incoming.take() {
            offer.destroy();
        }
        if let Some(t) = self.state.transfer.take() {
            t.offer.destroy();
        }
    }

    pub(super) fn hovering(&self) -> bool {
        self.state.incoming.is_some()
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context, active: bool) -> Option<PathBuf> {
        if active != self.state.active {
            self.state.active = active;
            if let Some(wake) = &self.wake {
                let _ = wake.send(active);
            }
        }
        self.queue.dispatch_pending(&mut self.state).ok()?;
        let path = self.state.read_transfer();
        let _ = self.connection.flush();
        if self.state.transfer.is_some() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        path.filter(|_| active)
    }
}

impl State {
    fn receive(&mut self, offer: Offer) {
        if self.active
            && self.transfer.is_none()
            && let Ok((reader, writer)) = UnixStream::pair()
            && reader.set_nonblocking(true).is_ok()
        {
            offer.receive(MIME.into(), writer.as_fd());
            self.transfer = Some(Transfer {
                offer,
                reader,
                bytes: Vec::new(),
                deadline: Instant::now() + Duration::from_secs(5),
            });
        } else {
            offer.destroy();
        }
    }
    fn read_transfer(&mut self) -> Option<PathBuf> {
        let t = self.transfer.as_mut()?;
        let mut buffer = [0; 8192];
        let path = match t.reader.read(&mut buffer) {
            Ok(0) => first_path(&t.bytes),
            Ok(n) if t.bytes.len() + n <= 65536 && Instant::now() < t.deadline => {
                t.bytes.extend_from_slice(&buffer[..n]);
                return None;
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ) && Instant::now() < t.deadline =>
            {
                return None;
            }
            _ => None,
        };
        if path.is_some() {
            t.offer.finish();
        }
        t.offer.destroy();
        self.transfer = None;
        path
    }
}

fn first_path(bytes: &[u8]) -> Option<PathBuf> {
    let uri = std::str::from_utf8(bytes)
        .ok()?
        .lines()
        .find(|s| !s.is_empty() && !s.starts_with('#'))?;
    url::Url::parse(uri).ok()?.to_file_path().ok()
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        s: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        else {
            return;
        };
        match interface.as_str() {
            "wl_data_device_manager" if version >= 3 => {
                s.manager = Some(registry.bind(name, 3, q, ()))
            }
            "wl_seat" => s.seats.push(registry.bind(name, 1, q, ())),
            _ => return,
        }
        if let Some(manager) = &s.manager {
            for seat in s.seats.drain(..) {
                manager.get_data_device(&seat, q, ());
            }
        }
    }
}
delegate_noop!(State: ignore wl_seat::WlSeat);
delegate_noop!(State: ignore wl_data_device_manager::WlDataDeviceManager);

impl Dispatch<Offer, ()> for State {
    fn event(
        s: &mut Self,
        offer: &Offer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_data_offer::Event::Offer{mime_type} if mime_type==MIME) {
            s.uris.push(offer.id());
        }
    }
}
impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
    event_created_child!(State, wl_data_device::WlDataDevice, [0 => (wl_data_offer::WlDataOffer, ())]);
    fn event(
        s: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_device::Event;
        match event {
            Event::Selection { id: Some(offer) } => {
                s.uris.retain(|id| id != &offer.id());
                offer.destroy();
            }
            Event::Enter {
                serial,
                surface,
                id,
                ..
            } => {
                if let Some(previous) = s.incoming.take() {
                    previous.destroy();
                }
                let Some(offer) = id else {
                    return;
                };
                let uri = s.uris.contains(&offer.id());
                s.uris.retain(|id| id != &offer.id());
                if s.active && uri && Some(surface.id()) == s.surface {
                    offer.accept(serial, Some(MIME.into()));
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                    s.incoming = Some(offer);
                } else {
                    offer.destroy();
                }
            }
            Event::Leave => {
                if let Some(offer) = s.incoming.take() {
                    offer.destroy();
                }
            }
            Event::Drop => {
                if let Some(offer) = s.incoming.take() {
                    s.receive(offer);
                }
            }
            _ => {}
        }
    }
}

#[test]
fn accepts_local_file_uris_and_ignores_comments() {
    assert_eq!(
        first_path(b"# drag\r\nfile:///tmp/cat%20photo.jpg\r\n"),
        Some(PathBuf::from("/tmp/cat photo.jpg"))
    );
    assert!(first_path(b"https://example.com/cat.jpg").is_none());
}
