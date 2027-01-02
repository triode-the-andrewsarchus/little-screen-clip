// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Original to Effekt and offered under MIT OR Apache-2.0. The public VST
// 2.4 interface was described by Xaymar/vst2sdk (BSD-3-Clause, Copyright (c)
// 2020 Xaymar Dirks) and the MIDI/time layouts were cross-checked against
// DISTRHO/DPF (ISC, Copyright (C) 2012-2024 Filipe Coelho). This is a
// fundamentally different, independently written declaration; the original
// authors' attribution is preserved in the repository NOTICE.
//
// Constant values and `#[repr(C)]` layouts are fixed by the VST 2.4 binary
// interface, so those facts necessarily match any other declaration. The
// grouping, naming, documentation, and defaults below are our own.

//! VST 2.4 C ABI declarations used by the host side.
//!
//! The plugin exports an entry point that returns an [`AEffect`] table. Calls
//! flow in two directions: the host invokes `AEffect::dispatcher` with plugin
//! opcodes, and the plugin calls back into the host with host opcodes. The
//! event and time structures travel through those calls.

#![allow(dead_code)]

use std::ffi::c_void;

macro_rules! define_codes {
    ($($name:ident = $value:expr;)+) => {
        $(
            pub(crate) const $name: i32 = $value;
        )+
    };
}

// Plugin entry point tag.
define_codes! {
    MAGIC = i32::from_be_bytes(*b"VstP");
}

// Capability bits reported by a plugin in `AEffect::flags`.
define_codes! {
    FLAG_HAS_EDITOR = 1;
    FLAG_CAN_REPLACING = 1 << 4;
    FLAG_PROGRAM_CHUNKS = 1 << 5;
    FLAG_IS_SYNTH = 1 << 8;
    FLAG_IS_EFFECT = 1 << 9;
}

// Plugin opcodes for `AEffect::dispatcher` (host -> plugin).
define_codes! {
    EFF_OPEN = 0;
    EFF_CLOSE = 1;
    EFF_SET_PROGRAM = 2;
    EFF_GET_PROGRAM = 3;
    EFF_GET_PROGRAM_NAME = 5;
    EFF_GET_PARAM_LABEL = 6;
    EFF_GET_PARAM_DISPLAY = 7;
    EFF_GET_PARAM_NAME = 8;
    EFF_SET_SAMPLE_RATE = 10;
    EFF_SET_BLOCK_SIZE = 11;
    EFF_MAINS_CHANGED = 12;
    EFF_EDIT_GET_RECT = 13;
    EFF_EDIT_OPEN = 14;
    EFF_EDIT_CLOSE = 15;
    EFF_EDIT_IDLE = 19;
    EFF_GET_CHUNK = 23;
    EFF_SET_CHUNK = 24;
    EFF_PROCESS_EVENTS = 25;
    EFF_CAN_BE_AUTOMATED = 26;
    EFF_GET_PROGRAM_NAME_INDEXED = 29;
    EFF_GET_PLUG_CATEGORY = 35;
    EFF_GET_EFFECT_NAME = 45;
    EFF_GET_VENDOR_STRING = 47;
    EFF_GET_PRODUCT_STRING = 48;
    EFF_GET_VENDOR_VERSION = 49;
    EFF_VENDOR_SPECIFIC = 50;
    EFF_CAN_DO = 51;
    EFF_GET_TAIL_SAMPLES = 52;
    EFF_SHELL_GET_NEXT_PLUGIN = 70;
    EFF_START_PROCESS = 71;
    EFF_STOP_PROCESS = 72;
    EFF_SET_PROCESS_PRECISION = 77;
}

// Values for `EFF_GET_PLUG_CATEGORY`.
define_codes! {
    PLUG_CATEG_EFFECT = 1;
    PLUG_CATEG_SYNTH = 2;
    PLUG_CATEG_SHELL = 10;
}

// Host opcodes for the callback (plugin -> host).
define_codes! {
    HOST_AUTOMATE = 0;
    HOST_VERSION = 1;
    HOST_CURRENT_ID = 2;
    HOST_IDLE = 3;
    HOST_GET_TIME = 7;
    HOST_PROCESS_EVENTS = 8;
    HOST_IO_CHANGED = 13;
    HOST_SIZE_WINDOW = 15;
    HOST_GET_SAMPLE_RATE = 16;
    HOST_GET_BLOCK_SIZE = 17;
    HOST_GET_INPUT_LATENCY = 18;
    HOST_GET_OUTPUT_LATENCY = 19;
    HOST_GET_CURRENT_PROCESS_LEVEL = 23;
    HOST_GET_AUTOMATION_STATE = 24;
    HOST_GET_VENDOR_STRING = 32;
    HOST_GET_PRODUCT_STRING = 33;
    HOST_GET_VENDOR_VERSION = 34;
    HOST_CAN_DO = 37;
    HOST_GET_LANGUAGE = 38;
    HOST_GET_DIRECTORY = 41;
    HOST_UPDATE_DISPLAY = 42;
    HOST_BEGIN_EDIT = 43;
    HOST_END_EDIT = 44;
}

// Event type tags stored in the leading `i32` of every event.
define_codes! {
    VST_MIDI_TYPE = 1;
    VST_SYSEX_TYPE = 6;
}

