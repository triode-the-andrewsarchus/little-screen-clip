//! Render a native UI into the same egui frame stream for strips and full screens.
use super::Frame;
use egui::{Event, Rect, epaint::Primitive, pos2, vec2};
use std::{
    io::{self, BufRead},
    time::{Duration, Instant},
};

pub enum Viewport<'a> {
    Strip(f32),
    Screen,
    /// Desktop GL callbacks need a current context with a matching drawable.
    Graphics(&'a mut dyn FnMut(&egui::ClippedPrimitive) -> egui::ColorImage),
}

#[derive(serde::Deserialize)]
struct Input {
    width: u32,
    scale: f32,
    #[serde(default)]
    wait: u64,
    #[serde(default)]
    events: Vec<(String, f32, f32)>,
    #[serde(default)]
    modifiers: u8,
}

fn modifiers(mask: u8) -> egui::Modifiers {
    egui::Modifiers {
        shift: mask & 1 != 0,
        ctrl: mask & 2 != 0,
        command: mask & 2 != 0,
        alt: mask & 4 != 0,
        ..Default::default()
    }
}

fn edit_key(code: f32, mods: egui::Modifiers) -> Result<char, String> {
    let c = char::from_u32(code as u32).ok_or("Invalid shortcut")?;
    let allowed = if mods.command {
        "bdzy"
    } else {
        "abdfglqs23456789"
    };
    if mods.alt || !allowed.contains(c.to_ascii_lowercase()) {
        return Err("Unsupported editing key".into());
    }
    Ok(c)
}

fn input_events(
    batch: Vec<(String, f32, f32)>,
    modifiers: egui::Modifiers,
) -> Result<Vec<Event>, String> {
    let mut events = Vec::new();
    for (kind, x, y) in batch {
        let pos = pos2(x, y);
        let event = match kind.as_str() {
            "char" => Event::Text(
                char::from_u32(x as u32)
                    .filter(|c| !c.is_control())
                    .ok_or("Invalid character")?
                    .to_string(),
            ),
            "Enter" | "Backspace" | "Delete" | "ArrowLeft" | "ArrowRight" | "ArrowUp"
            | "ArrowDown" | "edit" => {
                let name = if kind == "edit" {
                    edit_key(x, modifiers)?.to_string()
                } else {
                    kind
                };
                let key = egui::Key::from_name(&name).ok_or("Unknown key")?;
                events.extend([true, false].map(|pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                }));
                if name.len() == 1 && !modifiers.command {
                    events.push(Event::Text(name));
                }
                continue;
            }
            "move" => Event::PointerMoved(pos),
            "wheel" => Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                delta: vec2(x, y),
                modifiers,
            },
            "leave" => Event::PointerGone,
            "down" | "up" | "middle-down" | "middle-up" | "right-down" | "right-up" => {
                Event::PointerButton {
                    pos,
                    button: match kind.split_once('-') {
                        Some(("middle", _)) => egui::PointerButton::Middle,
                        Some(("right", _)) => egui::PointerButton::Secondary,
                        _ => egui::PointerButton::Primary,
                    },
                    pressed: kind.ends_with("down"),
                    modifiers,
                }
            }
            _ => return Err("Invalid pointer event".into()),
        };
        events.push(event);
    }
    Ok(events)
}

fn frame(
    ctx: &egui::Context,
    start: Instant,
    viewport: &mut Viewport<'_>,
    input: Input,
    paint: &mut impl FnMut(&mut egui::Ui),
) -> Result<Frame, String> {
    let scale = input.scale.clamp(1., 2.);
    let (width, height, scale) = match viewport {
        Viewport::Strip(height) => (input.width.clamp(340, 3840) as f32, *height, scale),
        Viewport::Screen => (input.width.clamp(960, 1800) as f32, 720., scale),
        Viewport::Graphics(_) => (1200., 720., 1.),
    };
    let modifiers = modifiers(input.modifiers);
    let mut events = input_events(input.events, modifiers)?;
    events.insert(0, Event::ModifiersChanged(modifiers));
    let deadline = Instant::now() + Duration::from_millis(input.wait.min(5000));
    let mut output = egui::FullOutput::default();
    loop {
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height))),
            time: Some(start.elapsed().as_secs_f64()),
            events: std::mem::take(&mut events),
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);
        output.append(ctx.run_ui(raw, |ui| paint(ui)));
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(24));
    }
    let ppp = output.pixels_per_point;
    if std::env::var_os("CLIP_DOC_TRACE").is_some() {
        for shape in &output.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                eprintln!("{}", text.galley.text());
            }
        }
    }
    let size = [(width * ppp).round() as u32, (height * ppp).round() as u32];
    let mut meshes = Vec::new();
    let mut callback_index = 0;
    for item in ctx.tessellate(output.shapes, ppp) {
        let mesh = match item.primitive {
            Primitive::Mesh(mesh) => mesh,
            // Embedded native views have no surface behind the sandboxed
            // guide. Keep its normal background where egui would cut a hole.
            Primitive::Clear(_) => continue,
            Primitive::Callback(_) => {
                let Viewport::Graphics(render) = viewport else {
                    continue;
                };
                let texture = egui::TextureId::User(callback_index);
                callback_index += 1;
                let delta =
                    egui::epaint::ImageDelta::full(render(&item), egui::TextureOptions::LINEAR);
                output.textures_delta.push(texture, delta);
                let mut mesh = egui::Mesh::with_texture(texture);
                mesh.add_rect_with_uv(
                    Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height)),
                    Rect::from_min_max(egui::Pos2::ZERO, pos2(1., 1.)),
                    egui::Color32::WHITE,
                );
                mesh
            }
        };
        meshes.push((item.clip_rect, mesh));
    }
    Ok(Frame {
        size,
        pixels_per_point: ppp,
        textures: output.textures_delta,
        meshes,
    })
}

/// Accept bounded pointer batches on a private pipe. Native platform output
/// (including clipboard and window commands) stays inside the example.
pub fn serve(
    ctx: &egui::Context,
    mut viewport: Viewport<'_>,
    mut paint: impl FnMut(&mut egui::Ui),
) -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let input = serde_json::from_str(&line?)?;
        frame(ctx, start, &mut viewport, input, &mut paint)?.write_to(&mut stdout)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editing_keys_can_also_type_but_shortcuts_do_not_insert_text() {
        let send = |c: char, mask| {
            input_events(vec![("edit".into(), c as u32 as f32, 0.)], modifiers(mask))
        };
        let split = send('s', 0).unwrap();
        assert!(matches!(
            split[0],
            Event::Key {
                key: egui::Key::S,
                pressed: true,
                ..
            }
        ));
        assert_eq!(split[2], Event::Text("s".into()));
        let undo = send('Z', 3).unwrap();
        assert_eq!(undo.len(), 2);
        assert!(
            matches!(undo[0], Event::Key{key:egui::Key::Z,modifiers,..} if modifiers.command && modifiers.shift)
        );
        assert!(send('5', 0).is_ok());
        assert!(send('s', 2).is_err());
        assert!(send('i', 2).is_err());
        assert!(send('r', 0).is_err());
        let drag = input_events(vec![("down".into(), 4., 5.)], modifiers(5)).unwrap();
        assert!(
            matches!(drag[0],Event::PointerButton{modifiers,..} if modifiers.shift && modifiers.alt)
        );
    }
}
