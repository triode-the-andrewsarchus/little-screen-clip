//! Workbench orchestration, organized by lifecycle and interaction responsibility.

use super::*;

mod actions;
mod daemon_actions;
pub(super) use daemon_actions::{DaemonMutation, DaemonMutationKind, action_result};
mod background;
pub(super) use background::{ClipboardSelection, MirrorJob, PaletteDiscovery, PaletteOpsJob};
mod appearance;
mod header;
mod image_sessions;
mod loaders;
mod rolling_editor;
mod shortcuts;
mod startup;
mod timeline;
pub(super) use timeline::{Leave, TimelineLoad};
mod update;
mod viewers;
