//! A worker owns both the graph and the callback allocation. Destroy the graph
//! (joining the PipeWire loop) before freeing any data visible to its callback.
use super::engine::Engine;

pub type Ports = [Vec<String>; 2];

#[cfg(not(live_pipewire))]
mod stub {
    use super::*;
    pub struct Graph;
    impl Graph {
        pub fn new() -> Result<Self, String> {
            Err("Install libpipewire-0.3-dev and rebuild to enable this tool.".into())
        }
        pub fn ports(&self) -> Ports {
            Default::default()
        }
        pub fn start(&mut self, _: Engine, _: &[String; 6]) -> Result<(), String> {
            Err("PipeWire unavailable".into())
        }
        pub fn poll(&self) -> Result<(), String> {
            Ok(())
        }
    }
}
#[cfg(live_pipewire)]
pub use native::{Graph, Playback};
#[cfg(not(live_pipewire))]
pub use stub::Graph;

#[cfg(live_pipewire)]
mod native {
    use super::*;
    use std::{
        ffi::{CStr, CString, c_char, c_void},
        ptr::NonNull,
        sync::atomic::Ordering::Relaxed,
    };

    unsafe extern "C" {
        /// # Safety
        /// No caller inputs. Returns null or a fresh playback graph owned by
        /// this thread until released once with clip_release.
        fn clip_playback() -> *mut c_void;
        /// # Safety
        /// The caller must drive a live clip_playback graph exclusively on its
        /// creating thread. Both outputs must point to distinct writable u32s
        /// for this call. The graph stays live and no outputs are retained.
        fn clip_play_status(g: *mut c_void, queued: *mut u32, gaps: *mut u32) -> i32;
        /// # Safety
        /// Same graph requirements as clip_play_status. The caller supplies
        /// count contiguous initialized stereo f32 pairs readable for the call.
        /// The C producer copies or rejects the entire block and retains no borrow.
        fn clip_play_write(g: *mut c_void, frames: *const c_void, count: usize) -> bool;
        fn clip_graph() -> *mut c_void;
        fn clip_release(g: *mut c_void);
        fn clip_port(g: *mut c_void, index: usize, out: *mut bool) -> *const c_char;
        fn clip_start(
            g: *mut c_void,
            state: *mut c_void,
            targets: *const *const c_char,
            rate: u32,
            failed: *mut i32,
        ) -> i32;
        fn clip_iterate(g: *mut c_void, ms: i32) -> i32;
    }

    // Safety invariant: only constructed from a successful clip_playback.
    // The inner Graph never escapes, cannot cross threads and owns the
    // connection and C-side queue until its destructor calls clip_release.
    pub struct Playback(Graph);

    impl Playback {
        pub fn open() -> Option<Self> {
            // SAFETY: clip_playback takes no Rust data. Transfer each non-null
            // result immediately into one Graph with no engine allocation.
            let raw = NonNull::new(unsafe { clip_playback() })?;
            Some(Self(Graph { raw, engine: None }))
        }

        pub fn status(&mut self) -> Option<(usize, usize, u32)> {
            let (mut queued, mut gaps) = (0, 0);
            // SAFETY: the Playback invariant and exclusive borrow give this
            // thread the live control handle. Separate stack locals give C two
            // distinct aligned u32 outputs for the duration of clip_play_status.
            let reserve = unsafe { clip_play_status(self.0.raw.as_ptr(), &mut queued, &mut gaps) };
            Some((usize::try_from(reserve).ok()?, queued as usize, gaps))
        }

        pub fn write(&mut self, frames: &[[f32; 2]]) -> bool {
            if frames.is_empty() {
                return true;
            }
            // SAFETY: same exclusive Playback invariant. Rust array layout
            // gives two adjacent f32s per pair, with the whole nonempty slice
            // initialized in one allocation. Its shared borrow covers the
            // synchronous copy and usize matches the C size_t frame count.
            unsafe { clip_play_write(self.0.raw.as_ptr(), frames.as_ptr().cast(), frames.len()) }
        }
    }

