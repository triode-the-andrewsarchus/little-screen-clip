//! Optional GDAL bridge. Only the positively identified driver sees /input.
//! No VRT, virtual filesystem paths from a document, PAM writes or network.
use super::{super::sandbox, AtomicBool, File, Raster};
use little_clip_core::CommandRequest;
use serde::Deserialize;
use std::{io::Cursor, path::Path};

#[derive(Deserialize)]
struct Header {
    size: [u32; 2],
    bands: Vec<Channel>,
    #[serde(rename = "geoTransform")]
    transform: Option<[f64; 6]>,
}
#[derive(Deserialize)]
struct Channel {
    #[serde(rename = "noDataValue")]
    nodata: Option<serde_json::Value>,
    #[serde(default)]
    description: String,
    #[serde(rename = "colorInterpretation", default)]
    color: String,
}

pub(super) fn available() -> bool {
    Path::new("/usr/bin/gdalinfo").is_file() && Path::new("/usr/bin/gdal_translate").is_file()
}

fn command(file: &File, program: &str, driver: &str) -> Result<CommandRequest, String> {
    let mut request = sandbox::input(file)?;
    // Integration tests can use an unpacked distro package without installing
    // libraries on the workstation or changing production helper discovery.
    let prefix = "/usr";
    #[cfg(test)]
    let prefix = if let Some(dir) = std::env::var_os("LITTLE_CLIP_TEST_GDAL_USR") {
        request = request.arg("--ro-bind").arg(dir).args([
            "/opt/gdal",
            "--setenv",
            "LD_LIBRARY_PATH",
            "/opt/gdal/lib",
            "--setenv",
            "PROJ_DATA",
            "/opt/gdal/share/proj",
            "--setenv",
            "GDAL_DATA",
            "/opt/gdal/share/gdal",
        ]);
        "/opt/gdal"
    } else {
        prefix
    };
    request = request.args([
        "--setenv",
        "GDAL_DISABLE_READDIR_ON_OPEN",
        "EMPTY_DIR",
        "--setenv",
        "GDAL_PAM_ENABLED",
        "NO",
        "--setenv",
        "GDAL_DRIVER_PATH",
        "disable",
        "--setenv",
        "PROJ_NETWORK",
        "OFF",
        "--setenv",
        "GDAL_CACHEMAX",
        "48",
    ]);
    Ok(request
        .arg(format!("{prefix}/bin/{program}"))
        .args(["-if", driver]))
}

fn header(file: &File, tag: &str, cancel: &AtomicBool) -> Result<(Header, &'static str), String> {
    let driver = match tag {
        "gdal-hfa" => "HFA",
        "gdal-gsag" => "GSAG",
        "gdal-gsbg" => "GSBG",
        "gdal-gs7bg" => "GS7BG",
        "gdal-bt" => "BT",
        "geotiff" => "GTiff",
        _ => return Err("Unsupported GDAL driver".into()),
    };
    if !cfg!(test) && !available() {
        return Err("Install gdalinfo and gdal_translate for this raster format".into());
    }
    let info = command(file, "gdalinfo", driver)?
        .args(["-json", "-nomd", "-norat", "-noct", "-nofl", "/input"])
        .max_output_bytes(2 << 20);
    let header: Header =
        serde_json::from_slice(&sandbox::output(info, cancel)?).map_err(|e| e.to_string())?;
    Ok((header, driver))
}

pub(super) fn dimensions(
    file: &File,
    tag: &str,
    cancel: &AtomicBool,
) -> Result<([u32; 2], usize), String> {
    let (header, _) = header(file, tag, cancel)?;
    Ok((header.size, header.bands.len()))
}

pub(super) fn read(
    file: &mut File,
    tag: &str,
    edge: usize,
    cancel: &AtomicBool,
) -> Result<Raster, String> {
    let (header, driver) = header(file, tag, cancel)?;
    let (edge, [w, h]) = header.preview(edge)?;
    // Appending no-data metadata to a non-seekable GTiff can relocate its
    // strip directory over the samples. Use per-band values from gdalinfo.
    let command = command(file, "gdal_translate", driver)?
        .args(["-q", "-of", "GTiff", "-ot", "Float32", "-outsize"])
        .arg(w.to_string())
        .arg(h.to_string())
        .args([
            "-r",
            "nearest",
            "-noxmp",
            "-norat",
            "-mask",
            "none",
            "-a_nodata",
            "none",
            "-co",
            "INTERLEAVE=PIXEL",
            "/input",
            "/vsistdout/",
        ]);
    let bytes = sandbox::output(command, cancel)?;
    let mut r = super::tiff::decode(Cursor::new(bytes), edge, cancel)?;
    if r.size != [w, h] || r.bands.len() != header.bands.len() {
        return Err("Unexpected GDAL output geometry".into());
    }
    r.size = header.size;
    r.coordinates = header.transform;
    for (band, meta) in r.bands.iter_mut().zip(header.bands) {
        meta.apply(band)
    }
    Ok(r)
}
impl Header {
    fn preview(&self, edge: usize) -> Result<(usize, [u32; 2]), String> {
        let [width, height] = self.size;
        let bands = self.bands.len();
        if width == 0 || height == 0 || !(1..=64).contains(&bands) {
            return Err("Unsupported GDAL dimensions".into());
        }
        let edge = edge.min(((6 << 20) as f64 / bands as f64).sqrt() as usize);
        let ratio = (f64::from(width.max(height)) / edge as f64).max(1.);
        let [w, h] = self
            .size
            .map(|n| ((f64::from(n) / ratio).round() as u32).max(1));
        Ok((edge, [w, h]))
    }
}
impl Channel {
    fn apply(self, band: &mut super::Band) {
        if let Some(no_data) = self.nodata.and_then(|v| v.as_f64()) {
            for value in &mut band.values {
                if *value == no_data as f32 {
                    *value = f32::NAN
                }
            }
        }
        if !self.description.is_empty() && self.description.len() <= 128 {
            band.name = self.description
        } else if matches!(self.color.as_str(), "Red" | "Blue" | "Green" | "Alpha") {
            band.name = self.color;
        }
    }
}
