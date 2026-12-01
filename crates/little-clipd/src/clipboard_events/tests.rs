//! A private Wayland compositor exercises offer identity and FD transfers.
use super::*;
use std::io::Read;
use wayland_protocols_wlr::data_control::v1::server::{
    zwlr_data_control_device_v1 as server_device, zwlr_data_control_manager_v1 as server_manager,
    zwlr_data_control_offer_v1 as server_offer, zwlr_data_control_source_v1 as server_source,
};
use wayland_server::{
    Client, DataInit, Dispatch as ServerDispatch, Display, DisplayHandle, GlobalDispatch, New,
    Resource, protocol::wl_seat as server_seat,
};

enum Change {
    Copy(Vec<u8>, String),
    Read(UnixStream),
    Replay(Vec<u8>),
    SupersedeUnattachedOffers,
}
struct Server {
    device: Option<server_device::ZwlrDataControlDeviceV1>,
    source: Option<server_source::ZwlrDataControlSourceV1>,
    publications: Arc<AtomicU64>,
    destroyed_offers: Arc<AtomicU64>,
}
#[derive(Clone)]
enum Data {
    External(Arc<[u8]>),
    Daemon(server_source::ZwlrDataControlSourceV1),
}
impl Server {
    fn offer(&mut self, handle: &DisplayHandle, data: Data, types: Vec<String>) {
        let offer = self.advertise(handle, data, types);
        self.device.as_ref().unwrap().selection(Some(&offer));
    }

    fn advertise(
        &self,
        handle: &DisplayHandle,
        data: Data,
        types: Vec<String>,
    ) -> server_offer::ZwlrDataControlOfferV1 {
        let device = self.device.as_ref().unwrap();
        let offer = device
            .client()
            .unwrap()
            .create_resource::<server_offer::ZwlrDataControlOfferV1, Data, Self>(handle, 1, data)
            .unwrap();
        device.data_offer(&offer);
        for mime in types {
            offer.offer(mime);
        }
        offer
    }
}
// Both advertised globals initialize their resource with stateless user data.
impl<I: Resource + 'static> GlobalDispatch<I, ()> for Server
where
    Self: ServerDispatch<I, ()>,
{
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<I>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        init.init(resource, ());
    }
}
impl ServerDispatch<server_seat::WlSeat, ()> for Server {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &server_seat::WlSeat,
        _: server_seat::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}