    pub struct Graph {
        // Safety invariant: uniquely owns a live connection created by
        // clip_graph or clip_playback on this thread until Drop.
        raw: NonNull<c_void>,
        engine: Option<NonNull<Engine>>,
    }
    impl Drop for Graph {
        fn drop(&mut self) {
            // SAFETY: Graph owns this live connection exclusively on its creator thread.
            // clip_release synchronizes with in-flight process callbacks.
            unsafe {
                clip_release(self.raw.as_ptr());
                if let Some(e) = self.engine.take() {
                    drop(Box::from_raw(e.as_ptr()));
                }
            }
        }
    }
    impl Graph {
        pub fn new() -> Result<Self, String> {
            // SAFETY: independent PipeWire connection with no borrowed data.
            let raw = NonNull::new(unsafe { clip_graph() })
                .ok_or("Cannot connect to PipeWire. Check the user audio service.")?;
            Ok(Self { raw, engine: None })
        }
        pub fn ports(&self) -> Ports {
            let mut ports = Ports::default();
            for i in 0.. {
                let mut out = false;
                // SAFETY: alias is NUL terminated and stable until the next poll.
                let p = unsafe { clip_port(self.raw.as_ptr(), i, &mut out) };
                if p.is_null() {
                    break;
                }
                let alias = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
                ports[usize::from(!out)].push(alias);
            }
            for p in &mut ports {
                p.sort();
            }
            ports
        }
        pub fn start(&mut self, engine: Engine, targets: &[String; 6]) -> Result<(), String> {
            if self.engine.is_some() {
                return Err("Already active".into());
            }
            let strings = targets
                .iter()
                .map(|s| CString::new(s.as_str()).map_err(|e| e.to_string()))
                .collect::<Result<Vec<_>, _>>()?;
            let pointers = strings.iter().map(|s| s.as_ptr()).collect::<Vec<_>>();
            let mut bad = -1;
            let rate = engine.rate;
            let state = NonNull::from(Box::leak(Box::new(engine)));
            self.engine = Some(state);
            // SAFETY: exactly six NUL-terminated targets are borrowed for this call
            // only. The callback's exclusively owned Engine is pinned until Drop.
            let res = unsafe {
                clip_start(
                    self.raw.as_ptr(),
                    state.as_ptr().cast(),
                    pointers.as_ptr(),
                    rate,
                    &mut bad,
                )
            };
            if res < 0 {
                let label = targets.get(bad as usize).map_or("PipeWire", String::as_str);
                return Err(format!(
                    "Cannot link {label} · {}",
                    std::io::Error::from_raw_os_error(-res)
                ));
            }
            Ok(())
        }
        pub fn poll(&self) -> Result<(), String> {
            // SAFETY: the Worker is the only caller driving the control loop.
            let res = unsafe { clip_iterate(self.raw.as_ptr(), 4) };
            if res < 0 {
                Err(format!(
                    "PipeWire · {}",
                    std::io::Error::from_raw_os_error(-res)
                ))
            } else {
                Ok(())
            }
        }
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn clip_process(
        state: *mut c_void,
        buffers: *const *mut f32,
        n: u32,
        rate: u32,
    ) {
        // SAFETY: one non-reentrant PipeWire filter callback, with three readable
        // and three distinct writable DSP buffers of n floats. Unlinked ports
        // can supply null. No slices or engine references outlive this callback.
        let engine = unsafe { &mut *state.cast::<Engine>() };
        let [l, r, dry, ml, mr, send] = unsafe { *buffers.cast::<[*mut f32; 6]>() };
        let inputs = [l, r, dry].map(|p| {
            if p.is_null() {
                &[][..]
            } else {
                unsafe { std::slice::from_raw_parts(p, n as usize) }
            }
        });
        let mut outputs = [ml, mr, send].map(|p| {
            if p.is_null() {
                &mut [][..]
            } else {
                unsafe { std::slice::from_raw_parts_mut(p, n as usize) }
            }
        });
        engine.controls.actual_rate.store(rate, Relaxed);
        if engine.rate != rate
            || engine.controls.stop.load(Relaxed)
            || engine.controls.failed.load(Relaxed)
        {
            for o in outputs {
                o.fill(0.);
            }
            return;
        }
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            engine.process(inputs, outputs.each_mut().map(|s| &mut **s), n as usize);
        }));
        if run.is_err() {
            for o in outputs {
                o.fill(0.);
            }
            engine.controls.failed.store(true, Relaxed);
        }
    }
}
