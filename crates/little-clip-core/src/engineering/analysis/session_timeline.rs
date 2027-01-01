//! Passive view of a saved signal session. Recording paths stay inert.
use super::Clock;
use crate::file_source::read_file_snapshot;
use serde::{Deserialize, de::IgnoredAny};
use std::{
    collections::BTreeSet,
    ops::Range,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Latest saved recipe version.
pub const VERSION: u32 = 2;
/// Maximum recording count in one recipe.
pub const MAX_SOURCES: usize = 8;
/// Maximum recipe size, including UI state.
pub const MAX_BYTES: usize = 2 << 20;

/// The displayable part of an analysis recipe, with recording spans aligned to workspace time.
pub struct Timeline {
    pub span: Range<f64>,
    pub equations: usize,
    pub recordings: Vec<(String, Range<f64>)>,
}

#[derive(Deserialize)]
struct Recipe {
    version: u32,
    span: Range<f64>,
    sources: Vec<Recording>,
    derived: Derived,
}

#[derive(Deserialize)]
struct Derived {
    equations: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
struct Recording {
    id: u64,
    path: String,
    revision: Vec<u8>,
    channels: Vec<(String, String)>,
    native_domain: Range<f64>,
    clock: Option<Clock>,
    offset: Option<f64>,
}

impl Recording {
    fn interval(self, version: u32) -> Result<(String, Range<f64>), String> {
        let clock =
            saved_clock(version, self.clock, self.offset).ok_or("Invalid saved recording clock")?;
        if !(1..u64::MAX / 2).contains(&self.id)
            || self.revision.len() != 56
            || self.channels.len() > 1024
            || !valid_span(&self.native_domain)
            || !clock.maps_range(&self.native_domain)
        {
            return Err("Invalid saved recording timeline".into());
        }
        let filename = self.path.rsplit('/').next().unwrap_or("");
        let filename: String = filename.chars().take(64).collect();
        Ok((
            format!("{filename} · {} channels", self.channels.len()),
            clock.workspace_range(&self.native_domain),
        ))
    }
}

impl Timeline {
    /// Reads only the saved display data from a guarded recipe snapshot.
    ///
    /// # Errors
    /// Rejects unsupported versions, malformed timelines, oversized or cancelled input.
    pub fn read(path: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Opening analysis was cancelled".into());
        }
        let bytes = read_file_snapshot(path, MAX_BYTES)?;
        Self::parse(&bytes, cancel)
    }

    /// Parses a guarded snapshot without following any recording paths.
    ///
    /// # Errors
    /// Rejects oversized, invalid or cancelled sessions.
    pub fn parse(bytes: &[u8], cancel: &AtomicBool) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("Analysis session exceeds the size limit".into());
        }
        let recipe: Recipe = serde_json::from_slice(bytes)
            .map_err(|error| format!("Invalid analysis session: {error}"))?;
        if !(1..=VERSION).contains(&recipe.version)
            || !(1..=MAX_SOURCES).contains(&recipe.sources.len())
            || !valid_span(&recipe.span)
            || recipe.derived.equations.len() > 32
        {
            return Err("Invalid analysis session timeline".into());
        }
        let mut ids = BTreeSet::new();
        let mut recordings = Vec::with_capacity(recipe.sources.len());
        for source in recipe.sources {
            if cancel.load(Ordering::Relaxed) || !ids.insert(source.id) {
                return Err("Invalid or cancelled recording timeline".into());
            }
            recordings.push(source.interval(recipe.version)?);
        }
        Ok(Self {
            span: recipe.span,
            equations: recipe.derived.equations.len(),
            recordings,
        })
    }
}

/// Checks the common saved time span constraints.
pub fn valid_span(span: &Range<f64>) -> bool {
    span.start.is_finite() && span.end.is_finite() && !span.is_empty()
}

/// Selects the clock field appropriate to the saved recipe version.
pub fn saved_clock(version: u32, clock: Option<Clock>, offset: Option<f64>) -> Option<Clock> {
    match (version, clock, offset) {
        (1, None, Some(offset)) => Some(Clock::offset(offset)),
        (VERSION, Some(clock), None) => Some(clock),
        _ => None,
    }
}
