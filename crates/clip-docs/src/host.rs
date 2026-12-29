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
}

fn input_events(batch: Vec<(String, f32, f32)>) -> Result<Vec<Event>, String> {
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
            | "ArrowDown" => {
                let key = egui::Key::from_name(&kind).ok_or("Unknown key")?;
                events.extend([true, false].map(|pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }));
                continue;
            }
            "move" => Event::PointerMoved(pos),
            "wheel" => Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                delta: vec2(x, y),
                modifiers: egui::Modifiers::NONE,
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
                    modifiers: egui::Modifiers::NONE,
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
    let mut events = input_events(input.events)?;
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
