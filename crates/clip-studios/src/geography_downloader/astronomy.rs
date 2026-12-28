//! Offline astronomy derivatives. The executable carries the converters, never
//! imports scripts from the asset tree, and publishes only the listed outputs.
use super::*;
use little_clip_core::file_source::read_file_snapshot;
use std::ffi::OsStr;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pack {
    task: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub mb: u64,
    folder: &'static str,
    outputs: &'static [&'static str],
}

const SMALL: &str = "solar-catalogs-v1";
const DEEP: &str = "deep-sky-v1";
const COSMOS: &str = "cosmos-v1";
pub const PACKS: &[Pack] = &[
    Pack {
        task: "orbits",
        label: "Small-body orbits",
        description: "MPC main belt and Trojans, JPL comets and trans-Neptunian objects, OSSOS and modeled belts",
        mb: 116,
        folder: SMALL,
        outputs: &[
            "comets.csv",
            "known-tnos.csv",
            "main-belt.csv",
            "modeled-tnos.csv",
        ],
    },
    Pack {
        task: "spacecraft",
        label: "Spacecraft and telescopes",
        description: "NASA 3D models, the Voyager Golden Record photograph and JPL mission tracks",
        mb: 38,
        folder: solar::missions::DIRECTORY,
        outputs: &[
            "voyager.craft",
            "hubble.craft",
            "webb.craft",
            "roman.craft",
            "parker.craft",
            "horizons.craft",
            "eagle.craft",
            "pioneer.craft",
            "golden-record.jpg",
            "missions.json",
        ],
    },
    Pack {
        task: "passes",
        label: "Historic comet passes",
        description: "Horizons tracks for Halley, Hale–Bopp, NEOWISE, 67P and Rosetta, plus the 67P nucleus",
        mb: 7,
        folder: SMALL,
        outputs: &[
            "halley-1986.json",
            "hale-bopp-1997.json",
            "neowise-2020.json",
            "rosetta-67p.json",
            "rosetta-relative.csv",
            "67p-mtp019.obj",
        ],
    },
    Pack {
        task: "shapes",
        label: "Mission shape models",
        description: "Rosetta 67P, Dawn Ceres and New Horizons Arrokoth",
        mb: 15,
        folder: SMALL,
        outputs: &[
            "67p-mtp019.obj",
            "ceres-dawn.obj",
            "arrokoth-porter-2024.obj",
        ],
    },
    Pack {
        task: "exoplanets",
        label: "Exoplanet systems",
        description: "NASA Exoplanet Archive · planetary systems, orbital elements and modeled appearances",
        mb: 6,
        folder: sky::DIRECTORY,
        outputs: &["exoplanets-v1.json"],
    },
    Pack {
        task: "pulsars",
        label: "Pulsars and magnetars",
        description: "ATNF · neutron star coordinates, estimated distances and spin periods",
        mb: 3,
        folder: sky::DIRECTORY,
        outputs: &["pulsars-v1.json"],
    },
    Pack {
        task: "periodic",
        label: "Variable stars",
        description: "Hipparcos periods, epochs and brightness ranges for modeled light curves",
        mb: 1,
        folder: sky::DIRECTORY,
        outputs: &["periodic-v1.json"],
    },
    Pack {
        task: "profiles",
        label: "Star profiles and spectra",
        description: "Hipparcos properties, constellation boundaries and reference spectra",
        mb: 17,
        folder: sky::DIRECTORY,
        outputs: &["hip-properties-v1.zst", "stellar-reference-v1.zst"],
    },
    Pack {
        task: "band",
        label: "Milky Way sky detail",
        description: "NASA Deep Star Maps, aligned and blended along the Galactic plane",
        mb: 375,
        folder: sky::DIRECTORY,
        outputs: &["milkyway-8192x1536.rgb.zst"],
    },
    Pack {
        task: "clusters",
        label: "Star clusters",
        description: "Hunt & Reffert clusters with individual Gaia members",
        mb: 14,
        folder: DEEP,
        outputs: &["clusters-v1.json", "members-v1.zst"],
    },
    Pack {
        task: "nebulae",
        label: "Nebulae",
        description: "24 survey fields and 12 Hubble views including the Keyhole Nebula and Finger of God",
        mb: 85,
        folder: DEEP,
        outputs: &["nebulae-v2.json", "nebulae-v2.jpg"],
    },
    Pack {
        task: "neighborhood",
        label: "Solar neighborhood and galaxies",
        description: "Voyager tracks, nearby Gaia stars, modeled Galactic disk and Local Group catalog",
        mb: 44,
        folder: COSMOS,
        outputs: &["nearby.zst", "galaxies.json", "disk.zst", "voyager.json"],
    },
    Pack {
        task: "structure",
        label: "Galactic structure and Spitzer galaxies",
        description: "Milky Way and M31 star formation, streams, globular orbits and over 1,000 S⁴G galaxies",
        mb: 24,
        folder: COSMOS,
        outputs: &["tracers.zst", "globular.zst", "spitzer.json"],
    },
    Pack {
        task: "web",
        label: "Laniakea and the cosmic web",
        description: "Cosmicflows-4, 2MRS, Sloan filaments and a separately colored model beyond Sloan coverage",
        mb: 20,
        folder: COSMOS,
        outputs: &["cosmic-web.zst", "modeled-web.zst"],
    },
    Pack {
        task: "medium",
        label: "Local Bubble and molecular clouds",
        description: "3D shell and ten nearby cloud regions · 5.4 MB installed",
        mb: 184,
        folder: COSMOS,
        outputs: &["medium.zst", "medium.json"],
    },
    Pack {
        task: "dust",
        label: "Interstellar dust",
        description: "Edenhofer et al. 3D extinction map, streamed into a 2.4 MB volume",
        mb: 1624,
        folder: COSMOS,
        outputs: &["dust.zst"],
    },
];

