//! Bounded preview scheduling. Only IDs wait in the queue. A worker snapshots
//! the item after admission and every publication checks its identity again.
use super::{DaemonContext, clipboard_events};
use little_clip_core::{
    AudioWaveform, ClipItem, ClipPayload, ImageThumbnail, SlotId, animation, config::AudioConfig,
};
use std::{collections::VecDeque, path::PathBuf, sync::Arc};
use uuid::Uuid;

const WORKERS: usize = 2;
#[derive(Default)]
pub(super) struct Queue {
    active: Vec<Uuid>,
    pending: VecDeque<Uuid>,
}

impl Queue {
    fn request(&mut self, id: Uuid) -> bool {
        if self.active.contains(&id) || self.pending.contains(&id) {
            return false;
        }
        if self.active.len() < WORKERS {
            self.active.push(id);
            return true;
        }
        if self.pending.len() >= SlotId::all().len() {
            self.pending.pop_front();
        }
        self.pending.push_back(id);
        false
    }

    fn finish(&mut self, id: Uuid) -> Option<Uuid> {
        self.active.retain(|active| *active != id);
        let next = self.pending.pop_front()?;
        self.active.push(next);
        Some(next)
    }
}

fn missing(payload: &ClipPayload) -> bool {
    match payload {
        ClipPayload::Image { thumbnail, .. } => thumbnail.is_none(),
        ClipPayload::Animation { thumbnail, .. } => thumbnail.is_none(),
        ClipPayload::MultiImage { thumbnails, .. } => thumbnails.is_empty(),
        ClipPayload::AudioRef { waveform, .. } => waveform
            .as_ref()
            .is_none_or(|wf| !wf.ch1_peaks.is_empty() && wf.dadaspec.is_none()),
        _ => false,
    }
}

pub(super) fn schedule(item: &ClipItem, ctx: Arc<DaemonContext>) {
    let mut id = item.id;
    if !missing(&item.payload)
        || !ctx
            .previews
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .request(id)
    {
        return;
    }
    tokio::spawn(async move {
        loop {
            let worker = ctx.clone();
            match tokio::task::spawn_blocking(move || generate(&worker, id)).await {
                Ok(Some(next)) => {
                    ctx.refresh_display().await;
                    if let FollowUp::Spectrum(path, config) = next {
                        spectrum(&ctx, id, path, config).await;
                    }
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "Preview worker failed"),
            }
            let Some(next) = ctx
                .previews
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .finish(id)
            else {
                break;
            };
            id = next;
        }
    });
}

enum FollowUp {
    Done,
    Spectrum(PathBuf, Box<AudioConfig>),
}

fn generate(ctx: &DaemonContext, id: Uuid) -> Option<FollowUp> {
    let payload = {
        let slots = ctx.manager.blocking_read();
        SlotId::all()
            .into_iter()
            .filter_map(|slot| slots.get(slot))
            .find(|item| item.id == id)?
            .payload
            .clone()
    };
    match payload {
        ClipPayload::Image { bytes, mime, .. } => {
            let image = ImageThumbnail::generate_with_mime(&bytes, Some(&mime), 320, 220)?;
            ctx.manager.blocking_write().update_thumbnail(id, image)
        }
        ClipPayload::Animation { path, format, .. } => {
            let thumbnail = if matches!(format.as_str(), "GIF" | "WEBP") {
                animation::decode_animated_gif_or_webp(&path, 200, 150, 25)
            } else if animation::is_video_path(&path) {
                animation::extract_video_preview_frames(&path, 200, 150, 25, 2.5, true)
            } else {
                None
            }?;
            ctx.manager
                .blocking_write()
                .update_animation_thumbnail(id, thumbnail)
        }
        ClipPayload::MultiImage {
            paths,
            preview_indices,
            ..
        } => {
            let thumbs: Vec<_> = preview_indices
                .iter()
                .filter_map(|&index| paths.get(index))
                .filter_map(|path| {
                    let bytes = little_clip_core::kernel_interface::read_content_bounded(
                        path,
                        clipboard_events::TRANSFER_LIMIT as usize,
                    )
                    .ok()?;
                    ImageThumbnail::generate_with_mime(
                        &bytes,
                        Some(&little_clip_core::item::guess_image_mime(path)),
                        200,
                        160,
                    )
                })
                .collect();
            !thumbs.is_empty()
                && ctx
                    .manager
                    .blocking_write()
                    .update_multi_image_thumbnails(id, thumbs)
        }
        ClipPayload::AudioRef {
            path, duration_ms, ..
        } => return waveform(ctx, id, path, duration_ms),
        _ => false,
    }
    .then_some(FollowUp::Done)
}

