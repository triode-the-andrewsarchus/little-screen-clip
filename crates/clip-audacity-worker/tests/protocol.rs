// SPDX-License-Identifier: GPL-3.0-only

use std::{
    io::{BufRead, Cursor, Write},
    process::{Output, Stdio},
    thread,
};

use serde_json::{Value, json};

fn command(input: &mut Vec<u8>, value: &Value) {
    serde_json::to_writer(&mut *input, value).unwrap();
    input.push(b'\n');
}

fn create(input: &mut Vec<u8>, id: u64, channels: usize, kind: &str, parameters: Value) {
    command(
        input,
        &json!({
            "op": "create", "id": id, "rate": 44100, "channels": channels,
            "effect": {"kind": kind, "parameters": parameters, "active": true, "version": 3}
        }),
    );
}

fn block(input: &mut Vec<u8>, id: u64, samples: &[[f32; 2]]) {
    command(
        input,
        &json!({"op": "block", "id": id, "frames": samples.len()}),
    );
    input.extend_from_slice(bytemuck::cast_slice(samples));
}

// Cargo supplies the path to this package's own binary. The test owns the
// child's pipes and waits for its exit without linking the application runtime.
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
fn run(input: Vec<u8>) -> Output {
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_clip-audacity-worker"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let sender = thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output().unwrap();
    let sent = sender.join().unwrap();
    if output.status.success() {
        sent.unwrap();
    }
    output
}

fn read_reply(output: &mut impl BufRead) -> Value {
    let mut line = Vec::new();
    output.read_until(b'\n', &mut line).unwrap();
    assert_eq!(line.pop(), Some(b'\n'));
    serde_json::from_slice(&line).unwrap()
}

fn read_audio(output: &mut impl BufRead, samples: &mut [impl bytemuck::Pod]) {
    assert_eq!(read_reply(output), json!({}));
    output
        .read_exact(bytemuck::cast_slice_mut(samples))
        .unwrap();
}

#[test]
fn effects_dispatch_with_latency_and_native_endian_pcm() {
    let mut input = Vec::new();
    create(
        &mut input,
        1,
        2,
        "Compressor",
        json!({"lookaheadMs": "10,0"}),
    );
    create(&mut input, 2, 2, "Limiter", json!({}));
    create(
        &mut input,
        3,
        2,
        "Phaser",
        json!({"DryWet": "0", "Gain": "-6,020599913"}),
    );
    create(
        &mut input,
        4,
        2,
        "Distortion",
        json!({"Threshold_dB": "-6"}),
    );
    block(&mut input, 3, &[[0.8, -0.2], [0.0, 0.35]]);
    block(&mut input, 4, &[[0.8, -0.8]]);

    let output = run(input);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let mut output = Cursor::new(output.stdout.as_slice());
    assert_eq!(read_reply(&mut output), json!({"latency": 441}));
    assert_eq!(read_reply(&mut output), json!({"latency": 44}));
    assert_eq!(read_reply(&mut output), json!({"latency": 0}));
    assert_eq!(read_reply(&mut output), json!({"latency": 0}));
    let mut phaser = [[0.0_f32; 2]; 2];
    read_audio(&mut output, &mut phaser);
    for (actual, expected) in phaser.into_iter().flatten().zip([0.4, -0.1, 0.0, 0.175]) {
        assert!((actual - expected).abs() < 1e-6);
    }
    let mut distortion = [[0.0_f32; 2]];
    read_audio(&mut output, &mut distortion);
    let [left, right] = distortion[0];
    assert!((0.7..0.8).contains(&left));
    assert_eq!(left, -right);
    assert!(output.fill_buf().unwrap().is_empty());
}

