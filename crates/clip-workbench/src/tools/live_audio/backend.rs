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
pub use native::Graph;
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

    pub struct Graph {
        raw: NonNull<c_void>,
        engine: Option<NonNull<Engine>>,
    }
    impl Drop for Graph {
        fn drop(&mut self) {
            // SAFETY: the graph was created by clip_graph and is owned only here.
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
