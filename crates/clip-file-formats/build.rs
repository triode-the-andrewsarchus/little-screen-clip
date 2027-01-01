//! Prepare the shared workbench photograph once at the LUT chart's resolution.
use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    const PHOTO: &str = "../little-clip-core/assets/synth.jpg";
    println!("cargo::rerun-if-changed={PHOTO}");
    let out = PathBuf::from(env::var("OUT_DIR")?);
    let thumbnail = image::open(PHOTO)?.thumbnail_exact(384, 288).into_rgb8();
    fs::write(out.join("lut_reference.rgb"), thumbnail.as_raw())?;
    Ok(())
}
