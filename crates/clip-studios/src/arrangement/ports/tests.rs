use super::*;
use std::time::Duration;

fn idle_ports() -> (Ports, SyncSender<(usize, InputEvent)>) {
    let (tx, input) = mpsc::sync_channel(INPUT_CAPACITY);
    let ports = Ports {
        shared: Arc::new(Shared::default()),
        thread: thread::current(),
        input,
    };
    (ports, tx)
}

fn ready_output(ports: &Ports) {
    ports.shared.state.lock().unwrap().status.output = Some(OutputPort::Osc(9123));
}

#[test]
fn counts_dropped_input_and_excludes_stale_events_after_a_port_change() {
    let (ports, tx) = idle_ports();
    let mut sink = InputSink {
        shared: ports.shared.clone(),
        tx,
        revision: 0,
    };
    let at = Instant::now();
    for _ in 0..INPUT_CAPACITY + 1 {
        sink.receive(at, &[0x91, 60, 100]);
    }
    sink.receive(at, &[0xf0; MAX_MESSAGE + 1]);
    assert_eq!(ports.take_dropped_input(), 2);
    assert_eq!(ports.take_dropped_input(), 0);
    let captured = ports.drain_input();
    assert_eq!(captured.len(), INPUT_CAPACITY);
    assert_eq!(captured[0].at, at);
    assert_eq!(captured[0].bytes, [0x91, 60, 100]);

    sink.receive(at, &[0xc0, 3]);
    ports.set_input(Some(InputPort::Osc(9123))).unwrap();
    sink.receive(at, &[0xc0, 4]);
    sink.revision = 1;
    sink.receive(at, &[0xc0, 5]);
    let captured = ports.drain_input();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].bytes, [0xc0, 5]);
}

#[test]
fn schedules_in_deadline_then_submission_order_and_never_early() {
    let (ports, _) = idle_ports();
    ready_output(&ports);
    let start = Instant::now();
    let early = start + Duration::from_millis(5);
    let late = early + Duration::from_millis(5);
    ports
        .schedule(vec![(late, vec![0xc1, 1]), (early, vec![0xe2, 0, 64])])
        .unwrap();
    ports.schedule(vec![(late, vec![0xc1, 2])]).unwrap();
    let mut state = ports.shared.state.lock().unwrap();
    assert!(matches!(state.pop_due(start), Err(Some(at)) if at == early));
    for (at, message) in [
        (early, &[0xe2, 0, 64][..]),
        (late, &[0xc1, 1][..]),
        (late, &[0xc1, 2][..]),
    ] {
        assert_eq!(&*state.pop_due(at).unwrap().bytes, message);
    }
    assert_eq!(state.scheduled_bytes, 0);
}

#[test]
fn silence_does_not_need_space_in_a_full_schedule() {
    let (ports, _) = idle_ports();
    ready_output(&ports);
    let at = Instant::now();
    ports
        .schedule(vec![(at, vec![0x90, 60, 100]); OUTPUT_CAPACITY])
        .unwrap();
    assert!(ports.schedule(vec![(at, vec![0x80, 60, 0])]).is_err());
    ports.silence();
    assert_eq!(ports.shared.schedule_revision.load(Ordering::Acquire), 1);
    assert!(ports.shared.state.lock().unwrap().schedule.is_empty());
    assert!(ports.schedule(vec![(at, vec![0x80, 60, 0])]).is_ok());
}

#[test]
fn sysex_requires_connection_specific_approval_and_a_complete_packet() {
    let (ports, _) = idle_ports();
    let at = Instant::now();
    let sysex = || (at, vec![0xf0, 0x7d, 0xf7]);
    ports.set_sysex_allowed(true);
    assert!(!ports.sysex_allowed());
    ready_output(&ports);
    // A rejected SysEx batch must never enqueue just some of its messages.
    assert!(ports.schedule(vec![(at, vec![0xc0, 3]), sysex()]).is_err());
    assert!(ports.shared.state.lock().unwrap().schedule.is_empty());
    ports.set_sysex_allowed(true);
    assert!(ports.sysex_allowed());
    assert!(ports.schedule(vec![(at, vec![0xf0, 0x7d])]).is_err());
    ports.schedule(vec![sysex(), sysex()]).unwrap();
    let first = ports.shared.state.lock().unwrap().pop_due(at).unwrap();

    ports.set_sysex_allowed(false);
    {
        let state = ports.shared.state.lock().unwrap();
        assert!(state.schedule.is_empty());
        assert_eq!(state.scheduled_bytes, 0);
    }
    ports.set_sysex_allowed(true);
    assert_ne!(
        first.sysex_approval,
        Some(ports.shared.sysex_approval.load(Ordering::Acquire))
    );
    ports.schedule(vec![sysex()]).unwrap();
    ports.set_output(Some(OutputPort::Osc(9124))).unwrap();
    assert!(!ports.sysex_allowed());
    assert!(ports.status().output.is_none());
    assert!(ports.shared.state.lock().unwrap().schedule.is_empty());
}

#[test]
fn round_trips_osc_midi_and_padded_sysex_without_sockets() {
    for bytes in [
        &[0x92, 60, 100][..],
        &[0xc5, 42],
        &[0xd3, 90],
        &[0xe9, 6, 64],
    ] {
        let packet = osc::encode_midi(bytes);
        assert_eq!(osc::decode(&packet), Some(bytes));
        assert_eq!(&packet[..12], b"/midi\0\0\0,m\0\0");
        assert_eq!(packet[12], 0);
    }
    let bytes = [0xf0, 0x7d, 0xf7];
    let packet = osc::encode_sysex(&bytes);
    assert_eq!(&packet[12..], &[0, 0, 0, 3, 0xf0, 0x7d, 0xf7, 0]);
    assert_eq!(osc::decode(&packet), Some(bytes.as_slice()));
    assert_eq!(osc::decode(&packet[..packet.len() - 1]), None);
    let mut invalid = packet;
    invalid[19] = 1;
    assert_eq!(osc::decode(&invalid), None);
    assert_eq!(osc::decode(b"#bundle\0"), None);
}

