//! Keep dense catalog inspection off the animated sky's paint path.
use super::{gaia, gpu, sky, world::Backdrop};
use egui::{Pos2, Rect};
use little_clip_core::jobs::task::Task;
use sky::catalog::Star;
use std::{sync::Arc, time::Duration};

#[derive(PartialEq)]
struct Key {
    pointer: Pos2,
    rect: Rect,
    axes: [[f32; 3]; 3],
    fov: [f32; 2],
    eye: Option<[f32; 3]>,
    catalog: usize,
    tiles: Option<usize>,
}

pub(super) struct Hover {
    key: Key,
    since: f64,
    job: Option<Task<Option<Star>>>,
    result: Option<Option<Star>>,
}

pub(super) fn poll(
    slot: &mut Option<Hover>,
    sky: &Backdrop,
    frame: Option<&gaia::Frame>,
    response: &egui::Response,
    pointer: Pos2,
) -> Option<Star> {
    let rect = response.rect;
    let key = Key {
        pointer,
        rect,
        axes: sky.axes,
        fov: sky.fov,
        eye: sky.star_eye,
        catalog: Arc::as_ptr(sky.assets.as_ref()?).addr(),
        tiles: sky.deep_stars.as_ref().map(|data| data.as_ptr().addr()),
    };
    let now = response.ctx.input(|input| input.time);
    if slot.as_ref().is_none_or(|hover| hover.key != key) {
        *slot = Some(Hover {
            key,
            since: now,
            job: None,
            result: None,
        });
    }
    let hover = slot.as_mut()?;
    if let Some(result) = hover.job.as_ref().and_then(Task::poll) {
        hover.job = None;
        hover.result = result.ok();
    }
    if let Some(hit) = &hover.result {
        return hit.clone();
    }
    if hover.job.is_none() && now - hover.since >= 0.09 {
        let sky = sky.clone();
        let frame = frame.cloned();
        hover.job = Some(Task::start(
            &super::STAR_JOBS,
            Duration::from_secs(2),
            move |_| pick(&sky, frame.as_ref(), rect, pointer, |_| true),
        ));
    }
    response
        .ctx
        .request_repaint_after(Duration::from_millis(16));
    None
}

pub(super) fn pick(
    backdrop: &Backdrop,
    frame: Option<&gaia::Frame>,
    rect: Rect,
    pointer: Pos2,
    exposed: impl Fn(Pos2) -> bool,
) -> Option<Star> {
    let catalog = backdrop.assets.as_ref()?.star_catalog()?;
    let view = backdrop.star_view(rect);
    let star = view.pick_from(
        catalog,
        rect,
        pointer,
        backdrop.star_eye,
        backdrop.star_exposure(),
        exposed,
    );
    let catalog_hit = star.and_then(|star| {
        let direction =
            gpu::star_direction(star.direction, star.distance_parsecs, backdrop.star_eye);
        let point = rect.center() + view.offset(direction)?;
        Some((star.clone(), pointer.distance_sq(point)))
    });
    let gaia_hit = frame.and_then(|frame| frame.pick(backdrop, rect, pointer));
    [catalog_hit, gaia_hit]
        .into_iter()
        .flatten()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(star, _)| star)
}
