//! Bounded source-row browsing shared by offline network and bus captures.

pub(super) mod rows;
pub(super) mod table;

pub(super) use super::read_job::{Job, KeyedJob, keyed_poll, poll, start};

pub(super) const PAGE_ROWS: u64 = 8192;