// Sizes match the fixed atlas dimensions and record strides accepted by the
// corresponding loaders. Reject even valid Zstandard frames with the wrong layout.
fn compressed_output(name: &str, data: &[u8]) -> bool {
    let (limit, stride) = match name {
        "milkyway-8192x1536.rgb.zst" => (8192 * 1536 * 3, 8192 * 1536 * 3),
        "disk.zst" => (3 * 1024 * 1024, 3 * 1024 * 1024),
        "medium.zst" => (320usize.pow(3), 320usize.pow(3)),
        "dust.zst" => (256 * 256 * 256, 256 * 256 * 256),
        "members-v1.zst" => (150_000 * 28, 28),
        "hip-properties-v1.zst" => (130_000 * 32, 32),
        "nearby.zst" => (340_000 * 40, 40),
        "modeled-web.zst" | "tracers.zst" | "globular.zst" => {
            return sky::cosmos::structure_data(name, data).is_some();
        }
        "cosmic-web.zst" => {
            return zstd::bulk::decompress(data, 400_000 * 16)
                .is_ok_and(|b| b.len() >= 350_000 * 16 && b.len() % 16 == 0);
        }
        "stellar-reference-v1.zst" => {
            return zstd::bulk::decompress(data, 512 * 1024).is_ok_and(|bytes| {
                serde_json::from_slice::<serde_json::Value>(&bytes)
                    .is_ok_and(|v| v["measured"].is_object())
            });
        }
        _ => return false,
    };
    zstd::bulk::decompress(data, limit)
        .is_ok_and(|bytes| !bytes.is_empty() && bytes.len() % stride == 0)
}

/// Read packs only when the Astronomy tab is opened, off the UI thread.
#[derive(Default)]
pub struct Inventory {
    installed: Option<Vec<Pack>>,
    checking: Option<Task<Vec<Pack>>>,
}

