// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Original to Effekt and offered under MIT OR Apache-2.0. The time-record
// layout was informed by DISTRHO/DPF distrho/src/DistrhoPluginVST2.cpp (ISC,
// Copyright (C) 2012-2024 Filipe Coelho) and 115dkk/vst-audio (MIT OR
// Apache-2.0, Copyright (c) 2026 115dkk). This is a fundamentally different
// implementation; the original authors' attribution is preserved in the
// repository NOTICE.

//! Transport data handed to plugins through `audioMasterGetTime`.
//!
//! Plugins can ask for transport state from any thread, including the audio
//! thread, so the latest values live in relaxed atomics and a per-thread
//! snapshot is materialised on demand. The snapshot pointer stays valid until
//! the same thread asks again.

use crate::abi::{self, TimeInfo};
use effekt_core::transport::TransportInfo;
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

thread_local! {
    static LAST_REPORTED: UnsafeCell<TimeInfo> = const { UnsafeCell::new(TimeInfo::ZERO) };
}

/// Atomics that mirror the subset of [`TransportInfo`] the plugin can observe.
#[derive(Default)]
struct TransportAtomics {
    samples: AtomicU64,
    beats: AtomicU64,
    tempo: AtomicU64,
    bar_origin: AtomicU64,
    loop_in: AtomicU64,
    loop_out: AtomicU64,
    beats_per_bar: AtomicU32,
    beat_unit: AtomicU32,
    flags: AtomicU32,
}

#[derive(Default)]
pub(crate) struct TimeState {
    shared: TransportAtomics,
}

impl TimeState {
    pub(crate) fn update(&self, transport: Option<TransportInfo>) {
        let transport = transport.unwrap_or_default();
        let mut flags = 0;

        publish_f64(
            &self.shared.samples,
            Some(transport.song_position_samples.unwrap_or(0) as f64),
        );
        publish_optional(
            &self.shared.tempo,
            transport.tempo_bpm,
            abi::KVST_TEMPO_VALID,
            &mut flags,
        );
        publish_optional(
            &self.shared.beats,
            transport.song_position_beats,
            abi::KVST_PPQ_POS_VALID,
            &mut flags,
        );
        publish_optional(
            &self.shared.bar_origin,
            transport.bar_start_beats,
            abi::KVST_BARS_VALID,
            &mut flags,
        );

        let sig = transport.time_signature;
        self.shared
            .beats_per_bar
            .store(sig.map_or(0, |(beats, _)| beats), Ordering::Relaxed);
        self.shared
            .beat_unit
            .store(sig.map_or(0, |(_, unit)| unit), Ordering::Relaxed);
        if sig.is_some() {
            flags |= abi::KVST_TIME_SIG_VALID;
        }

        publish_f64(&self.shared.loop_in, None);
        publish_f64(&self.shared.loop_out, None);

        for (active, bit) in [
            (transport.playing, abi::KVST_TRANSPORT_PLAYING),
            (transport.recording, abi::KVST_TRANSPORT_RECORDING),
            (transport.loop_active, abi::KVST_TRANSPORT_CYCLE_ACTIVE),
        ] {
            if active {
                flags |= bit;
            }
        }

        #[allow(clippy::cast_possible_truncation)]
        self.shared.flags.store(flags as u32, Ordering::Relaxed);
    }

    pub(crate) fn pointer(&self, sample_rate: f64) -> isize {
        let shared = &self.shared;
        let mut info = TimeInfo::ZERO;
        info.sample_position = read_f64(&shared.samples);
        info.sample_rate = sample_rate;
        info.ppq_position = read_f64(&shared.beats);
        info.tempo = read_f64(&shared.tempo);
        info.bar_start_position = read_f64(&shared.bar_origin);
        info.cycle_start_position = read_f64(&shared.loop_in);
        info.cycle_end_position = read_f64(&shared.loop_out);
        info.time_sig_numerator = shared.beats_per_bar.load(Ordering::Relaxed) as i32;
        info.time_sig_denominator = shared.beat_unit.load(Ordering::Relaxed) as i32;
        info.flags = shared.flags.load(Ordering::Relaxed) as i32;

        LAST_REPORTED.with(|slot| {
            unsafe { slot.get().write(info) };
            slot.get() as isize
        })
    }
}

fn publish_optional(slot: &AtomicU64, value: Option<f64>, bit: i32, flags: &mut i32) {
    publish_f64(slot, value);
    if value.is_some() {
        *flags |= bit;
    }
}

fn publish_f64(slot: &AtomicU64, value: Option<f64>) {
    slot.store(value.unwrap_or(0.0).to_bits(), Ordering::Relaxed);
}

pub(crate) fn read_f64(slot: &AtomicU64) -> f64 {
    f64::from_bits(slot.load(Ordering::Relaxed))
}