#[test]
fn idle_worker_shuts_down_without_opening_any_ports() {
    let ports = Ports::new().unwrap();
    let shared = ports.shared.clone();
    let status = ports.status();
    assert!(status.inputs.is_empty());
    assert!(status.outputs.is_empty());
    assert!(status.input.is_none());
    assert!(status.output.is_none());
    drop(ports);
    let until = Instant::now() + Duration::from_secs(2);
    while Arc::strong_count(&shared) != 1 {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn dropped_playhead_cannot_stop_or_write_to_a_new_run() {
    let (ports, _) = idle_ports();
    ready_output(&ports);
    let first = ports.lease();
    ports.silence();
    let now = Instant::now();
    ports.schedule(vec![(now, vec![0x91, 42, 10])]).unwrap();
    assert!(first.schedule(vec![(now, vec![0xc0, 4])]).is_err());
    first.silence();
    assert_eq!(
        &*ports
            .shared
            .state
            .lock()
            .unwrap()
            .pop_due(now)
            .unwrap()
            .bytes,
        &[0x91, 42, 10]
    );
}

#[test]
fn loopback_transports_channel_messages_and_only_authorized_sysex() {
    // Reserve a free loopback port without depending on a fixed test port.
    let local = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let port = local.local_addr().unwrap().port();
    let ports = Ports::new().unwrap();
    drop(local);
    ports.set_input(Some(InputPort::Osc(port))).unwrap();
    ports.set_output(Some(OutputPort::Osc(port))).unwrap();
    let until = Instant::now() + Duration::from_secs(3);
    while ports.status().input.is_none() || ports.status().output.is_none() {
        assert!(Instant::now() < until, "{:?}", ports.status());
        thread::sleep(Duration::from_millis(1));
    }
    let old = ports.lease();
    let sysex = vec![0xf0, 0x7d, 13, 0xf7];
    ports.set_sysex_allowed(true);
    assert!(old.schedule(vec![(Instant::now(), sysex.clone())]).is_err());
    let messages = [
        vec![0xc3, 5],
        vec![0x92, 60, 93],
        vec![0xe2, 99, 51],
        sysex,
        vec![0x82, 60, 90],
    ];
    let start = Instant::now();
    ports
        .schedule(messages.iter().map(|m| (start, m.clone())).collect())
        .unwrap();
    let mut received = vec![];
    while received.len() < messages.len() {
        assert!(Instant::now() < until, "{:?}", ports.status());
        received.extend(ports.drain_input().into_iter().map(|event| event.bytes));
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(received, messages);
}

#[test]
fn render_ahead_waits_for_device_then_spaces_offsets_and_revokes_pending_sysex() {
    let (ports, _) = idle_ports();
    ready_output(&ports);
    ports.set_sysex_allowed(true);
    let (mut stamps, mut packets) = ports.lease().attach(48000).unwrap();
    let pc = vec![0xc0, 12];
    packets
        .push(vec![(0, vec![0xf0, 0x7d, 0xf7]), (240, pc.clone())])
        .unwrap();
    let pop = || {
        ports
            .shared
            .state
            .lock()
            .unwrap()
            .blocks
            .as_mut()
            .unwrap()
            .next()
    };
    assert!(pop().is_none());
    let now = Instant::now();
    ports.set_sysex_allowed(false);
    ports.set_sysex_allowed(true);
    stamps.push(now).unwrap();
    pop().unwrap().send(ports.shared.clone()).unwrap();
    let mut state = ports.shared.state.lock().unwrap();
    let due = now + Duration::from_millis(5);
    assert!(matches!(state.pop_due(now),Err(Some(t)) if t==due));
    assert_eq!(&*state.pop_due(due).unwrap().bytes, &pc);
    assert!(state.schedule.is_empty());
}

#[test]
fn monitoring_is_independent_revocable_and_does_not_feed_sysex() {
    let (ports, tx) = idle_ports();
    ports.shared.state.lock().unwrap().status.input = Some(InputPort::Osc(9127));
    let sink = InputSink {
        shared: ports.shared.clone(),
        tx,
        revision: 0,
    };
    let mut first = ports.monitor_tap().unwrap();
    let at = Instant::now();
    sink.receive(at, &[0xc1, 17]);
    sink.receive(at, &[0xf0, 0x03, 0xf7]);
    sink.receive(at, &[0x91, 66, 127]);
    let mut received = vec![];
    assert!(
        first
            .drain(|msg| {
                received.push(msg.to_vec());
                Ok(())
            })
            .unwrap()
    );
    assert_eq!(received, [vec![0xc1, 17], vec![0x91, 66, 127]]);
    assert_eq!(ports.drain_input().len(), 3);
    sink.receive(at, &[0x81, 66, 0]);
    let mut next = ports.monitor_tap().unwrap();
    assert!(!first.drain(|_| panic!("stale arm")).unwrap());
    assert!(next.drain(|_| panic!("event from previous track")).unwrap());
    for _ in 0..=INPUT_CAPACITY {
        sink.receive(at, &[0xb1, 1, 0]);
        ports.drain_input();
    }
    assert!(next.drain(|_| panic!("queue lost data")).is_err());
    assert_eq!(ports.take_dropped_input(), 0);
    let mut last = ports.monitor_tap().unwrap();
    sink.receive(at, &[0x92, 60, 73]);
    ports.set_input(None).unwrap();
    assert!(!last.drain(|_| panic!("stale port")).unwrap());
}