// Bits for `TimeInfo::flags`.
define_codes! {
    KVST_TRANSPORT_PLAYING = 1 << 1;
    KVST_TRANSPORT_CYCLE_ACTIVE = 1 << 2;
    KVST_TRANSPORT_RECORDING = 1 << 3;
    KVST_PPQ_POS_VALID = 1 << 9;
    KVST_TEMPO_VALID = 1 << 10;
    KVST_BARS_VALID = 1 << 11;
    KVST_CYCLE_POS_VALID = 1 << 12;
    KVST_TIME_SIG_VALID = 1 << 13;
}

/// Dispatcher signature shared by plugin entry points and the host callback.
pub(crate) type Callback =
    unsafe extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize;
/// Single-precision audio processing entry point.
pub(crate) type Process = unsafe extern "C" fn(*mut AEffect, *const *const f32, *mut *mut f32, i32);
/// Double-precision audio processing entry point.
pub(crate) type Process64 =
    unsafe extern "C" fn(*mut AEffect, *const *const f64, *mut *mut f64, i32);
/// Parameter setters and getters.
pub(crate) type SetParameter = unsafe extern "C" fn(*mut AEffect, u32, f32);
pub(crate) type GetParameter = unsafe extern "C" fn(*mut AEffect, u32) -> f32;
/// Plugin module entry point; receives the host callback and returns the table.
pub(crate) type Entry = unsafe extern "C" fn(Callback) -> *mut AEffect;

/// The plugin's function table and metadata.
///
/// The plugin owns this allocation. The host parks its own state in
/// `host_state` so every callback can find it again.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct AEffect {
    pub magic: i32,
    pub dispatcher: Option<Callback>,
    pub process: Option<Process>,
    pub set_parameter: Option<SetParameter>,
    pub get_parameter: Option<GetParameter>,
    pub num_programs: i32,
    pub num_params: i32,
    pub num_inputs: i32,
    pub num_outputs: i32,
    pub flags: i32,
    pub host_state: *mut c_void,
    pub reserved: *mut c_void,
    pub initial_delay: i32,
    pub real_quality: i32,
    pub offline_quality: i32,
    pub io_ratio: f32,
    pub object: *mut c_void,
    pub user: *mut c_void,
    pub unique_id: i32,
    pub version: i32,
    pub process_replacing: Option<Process>,
    pub process_double: Option<Process64>,
    pub tail: [u8; 56],
}

impl Default for AEffect {
    fn default() -> Self {
        // SAFETY: every field is an integer, float, byte array, raw pointer, or
        // `Option<extern "C" fn>`; an all-zero bit pattern is valid for all of
        // them (null pointers and `None`). Only `io_ratio` needs a non-zero
        // default, applied after zeroing.
        let mut table: Self = unsafe { std::mem::zeroed() };
        table.magic = MAGIC;
        table.io_ratio = 1.0;
        table
    }
}

/// Channel-voice MIDI event carried inside an [`EventList`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MidiEvent {
    pub kind: i32,
    pub byte_size: i32,
    pub delta_frames: i32,
    pub flags: i32,
    pub note_length: i32,
    pub note_offset: i32,
    pub midi_data: [u8; 4],
    pub detune: i8,
    pub note_off_velocity: u8,
    pub reserved1: u8,
    pub reserved2: u8,
}

/// Number of event pointers the host batches per process call.
pub const MAX_EVENTS: usize = 512;

/// Header followed by an array of pointers to [`MidiEvent`] or [`SysExEvent`].
#[repr(C)]
pub(crate) struct EventList {
    pub num_events: i32,
    pub reserved: isize,
    pub events: [*const c_void; MAX_EVENTS],
}

impl Default for EventList {
    fn default() -> Self {
        // SAFETY: the header and the pointer array are all zero-valid; an
        // all-zero value is an empty list.
        unsafe { std::mem::zeroed() }
    }
}

/// System-exclusive event carried inside an [`EventList`].
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct SysExEvent {
    pub kind: i32,
    pub byte_size: i32,
    pub delta_frames: i32,
    pub flags: i32,
    pub dump_bytes: i32,
    pub reserved1: isize,
    pub sysex_dump: *mut u8,
    pub reserved2: isize,
}

impl SysExEvent {
    /// Size of the fixed part that precedes the pointed-to payload.
    const HEADER_BYTES: usize = 8;
}

impl Default for SysExEvent {
    fn default() -> Self {
        Self {
            kind: VST_SYSEX_TYPE,
            byte_size: (std::mem::size_of::<Self>() - Self::HEADER_BYTES) as i32,
            delta_frames: 0,
            flags: 0,
            dump_bytes: 0,
            reserved1: 0,
            sysex_dump: std::ptr::null_mut(),
            reserved2: 0,
        }
    }
}

/// Transport snapshot returned for [`HOST_GET_TIME`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TimeInfo {
    pub sample_position: f64,
    pub sample_rate: f64,
    pub nano_seconds: f64,
    pub ppq_position: f64,
    pub tempo: f64,
    pub bar_start_position: f64,
    pub cycle_start_position: f64,
    pub cycle_end_position: f64,
    pub time_sig_numerator: i32,
    pub time_sig_denominator: i32,
    pub smpte_offset: i32,
    pub smpte_frame_rate: i32,
    pub samples_to_next_clock: i32,
    pub flags: i32,
}

impl TimeInfo {
    /// All-zero transport state, used to seed the per-thread snapshot.
    ///
    /// SAFETY: every field is an `f64` or `i32`, for which all-zero is valid.
    pub(crate) const ZERO: Self = unsafe { std::mem::zeroed() };
}

/// Editor rectangle with the origin at the top-left.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rect {
    pub top: i16,
    pub left: i16,
    pub bottom: i16,
    pub right: i16,
}
