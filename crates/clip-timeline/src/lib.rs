//! Timeline documents, editing and signal processing independent of a UI or audio device.
#![forbid(unsafe_code)]

pub mod audacity;
pub mod stretch;

mod automation;
mod edit;
mod model;
mod time;
pub use automation::{Curve, Point, Shape};
pub use model::*;
pub use time::{Clock, Tempo};