fn waveform(ctx: &DaemonContext, id: Uuid, path: PathBuf, duration_ms: u64) -> Option<FollowUp> {
    let config = ctx.config.blocking_read().audio.clone();
    let (waveform, next) = match little_clip_core::compute_plain_waveform(&path, 200, &config) {
        Some(waveform) => (waveform, FollowUp::Spectrum(path, Box::new(config))),
        None => {
            tracing::warn!(?path, "Failed to decode audio waveform");
            (
                AudioWaveform {
                    dadaspec: None,
                    channels: 2,
                    sample_rate: 44100,
                    duration_ms,
                    ch1_peaks: Vec::new(),
                    ch2_peaks: None,
                    spectral_colors: None,
                    is_snippet: false,
                    snippet_start_ms: 0,
                    snippet_duration_ms: 0,
                },
                FollowUp::Done,
            )
        }
    };
    ctx.manager
        .blocking_write()
        .update_audio_waveform(id, waveform)
        .then_some(next)
}

async fn spectrum(ctx: &DaemonContext, id: Uuid, path: PathBuf, config: Box<AudioConfig>) {
    let current = {
        let slots = ctx.manager.read().await;
        SlotId::all()
            .into_iter()
            .filter_map(|slot| slots.get(slot))
            .any(|item| item.id == id)
    };
    if !current {
        return;
    }
    let colors = tokio::task::spawn_blocking(move || {
        little_clip_core::compute_spectral_colors(&path, 200, &config)
    })
    .await;
    if let Ok(Some(colors)) = colors {
        let updated = ctx
            .manager
            .write()
            .await
            .attach_audio_spectral_colors(id, colors);
        if updated {
            ctx.refresh_display().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn decode_requires_a_live_slot_and_updates_all_copies() {
        use super::super::tests::{PIXEL_PNG, test_context};
        let ctx = test_context(Default::default());
        let item = ClipItem::from_image(PIXEL_PNG.to_vec(), 1, 1, "image/png");
        let id = item.id;
        let worker = ctx.clone();
        assert!(
            tokio::task::spawn_blocking(move || generate(&worker, id))
                .await
                .unwrap()
                .is_none()
        );
        {
            let mut slots = ctx.manager.write().await;
            slots.push_left(item.clone());
            slots.push_right(item);
        }
        let worker = ctx.clone();
        assert!(matches!(
            tokio::task::spawn_blocking(move || generate(&worker, id))
                .await
                .unwrap(),
            Some(FollowUp::Done)
        ));
        let slots = ctx.manager.read().await;
        for slot in [slots.left_hand(), slots.right_hand()] {
            assert!(!missing(&slot.unwrap().payload));
        }
    }

    #[test]
    fn burst_coalesces_duplicates_and_bounds_waiting_ids() {
        let mut queue = Queue::default();
        let ids: Vec<_> = (0..32).map(|_| Uuid::new_v4()).collect();
        for (index, &id) in ids.iter().enumerate() {
            assert_eq!(queue.request(id), index < WORKERS);
            assert!(!queue.request(id));
        }
        assert_eq!(queue.active.len(), WORKERS);
        assert_eq!(queue.pending.len(), SlotId::all().len());
        assert_eq!(
            queue.finish(ids[0]),
            Some(ids[ids.len() - SlotId::all().len()])
        );
        assert_eq!(queue.active.len(), WORKERS);
    }
}