#[test]
fn processors_keep_independent_history_across_blocks() {
    let mut input = Vec::new();
    let wet = json!({"Delay": "0", "WetOnly": "1"});
    create(&mut input, 11, 1, "Reverb", wet.clone());
    block(&mut input, 11, &[[1.0, 0.0]]);
    create(&mut input, 12, 1, "Reverb", wet);
    block(&mut input, 12, &[[0.0; 2]; 512]);
    block(&mut input, 11, &[[0.0; 2]; 512]);
    block(&mut input, 12, &[[0.0; 2]; 353]);
    block(&mut input, 11, &[[0.0; 2]; 353]);
    let output = run(input);
    assert!(output.status.success());
    let mut output = Cursor::new(output.stdout.as_slice());

    assert_eq!(read_reply(&mut output), json!({"latency": 0}));
    let mut first = [[0.0_f32; 2]];
    read_audio(&mut output, &mut first);
    assert_eq!(first, [[0.0; 2]]);
    assert_eq!(read_reply(&mut output), json!({"latency": 0}));
    let mut buffer = [[0.0_f32; 2]; 512];
    read_audio(&mut output, &mut buffer);
    assert!(buffer.iter().flatten().all(|&sample| sample == 0.0));
    read_audio(&mut output, &mut buffer);
    assert!(buffer.iter().flatten().all(|&sample| sample == 0.0));
    read_audio(&mut output, &mut buffer[..353]);
    assert!(buffer[..353].iter().flatten().all(|&sample| sample == 0.0));
    read_audio(&mut output, &mut buffer[..353]);
    assert!(buffer[..352].iter().flatten().all(|&sample| sample == 0.0));
    assert!((buffer[352][0] - f32::from_bits(0x3c183b3f)).abs() < 1e-8);
    assert_eq!(buffer[352][0], buffer[352][1]);
    assert!(output.fill_buf().unwrap().is_empty());
}

#[test]
fn pitch_reads_and_writes_planar_stereo_and_supports_empty_input() {
    let mut input = Vec::new();
    command(
        &mut input,
        &json!({
            "op": "pitch", "rate": 48000, "channels": 2, "stretch": 1.0,
            "cents": 0.0, "voice": false, "input": 3, "output": 5
        }),
    );
    input.extend_from_slice(bytemuck::cast_slice(&[0.1_f32, 0.2, 0.3, -0.6, -0.7, -0.8]));
    command(
        &mut input,
        &json!({
            "op": "pitch", "rate": 44100, "channels": 1, "stretch": 2.0,
            "cents": 700, "voice": true, "input": 0, "output": 128
        }),
    );

    let output = run(input);
    assert!(output.status.success());
    let mut output = Cursor::new(output.stdout.as_slice());
    let mut stereo = [0.0_f32; 10];
    read_audio(&mut output, &mut stereo);
    assert_eq!(
        stereo,
        [0.1, 0.2, 0.3, 0.0, 0.0, -0.6, -0.7, -0.8, 0.0, 0.0]
    );
    let mut mono = [0.0_f32; 128];
    read_audio(&mut output, &mut mono);
    assert_eq!(mono, [0.0; 128]);
    assert!(output.fill_buf().unwrap().is_empty());
}

#[test]
fn pitch_shifts_a_synthetic_tone_without_cross_feeding() {
    const RATE: u32 = 48_000;
    const FRAMES: usize = 24_000;
    let sine =
        |index: usize, hz: f64| (std::f64::consts::TAU * index as f64 * hz / f64::from(RATE)).sin();
    let left: Vec<f32> = (0..FRAMES).map(|i| (0.4 * sine(i, 600.0)) as f32).collect();
    let right = vec![0.0_f32; FRAMES];
    let mut input = Vec::new();
    command(
        &mut input,
        &json!({
            "op": "pitch", "rate": RATE, "channels": 2, "stretch": 1.0,
            "cents": 1200, "voice": false, "input": FRAMES, "output": FRAMES
        }),
    );
    input.extend_from_slice(bytemuck::cast_slice(&left));
    input.extend_from_slice(bytemuck::cast_slice(&right));

    let output = run(input);
    let mut protocol = Cursor::new(output.stdout.as_slice());
    assert!(output.status.success(), "{:?}", read_reply(&mut protocol));
    let mut audio = vec![0.0_f32; FRAMES * 2];
    read_audio(&mut protocol, &mut audio);
    let left = &audio[6000..18_000];
    let tone_magnitude = |hz: f64| {
        let (re, im) = left
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(re, im), (i, &x)| {
                let x = f64::from(x);
                let phase = std::f64::consts::TAU * i as f64 * hz / f64::from(RATE);
                let (sin, cos) = phase.sin_cos();
                (re + x * cos, im + x * sin)
            });
        re.hypot(im)
    };
    let octave = tone_magnitude(1200.0);
    assert!(octave > 1000.0);
    assert!(octave > 20.0 * tone_magnitude(600.0));
    assert!(audio[FRAMES..].iter().all(|sample| sample.abs() < 1e-8));
}