impl Inventory {
    pub fn poll(&mut self, ctx: &egui::Context, root: &Path) -> Option<&[Pack]> {
        if self.installed.is_none() {
            let check = self.checking.get_or_insert_with(|| {
                let root = root.to_owned();
                Task::start_unbounded(asset_workers(), move |cancel| {
                    PACKS
                        .iter()
                        .copied()
                        .take_while(|_| !cancel.load(Ordering::Relaxed))
                        .filter(|pack| pack.files(&root).is_ok())
                        .collect()
                })
            });
            if let Some(result) = check.poll() {
                self.checking = None;
                self.installed = Some(result.unwrap_or_default());
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        self.installed.as_deref()
    }
}

fn json_output(name: &str, data: &[u8]) -> bool {
    match name {
        "nebulae-v2.json" => sky::deep_sky::nebula_fields(data).is_some(),
        "periodic-v1.json" => sky::profiles::periodic_records(data).len() >= 2000,
        "missions.json" => {
            // Older tracks remain usable offline. Offer a refresh when the
            // short Hubble prediction window no longer reaches today.
            solar::missions::parse(data)
                .and_then(|tracks| {
                    let orbit = tracks.get(&solar::missions::HUBBLE)?;
                    solar::missions::hubble_km(orbit, solar::scene_day(chrono::Utc::now()))
                })
                .is_some()
        }
        "medium.json" => sky::deep_sky::medium(data).is_some(),
        "spitzer.json" => sky::deep_sky::spitzer(data).is_some(),
        _ => serde_json::from_slice::<serde_json::Value>(data).is_ok_and(|v| {
            if name == "galaxies.json" {
                return v.as_array().is_some_and(|objects| {
                    objects.iter().any(|o| o["galaxy"]["mean_v"].is_number())
                });
            }
            v.as_array().is_some_and(|a| !a.is_empty())
                || v["result"].as_str().is_some_and(|s| s.contains("$$EOE"))
        }),
    }
}

// Legacy packs remain readable offline. Offer a fresh download when the
// exoplanet catalog predates the per-planet surface data.
fn current_stellar_pack(name: &str, data: &[u8]) -> bool {
    let systems = sky::stellar::parse(data);
    if systems.len() < 3000 {
        return false;
    }
    if name != "exoplanets-v1.json" {
        return true;
    }
    systems.iter().all(|s| {
        s.bodies
            .iter()
            .any(|b| b.kind == sky::stellar::Kind::Planet)
            && s.bodies
                .iter()
                .filter(|b| b.kind == sky::stellar::Kind::Planet)
                .all(|b| b.appearance.is_some())
    })
}

impl Pack {
    pub fn small_bodies(self) -> bool {
        self.folder == SMALL
    }

    fn files(self, root: &Path) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
        self.outputs
            .iter()
            .map(|&name| {
                let data = read_file_snapshot(&root.join(self.folder).join(name), 40_000_000)?;
                let valid = if name == "nebulae-v2.jpg" {
                    data.len() <= 38_000_000
                        && data.ends_with(&[255, 217])
                        && image::ImageReader::with_format(
                            std::io::Cursor::new(&data),
                            image::ImageFormat::Jpeg,
                        )
                        .into_dimensions()
                        .is_ok_and(|size| size == (6144, 6144))
                } else if sky::stellar::FILES.contains(&name) {
                    current_stellar_pack(name, &data)
                } else {
                    match name.rsplit_once('.').unwrap().1 {
                        "craft" => solar::spacecraft::Model::decode(&data).is_some(),
                        "jpg" if name == "golden-record.jpg" => {
                            solar::spacecraft::record(&data).is_some()
                        }
                        "zst" => compressed_output(name, &data),
                        "json" => json_output(name, &data),
                        "csv" => {
                            data.len() > 1024
                                && data.starts_with(if name == "rosetta-relative.csv" {
                                    b"unix_seconds,"
                                } else {
                                    b"designation,"
                                })
                        }
                        "obj" => data.len() > 100_000 && data.windows(3).any(|v| v == b"\nf "),
                        _ => false,
                    }
                };
                valid
                    .then_some((name, data))
                    .ok_or_else(|| format!("Invalid astronomy data: {name}"))
            })
            .collect()
    }
}

macro_rules! converter {
    ($name:literal) => {
        (
            concat!($name, ".py"),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../scripts/",
                $name,
                ".py"
            )),
        )
    };
}
const WORKER: [(&str, &str); 11] = [
    converter!("prepare_spacecraft"),
    converter!("prepare_medium"),
    converter!("prepare_galactic"),
    converter!("prepare_stellar"),
    converter!("prepare_astronomy"),
    converter!("prepare_moon_maps"),
    converter!("prepare_cosmos"),
    converter!("prepare_solar_catalogs"),
    converter!("prepare_star_profiles"),
    converter!("prepare_deep_sky"),
    converter!("prepare_milky_way"),
];