impl ServerDispatch<server_manager::ZwlrDataControlManagerV1, ()> for Server {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &server_manager::ZwlrDataControlManagerV1,
        request: server_manager::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        match request {
            server_manager::Request::GetDataDevice { id, .. } => {
                let device = init.init(id, ());
                device.selection(None);
                device.primary_selection(None);
                state.device = Some(device);
            }
            server_manager::Request::CreateDataSource { id } => {
                init.init(id, Mutex::new(Vec::<String>::new()));
            }
            _ => {}
        }
    }
}
impl ServerDispatch<server_device::ZwlrDataControlDeviceV1, ()> for Server {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &server_device::ZwlrDataControlDeviceV1,
        request: server_device::Request,
        _: &(),
        handle: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if let server_device::Request::SetSelection {
            source: Some(source),
        } = request
        {
            if let Some(old) = state.source.replace(source.clone()) {
                old.cancelled();
            }
            let types = source
                .data::<Mutex<Vec<String>>>()
                .unwrap()
                .lock()
                .unwrap()
                .clone();
            state.offer(handle, Data::Daemon(source), types);
            state.publications.fetch_add(1, Ordering::Release);
        }
    }
}
impl ServerDispatch<server_source::ZwlrDataControlSourceV1, Mutex<Vec<String>>> for Server {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &server_source::ZwlrDataControlSourceV1,
        request: server_source::Request,
        types: &Mutex<Vec<String>>,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if let server_source::Request::Offer { mime_type } = request {
            types.lock().unwrap().push(mime_type);
        }
    }
}
impl ServerDispatch<server_offer::ZwlrDataControlOfferV1, Data> for Server {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &server_offer::ZwlrDataControlOfferV1,
        request: server_offer::Request,
        data: &Data,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        match request {
            server_offer::Request::Receive { mime_type, fd } => match data {
                Data::External(bytes) => {
                    File::from(fd).write_all(bytes).unwrap();
                }
                Data::Daemon(source) => source.send(mime_type, fd.as_fd()),
            },
            server_offer::Request::Destroy => {
                state.destroyed_offers.fetch_add(1, Ordering::Release);
            }
            _ => {}
        }
    }
}
struct Fixture {
    changes: mpsc::Sender<Change>,
    publications: Arc<AtomicU64>,
    destroyed_offers: Arc<AtomicU64>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        // Disconnect the server command loop before joining it.
        let (replacement, _) = mpsc::channel();
        drop(std::mem::replace(&mut self.changes, replacement));
        self.worker.take().unwrap().join().unwrap();
    }
}
fn fixture() -> (Clipboard, watch::Receiver<Option<Arc<Incoming>>>, Fixture) {
    let (client, server) = UnixStream::pair().unwrap();
    let mut display = Display::<Server>::new().unwrap();
    let mut handle = display.handle();
    handle.insert_client(server, Arc::new(())).unwrap();
    handle.create_global::<Server, server_seat::WlSeat, ()>(1, ());
    handle.create_global::<Server, server_manager::ZwlrDataControlManagerV1, ()>(2, ());
    let (changes, receiver) = mpsc::channel();
    let publications = Arc::new(AtomicU64::new(0));
    let observed = publications.clone();
    let destroyed_offers = Arc::new(AtomicU64::new(0));
    let destroyed = Arc::clone(&destroyed_offers);
    let worker = std::thread::spawn(move || {
        let mut state = Server {
            device: None,
            source: None,
            publications: observed,
            destroyed_offers: destroyed,
        };
        loop {
            display.dispatch_clients(&mut state).unwrap();
            if state.device.is_some() {
                match receiver.try_recv() {
                    Ok(Change::Copy(bytes, mime)) => {
                        if let Some(source) = state.source.take() {
                            source.cancelled();
                        }
                        state.offer(&handle, Data::External(bytes.into()), vec![mime]);
                    }
                    Ok(Change::Replay(bytes)) => {
                        let source = state.source.take().unwrap();
                        let types = source
                            .data::<Mutex<Vec<String>>>()
                            .unwrap()
                            .lock()
                            .unwrap()
                            .clone();
                        source.cancelled();
                        state.offer(&handle, Data::External(bytes.into()), types);
                    }
                    Ok(Change::Read(fd)) => state
                        .source
                        .as_ref()
                        .unwrap()
                        .send("text/plain".into(), fd.as_fd()),
                    Ok(Change::SupersedeUnattachedOffers) => {
                        state.advertise(&handle, Data::External(Arc::new([])), Vec::new());
                        state.advertise(
                            &handle,
                            Data::External(Arc::new([])),
                            vec!["text/plain".into()],
                        );
                        let mut types: Vec<_> = (0..512)
                            .map(|index| format!("application/x-other-{index}"))
                            .collect();
                        types.push("image/png".into());
                        state.offer(&handle, Data::External(Arc::from(&b"new data"[..])), types);
                    }
                    Err(mpsc::TryRecvError::Disconnected) => break,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            display.flush_clients().unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
    });
    let (clipboard, selections) = Clipboard::spawn_on(move || {
        Connection::from_socket(client).map_err(|error| error.to_string())
    })
    .unwrap();
    (
        clipboard,
        selections,
        Fixture {
            changes,
            publications,
            destroyed_offers,
            worker: Some(worker),
        },
    )
}

#[tokio::test]
async fn abandoned_wayland_offers_are_destroyed_and_late_preferred_mime_is_used() {
    let (clipboard, mut selections, server) = fixture();
    selections.changed().await.unwrap();
    selections.borrow_and_update();
    server
        .changes
        .send(Change::SupersedeUnattachedOffers)
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), selections.changed())
        .await
        .unwrap()
        .unwrap();
    let incoming = selections.borrow_and_update().clone().unwrap();
    let (bytes, mime) = incoming.read().await.unwrap();
    assert_eq!(bytes, b"new data");
    assert_eq!(mime, "image/png");
    assert!(clipboard.barrier().await.unwrap());
    assert_eq!(server.destroyed_offers.load(Ordering::Acquire), 2);
}
async fn wait_for(mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn identical_external_offers_are_distinct_and_tagged_publications_do_not_echo() {
    let (clipboard, mut selections, server) = fixture();
    // The initial empty selection is a baseline, and never claims a pending copy.
    selections.changed().await.unwrap();
    assert!(selections.borrow_and_update().is_none());
    let bytes = b"same selection".to_vec();
    let mut previous = 0;
    for _ in 0..2 {
        server
            .changes
            .send(Change::Copy(bytes.clone(), "text/plain".into()))
            .unwrap();
        selections.changed().await.unwrap();
        let incoming = selections.borrow_and_update().clone().unwrap();
        assert!(!incoming.initial);
        assert!(incoming.serial > previous);
        assert_eq!(incoming.read().await.unwrap().0, bytes);
        previous = incoming.serial;
    }
    assert!(
        clipboard
            .publish(bytes.clone().into(), "text/plain;charset=utf-8".into())
            .await
            .unwrap()
    );
    selections.changed().await.unwrap();
    assert!(
        selections.borrow_and_update().is_none(),
        "daemon marker suppresses its own offer"
    );
    assert!(!clipboard.is_current(previous));
    let (mut reader, writer) = UnixStream::pair().unwrap();
    reader
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    server.changes.send(Change::Read(writer)).unwrap();
    let transferred = tokio::task::spawn_blocking(move || {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        bytes
    })
    .await
    .unwrap();
    assert_eq!(transferred, bytes);
    server.changes.send(Change::Replay(bytes.clone())).unwrap();
    selections.changed().await.unwrap();
    let replay = selections
        .borrow_and_update()
        .clone()
        .expect("retired source marker cannot suppress a later offer");
    assert_eq!(replay.read().await.unwrap().0, bytes);
    // A user copying bytes equal to the daemon's publication remains observable.
    server
        .changes
        .send(Change::Copy(bytes.clone(), "text/plain".into()))
        .unwrap();
    selections.changed().await.unwrap();
    let incoming = selections.borrow_and_update().clone().unwrap();
    assert_eq!(incoming.read().await.unwrap().0, bytes);
    assert_eq!(server.publications.load(Ordering::Acquire), 1);
    drop(clipboard);
}

#[tokio::test]
async fn delayed_restore_requires_the_same_external_selection_and_left_item() {
    use little_clip_core::{ClipItem, HandSide, SlotManager};

    let (clipboard, mut selections, server) = fixture();
    selections.changed().await.unwrap();
    selections.borrow_and_update();
    let left = ClipItem::from_text("old left");
    let mut manager = SlotManager::default();
    manager.push_to_hand(left.clone(), HandSide::Left);
    let mut ctx = super::super::tests::test_context(manager);
    Arc::get_mut(&mut ctx).unwrap().clipboard = Some(clipboard);

    let mut serials = Vec::new();
    for bytes in [b"routed".as_slice(), b"new desktop selection".as_slice()] {
        server
            .changes
            .send(Change::Copy(bytes.to_vec(), "text/plain".into()))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), selections.changed())
            .await
            .unwrap()
            .unwrap();
        let incoming = selections.borrow_and_update().clone().unwrap();
        assert_eq!(incoming.read().await.unwrap().0, bytes);
        serials.push(incoming.serial);
    }

    ctx.restore_os_clipboard_after_route(left.clone(), serials[0])
        .await;
    assert_eq!(server.publications.load(Ordering::Acquire), 0);

    let new_left = ClipItem::from_text("new left");
    ctx.manager
        .write()
        .await
        .push_to_hand(new_left.clone(), HandSide::Left);
    ctx.restore_os_clipboard_after_route(left, serials[1]).await;
    assert_eq!(server.publications.load(Ordering::Acquire), 0);

    ctx.restore_os_clipboard_after_route(new_left, serials[1])
        .await;
    assert_eq!(server.publications.load(Ordering::Acquire), 1);
}

