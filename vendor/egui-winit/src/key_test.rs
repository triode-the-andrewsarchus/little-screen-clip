use egui::{Context, Id};
use winit::{event::KeyEvent, keyboard::PhysicalKey};

#[derive(Clone, Default)]
struct Test {
    armed: bool,
    events: Vec<(PhysicalKey, bool)>,
}

fn id() -> Id {
    Id::unique("focused-physical-key-test")
}

/// Start an empty, window-local test.
pub fn start(ctx: &Context) {
    ctx.data_mut(|d| {
        d.insert_temp(
            id(),
            Test {
                armed: true,
                events: Vec::new(),
            },
        )
    });
}

/// End capture and discard pending events.
pub fn stop(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<Test>(id()));
}

/// Returns None after losing focus.
pub fn drain(ctx: &Context) -> Option<Vec<(PhysicalKey, bool)>> {
    ctx.data_mut(|d| {
        let t = d.get_temp_mut_or_default::<Test>(id());
        t.armed.then(|| std::mem::take(&mut t.events))
    })
}

pub(super) fn record(ctx: &Context, event: &KeyEvent) -> bool {
    ctx.data_mut(|d| {
        let t = d.get_temp_mut_or_default::<Test>(id());
        if t.armed && !event.repeat && t.events.len() < 1024 {
            t.events
                .push((event.physical_key, event.state.is_pressed()));
        }
        t.armed
    })
}
