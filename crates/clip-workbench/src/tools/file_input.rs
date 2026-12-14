//! One desktop URI target for the visible tool. Never dispatch a previous
//! tab's unfinished drop to a new destination.
mod wayland_drop;

use super::{Category, Tools};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Duration};

#[derive(Copy, Clone, PartialEq)]
pub(super) enum Destination {
    Palette,
    Composition,
    ImageTool(usize),
    Hashes,
}

#[derive(Default)]
pub(super) struct Drops {
    target: Option<wayland_drop::Target>,
    owner: Option<Destination>,
}
impl Drops {
    fn receive(
        &mut self,
        ctx: &egui::Context,
        owner: Option<Destination>,
    ) -> (Option<PathBuf>, bool) {
        if self.owner != owner
            && let Some(target) = self.target.as_mut()
        {
            target.retire();
        }
        self.owner = owner;
        let native = self
            .target
            .as_mut()
            .and_then(|target| target.poll(ctx, owner.is_some()));
        if owner.is_none() {
            return (None, false);
        }
        let hovered = self.target.as_ref().is_some_and(|t| t.hovering())
            || ctx.input(|i| !i.raw.hovered_files.is_empty());
        let path = native
            .or_else(|| ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned())));
        (path, hovered)
    }
}

impl Tools {
    pub(crate) fn attach(&mut self, cc: &eframe::CreationContext<'_>) {
        self.drops.target = wayland_drop::Target::new(cc);
    }
    pub(crate) fn poll_files(&mut self, ctx: &egui::Context, visible: Option<Category>) {
        let owner = match visible.filter(|_| !self.finder.open && !self.art.capturing()) {
            Some(Category::Art) => self.art.destination(),
            Some(Category::Developer)
                if self.selected.get(&Category::Developer)
                    == Some(&super::developer::HASH_PAGE) =>
            {
                Some(Destination::Hashes)
            }
            _ => None,
        };
        let (mut path, hovered) = self.drops.receive(ctx, owner);
        if owner == Some(Destination::Hashes) {
            self.developer.hash_drop(path.take(), hovered);
        }
        self.art.poll_studio(ctx, owner, path, hovered);
    }
}

pub(super) fn choose_file(args: &[&str], cancel: &AtomicBool) -> Result<Option<PathBuf>, String> {
    use std::os::unix::ffi::OsStringExt;
    let output = little_clip_core::CommandRequest::new("zenity")
        .arg("--file-selection")
        .args(args.iter().copied())
        .timeout(Duration::from_secs(600))
        .max_output_bytes(16 * 1024)
        .die_with_parent()
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    if !output.status.success() || output.stdout_truncated {
        return Err("File chooser failed. Enter a path below instead.".into());
    }
    let mut bytes = output.stdout;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    Ok(Some(std::ffi::OsString::from_vec(bytes).into()))
}