#[tokio::test]
#[ignore = "use an isolated X server; this test changes its clipboard owner"]
async fn x11_guarded_publication_rejects_superseded_selection() {
    use x11rb::{
        connection::Connection as _,
        protocol::xproto::{ConnectionExt as _, CreateWindowAux, WindowClass},
    };

    let (connection, screen) = x11rb::connect(None).unwrap();
    let root = connection.setup().roots[screen].root;
    let selection = connection
        .intern_atom(false, b"CLIPBOARD")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let (clipboard, _selections) = Clipboard::spawn_x11().unwrap();
    assert!(clipboard.barrier().await.unwrap());
    let mut previous = clipboard.serial.load(Ordering::Acquire);
    let mut owners = Vec::new();
    for _ in 0..2 {
        let owner = connection.generate_id().unwrap();
        connection
            .create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                owner,
                root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_ONLY,
                x11rb::COPY_FROM_PARENT,
                &CreateWindowAux::new(),
            )
            .unwrap()
            .check()
            .unwrap();
        connection
            .set_selection_owner(owner, selection, x11rb::CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap();
        wait_for(|| !clipboard.is_current(previous)).await;
        previous = clipboard.serial.load(Ordering::Acquire);
        owners.push((owner, previous));
    }

    let mime = "text/plain".to_string();
    let bytes: Arc<[u8]> = Arc::from(b"guarded".as_slice());
    let (current_owner, current_serial) = owners[1];
    assert!(
        !clipboard
            .publish_if_current(Arc::clone(&bytes), mime.clone(), owners[0].1)
            .await
            .unwrap()
    );
    assert_eq!(
        connection
            .get_selection_owner(selection)
            .unwrap()
            .reply()
            .unwrap()
            .owner,
        current_owner
    );
    assert!(
        clipboard
            .publish_if_current(bytes, mime, current_serial)
            .await
            .unwrap()
    );
    assert_ne!(
        connection
            .get_selection_owner(selection)
            .unwrap()
            .reply()
            .unwrap()
            .owner,
        current_owner
    );
}

