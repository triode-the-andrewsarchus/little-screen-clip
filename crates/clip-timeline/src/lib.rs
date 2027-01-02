//! Timeline documents, editing and signal processing independent of a UI or audio device.
#![forbid(unsafe_code)]

pub mod audacity;
pub mod compression;
pub mod effects;
pub mod equalizer;
pub mod spectral;
pub mod stretch;
pub mod timewarp;
pub mod wave;

mod ara;
pub use ara::RegionRender;
mod automation;
mod cuts;
pub use cuts::CutLine;
mod device;
mod edit;
pub use device::{Device, Parameter, Slot};
pub mod performance;
pub mod pitch;
pub mod rhythm;
mod section;
pub use section::Section;
mod sequence;
pub use sequence::*;
mod media;
pub mod midi;
pub mod mix;
mod model;
pub mod native;
pub use media::{Audio, Bank, Page, PageCache, Peak, STRIDE, Session};
mod time;
pub use automation::{Curve, Point, Shape};
pub use model::*;
pub use time::{Anchor, ClipTempo, Clock, MeterChange, Tempo};
