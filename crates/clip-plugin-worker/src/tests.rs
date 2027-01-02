use super::*;
use audio::Stream;
use serde_json::json;

fn read(mut extra: serde_json::Value) -> Result<Request> {
    if extra.get("path").is_none() {
        extra["path"] = json!("/plugin/test.clap");
    }
    request(format!("{extra}\n").as_bytes())
}

fn reply(req: &Request) -> Reply {
    Reply {
        name: "test".into(),
        inputs: 1,
        outputs: 1,
        midi: true,
        ara: false,
        parameters: vec![Parameter {
            id: 77,
            name: "Gain".into(),
            min: -3.,
            max: 3.,
            default: 0.,
        }],
        frames: req.frames,
        latency: 0,
    }
}

#[test]
fn header_is_bounded_and_only_accepts_mounted_paths() {
    let mut oversized = vec![b' '; HEADER_BYTES];
    oversized.extend_from_slice(b"{\"path\":\"/plugin/test.clap\"}\n");
    assert!(request(&oversized[..]).is_err());
    for extra in [
        json!({"path":"/other/test.clap"}),
        json!({"path":"/plugin/../test.clap"}),
        json!({"rate":192001}),
        json!({"tempo":0}),
        json!({"frames":2,"position":i64::MAX}),
        json!({"frames":2,"locks":[[1,77,0.],[0,77,0.]]}),
        json!({"frames":2,"locks":[[2,77,1.]]}),
        json!({"frames":16777217}),
        json!({"midi":[[0,144,60,127]]}),
        json!({"frames":1,"midi":[[0,144,60,128]]}),
        json!({"frames":2,"midi":[[1,144,60,127],[0,128,60,0]]}),
        json!({"parameters": vec![(0,1.); PARAM_LIMIT+1]}),
    ] {
        assert!(read(extra).is_err());
    }
}

#[test]
fn parameter_ids_and_native_ranges_are_checked_before_setting() {
    for params in [json!([[1, 2.0]]), json!([[77, 4.0]])] {
        let req = read(json!({"parameters":params})).unwrap();
        assert!(
            reply(&req)
                .configure(&req, |_, _| panic!("invalid control reached plug-in"))
                .is_err()
        );
    }
    let req = read(json!({"parameters":[[77,-2.5]]})).unwrap();
    let mut seen = None;
    reply(&req)
        .configure(&req, |id, value| {
            seen = Some((id, value));
            Ok(())
        })
        .unwrap();
    assert_eq!(seen, Some((77, -2.5)));
}

#[test]
fn probe_runs_silent_block_and_returns_header_only() {
    let req = read(json!({})).unwrap();
    let mut out = Vec::new();
    Stream {
        req: &req,
        input: &mut io::empty(),
        out: &mut out,
        started: &mut false,
    }
    .render(reply(&req), |block, _, _, _, _| {
        assert_eq!(block.channel(0), [0.; BLOCK]);
        Ok(37)
    })
    .unwrap();
    let line: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(line["latency"], 37);
    assert_eq!(line["frames"], 0);
}

#[test]
fn mono_downmix_and_note_events_survive_a_short_final_block() {
    let req = read(json!({"frames":513,"midi":[[511,145,60,99],[512,129,60,0]]})).unwrap();
    let stereo = [0.75f32.to_le_bytes(), 0.25f32.to_le_bytes()]
        .concat()
        .repeat(req.frames);
    let mut out = Vec::new();
    Stream {
        req: &req,
        input: &mut stereo.as_slice(),
        out: &mut out,
        started: &mut false,
    }
    .render(reply(&req), |block, start, events, _, _| {
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0 - start, if start == 0 { 511 } else { 0 });
        for x in block.channel_mut(0) {
            *x *= 0.5;
        }
        Ok(0)
    })
    .unwrap();
    let start = out.iter().position(|b| *b == b'\n').unwrap() + 1;
    assert_eq!(&out[start..], 0.25f32.to_le_bytes().repeat(req.frames * 2));
}

#[test]
fn reject_short_input_and_nonfinite_samples() {
    let req = read(json!({"frames":1})).unwrap();
    for (input, sample) in [
        (vec![0; 7], 0.),
        (f32::NAN.to_le_bytes().repeat(2), 0.),
        (vec![0; 8], f32::INFINITY),
    ] {
        let mut out = Vec::new();
        let result = Stream {
            req: &req,
            input: &mut input.as_slice(),
            out: &mut out,
            started: &mut false,
        }
        .render(reply(&req), |block, _, _, _, _| {
            block.channel_mut(0)[0] = sample;
            Ok(0)
        });
        assert!(result.is_err());
        assert!(out.is_empty());
    }
}

#[test]
fn transport_locks_and_notes_share_the_same_sample_clock() {
    let req = read(json!({"frames":900,"position":24000,"tempo":120,
        "locks":[[500,77,1.],[500,77,2.],[501,77,0.]],
        "midi":[[500,144,60,100],[501,128,60,0]]
    }))
    .unwrap();
    let mut blocks = Vec::new();
    Stream {
        req: &req,
        input: &mut io::BufReader::new(io::repeat(0)),
        out: &mut io::sink(),
        started: &mut false,
    }
    .render(reply(&req), |block, start, events, locks, clock| {
        assert_eq!(clock.position_samples, Some(24000 + i64::from(start)));
        blocks.push((start, block.num_frames(), events.len(), locks.len()));
        Ok(0)
    })
    .unwrap();
    assert_eq!(req.transport().position_beats, Some(1.));
    assert_eq!(blocks, [(0, 500, 0, 0), (500, 1, 1, 2), (501, 399, 1, 1)]);
}