impl DownloadSession<'_> {
    fn prerequisites(&self, pack: Pack, base: f32, span: f32) -> Result<(), String> {
        if matches!(pack.task, "periodic" | "spacecraft") {
            return Ok(());
        }
        if pack.task == "structure" {
            let parent = PACKS
                .iter()
                .find(|p| p.task == "neighborhood")
                .ok_or("Missing neighborhood pack")?;
            return self.astronomy(*parent, base, span * 0.2);
        }
        if !pack.small_bodies() {
            self.run(DownloadPack::Sky, base, span * 0.1)?;
            self.run(DownloadPack::StarCatalog, base + span * 0.1, span * 0.1)?;
        } else if pack.task != "orbits" {
            self.astronomy(
                PACKS
                    .iter()
                    .copied()
                    .find(|p| p.task == "orbits")
                    .ok_or("Missing orbit pack")?,
                base,
                span * 0.2,
            )?;
        }
        Ok(())
    }

    pub(super) fn astronomy(&self, pack: Pack, base: f32, span: f32) -> Result<(), String> {
        self.prerequisites(pack, base, span)?;
        if pack.files(&self.root.path()).is_ok() {
            return Ok(());
        }
        // Dust is read in ranges, never staged as a multi-gigabyte FITS file.
        let scratch = match pack.task {
            "periodic" => 2,
            "orbits" => 180,
            "passes" => 12,
            "band" => 1150,
            _ => 650,
        };
        require_space(self.remaining()?, scratch * 1_000_000)?;
        self.report(
            base + span * 0.2,
            &format!("Downloading and preparing {}…", pack.label),
        );
        let work = tempfile::Builder::new()
            .prefix(".astronomy-")
            .tempdir_in(self.root.path())
            .map_err(|e| e.to_string())?;
        self.prepare(pack.task, pack.label, work.path(), base, span)?;
        let files = pack.files(work.path())?;
        drop(work);
        require_space(
            self.remaining()?,
            files.iter().map(|(_, v)| v.len() as u64).sum(),
        )?;
        if self.cancelled.load(Ordering::Relaxed) {
            return Err("Download cancelled".into());
        }
        let output = AssetDirectory::create(&self.root.path().join(pack.folder))
            .map_err(|e| e.to_string())?;
        for (name, bytes) in files {
            output
                .write(OsStr::new(name), &bytes)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub(super) fn moon_map(
        &self,
        asset: &solar::assets::Download,
        spec: &solar::assets::Preparation,
        base: f32,
        span: f32,
    ) -> Result<(), String> {
        use solar::assets::{PREVIEW, PREVIEW_SIZE, prepared_image};
        if asset.present(&self.root.path())
            && let Ok(dir) = AssetDirectory::open(&self.root.path().join(&asset.folder))
            && let Ok(preview) = dir.open_file(OsStr::new(PREVIEW))
            && prepared_image(&preview, PREVIEW_SIZE)
        {
            return Ok(());
        }
        let bytes = *asset.size.end();
        require_space(self.remaining()?, bytes + 90_000_000)?;
        let work = tempfile::Builder::new()
            .prefix(".moon-")
            .tempdir_in(self.root.path())
            .map_err(|e| e.to_string())?;
        self.download_checked_files(
            work.path(),
            [("source", asset.url.as_str(), asset.size.clone())],
            |_, _| true,
            base,
            span * 0.7,
        )?;
        fs::write(
            work.path().join("map.json"),
            serde_json::to_vec(spec).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        self.prepare(
            "moon",
            "moon imagery",
            work.path(),
            base + span * 0.7,
            span * 0.3,
        )?;
        self.install_moon_images(work.path(), asset, spec)
    }

    fn install_moon_images(
        &self,
        work: &Path,
        asset: &solar::assets::Download,
        spec: &solar::assets::Preparation,
    ) -> Result<(), String> {
        use solar::assets::{PREVIEW, PREVIEW_SIZE, prepared_image};
        let output = AssetDirectory::create(&self.root.path().join(&asset.folder))
            .map_err(|e| e.to_string())?;
        let prepared = AssetDirectory::open(work).map_err(|e| e.to_string())?;
        for (name, size) in [(PREVIEW, PREVIEW_SIZE), (asset.name, spec.size)] {
            let mut file = prepared
                .open_file(OsStr::new(name))
                .map_err(|e| e.to_string())?;
            if !prepared_image(&file, size) {
                return Err(format!("Invalid prepared map: {name}"));
            }
            let mut stage = output.stage().map_err(|e| e.to_string())?;
            std::io::copy(&mut file, &mut stage).map_err(|e| e.to_string())?;
            if self.cancelled.load(Ordering::Relaxed) {
                return Err("Download cancelled".into());
            }
            output
                .install(stage, OsStr::new(name))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn prepare(
        &self,
        task: &str,
        label: &str,
        path: &Path,
        base: f32,
        span: f32,
    ) -> Result<(), String> {
        for (name, source) in WORKER {
            fs::write(path.join(name), source).map_err(|e| e.to_string())?;
        }
        let input = match task {
            "band" => Some(sky::STARS),
            "clusters" | "neighborhood" => Some(sky::catalog::HYG),
            _ => None,
        };
        if let Some(name) = input {
            let file = Path::new(sky::DIRECTORY).join(name);
            let bytes = read_file_snapshot(&self.root.path().join(&file), 64_000_000)?;
            fs::create_dir(path.join(sky::DIRECTORY))
                .and_then(|_| fs::write(path.join(file), bytes))
                .map_err(|e| e.to_string())?;
        }
        let started = Instant::now();
        let mut updated = Duration::ZERO;
        let result = CommandRequest::new("python3")
            .args(["-I", "-u", "prepare_astronomy.py", task])
            .current_dir(path)
            .own_process_group()
            .die_with_parent()
            .timeout(Duration::from_secs(7200))
            .run_cancellable_with_progress(self.cancelled, || {
                let elapsed = started.elapsed();
                if elapsed.saturating_sub(updated) < Duration::from_secs(1) {
                    return;
                }
                updated = elapsed;
                let fraction = read_file_snapshot(&path.join("progress"), 64)
                    .ok()
                    .and_then(|v| std::str::from_utf8(&v).ok()?.parse::<f32>().ok())
                    .unwrap_or_default()
                    .clamp(0., 1.);
                self.report(
                    base + span * (0.2 + 0.77 * fraction),
                    &format!("Preparing {} · {}s", label, elapsed.as_secs()),
                );
            })
            .map_err(|e| format!("Python 3 preparation failed: {e}"))?;
        if !result.status.success() {
            let message = result.stderr_lossy();
            return Err(message
                .lines()
                .rev()
                .find(|s| !s.is_empty())
                .unwrap_or("Astronomy preparation failed")
                .chars()
                .take(350)
                .collect());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncated_derivatives_are_never_reused() {
        let bad = zstd::bulk::compress(&[0; 32], 1).unwrap();
        for file in [
            "tracers.zst",
            "globular.zst",
            "cosmic-web.zst",
            "dust.zst",
            "disk.zst",
            "members-v1.zst",
            "stellar-reference-v1.zst",
        ] {
            assert!(!compressed_output(file, &bad));
        }
    }

    #[test]
    #[ignore = "Live network download into a temporary asset root"]
    fn clean_install() {
        let base = std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap();
        let temp = tempfile::tempdir_in(base).unwrap();
        let (root, _owner) = begin_download(temp.path()).unwrap();
        let config = AppConfig::default();
        let session = DownloadSession {
            root: &root,
            config: &config,
            cancelled: &AtomicBool::new(false),
            progress: &Mutex::new(DownloadProgress {
                fraction: 0.,
                message: String::new(),
            }),
            viewfinder: None,
            disk_ceiling: 3_000_000_000,
        };
        let requested =
            std::env::var("LITTLE_CLIP_DOWNLOAD_PACKS").unwrap_or_else(|_| "neighborhood".into());
        if requested.split(',').any(|name| name == "moon") {
            for id in [602, 401, 402, 607, 808] {
                let asset = solar::assets::Download::for_body(id).unwrap();
                session.run(DownloadPack::World(id), 0., 1.).unwrap();
                assert!(asset.present(temp.path()));
                let preview =
                    fs::File::open(temp.path().join(&asset.folder).join(solar::assets::PREVIEW))
                        .unwrap();
                assert!(solar::assets::prepared_image(
                    &preview,
                    solar::assets::PREVIEW_SIZE
                ));
                if let Some(shape) = solar::assets::Download::shape(id) {
                    assert!(shape.present(temp.path()));
                }
                if let Some(orbit) = solar::assets::Download::orbit(id) {
                    assert!(orbit.present(temp.path()));
                }
            }
        }
        if requested.split(',').any(|name| name == "moon_shapes") {
            for body in solar::bodies() {
                if let Some(shape) = solar::assets::Download::shape(body.id) {
                    session.world_file(shape, 0., 1.).unwrap();
                    assert!(
                        solar::assets::Download::shape(body.id)
                            .unwrap()
                            .present(temp.path())
                    );
                }
            }
        }
        for &pack in PACKS
            .iter()
            .filter(|p| requested.split(',').any(|name| name == p.task))
        {
            eprintln!("Downloading {}", pack.label);
            session.run(DownloadPack::Astronomy(pack), 0., 1.).unwrap();
            pack.files(temp.path()).unwrap();
        }
        assert!(
            !fs::read_dir(temp.path())
                .unwrap()
                .flatten()
                .any(|f| f.file_name().as_encoded_bytes().starts_with(b".astronomy-"))
        );
    }

    #[test]
    #[ignore = "Check the complete local astronomy installation"]
    fn complete_install() {
        let root = PathBuf::from(std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap());
        for pack in PACKS {
            pack.files(&root).unwrap();
        }
    }
}
