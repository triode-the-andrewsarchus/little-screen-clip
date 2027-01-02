// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Original to Effekt and offered under MIT OR Apache-2.0. The callback
// and event-list handling were informed by 115dkk/vst-audio (MIT OR
// Apache-2.0, Copyright (c) 2026 115dkk) and DISTRHO/DPF (ISC, Copyright (C)
// 2012-2024 Filipe Coelho). This is a fundamentally different implementation;
// the original authors' attribution is preserved in the repository NOTICE.

//! Host state and the single C callback VST 2 plugins talk through.
//!
//! The plugin holds a pointer to [`HostShared`] in `AEffect::host_state`; every
//! request and every queued event arrives through [`host_callback`]. Parameter
//! changes, gestures, and incoming MIDI/SysEx are pushed into an [`ArrayQueue`]
//! that the processor drains after each block.

use crate::abi::{self, AEffect, EventList as VstEventList, MidiEvent, SysExEvent};
use crate::midi::midi_body;
use crate::time::{TimeState, read_f64};
use crate::{DEFAULT_BLOCK_SIZE, DEFAULT_SAMPLE_RATE};
use crossbeam_queue::ArrayQueue;
use effekt_core::events::{Event, EventBody, MidiData};
use std::cell::Cell;
use std::ffi::{CString, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

// Keep the plug-in-to-host callback queue at its original limit.
const MAX_EVENTS: usize = 64;

thread_local! {
    pub(crate) static CURRENT_ID: Cell<i32> = const { Cell::new(0) };
    pub(crate) static PROCESS_LEVEL: Cell<isize> = const { Cell::new(1) };
}

const FEATURES: [&[u8]; 8] = [
    b"sendVstEvents",
    b"sendVstMidiEvent",
    b"receiveVstEvents",
    b"receiveVstMidiEvent",
    b"sendVstTimeInfo",
    b"sizeWindow",
    b"startStopProcess",
    b"shellCategory",
];

pub(crate) struct HostShared {
    pub(crate) rate: AtomicU64,
    pub(crate) block: AtomicUsize,
    pub(crate) outbound: ArrayQueue<Event>,
    dropped: AtomicU32,
    pub(crate) editor_active: AtomicBool,
    pub(crate) pending_size: AtomicU64,
    io_dirty: AtomicBool,
    pub(crate) transport: TimeState,
    plugin_dir: Option<CString>,
}

impl HostShared {
    pub(crate) fn new(directory: Option<CString>) -> Self {
        Self {
            rate: AtomicU64::new(DEFAULT_SAMPLE_RATE.to_bits()),
            block: AtomicUsize::new(DEFAULT_BLOCK_SIZE),
            outbound: ArrayQueue::new(MAX_EVENTS),
            dropped: AtomicU32::new(0),
            editor_active: AtomicBool::new(false),
            pending_size: AtomicU64::new(0),
            io_dirty: AtomicBool::new(false),
            transport: TimeState::default(),
            plugin_dir: directory,
        }
    }

    pub(crate) fn take_editor_size(&self) -> Option<(u32, u32)> {
        let packed = self.pending_size.swap(0, Ordering::AcqRel);
        (packed != 0).then_some(((packed >> 32) as u32, packed as u32))
    }
}

/// Restores the previous process level when dropped.
pub(crate) struct ProcessLevel(isize);

impl ProcessLevel {
    pub(crate) fn enter() -> Self {
        Self(PROCESS_LEVEL.replace(2))
    }
}

impl Drop for ProcessLevel {
    fn drop(&mut self) {
        PROCESS_LEVEL.set(self.0);
    }
}

/// Copies at most 63 bytes of `text` plus a NUL into plugin-owned memory.
fn reply_text(destination: *mut c_void, text: &[u8]) -> isize {
    if destination.is_null() {
        return 0;
    }
    let length = text.len().min(63);
    unsafe {
        let out = std::slice::from_raw_parts_mut(destination.cast::<u8>(), length + 1);
        out[..length].copy_from_slice(&text[..length]);
        out[length] = 0;
    }
    1
}

/// Answers `HOST_CAN_DO` for the optional features this host implements.
fn supports(query: *mut c_void) -> isize {
    if query.is_null() {
        return 0;
    }
    let mut name = [0u8; 128];
    let mut length = 0;
    while length < name.len() {
        let byte = unsafe { query.cast::<u8>().add(length).read() };
        if byte == 0 {
            let known = FEATURES.iter().any(|feature| *feature == &name[..length]);
            return isize::from(known);
        }
        name[length] = byte;
        length += 1;
    }
    0
}

pub(crate) unsafe extern "C" fn host_callback(
    effect: *mut AEffect,
    opcode: i32,
    index: i32,
    value: isize,
    pointer: *mut c_void,
    option: f32,
) -> isize {
    if let Some(answer) = global_request(opcode, pointer) {
        return answer;
    }

    if effect.is_null() {
        return match opcode {
            abi::HOST_GET_SAMPLE_RATE => DEFAULT_SAMPLE_RATE as isize,
            abi::HOST_GET_BLOCK_SIZE => DEFAULT_BLOCK_SIZE as isize,
            _ => 0,
        };
    }

    let state = unsafe { (*effect).host_state.cast::<HostShared>() };
    if state.is_null() {
        return 0;
    }
    state_request(unsafe { &*state }, opcode, index, value, pointer, option)
}

/// Handles opcodes that depend only on process-wide state.
fn global_request(opcode: i32, pointer: *mut c_void) -> Option<isize> {
    let answer = match opcode {
        abi::HOST_CURRENT_ID => CURRENT_ID.with(Cell::get) as isize,
        abi::HOST_VERSION => 2400,
        abi::HOST_GET_CURRENT_PROCESS_LEVEL => PROCESS_LEVEL.with(Cell::get),
        abi::HOST_CAN_DO => supports(pointer),
        abi::HOST_GET_VENDOR_STRING | abi::HOST_GET_PRODUCT_STRING => {
            reply_text(pointer, b"Effekt")
        }
        abi::HOST_GET_VENDOR_VERSION => 11_005,
        abi::HOST_GET_LANGUAGE => 1,
        _ => return None,
    };
    Some(answer)
}

/// Handles opcodes that read or update the plugin instance's host state.
fn state_request(
    state: &HostShared,
    opcode: i32,
    index: i32,
    value: isize,
    pointer: *mut c_void,
    option: f32,
) -> isize {
    match opcode {
        abi::HOST_AUTOMATE => {
            if index >= 0 && option.is_finite() {
                enqueue(
                    state,
                    Event {
                        sample_offset: 0,
                        body: EventBody::ParamValue {
                            param_id: index as u32,
                            value: f64::from(option),
                        },
                    },
                );
            }
            1
        }
        abi::HOST_GET_TIME => state.transport.pointer(read_f64(&state.rate)),
        abi::HOST_PROCESS_EVENTS => unsafe { receive(state, pointer) },
        abi::HOST_IO_CHANGED => {
            state.io_dirty.store(true, Ordering::Release);
            1
        }
        abi::HOST_SIZE_WINDOW => clamp_editor_size(state, index, value),
        abi::HOST_GET_SAMPLE_RATE => read_f64(&state.rate) as isize,
        abi::HOST_GET_BLOCK_SIZE => state.block.load(Ordering::Relaxed) as isize,
        abi::HOST_GET_AUTOMATION_STATE => 1,
        abi::HOST_GET_DIRECTORY => state
            .plugin_dir
            .as_ref()
            .map_or(0, |directory| directory.as_ptr() as isize),
        abi::HOST_BEGIN_EDIT => {
            gesture(state, index, true);
            1
        }
        abi::HOST_END_EDIT => {
            gesture(state, index, false);
            1
        }
        _ => 0,
    }
}

/// Records a valid editor resize; returns 1 only when it was accepted.
fn clamp_editor_size(state: &HostShared, width: i32, height: isize) -> isize {
    let in_range = (1..=8192).contains(&width) && (1..=8192).contains(&height);
    if !state.editor_active.load(Ordering::Acquire) || !in_range {
        return 0;
    }
    let packed = ((width as u64) << 32) | height as u64;
    state.pending_size.store(packed, Ordering::Release);
    1
}

fn gesture(state: &HostShared, index: i32, active: bool) {
    if index < 0 {
        return;
    }
    enqueue(
        state,
        Event {
            sample_offset: 0,
            body: EventBody::ParamGesture {
                param_id: index as u32,
                active,
            },
        },
    );
}

fn enqueue(state: &HostShared, event: Event) {
    if state.outbound.push(event).is_err() {
        state.dropped.fetch_add(1, Ordering::Relaxed);
    }
}

/// Reads the event pointers a plugin queued and converts them to core events.
#[allow(clippy::cast_ptr_alignment)]
unsafe fn receive(state: &HostShared, list: *mut c_void) -> isize {
    if list.is_null() {
        return 0;
    }
    let base = list.cast::<u8>();
    let count = unsafe { base.cast::<i32>().read_unaligned() };
    if !(0..=MAX_EVENTS as i32).contains(&count) {
        state.dropped.fetch_add(1, Ordering::Relaxed);
        return 0;
    }

    let slots = unsafe {
        base.add(std::mem::offset_of!(VstEventList, events))
            .cast::<*const c_void>()
    };
    for index in 0..count as usize {
        let event = unsafe { slots.add(index).read_unaligned() };
        if !event.is_null() {
            unsafe { accept(state, event) };
        }
    }
    1
}

unsafe fn accept(state: &HostShared, event: *const c_void) {
    let kind = unsafe { event.cast::<i32>().read() };
    let byte_size = unsafe { event.cast::<i32>().add(1).read() };
    let readable = usize::try_from(byte_size).unwrap_or(0).saturating_add(8);
    match kind {
        abi::VST_MIDI_TYPE => unsafe { accept_midi(state, event, readable) },
        abi::VST_SYSEX_TYPE => unsafe { accept_sysex(state, event, readable) },
        _ => {
            state.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

unsafe fn accept_midi(state: &HostShared, event: *const c_void, readable: usize) {
    if readable < std::mem::size_of::<MidiEvent>() {
        state.dropped.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let midi = unsafe { event.cast::<MidiEvent>().read() };
    enqueue(
        state,
        Event {
            sample_offset: u32::try_from(midi.delta_frames.max(0)).unwrap_or(0),
            body: EventBody::Midi(midi_body(midi.midi_data)),
        },
    );
}

unsafe fn accept_sysex(state: &HostShared, event: *const c_void, readable: usize) {
    let needed = std::mem::offset_of!(SysExEvent, sysex_dump) + std::mem::size_of::<*mut u8>();
    if readable < needed {
        state.dropped.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let sysex = unsafe { event.cast::<SysExEvent>().read() };
    let length = usize::try_from(sysex.dump_bytes.max(0)).unwrap_or(0).min(8);
    if length == 0 || sysex.sysex_dump.is_null() {
        return;
    }
    let mut data = [0u8; 8];
    unsafe {
        ptr::copy_nonoverlapping(sysex.sysex_dump, data.as_mut_ptr(), length);
    }
    enqueue(
        state,
        Event {
            sample_offset: u32::try_from(sysex.delta_frames.max(0)).unwrap_or(0),
            body: EventBody::Midi(MidiData::Raw {
                len: length as u8,
                data,
            }),
        },
    );
}
