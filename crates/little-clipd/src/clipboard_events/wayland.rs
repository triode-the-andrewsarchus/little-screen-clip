//! Wayland `wlr-data-control` clipboard event watcher and publisher.

use super::{Command, Incoming, IncomingReader, Request, TRANSFER_TIMEOUT, mime_priority};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
};
use tokio::sync::{Semaphore, oneshot, watch};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    backend::ObjectId,
    delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_callback, wl_registry, wl_seat},
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1 as device, zwlr_data_control_manager_v1 as manager,
    zwlr_data_control_offer_v1 as offer, zwlr_data_control_source_v1 as source,
};

enum Sync {
    Acknowledge(oneshot::Sender<()>),
    MarkSelectionChecked(Arc<AtomicBool>),
}

type SyncData = Mutex<Option<Sync>>;

struct PendingPublication {
    serial: u64,
    bytes: Arc<[u8]>,
    mime: String,
    reply: oneshot::Sender<()>,
    checked: Arc<AtomicBool>,
}

const MARKER_PREFIX: &str = "application/x-little-screen-clip-";
const MAX_MIME_BYTES: usize = 1024;

struct PendingOffer {
    proxy: offer::ZwlrDataControlOfferV1,
    preferred: Option<(u8, String)>,
    own_source: Option<ObjectId>,
}

pub(super) fn spawn_on(
    connect: impl FnOnce() -> Result<Connection, String> + Send + 'static,
    requests: mpsc::Receiver<Request>,
    selection: watch::Sender<Option<Arc<Incoming>>>,
    serial: Arc<AtomicU64>,
    runtime: tokio::runtime::Handle,
) -> io::Result<()> {
    std::thread::Builder::new()
        .name("clipboard-events".into())
        .spawn(move || {
            if let Err(error) = connect()
                .map_err(|error| -> Box<dyn std::error::Error> { error.into() })
                .and_then(|connection| run(connection, requests, selection, serial, runtime))
            {
                tracing::warn!(%error, "Wayland clipboard event connection stopped");
            }
        })?;
    Ok(())
}

struct State {
    manager: manager::ZwlrDataControlManagerV1,
    device: device::ZwlrDataControlDeviceV1,
    selection: watch::Sender<Option<Arc<Incoming>>>,
    serial: Arc<AtomicU64>,
    own_markers: HashMap<ObjectId, String>,
    pending_offer: Option<PendingOffer>,
    current: Option<offer::ZwlrDataControlOfferV1>,
    initialized: bool,
    finished: bool,
    runtime: tokio::runtime::Handle,
    writes: Arc<Semaphore>,
    pending_publication: Option<PendingPublication>,
}