#[test]
fn inactive_effect_passes_through_and_eof_is_clean() {
    let output = run(Vec::new());
    assert!(output.status.success());
    assert!(output.stdout.is_empty());

    let mut input = Vec::new();
    command(
        &mut input,
        &json!({
            "op": "create", "id": 12, "rate": 44100, "channels": 1,
            "effect": {"kind": "Compressor", "parameters": {}, "active": false, "version": 3}
        }),
    );
    block(&mut input, 12, &[[0.9, 0.0]]);
    let output = run(input);
    assert!(output.status.success());
    let mut output = Cursor::new(output.stdout.as_slice());
    assert_eq!(read_reply(&mut output), json!({"latency": 0}));
    let mut frame = [[0.0_f32; 2]];
    read_audio(&mut output, &mut frame);
    assert_eq!(frame, [[0.9; 2]]);
    assert!(output.fill_buf().unwrap().is_empty());
}

#[test]
fn invalid_requests_return_one_error_and_exit() {
    let mut incomplete_block = Vec::new();
    create(&mut incomplete_block, 1, 2, "Phaser", json!({}));
    command(
        &mut incomplete_block,
        &json!({"op": "block", "id": 1, "frames": 1}),
    );
    incomplete_block.extend_from_slice(&[0; 3]);
    let mut nonfinite = Vec::new();
    create(&mut nonfinite, 1, 2, "Reverb", json!({}));
    block(&mut nonfinite, 1, &[[f32::INFINITY, 0.0]]);
    let mut duplicate = Vec::new();
    create(&mut duplicate, 1, 2, "Phaser", json!({}));
    create(&mut duplicate, 1, 2, "Reverb", json!({}));
    let mut oversized_pitch = Vec::new();
    command(
        &mut oversized_pitch,
        &json!({
            "op": "pitch", "rate": 48000, "channels": 2, "stretch": 1.0,
            "cents": 0, "voice": false, "input": 17_000_000, "output": 1
        }),
    );

    for (request, successful_replies, error) in [
        (
            br#"{"op":"block","id":1,"frames":1}"#.to_vec(),
            0,
            "Incomplete",
        ),
        (vec![b' '; 65_536], 0, "oversized"),
        (
            b"{\"op\":\"block\",\"id\":1,\"frames\":1}\n".to_vec(),
            0,
            "Unknown",
        ),
        (
            b"{\"op\":\"block\",\"id\":1,\"frames\":513}\n".to_vec(),
            0,
            "Invalid Audacity block size",
        ),
        (incomplete_block, 1, "Incomplete Audacity PCM"),
        (nonfinite, 1, "Non-finite"),
        (duplicate, 1, "Duplicate"),
        (oversized_pitch, 0, "sample limit"),
    ] {
        let output = run(request);
        assert!(!output.status.success());
        let mut output = Cursor::new(output.stdout.as_slice());
        for _ in 0..successful_replies {
            assert_eq!(read_reply(&mut output), json!({"latency": 0}));
        }
        let reply = read_reply(&mut output);
        assert!(reply["error"].as_str().unwrap().contains(error), "{reply}");
        assert!(output.fill_buf().unwrap().is_empty());
    }
}