#[tokio::test]
async fn repeated_identical_text_and_images_claim_only_new_routes() {
    use little_clip_core::{ClipPayload, HandSide, SlotManager, ipc::ClipboardRouteStatus};
    let (clipboard, selections, server) = fixture();
    let mut ctx = super::super::tests::test_context(SlotManager::default());
    Arc::get_mut(&mut ctx).unwrap().clipboard = Some(clipboard);
    let watcher = tokio::spawn(super::super::watch_clipboard_events(
        ctx.clone(),
        selections,
    ));
    wait_for(|| {
        ctx.clipboard
            .as_ref()
            .unwrap()
            .serial
            .load(Ordering::Acquire)
            > 0
    })
    .await;
    let mut png = Vec::new();
    image_fixture(&mut png);
    for (bytes, mime) in [(b"equal text".to_vec(), "text/plain"), (png, "image/png")] {
        let matches = |item: &little_clip_core::ClipItem| match &item.payload {
            ClipPayload::Text(text) => text.as_bytes() == bytes,
            ClipPayload::Image { bytes: found, .. } => found == &bytes,
            _ => false,
        };
        server
            .changes
            .send(Change::Copy(bytes.clone(), mime.into()))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if ctx.manager.read().await.left_hand().is_some_and(&matches) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        let id = uuid::Uuid::new_v4();
        let response = ctx
            .arm_clipboard_route(Some(id), HandSide::Right, 10_000, false)
            .await;
        assert!(matches!(
            response,
            little_clip_core::ipc::IpcResponse::ClipboardRoute {
                status: ClipboardRouteStatus::Pending,
                ..
            }
        ));
        let own = ctx.manager.read().await.left_hand().unwrap().clone();
        super::super::copy_to_os_clipboard(&own, &ctx).await;
        assert!(ctx.clipboard.as_ref().unwrap().barrier().await.unwrap());
        assert_eq!(
            ctx.route_next_clipboard
                .read()
                .await
                .status(id, tokio::time::Instant::now()),
            ClipboardRouteStatus::Pending
        );
        server
            .changes
            .send(Change::Copy(bytes.clone(), mime.into()))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if ctx
                    .route_next_clipboard
                    .read()
                    .await
                    .status(id, tokio::time::Instant::now())
                    == ClipboardRouteStatus::Claimed
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if ctx.manager.read().await.right_hand().is_some_and(&matches) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    }
    watcher.abort();
    let _ = watcher.await;
    for slot in little_clip_core::SlotId::all() {
        if let Some(item) = ctx.manager.read().await.get(slot)
            && let ClipPayload::Image {
                path: Some(path), ..
            } = &item.payload
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn image_fixture(bytes: &mut Vec<u8>) {
    // A real one-pixel PNG, copied through the protocol and ordinary image reader.
    bytes.extend_from_slice(&[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 8, 215, 99, 248, 207, 192, 240, 31,
        0, 5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ]);
}

#[tokio::test]
async fn a_lost_selection_connection_rejects_new_routes() {
    use little_clip_core::{HandSide, SlotManager, ipc::IpcResponse};
    let (clipboard, mut selections, server) = fixture();
    assert!(clipboard.barrier().await.unwrap());
    let mut ctx = super::super::tests::test_context(SlotManager::default());
    Arc::get_mut(&mut ctx).unwrap().clipboard = Some(clipboard);
    drop(server);
    while selections.changed().await.is_ok() {
        selections.borrow_and_update();
    }
    let response = ctx
        .arm_clipboard_route(Some(uuid::Uuid::new_v4()), HandSide::Right, 2000, false)
        .await;
    assert!(matches!(response, IpcResponse::Error { .. }));
}

#[tokio::test]
async fn routes_are_claimed_while_a_native_transfer_is_still_waiting() {
    use little_clip_core::{HandSide, SlotManager, ipc::ClipboardRouteStatus};
    use tokio::time::{Instant, timeout};
    let (commands, _) = mpsc::sync_channel(1);
    let serial = Arc::new(AtomicU64::new(1));
    let mut ctx = super::super::tests::test_context(SlotManager::default());
    Arc::get_mut(&mut ctx).unwrap().clipboard = Some(Clipboard {
        commands,
        wakeup: None,
        serial: Arc::clone(&serial),
    });
    let (selection, incoming) = watch::channel(None);
    let watcher_ctx = Arc::clone(&ctx);
    let watcher = tokio::spawn(async move {
        super::super::capture_native_clipboard_events(&watcher_ctx, incoming).await;
    });
    let publish = |serial| {
        let ctx = &ctx;
        let selection = &selection;
        let request = uuid::Uuid::new_v4();
        async move {
            ctx.route_next_clipboard.write().await.install(
                Some(request),
                HandSide::Right,
                Instant::now() + Duration::from_secs(4),
                false,
            );
            let (send, receive) = oneshot::channel();
            let offer = Arc::new(Incoming {
                serial,
                observed: Instant::now(),
                initial: false,
                mime: "text/plain".into(),
                reader: Mutex::new(Some(IncomingReader::X11(receive))),
            });
            selection.send_replace(Some(Arc::clone(&offer)));
            (request, send, offer)
        }
    };
    let (first_id, first, first_offer) = publish(1).await;
    timeout(Duration::from_secs(2), async {
        while first_offer.reader.lock().unwrap().is_some() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        ctx.route_next_clipboard
            .write()
            .await
            .cancel(first_id, Instant::now()),
        ClipboardRouteStatus::Claimed
    );

    serial.store(2, Ordering::Release);
    let (second_id, second, _) = publish(2).await;
    timeout(Duration::from_secs(2), async {
        while ctx
            .route_next_clipboard
            .read()
            .await
            .status(second_id, Instant::now())
            != ClipboardRouteStatus::Claimed
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(ctx.manager.read().await.right_hand().is_none());
    first.send(Ok(b"superseded clipboard".to_vec())).unwrap();
    second.send(Ok(b"current clipboard".to_vec())).unwrap();
    drop(selection);
    timeout(Duration::from_secs(2), watcher)
        .await
        .unwrap()
        .unwrap();
    let manager = ctx.manager.read().await;
    assert!(manager.left_hand().is_none());
    assert_eq!(
        manager
            .right_hand()
            .and_then(little_clip_core::ClipItem::to_clipboard_text)
            .as_deref(),
        Some("current clipboard")
    );
}

#[tokio::test]
async fn poisoned_selection_state_reports_a_read_failure_instead_of_panicking() {
    let incoming = Incoming {
        serial: 1,
        observed: tokio::time::Instant::now(),
        initial: false,
        mime: "text/plain".into(),
        reader: Mutex::new(None),
    };
    assert!(
        std::panic::catch_unwind(|| {
            let _guard = incoming.reader.lock().unwrap();
            panic!("simulate a selection-state failure");
        })
        .is_err()
    );
    assert_eq!(
        incoming.read().await.unwrap_err(),
        "Clipboard selection state is unavailable"
    );
}

#[tokio::test]
async fn compatibility_tool_reads_publish_only_complete_successful_output() {
    use little_clip_core::CommandRequest;
    let request = || CommandRequest::new("/bin/sh").args(["-c", "printf complete"]);
    assert_eq!(
        read_with_tool(request(), 32).await,
        Some(b"complete".to_vec())
    );
    assert!(read_with_tool(request(), 3).await.is_none());
    assert!(
        read_with_tool(
            CommandRequest::new("/bin/sh").args(["-c", "printf partial; exit 1"]),
            32
        )
        .await
        .is_none()
    );
    assert!(
        read_with_tool(
            CommandRequest::new("/definitely/missing/clipboard-adapter"),
            32
        )
        .await
        .is_none()
    );
}