fn run(
    connection: Connection,
    requests: mpsc::Receiver<Request>,
    selection: watch::Sender<Option<Arc<Incoming>>>,
    serial: Arc<AtomicU64>,
    runtime: tokio::runtime::Handle,
) -> Result<(), Box<dyn std::error::Error>> {
    let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
    let qh = queue.handle();
    let manager: manager::ZwlrDataControlManagerV1 = globals.bind(&qh, 1..=2, ())?;
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ())?;
    let device = manager.get_data_device(&seat, &qh, ());
    let mut state = State {
        manager,
        device,
        selection,
        serial,
        own_markers: HashMap::new(),
        pending_offer: None,
        current: None,
        initialized: false,
        finished: false,
        runtime,
        writes: Arc::new(Semaphore::new(8)),
        pending_publication: None,
    };
    loop {
        queue.dispatch_pending(&mut state)?;
        if state.finished {
            return Err("Clipboard seat retired".into());
        }
        if !state.process_requests(&requests, &connection, &qh) {
            return Ok(());
        }
        connection.flush()?;
        let Some(read) = queue.prepare_read() else {
            continue;
        };
        let ready = {
            let descriptor = read.connection_fd();
            let mut fds = [rustix::event::PollFd::new(
                &descriptor,
                rustix::event::PollFlags::IN,
            )];
            rustix::event::poll(
                &mut fds,
                Some(&rustix::event::Timespec {
                    tv_sec: 0,
                    tv_nsec: 25_000_000,
                }),
            )
        };
        match ready {
            Ok(0) | Err(rustix::io::Errno::INTR) => {}
            Ok(_) => {
                read.read()?;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

impl State {
    fn take_offer(
        &mut self,
        expected: Option<&offer::ZwlrDataControlOfferV1>,
    ) -> Option<PendingOffer> {
        let pending = self.pending_offer.take()?;
        if expected == Some(&pending.proxy) {
            return Some(pending);
        }
        pending.proxy.destroy();
        None
    }

    fn process_requests(
        &mut self,
        requests: &mpsc::Receiver<Request>,
        connection: &Connection,
        qh: &QueueHandle<Self>,
    ) -> bool {
        if let Some(request) = self.pending_publication.take()
            && !request.reply.is_closed()
        {
            if !request.checked.load(Ordering::Relaxed) {
                self.pending_publication = Some(request);
                return true;
            }
            // The protocol has no conditional set. Drain the events queued by
            // the round trip before checking the selection and publishing.
            if self.serial.load(Ordering::Acquire) == request.serial {
                self.publish(qh, request.bytes, request.mime);
                let sync = Sync::Acknowledge(request.reply);
                connection.display().sync(qh, Mutex::new(Some(sync)));
            }
        }
        while self.pending_publication.is_none() {
            let request = match requests.try_recv() {
                Ok(request) => request,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => return false,
            };
            if request.reply.is_closed() {
                continue;
            }
            let sync = match request.command {
                Command::Publish {
                    bytes,
                    mime,
                    expected_selection: Some(serial),
                } => {
                    let checked = Arc::new(AtomicBool::new(false));
                    self.pending_publication = Some(PendingPublication {
                        serial,
                        bytes,
                        mime,
                        reply: request.reply,
                        checked: Arc::clone(&checked),
                    });
                    Sync::MarkSelectionChecked(checked)
                }
                Command::Publish {
                    bytes,
                    mime,
                    expected_selection: None,
                } => {
                    self.publish(qh, bytes, mime);
                    Sync::Acknowledge(request.reply)
                }
                Command::Barrier => Sync::Acknowledge(request.reply),
            };
            connection.display().sync(qh, Mutex::new(Some(sync)));
        }
        true
    }

    fn publish(&mut self, qh: &QueueHandle<Self>, bytes: Arc<[u8]>, mime: String) {
        let source = self.manager.create_data_source(qh, bytes);
        let utf8 = mime == "text/plain;charset=utf-8";
        source.offer(mime);
        if utf8 {
            source.offer("text/plain".into());
            source.offer("UTF8_STRING".into());
        }
        let marker = format!("{MARKER_PREFIX}{}", uuid::Uuid::new_v4());
        source.offer(marker.clone());
        self.own_markers.insert(source.id(), marker);
        self.device.set_selection(Some(&source));
    }
}

impl Dispatch<device::ZwlrDataControlDeviceV1, ()> for State {
    event_created_child!(State, device::ZwlrDataControlDeviceV1, [0 => (offer::ZwlrDataControlOfferV1, ())]);
    fn event(
        state: &mut Self,
        _: &device::ZwlrDataControlDeviceV1,
        event: device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            device::Event::DataOffer { id } => {
                // The MIME events and the selection follow their data offer.
                // Any earlier unattached object has been superseded.
                state.take_offer(None);
                state.pending_offer = Some(PendingOffer {
                    proxy: id,
                    preferred: None,
                    own_source: None,
                });
            }
            device::Event::Selection { id } => {
                if let Some(old) = state.current.take() {
                    old.destroy();
                }
                let serial = state.serial.fetch_add(1, Ordering::AcqRel) + 1;
                let initial = !std::mem::replace(&mut state.initialized, true);
                let pending = state.take_offer(id.as_ref());
                let incoming = pending.and_then(|offer| {
                    if offer
                        .own_source
                        .is_some_and(|source| state.own_markers.contains_key(&source))
                    {
                        return None;
                    }
                    let (_, mime) = offer.preferred?;
                    let (reader, writer) = UnixStream::pair().ok()?;
                    offer.proxy.receive(mime.clone(), writer.as_fd());
                    Some(Arc::new(Incoming {
                        serial,
                        observed: tokio::time::Instant::now(),
                        initial,
                        mime,
                        reader: Mutex::new(Some(IncomingReader::Wayland(reader))),
                    }))
                });
                state.current = id;
                state.selection.send_replace(incoming);
            }
            device::Event::PrimarySelection { id } => {
                state.take_offer(id.as_ref());
                if let Some(offer) = id {
                    offer.destroy();
                }
            }
            device::Event::Finished => state.finished = true,
            _ => {}
        }
    }
}

impl Dispatch<offer::ZwlrDataControlOfferV1, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &offer::ZwlrDataControlOfferV1,
        event: offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let offer::Event::Offer { mime_type } = event else {
            return;
        };
        let Some(pending) = state
            .pending_offer
            .as_mut()
            .filter(|pending| &pending.proxy == proxy)
        else {
            return;
        };
        if mime_type.len() > MAX_MIME_BYTES {
            return;
        }
        // Keep the best MIME across the whole announcement plus any active
        // self-copy marker, even when either arrives after many other formats.
        if mime_type.starts_with(MARKER_PREFIX)
            && let Some((source, _)) = state
                .own_markers
                .iter()
                .find(|(_, marker)| **marker == mime_type)
        {
            pending.own_source = Some(source.clone());
        }
        let priority = mime_priority(&mime_type);
        if pending
            .preferred
            .as_ref()
            .is_none_or(|(best, _)| priority < *best)
        {
            pending.preferred = Some((priority, mime_type));
        }
    }
}