#[test]
fn opaque_state_is_bounded_separately_from_settings() {
    let raw = vec![0xab; STATE_LIMIT];
    let encoded = BASE64_STANDARD.encode(&raw);
    let decoded = read(json!({"state":encoded})).unwrap();
    assert_eq!(decoded.state.unwrap().len(), raw.len());
    let beyond = BASE64_STANDARD.encode(vec![0; STATE_LIMIT + 1]);
    assert!(read(json!({"state":beyond})).is_err());
    assert!(read(json!({"state":"bad%"})).is_err());
    assert!(read(json!({"state":""})).is_err());
}

#[test]
fn streaming_packets_keep_position_and_reset_event_offsets_without_headers() {
    let mut req = read(json!({"position":24000,"tempo":120,"latency":5})).unwrap();
    req.mode = Mode::Stream;
    let mut input = Vec::new();
    for (n, tempo) in [(512, 120), (3, 90)] {
        let line = json!({"frames":n,"tempo":tempo,"midi":[[n-1,144,60,64]],"locks":[[1,77,1.0]]});
        writeln!(input, "{line}").unwrap();
        input.extend(0.25f32.to_le_bytes().repeat(2 * n));
    }
    let mut out = Vec::new();
    let mut blocks = Vec::new();
    Stream {
        req: &req,
        input: &mut input.as_slice(),
        out: &mut out,
        started: &mut true,
    }
    .render(reply(&req), |_, start, notes, locks, clock| {
        blocks.push((
            start,
            notes.len(),
            locks.len(),
            clock.position_samples.unwrap(),
            clock.tempo_bpm.unwrap(),
        ));
        Ok(5)
    })
    .unwrap();
    assert_eq!(out, 0.25f32.to_le_bytes().repeat(2 * 515));
    assert_eq!(
        blocks,
        [
            (0, 0, 0, 24000, 120.),
            (1, 1, 1, 24001, 120.),
            (0, 0, 0, 24512, 90.),
            (1, 1, 1, 24513, 90.)
        ]
    );
}

#[test]
fn streaming_failure_emits_no_partial_audio_or_json() {
    let mut req = read(json!({"latency":10})).unwrap();
    req.mode = Mode::Stream;
    for line in [
        json!({"frames":0}),
        json!({"frames":513}),
        json!({"frames":3}),
        json!({"frames":2,"locks":[[1,55,0.]]}),
        json!({"frames":2,"midi":[[2,144,60,50]]}),
        json!({"frames":2,"locks":[[1,77,0.]]}),
    ] {
        let mut bytes = format!("{line}\n").into_bytes();
        bytes.extend([0; 16]);
        let mut out = Vec::new();
        let result = Stream {
            req: &req,
            input: &mut bytes.as_slice(),
            out: &mut out,
            started: &mut true,
        }
        .render(reply(&req), |_, start, _, _, _| Ok(10 + start));
        assert!(result.is_err());
        assert!(out.is_empty());
    }
}

#[test]
fn packets_follow_a_loop_jump_and_meter_change_without_resetting_the_instance() {
    let mut req = read(json!({"tempo":120.0})).unwrap();
    req.mode = Mode::Stream;
    let mut input = vec![];
    for (frame, beat, bar) in [(144_000, 6., 2), (72_000, 3., 1)] {
        let line = json!({"frames":2,"tempo":90.0,"location":{
            "frame":frame,"beat":beat,"bar":bar,"downbeat":beat,"meter":[6,8],"cycle":[3.,7.],"recording":false
        }});
        writeln!(input, "{line}").unwrap();
        input.extend([0u8; 16]);
    }
    let mut positions = vec![];
    Stream {
        req: &req,
        input: &mut input.as_slice(),
        out: &mut Vec::new(),
        started: &mut true,
    }
    .render(reply(&req), |_, _, _, _, t| {
        assert_eq!(t.time_signature, Some((6, 8)));
        assert_eq!(t.loop_beats, Some((3., 7.)));
        positions.push((
            t.position_samples.unwrap(),
            t.position_beats.unwrap(),
            t.bar_number.unwrap(),
        ));
        Ok(0)
    })
    .unwrap();
    assert_eq!(positions, [(144000, 6., 2), (72000, 3., 1)]);
}

#[test]
fn live_monitor_and_punch_report_the_actual_transport_state() {
    let mut req = read(json!({"tempo":120.0})).unwrap();
    req.mode = Mode::Stream;
    let mut input = vec![];
    for (playing, recording) in [(false, false), (true, true), (true, false)] {
        let header = json!({"frames":4,"tempo":120.0,"location":{
            "frame":0,"beat":0.,"bar":0,"downbeat":0.,"meter":[4,4],
            "recording":recording,"playing":playing
        }});
        writeln!(input, "{header}").unwrap();
        input.extend([0u8; 32]);
    }
    let mut states = vec![];
    Stream {
        req: &req,
        input: &mut input.as_slice(),
        out: &mut Vec::new(),
        started: &mut true,
    }
    .render(reply(&req), |_, _, _, _, t| {
        states.push((t.playing, t.recording));
        Ok(0)
    })
    .unwrap();
    assert_eq!(states, [(false, false), (true, true), (true, false)]);
}
