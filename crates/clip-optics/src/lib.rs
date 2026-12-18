//! Physical optics for the Little Screen Clip workbench.
//!
//! Lengths are millimeters unless a name includes a unit suffix. Complex
//! amplitudes use exp(−iωt). Arrays are row major, with x right and y down.
//! Each incoherent mode and wavelength owns its own field until detection.
pub use num_complex::Complex64 as C;
pub mod archive;
pub mod experiment;
pub mod field;
pub mod formula;
pub mod mask;
pub mod polarimetry;
pub mod pupil;
pub mod relay;