impl Dispatch<source::ZwlrDataControlSourceV1, Arc<[u8]>> for State {
    fn event(
        state: &mut Self,
        source: &source::ZwlrDataControlSourceV1,
        event: source::Event,
        bytes: &Arc<[u8]>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            source::Event::Cancelled => {
                state.own_markers.remove(&source.id());
                source.destroy();
            }
            source::Event::Send { fd, .. } => {
                let Ok(permit) = state.writes.clone().try_acquire_owned() else {
                    return;
                };
                let bytes = bytes.clone();
                state.runtime.spawn(async move {
                    let _permit = permit;
                    let _ =
                        tokio::time::timeout(TRANSFER_TIMEOUT, write_selection(fd, &bytes)).await;
                });
            }
            _ => {}
        }
    }
}

async fn write_selection(fd: OwnedFd, mut bytes: &[u8]) -> io::Result<()> {
    // SAFETY: fd is owned and valid. Only its file-status flags are changed.
    if let Err(error) = rustix::fs::fcntl_getfl(&fd)
        .and_then(|flags| rustix::fs::fcntl_setfl(&fd, flags | rustix::fs::OFlags::NONBLOCK))
    {
        return Err(error.into());
    }
    // SAFETY: AsyncFd owns this nonblocking file until registration is removed.
    // It is never closed or replaced through an alias while registered.
    let fd = unsafe { tokio::io::unix::AsyncFd::register(File::from(fd))? };
    while !bytes.is_empty() {
        let mut ready = fd.writable().await?;
        if let Ok(result) = ready.try_io(|inner| inner.get_ref().write(bytes)) {
            let written = result?;
            if written == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            bytes = &bytes[written..];
        }
    }
    Ok(())
}

impl Dispatch<wl_callback::WlCallback, SyncData> for State {
    fn event(
        _: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        sync: &SyncData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // The option only owns pending work, so taking it is
        // safe even if an earlier callback panicked while holding the guard.
        let sync = sync
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        match sync {
            Some(Sync::Acknowledge(reply)) => {
                let _ = reply.send(());
            }
            Some(Sync::MarkSelectionChecked(checked)) => checked.store(true, Ordering::Relaxed),
            None => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore manager::ZwlrDataControlManagerV1);
delegate_noop!(State: ignore wl_seat::WlSeat);
