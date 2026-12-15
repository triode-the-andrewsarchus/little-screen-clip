mod artifact;
use super::*;
pub(super) use artifact::AudioSliceArtifact;
use little_clip_core::{jobs::task::Task, process::CommandRequest};

#[derive(Clone, Copy)]
pub(super) enum AudioImageKind {
    Waveform,
    Spectrum,
}

fn directory_picker_job(
    program: PathBuf,
    start_dir: String,
    workers: &BackgroundJobs,
) -> Task<Result<Option<String>, String>> {
    Task::start_unbounded(workers, move |cancelled| {
        let mut request = CommandRequest::new(program)
            .args([
                "--file-selection",
                "--directory",
                "--title=Select Destination Folder",
            ])
            .own_process_group()
            .timeout(Duration::MAX)
            .max_output_bytes(32 * 1024);
        if !start_dir.is_empty() && Path::new(&start_dir).is_dir() {
            request = request.arg(format!("--filename={start_dir}/"));
        }
        let output = request
            .run_cancellable(cancelled)
            .map_err(|error| error.to_string())?;
        if output.stdout_truncated {
            return Err("Destination picker returned an oversized path".into());
        }
        if output.status.success() {
            let picked = String::from_utf8_lossy(&output.stdout);
            let picked = picked.trim_end_matches(['\r', '\n']);
            Ok((!picked.is_empty()).then(|| picked.to_owned()))
        } else if output.status.code() == Some(1) {
            Ok(None)
        } else {
            Err(format!("Destination picker failed: {}", output.status))
        }
    })
}

#[cfg(test)]
mod picker_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn closing_the_audio_save_dialog_cancels_and_reaps_its_picker() {
        let directory = tempfile::tempdir().unwrap();
        let picker = directory.path().join("picker");
        let pid_file = directory.path().join("pid");
        std::fs::write(
            &picker,
            format!("#!/bin/sh\ncd '{}' || exit 2\nprintf '%s\\n' \"$$\" > pid.tmp\nmv pid.tmp pid\nwhile :; do sleep 1; done\n",
                directory.path().display()),
        ).unwrap();
        std::fs::set_permissions(&picker, std::fs::Permissions::from_mode(0o700)).unwrap();
        let jobs = BackgroundJobs::new(1, 1);
        let mut state = AudioPreviewState::new(PathBuf::from("/missing-input.wav"), "test".into());
        state.save_dialog_open = true;
        state.browse_job = Some(directory_picker_job(picker, String::new(), &jobs));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !pid_file.exists() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let pid: u32 = std::fs::read_to_string(pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let proc = PathBuf::from(format!("/proc/{pid}"));
        assert!(proc.exists());

        state.save_dialog_open = false;
        state.poll_browse_directory(&egui::Context::default(), 0.0);
        assert!(state.browse_job.is_none());
        let deadline = Instant::now() + Duration::from_secs(5);
        while proc.exists() {
            assert!(
                Instant::now() < deadline,
                "picker process survived dialog closure"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl AudioPreviewState {
    pub(super) fn session_edit_filter(&self) -> Option<String> {
        let regions = self.region_edits();
        if regions.is_empty() && self.track_gain_db == 0.0 {
            return None;
        }
        let mut cuts = vec![0.0, self.duration_sec];
        for region in &regions {
            cuts.push(region.start_sec.clamp(0.0, self.duration_sec));
            cuts.push(region.end_sec.clamp(0.0, self.duration_sec));
        }
        cuts.sort_by(f32::total_cmp);
        cuts.dedup();
        let mut filters = Self::gain_filter(self.track_gain_db, false)
            .into_iter()
            .collect::<Vec<_>>();
        for pair in cuts.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            if end - start < 0.00001 {
                continue;
            }
            let mid = (start + end) * 0.5;
            let region = regions
                .iter()
                .find(|r| mid >= r.start_sec && mid <= r.end_sec)
                .copied();
            if let Some(gain_filter) = region.and_then(Self::region_filter) {
                let enable = format!("enable='between(t,{start:.6},{end:.6})'");
                filters.extend(
                    gain_filter
                        .split(',')
                        .map(|part| format!("{part}:{enable}")),
                );
            }
        }
        (!filters.is_empty()).then(|| filters.join(","))
    }

    pub(super) fn crossfade_mix_expression(region: AudioRegionEdit, duration_sec: f32) -> String {
        let fade = region.crossfade_sec.max(0.0);
        if fade <= 0.0 {
            return format!("between(t,{:.6},{:.6})", region.start_sec, region.end_sec);
        }
        let left = if region.start_sec <= 0.0 {
            "1".to_string()
        } else {
            format!(
                "clip((t-{:.6})/{fade:.6},0,1)",
                (region.start_sec - fade).max(0.0)
            )
        };
        let right = if region.end_sec >= duration_sec {
            "1".to_string()
        } else {
            format!(
                "clip(({:.6}-t)/{fade:.6},0,1)",
                (region.end_sec + fade).min(duration_sec)
            )
        };
        format!("({left})*({right})")
    }

    pub(super) fn session_crossfade_filter_complex(&self) -> Option<(String, String)> {
        let regions = self.region_edits();
        if !regions.iter().any(|region| region.crossfade_sec > 0.0) {
            return None;
        }
        let mut graph = Vec::new();
        let mut input = "0:a".to_string();
        if let Some(gain) = Self::gain_filter(self.track_gain_db, false) {
            graph.push(format!("[0:a]{gain}[track]"));
            input = "track".to_string();
        }
        for (index, region) in regions.into_iter().enumerate() {
            let effect = Self::region_filter(region)?;
            let mix = Self::crossfade_mix_expression(region, self.duration_sec);
            let dry = format!("dry{index}");
            let wet = format!("wet{index}");
            let dry_mix = format!("dry_mix{index}");
            let wet_mix = format!("wet_mix{index}");
            let output = format!("edit{}", index + 1);
            graph.push(format!("[{input}]asplit=2[{dry}][{wet}]"));
            graph.push(format!(
                "[{wet}]{effect},volume='{mix}':eval=frame[{wet_mix}]"
            ));
            graph.push(format!("[{dry}]volume='1-({mix})':eval=frame[{dry_mix}]"));
            graph.push(format!(
                "[{dry_mix}][{wet_mix}]amix=inputs=2:duration=first:dropout_transition=0:normalize=0[{output}]"
            ));
            input = output;
        }
        Some((graph.join(";"), format!("[{input}]")))
    }

    pub fn copy_selected_segment(&mut self, now: f64, mode: ChannelCopyMode) {
        let (start, end) = self
            .active_selection_range()
            .unwrap_or((0.0, self.duration_sec.max(0.1)));
        let active_region = self
            .active_region_edit()
            .unwrap_or_else(|| self.region_edit(start, end, 0.0, 0.0, None, None));
        let region = self.export_region_edit(
            start,
            end,
            0.0,
            active_region.gain_db,
            active_region.low_pass_hz,
            active_region.high_pass_hz,
        );

        let mut plan = audio_slice_copy_plan(
            &self.path,
            start,
            end,
            mode,
            Self::channel_edit_filter(mode, region),
        );
        plan.read_check = self.read_check.clone();
        plan.file_source = self.file_source.clone();
        if self.slice_copy_job.is_some() {
            self.status_toast = Some((
                crate::ui_ext::StatusMessage::new(
                    crate::icons::Icon::Copy,
                    "Audio slice copy is already in progress".to_owned(),
                ),
                now,
            ));
            return;
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let (ticket, receiver) =
            crate::desktop_ipc::mutation_jobs().submit(Duration::MAX, move || {
                extract_and_handoff_audio_slice(plan, &worker_cancelled)
                    .map(|delivery| audio_slice_copy_status(mode, start, end, delivery))
                    .map_err(|error| {
                        format!(
                            "Failed to copy {} ({:.3}s): {error}",
                            audio_slice_copy_description(mode),
                            (end - start).max(0.001)
                        )
                    })
            });
        self.slice_copy_job = Some(AudioSliceCopyJob {
            ticket,
            cancelled,
            receiver,
        });
        self.status_toast = Some((
            crate::ui_ext::StatusMessage::new(
                crate::icons::Icon::Copy,
                "Preparing audio slice for clipboard…".to_owned(),
            ),
            now,
        ));
    }

    pub(super) fn poll_slice_copy_job(&mut self, ctx: &egui::Context, now: f64) {
        let Some(job) = &self.slice_copy_job else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(80));
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(JobError::Cancelled),
        };
        self.slice_copy_job = None;
        let message = match result {
            Ok(Ok(message)) => crate::ui_ext::StatusMessage::new(crate::icons::Icon::Copy, message),
            Ok(Err(error)) => crate::ui_ext::StatusMessage::new(crate::icons::Icon::Alert, error),
            Err(JobError::Cancelled) => crate::ui_ext::StatusMessage::new(
                crate::icons::Icon::Alert,
                "Audio slice copy was cancelled",
            ),
            Err(error) => crate::ui_ext::StatusMessage::new(
                crate::icons::Icon::Alert,
                format!("Audio slice copy failed: {error}"),
            ),
        };
        self.status_toast = Some((message, now));
        ctx.request_repaint();
    }

    pub fn copy_all_multi_segments(&mut self, now: f64, mode: ChannelCopyMode) {
        if self.multi_selections.is_empty() {
            self.copy_selected_segment(now, mode);
            return;
        }
        if self.slice_copy_job.is_some() {
            self.status_toast = Some((
                crate::ui_ext::StatusMessage::new(
                    crate::icons::Icon::Copy,
                    "Audio slice copy is already in progress".to_owned(),
                ),
                now,
            ));
            return;
        }
        let plans = self
            .multi_selections
            .iter()
            .enumerate()
            .map(|(i, &(start, end))| {
                let (s, e) = if start < end {
                    (start, end)
                } else {
                    (end, start)
                };
                let region = self.export_region_edit(
                    s,
                    e,
                    self.region_crossfade_sec.get(i).copied().unwrap_or(0.0),
                    self.region_gain_db.get(i).copied().unwrap_or(0.0),
                    self.region_low_pass_hz.get(i).copied().flatten(),
                    self.region_high_pass_hz.get(i).copied().flatten(),
                );
                let mut plan = audio_slice_copy_plan(
                    &self.path,
                    s,
                    e,
                    mode,
                    Self::channel_edit_filter(mode, region),
                );
                plan.read_check = self.read_check.clone();
                plan.file_source = self.file_source.clone();
                plan
            })
            .collect::<Vec<_>>();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let (ticket, receiver) =
            crate::desktop_ipc::mutation_jobs().submit(Duration::MAX, move || {
                run_audio_slice_batch(
                    &plans,
                    mode,
                    &worker_cancelled,
                    extract_audio_slice_owned,
                    send_audio_handoff,
                    |paths| {
                        little_clip_core::copy_file_uris_to_system_clipboard(paths)
                            .map_err(|error| error.to_string())
                    },
                )
            });
        self.slice_copy_job = Some(AudioSliceCopyJob {
            ticket,
            cancelled,
            receiver,
        });
        self.status_toast = Some((
            crate::ui_ext::StatusMessage::new(
                crate::icons::Icon::Copy,
                format!(
                    "Preparing {} audio slices for clipboard…",
                    self.multi_selections.len()
                ),
            ),
            now,
        ));
    }

    pub fn copy_waveform_image(&mut self, palette: &AppPalette, now: f64) {
        self.copy_analysis_image_on(
            AudioImageKind::Waveform,
            palette,
            now,
            crate::desktop_ipc::mutation_jobs(),
            |request| crate::send_ipc_request(&request).map_err(|error| error.to_string()),
            little_clip_core::copy_bytes_to_system_clipboard,
        );
    }

    pub fn copy_spectrum_image(&mut self, palette: &AppPalette, now: f64) {
        self.copy_analysis_image_on(
            AudioImageKind::Spectrum,
            palette,
            now,
            crate::desktop_ipc::mutation_jobs(),
            |request| crate::send_ipc_request(&request).map_err(|error| error.to_string()),
            little_clip_core::copy_bytes_to_system_clipboard,
        );
    }

    pub(super) fn copy_analysis_image_on(
        &mut self,
        kind: AudioImageKind,
        palette: &AppPalette,
        now: f64,
        jobs: &BackgroundJobs,
        mut send: impl FnMut(IpcRequest) -> Result<little_clip_core::ipc::IpcResponse, String>
        + Send
        + 'static,
        mut copy: impl FnMut(&[u8], &str) -> Result<(), little_clip_core::clipboard::ClipboardError>
        + Send
        + 'static,
    ) {
        if self.image_copy_job.is_some() {
            return;
        }
        let Some(source_analysis) = self.analysis.clone() else {
            self.status_toast = Some((
                crate::ui_ext::StatusMessage::new(
                    crate::icons::Icon::Alert,
                    "Audio analysis not yet available",
                ),
                now,
            ));
            return;
        };
        let analysis = self
            .edited_waveform
            .clone()
            .unwrap_or_else(|| source_analysis.clone());
        let edits = self.region_edits();
        let start = self.view_start_sec;
        let duration = self.view_duration_sec;
        let total = self.duration_sec;
        let palette = palette.clone();
        self.image_copy_job = Some(crate::desktop_ipc::PendingRequest::start(jobs, move || {
            let bytes = match kind {
                AudioImageKind::Waveform => Self::render_waveform_copy(
                    &analysis,
                    &source_analysis,
                    &edits,
                    start,
                    duration,
                    total,
                    &palette,
                )?,
                AudioImageKind::Spectrum => {
                    let (font_reg, _, _, font_mono) =
                        little_clip_render::ScreenRenderer::load_fonts();
                    tools::render_spectrum_image(
                        &analysis,
                        start,
                        duration,
                        total,
                        &palette,
                        font_mono.as_ref(),
                        font_reg.as_ref(),
                    )?
                }
            };
            crate::desktop_ipc::copy_image_to_targets(
                &bytes,
                "image/png",
                little_clip_core::HandSide::Left,
                || false,
                |request| crate::desktop_ipc::action_result(send(request.clone())?),
                |bytes, mime| copy(bytes, mime).map_err(|error| error.to_string()),
            )?;
            Ok(little_clip_core::ipc::IpcResponse::Success {
                message: "Copied audio image to OS clipboard".into(),
            })
        }));
        self.status_toast = Some((
            crate::ui_ext::StatusMessage::new(crate::icons::Icon::Copy, "Preparing audio image…"),
            now,
        ));
    }

    pub(super) fn poll_image_copy(&mut self, ctx: &egui::Context, now: f64) {
        let Some(result) = self.image_copy_job.as_ref().and_then(|job| job.poll(ctx)) else {
            return;
        };
        self.image_copy_job = None;
        self.status_toast = result
            .and_then(crate::desktop_ipc::action_result)
            .err()
            .map(|error| {
                (
                    crate::ui_ext::StatusMessage::new(
                        crate::icons::Icon::Alert,
                        format!("Could not copy audio image: {error}"),
                    ),
                    now,
                )
            });
        ctx.request_repaint();
    }

    pub(super) fn render_waveform_copy(
        analysis: &FullAudioAnalysis,
        source_analysis: &FullAudioAnalysis,
        region_edits: &[AudioRegionEdit],
        view_start_sec: f32,
        view_duration_sec: f32,
        duration_sec: f32,
        palette: &AppPalette,
    ) -> Result<Vec<u8>, String> {
        let (font_reg, _, _, font_mono) = little_clip_render::ScreenRenderer::load_fonts();
        tools::render_waveform_image(
            analysis,
            source_analysis,
            region_edits,
            view_start_sec,
            view_duration_sec,
            duration_sec,
            palette,
            font_mono.as_ref(),
            font_reg.as_ref(),
        )
    }

    fn export_ranges(&self) -> Vec<(f32, f32)> {
        match self.selection_mode {
            SelectionMode::Single => {
                if let Some((s, e)) = self.selection {
                    vec![if s < e { (s, e) } else { (e, s) }]
                } else {
                    vec![(0.0, self.duration_sec)]
                }
            }
            SelectionMode::Multi => {
                if !self.multi_selections.is_empty() {
                    self.multi_selections
                        .iter()
                        .map(|&(s, e)| if s < e { (s, e) } else { (e, s) })
                        .collect()
                } else if let Some((s, e)) = self.selection {
                    vec![if s < e { (s, e) } else { (e, s) }]
                } else {
                    vec![(0.0, self.duration_sec)]
                }
            }
        }
    }

    pub fn reset_save_filenames(&mut self) {
        let base_name = self
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("audio");

        let ext = self
            .path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_else(|| "wav".to_string());
        let export_ext = if matches!(ext.as_str(), "wav" | "flac" | "mp3" | "ogg") {
            ext.as_str()
        } else {
            "wav"
        };

        let slices = self.export_ranges();

        self.save_filenames = slices
            .into_iter()
            .map(|(s, e)| {
                let dur = (e - s).max(0.001);
                format_sample_filename(base_name, s, dur, "", export_ext)
            })
            .collect();
    }

    pub fn open_save_dialog(&mut self) {
        if self.save_destination_dir.is_empty() {
            self.save_destination_dir = self
                .path
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| ".".to_string());
        }
        self.reset_save_filenames();
        self.save_dialog_open = true;
    }

    pub fn start_browse_directory(&mut self, now: f64) {
        if self.browse_job.is_some() {
            return;
        }
        if !crate::ui_ext::is_zenity_available() {
            self.status_toast = Some((
                crate::ui_ext::StatusMessage::new(
                    crate::icons::Icon::Alert,
                    "Zenity not found; enter destination path directly".to_string(),
                ),
                now,
            ));
            return;
        }
        static PICKER_WORKERS: std::sync::LazyLock<BackgroundJobs> =
            std::sync::LazyLock::new(|| {
                BackgroundJobs::shared(little_clip_core::jobs::Pool::Storage, 1, 2)
            });
        self.browse_job = Some(directory_picker_job(
            PathBuf::from("zenity"),
            self.save_destination_dir.clone(),
            &PICKER_WORKERS,
        ));
    }

    /// Exports a single edited sample to a non-overwriting sibling of its source.
    pub fn save_edited_sibling(&mut self, now: f64) -> Result<(), String> {
        if self.selection_mode == SelectionMode::Multi && self.multi_selections.len() > 1 {
            return Err("Choose a single region to return to the drum pad.".into());
        }
        let destination = self
            .path
            .parent()
            .ok_or("Sample has no parent directory")?
            .to_path_buf();
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
        self.save_filenames = vec![format!("{stem}.edited.wav")];
        self.open_folder_after_save = false;
        self.completed_saves.clear();
        self.execute_save_to(now, destination, true)
    }

    pub fn execute_save(&mut self, now: f64) -> Result<(), String> {
        self.execute_save_to(now, PathBuf::from(self.save_destination_dir.trim()), false)
    }

    fn execute_save_to(
        &mut self,
        now: f64,
        dest_dir: PathBuf,
        versioned: bool,
    ) -> Result<(), String> {
        if self.save_job.is_some() {
            return Err("An audio save is already in progress".to_owned());
        }
        let slices = self.export_ranges();

        let mut regions = Vec::with_capacity(slices.len());
        for (i, &(start, end)) in slices.iter().enumerate() {
            let mut filename = self
                .save_filenames
                .get(i)
                .cloned()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| {
                    let base_name = self
                        .path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("audio");
                    let dur = (end - start).max(0.001);
                    format_sample_filename(base_name, start, dur, "", "wav")
                });

            if !filename.contains('.') {
                filename.push_str(".wav");
            }

            let gain_db = match self.selection_mode {
                SelectionMode::Single if self.selection.is_some() => self.single_region_gain_db,
                SelectionMode::Multi if !self.multi_selections.is_empty() => {
                    self.region_gain_db.get(i).copied().unwrap_or(0.0)
                }
                _ => 0.0,
            };
            let (low_pass_hz, high_pass_hz) = match self.selection_mode {
                SelectionMode::Single if self.selection.is_some() => {
                    (self.single_low_pass_hz, self.single_high_pass_hz)
                }
                SelectionMode::Multi if !self.multi_selections.is_empty() => (
                    self.region_low_pass_hz.get(i).copied().flatten(),
                    self.region_high_pass_hz.get(i).copied().flatten(),
                ),
                _ => (None, None),
            };
            let region =
                self.export_region_edit(start, end, 0.0, gain_db, low_pass_hz, high_pass_hz);
            regions.push(AudioSaveRegion {
                start,
                end,
                filename,
                filter: Self::region_filter(region),
            });
        }
        let plan = AudioSavePlan {
            versioned,
            read_check: self.read_check.clone(),
            file_source: self.file_source.clone(),
            destination: dest_dir,
            source: self.path.clone(),
            regions,
            open_folder: self.open_folder_after_save,
        };
        let destination_name = plan_destination_name(&plan.destination.to_string_lossy());
        let receiver = little_clip_core::jobs::task::AcceptedWrite::start(
            BackgroundJobs::global(),
            move || run_audio_save(plan),
        );
        self.save_job = Some(AudioSaveJob {
            receiver,
            destination_name,
            stem_export: false,
        });
        self.status_toast = Some((
            crate::ui_ext::StatusMessage::new(
                crate::icons::Icon::Save,
                "Saving audio file(s)…".to_owned(),
            ),
            now,
        ));
        Ok(())
    }

    pub(super) fn poll_save_job(&mut self, ctx: &egui::Context, now: f64) {
        let Some(job) = &self.save_job else {
            return;
        };
        let destination_name = job.destination_name.clone();
        let stem_export = job.stem_export;
        ctx.request_repaint_after(Duration::from_millis(80));
        let result = match job.receiver.completion().try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(JobError::Cancelled),
        };
        self.save_job = None;
        let successful = matches!(&result, Ok(Ok(outcome)) if outcome.failures.is_empty());
        let message = match result {
            Ok(Ok(outcome)) => {
                self.completed_saves = outcome.saved_paths;
                self.save_dialog_open = false;
                if outcome.failures.is_empty() {
                    if stem_export {
                        self.stem_separation.save_dialog_open = false;
                    }
                    crate::ui_ext::StatusMessage::new(
                        crate::icons::Icon::Save,
                        format!(
                            "Saved {} file(s) to {destination_name}/",
                            outcome.saved_count
                        ),
                    )
                } else {
                    crate::ui_ext::StatusMessage::new(
                        crate::icons::Icon::Alert,
                        format!(
                            "Saved {} file(s) to {destination_name}; failed: {}",
                            outcome.saved_count,
                            outcome.failures.join(", ")
                        ),
                    )
                }
            }
            Ok(Err(error)) => crate::ui_ext::StatusMessage::new(crate::icons::Icon::Alert, error),
            Err(error) => crate::ui_ext::StatusMessage::new(
                crate::icons::Icon::Alert,
                format!("Audio save failed: {error}"),
            ),
        };
        if stem_export {
            self.stem_separation.status = successful.then(|| "Stem export complete.".into());
            self.stem_separation.error = (!successful).then(|| message.text.clone());
        }
        self.status_toast = Some((message, now));
        ctx.request_repaint();
    }

    pub fn quick_save(&mut self, now: f64) {
        if self.save_destination_dir.is_empty() {
            self.save_destination_dir = self
                .path
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| ".".to_string());
        }
        self.reset_save_filenames();
        let _ = self.execute_save(now);
    }

    pub(super) fn poll_browse_directory(&mut self, ctx: &egui::Context, now: f64) {
        if !self.save_dialog_open {
            self.browse_job = None;
            return;
        }
        if let Some(job) = &self.browse_job {
            if let Some(result) = job.poll() {
                self.browse_job = None;
                match result
                    .map_err(|error| error.to_string())
                    .and_then(|result| result)
                {
                    Ok(Some(directory)) => self.save_destination_dir = directory,
                    Ok(None) => {}
                    Err(error) => {
                        self.status_toast = Some((crate::ui_ext::StatusMessage::error(error), now))
                    }
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
    }

    pub fn render_save_dialog(&mut self, ctx: &egui::Context, palette: &AppPalette, now: f64) {
        self.poll_save_job(ctx, now);
        if !self.save_dialog_open {
            self.browse_job = None;
            return;
        }

        self.poll_browse_directory(ctx, now);

        let mut close_dialog = false;
        let mut trigger_save = false;

        egui::Window::new("Save Audio Selection to File(s)")
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .default_size(Vec2::new(580.0, 360.0))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(crate::ui_ext::modal_window_frame(ctx, palette))
            .show(ctx, |ui| {
                close_dialog |= crate::ui_ext::modal_header(
                    ui,
                    Some(crate::icons::Icon::Save),
                    "Save Audio Selection to File(s)",
                    palette,
                );
                ui.label(
                    egui::RichText::new(
                        "Extract and save selections as individual audio files with sample timestamps & durations.",
                    )
                    .color(hex_to_c32(&palette.colors.text_secondary)),
                );
                ui.add_space(crate::ui_ext::SPACE_SM);

                // 1. Destination Directory
                ui.horizontal(|ui| {
                    ui.add(crate::icons::Icon::Folder.label(egui::RichText::new("Destination:")
                            .strong()
                            .color(hex_to_c32(&palette.colors.text_primary))));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(clip_ui::buttons::ButtonRole::Secondary.button("Browse…", palette))
                            .on_hover_text("Choose destination folder via file manager dialog").clicked() {
                            self.start_browse_directory(now);
                        }
                        ui.add_sized(
                            [ui.available_width().max(100.0), crate::ui_ext::CONTROL_HEIGHT],
                            egui::TextEdit::singleline(&mut self.save_destination_dir)
                                .id(egui::Id::unique("audio_save_destination")),
                        );
                    });
                });

                ui.add_space(10.0);

                // 2. Filenames list
                let slice_count = self.save_filenames.len();
                ui.horizontal(|ui| {
                    ui.add(crate::icons::Icon::Text.label(egui::RichText::new(format!("Files to Save ({}):", slice_count))
                            .strong()
                            .color(hex_to_c32(&palette.colors.text_primary))));
                    ui.add_space(crate::ui_ext::SPACE_SM);
                    if ui.add(clip_ui::buttons::ButtonRole::Secondary.button_with_icon(Some(crate::icons::Icon::Undo), "Reset Names", palette))
                        .on_hover_text("Reset filenames to default original_name + timestamp + duration").clicked() {
                        self.reset_save_filenames();
                    }
                });
                ui.label(
                    egui::RichText::new("Format: [OriginalName]_[SampleTimestamp]_[Duration]")
                        .size(crate::ui_ext::BODY_FONT_SIZE)
                        .color(hex_to_c32(&palette.colors.text_muted)),
                );

                ui.add_space(crate::ui_ext::ITEM_SPACING_Y);
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .show(ui, |ui| {
                        for (idx, filename) in self.save_filenames.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(format!("#{:02}:", idx + 1)).weak());
                                ui.add_sized(
                                    [
                                        ui.available_width().max(64.0),
                                        crate::ui_ext::CONTROL_HEIGHT,
                                    ],
                                    egui::TextEdit::singleline(filename)
                                        .id(egui::Id::unique(("audio_save_filename", idx))),
                                );
                            });
                        }
                    });

                ui.add_space(10.0);
                ui.checkbox(
                    &mut self.open_folder_after_save,
                    "Open destination folder in file manager after saving",
                );

                ui.add_space(crate::ui_ext::SPACE_MD);
                ui.separator();
                ui.add_space(crate::ui_ext::SPACE_SM);

                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_text = if slice_count == 1 {
                            "Save File [Enter]".to_string()
                        } else {
                            format!("Save All {} Files [Enter]", slice_count)
                        };
                        let save_btn = clip_ui::buttons::ButtonRole::Primary.button_with_icon(Some(crate::icons::Icon::Save), btn_text, palette)
                            .corner_radius(CornerRadius::from(crate::ui_ext::PANEL_CORNER_RADIUS));

                        let is_enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui.add(save_btn).clicked() || is_enter {
                            trigger_save = true;
                        }

                        if ui.add(clip_ui::buttons::ButtonRole::Secondary.button("Cancel [Esc]", palette)).clicked()
                            || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                            close_dialog = true;
                        }
                    });
                });
            });

        if trigger_save {
            self.browse_job = None;
            let _ = self.execute_save(now);
        } else if close_dialog {
            self.browse_job = None;
            self.save_dialog_open = false;
        }
    }
}

pub(super) fn handoff_audio_slice(
    path: &Path,
    cancelled: &AtomicBool,
    send_to_daemon: impl FnMut(&IpcRequest) -> Result<(), String>,
    mut copy_to_system: impl FnMut(&Path) -> Result<(), String>,
) -> Result<AudioSliceDelivery, String> {
    let owned_path = path.to_path_buf();
    handoff_audio_files(
        std::slice::from_ref(&owned_path),
        cancelled,
        send_to_daemon,
        |paths| copy_to_system(&paths[0]),
    )
}

pub(super) fn handoff_audio_files(
    paths: &[PathBuf],
    cancelled: &AtomicBool,
    mut send_to_daemon: impl FnMut(&IpcRequest) -> Result<(), String>,
    mut copy_to_system: impl FnMut(&[PathBuf]) -> Result<(), String>,
) -> Result<AudioSliceDelivery, String> {
    if cancelled.load(Ordering::Acquire) {
        return Err("Audio slice copy cancelled".to_owned());
    }
    if paths.is_empty() {
        return Err("No audio slices were available to hand off".to_owned());
    }
    let request = if paths.len() == 1 {
        IpcRequest::PushFile {
            path: paths[0].clone(),
            hand: little_clip_core::HandSide::Left,
        }
    } else {
        IpcRequest::PushFiles {
            paths: paths.to_vec(),
            hand: little_clip_core::HandSide::Left,
        }
    };
    let daemon_result = send_to_daemon(&request);
    if daemon_result.is_err() && cancelled.load(Ordering::Acquire) {
        return Err("Audio slice copy cancelled".to_owned());
    }
    // A successful hand push does not acknowledge OS clipboard publication.
    // Publish the file URIs directly as well, and surface a failure instead of
    // reporting success while an unrelated previous text selection remains.
    copy_to_system(paths).map_err(|clipboard_error| match &daemon_result {
        Ok(()) => {
            format!("Audio reached Left Hand, but system clipboard failed: {clipboard_error}")
        }
        Err(ipc_error) => format!(
            "Daemon handoff failed ({ipc_error}); system clipboard failed ({clipboard_error})"
        ),
    })?;
    Ok(if daemon_result.is_ok() {
        AudioSliceDelivery::Daemon
    } else {
        AudioSliceDelivery::SystemClipboard
    })
}

#[allow(
    clippy::disallowed_types,
    reason = "Audio export owns the prepared FFmpeg child and staging descriptors"
)]
pub fn run_audio_command_cancellable(
    command: &mut std::process::Command,
    cancelled: &AtomicBool,
) -> Result<std::process::ExitStatus, String> {
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start audio process: {error}"))?;
    loop {
        if cancelled.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Audio process cancelled".to_owned());
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Could not wait for audio process: {error}"));
            }
        }
    }
}

pub fn extract_audio_slice_file(
    plan: &AudioSliceCopyPlan,
    cancelled: &AtomicBool,
) -> Result<PathBuf, String> {
    extract_audio_slice_owned(plan, cancelled).map(AudioSliceArtifact::retain)
}

pub(super) fn extract_audio_slice_owned(
    plan: &AudioSliceCopyPlan,
    cancelled: &AtomicBool,
) -> Result<AudioSliceArtifact, String> {
    use std::os::fd::AsRawFd;
    if cancelled.load(Ordering::Acquire) {
        return Err("Audio slice copy cancelled".to_owned());
    }
    plan.read_check.validate(cancelled)?;
    let (input, source) = plan
        .read_check
        .open(&plan.source, plan.file_source.as_ref(), cancelled)
        .map_err(|e| format!("Failed to extract audio segment via ffmpeg: {e}"))?;
    let staging_dir = plan.output.parent().unwrap_or_else(|| Path::new("."));
    let directory = little_clip_core::kernel_interface::create_content_directory(staging_dir)
        .map_err(|error| format!("Failed to create audio staging directory: {error}"))?;
    let filename = plan
        .output
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid audio slice filename")?;
    let save = AudioSavePlan {
        read_check: plan.read_check.clone(),
        source: PathBuf::from(format!("/proc/self/fd/{}", input.as_raw_fd())),
        file_source: Some(source),
        destination: staging_dir.to_owned(),
        versioned: false,
        open_folder: false,
        regions: Vec::new(),
    };
    let region = AudioSaveRegion {
        start: plan.start,
        end: plan.end,
        filename: filename.into(),
        filter: plan.filter.clone(),
    };
    save_audio_region_cancellable(&save, &region, &directory, cancelled)
        .map_err(|error| format!("Failed to extract audio segment via ffmpeg: {error}"))
}

fn send_audio_handoff(request: &IpcRequest) -> Result<(), String> {
    match crate::send_ipc_request(request) {
        Ok(little_clip_core::ipc::IpcResponse::Success { .. }) => Ok(()),
        Ok(little_clip_core::ipc::IpcResponse::Error { error }) => Err(error),
        Ok(response) => Err(format!("unexpected daemon response: {response:?}")),
        Err(error) => Err(error.to_string()),
    }
}

pub(super) fn extract_and_handoff_audio_slice(
    plan: AudioSliceCopyPlan,
    cancelled: &AtomicBool,
) -> Result<AudioSliceDelivery, String> {
    copy_audio_slice_with(plan, cancelled, send_audio_handoff, |path| {
        little_clip_core::copy_file_uris_to_system_clipboard(&[path])
            .map_err(|error| error.to_string())
    })
}

/// Extracts a guarded slice and publishes it through supplied hand and desktop writers.
///
/// Retains the generated file once another process may have received its path.
/// A successful hand push does not replace desktop clipboard publication.
///
/// # Errors
/// Returns source validation, rendering, cancellation or desktop clipboard errors.
pub fn copy_audio_slice_with(
    plan: AudioSliceCopyPlan,
    cancelled: &AtomicBool,
    mut send: impl FnMut(&IpcRequest) -> Result<(), String>,
    copy: impl FnMut(&Path) -> Result<(), String>,
) -> Result<AudioSliceDelivery, String> {
    let mut artifact = extract_audio_slice_owned(&plan, cancelled)?;
    let output = artifact.path.clone();
    handoff_audio_slice(
        &output,
        cancelled,
        |request| {
            // Even a lost acknowledgment can leave the daemon owning this path.
            artifact.preserve();
            send(request)
        },
        copy,
    )
}

/// Copies a file-backed selection through the shared slice exporter and desktop clipboard.
///
/// Times are seconds in the original source. The retained source snapshot must still match
/// the path before and after extraction. The exported file is retained for clipboard consumers.
///
/// # Errors
///
/// Returns an error for an empty or invalid range, a replaced source, cancellation, export
/// failure, or inability to publish the file URI. An unavailable daemon falls back to the
/// desktop clipboard.
pub fn copy_file_audio_segment(
    path: &Path,
    source: &crate::file_source::FileSource,
    start: f32,
    end: f32,
    cancelled: &AtomicBool,
) -> Result<String, String> {
    let (start, end) = (start.min(end), start.max(end));
    if !start.is_finite() || !end.is_finite() || start < 0.0 || end - start < 0.001 {
        return Err("Select a non-empty audio range first.".into());
    }
    if crate::file_source::FileSource::capture(path)? != *source {
        return Err("Audio source changed; reload it before copying.".into());
    }
    let plan = audio_slice_copy_plan(path, start, end, ChannelCopyMode::Native, None)
        .with_file_source(source.clone());
    let mut artifact = extract_audio_slice_owned(&plan, cancelled)?;
    let output = artifact.path.clone();
    if crate::file_source::FileSource::capture(path)? != *source {
        return Err("Audio source changed while copying; copy it again.".into());
    }
    if cancelled.load(Ordering::Acquire) {
        return Err("Audio slice copy cancelled".into());
    }
    let copied =
        little_clip_core::copy_file_uris_to_system_clipboard(std::slice::from_ref(&output));
    if copied.is_ok()
        || matches!(
            &copied,
            Err(little_clip_core::clipboard::ClipboardError::Failed(_))
        )
    {
        artifact.preserve();
    }
    copied.map_err(|error| error.to_string())?;
    let delivery = handoff_audio_slice(&output, cancelled, send_audio_handoff, |_| Ok(()))?;
    Ok(format!(
        "{}; desktop clipboard contains the audio file.",
        audio_slice_copy_status(ChannelCopyMode::Native, start, end, delivery)
    ))
}

pub(super) fn run_audio_slice_batch(
    plans: &[AudioSliceCopyPlan],
    mode: ChannelCopyMode,
    cancelled: &AtomicBool,
    mut extract: impl FnMut(&AudioSliceCopyPlan, &AtomicBool) -> Result<AudioSliceArtifact, String>,
    mut send_to_daemon: impl FnMut(&IpcRequest) -> Result<(), String>,
    copy_to_system: impl FnMut(&[PathBuf]) -> Result<(), String>,
) -> Result<String, String> {
    let mut artifacts = Vec::with_capacity(plans.len());
    let mut paths = Vec::with_capacity(plans.len());
    let mut completed = Vec::with_capacity(plans.len());
    let mut failures = Vec::new();
    for plan in plans {
        if cancelled.load(Ordering::Acquire) {
            return Err("Audio slice copy cancelled".to_owned());
        }
        let name = plan
            .output
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("audio slice")
            .to_owned();
        match extract(plan, cancelled) {
            Ok(artifact) => {
                paths.push(artifact.path.clone());
                artifacts.push(artifact);
                completed.push(name);
            }
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    if paths.is_empty() {
        return Err(format!(
            "All {} audio slices failed: {}",
            plans.len(),
            failures.join("; ")
        ));
    }
    let partial_failures = if failures.is_empty() {
        String::new()
    } else {
        format!("; failed: {}", failures.join("; "))
    };
    let delivery = handoff_audio_files(
        &paths,
        cancelled,
        |request| {
            for artifact in &mut artifacts {
                artifact.preserve();
            }
            send_to_daemon(request)
        },
        copy_to_system,
    )
    .map_err(|error| {
        format!(
            "Failed to hand off {} extracted slice(s) ({}): {error}{partial_failures}",
            paths.len(),
            completed.join(", ")
        )
    })?;
    let delivery = match delivery {
        AudioSliceDelivery::Daemon => "Left Hand",
        AudioSliceDelivery::SystemClipboard => "system clipboard fallback",
    };
    let mode = match mode {
        ChannelCopyMode::Native => "",
        ChannelCopyMode::LeftOnly => " LEFT (mono)",
        ChannelCopyMode::RightOnly => " RIGHT (mono)",
    };
    Ok(format!(
        "Copied {}/{} audio{mode} slices to {delivery}; completed: {}{partial_failures}",
        paths.len(),
        plans.len(),
        completed.join(", ")
    ))
}

pub(super) fn audio_slice_copy_status(
    mode: ChannelCopyMode,
    start: f32,
    end: f32,
    delivery: AudioSliceDelivery,
) -> String {
    let description = audio_slice_copy_description(mode);
    let delivery = match delivery {
        AudioSliceDelivery::Daemon => "Left Hand",
        AudioSliceDelivery::SystemClipboard => "system clipboard fallback",
    };
    format!(
        "Copied {description} ({:02}:{:04.1} - {:02}:{:04.1}, {:.3}s) to {delivery}",
        (start / 60.0) as u32,
        start % 60.0,
        (end / 60.0) as u32,
        end % 60.0,
        (end - start).max(0.001)
    )
}

pub(super) fn audio_slice_copy_description(mode: ChannelCopyMode) -> &'static str {
    match mode {
        ChannelCopyMode::Native => "slice",
        ChannelCopyMode::LeftOnly => "LEFT (mono) slice",
        ChannelCopyMode::RightOnly => "RIGHT (mono) slice",
    }
}

pub fn audio_slice_copy_plan(
    source: &Path,
    start: f32,
    end: f32,
    mode: ChannelCopyMode,
    filter: Option<String>,
) -> AudioSliceCopyPlan {
    let base_name = source
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("audio");
    let suffix = match mode {
        ChannelCopyMode::Native => "",
        ChannelCopyMode::LeftOnly => "_left_mono",
        ChannelCopyMode::RightOnly => "_right_mono",
    };
    let filename =
        format_sample_filename(base_name, start, (end - start).max(0.001), suffix, "wav");
    AudioSliceCopyPlan {
        read_check: Default::default(),
        file_source: None,
        source: source.to_owned(),
        output: std::env::temp_dir()
            .join("little_clip_audio_segments")
            .join(uuid::Uuid::new_v4().to_string())
            .join(filename),
        start,
        end,
        filter,
    }
}

pub(super) fn run_audio_save(plan: AudioSavePlan) -> Result<AudioSaveOutcome, String> {
    plan.read_check.validate(&AtomicBool::new(false))?;
    if let Some(source) = &plan.file_source {
        source.check()?;
    }
    let directory = little_clip_core::kernel_interface::create_content_directory(&plan.destination)
        .map_err(|error| format!("Cannot create destination directory: {error}"))?;
    let mut saved_paths = Vec::new();
    let mut failures = Vec::new();
    for region in &plan.regions {
        match save_audio_region(&plan, region, &directory) {
            Ok(path) => saved_paths.push(path),
            Err(error) => failures.push(format!("{}: {error}", region.filename)),
        }
    }
    if saved_paths.is_empty() {
        return Err(if failures.is_empty() {
            "ffmpeg did not produce any output files".to_owned()
        } else {
            format!("Failed to save audio file(s): {}", failures.join(", "))
        });
    }
    if plan.open_folder {
        let folder = saved_paths
            .first()
            .and_then(|path| path.parent())
            .unwrap_or(&plan.destination);
        if let Ok(folder) = std::path::absolute(folder) {
            let _ = CommandRequest::detached("xdg-open")
                .arg(folder)
                .launch_handoff();
        }
    }
    Ok(AudioSaveOutcome {
        saved_count: saved_paths.len(),
        saved_paths,
        failures,
    })
}

pub(super) fn save_audio_region(
    plan: &AudioSavePlan,
    region: &AudioSaveRegion,
    directory: &little_clip_core::kernel_interface::PinnedContentDir,
) -> Result<PathBuf, String> {
    save_audio_region_cancellable(plan, region, directory, &AtomicBool::new(false))
        .map(AudioSliceArtifact::retain)
}
fn save_audio_region_cancellable(
    plan: &AudioSavePlan,
    region: &AudioSaveRegion,
    directory: &little_clip_core::kernel_interface::PinnedContentDir,
    cancelled: &AtomicBool,
) -> Result<AudioSliceArtifact, String> {
    use std::os::fd::AsRawFd;
    if Path::new(&region.filename).file_name() != Some(std::ffi::OsStr::new(&region.filename)) {
        return Err("Enter one audio export filename".into());
    }
    let rendered = session_edit::render_audio_file(
        &plan.source,
        plan.file_source.as_ref(),
        &plan.read_check,
        region,
        AudioRenderMode::Export,
        cancelled,
        Some(directory.try_clone().map_err(|error| error.to_string())?),
    )?;
    let anchor = PathBuf::from(format!("/proc/self/fd/{}", rendered.directory.as_raw_fd()));
    let parent = std::fs::read_link(&anchor).map_err(|error| error.to_string())?;
    let (out_path, installed) =
        install_audio_output(rendered.staging, &anchor, plan, &region.filename)?;
    let path = std::fs::read_link(&anchor)
        .unwrap_or(parent)
        .join(out_path.file_name().ok_or("Missing output name")?);
    Ok(AudioSliceArtifact::new(path, rendered.directory, installed))
}

/// Checks source identity and applies the session's installation policy.
fn install_audio_output(
    staging: tempfile::NamedTempFile,
    anchor: &Path,
    plan: &AudioSavePlan,
    filename: &str,
) -> Result<(PathBuf, std::fs::File), String> {
    let out_path = anchor.join(filename);
    if let Some(source) = &plan.file_source {
        source.check()?;
        install_saved_audio(staging, anchor, filename, plan.versioned)
    } else {
        match little_clip_core::kernel_interface::require_content(&out_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        let installed = staging
            .persist(&out_path)
            .map_err(|error| error.to_string())?;
        Ok((out_path, installed))
    }
}

/// Installs a staged file once, retrying only atomic name collisions for sibling edits.
fn install_saved_audio(
    mut staged: tempfile::NamedTempFile,
    directory: &Path,
    filename: &str,
    versioned: bool,
) -> Result<(PathBuf, std::fs::File), String> {
    let name = Path::new(filename);
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let extension = name.extension().unwrap_or_default().to_string_lossy();
    for version in 0..10_000 {
        let output = directory.join(if version == 0 {
            filename.to_owned()
        } else {
            format!("{stem}-{version}.{extension}")
        });
        match staged.persist_noclobber(&output) {
            Ok(file) => return Ok((output, file)),
            Err(error) if versioned && error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                staged = error.file;
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("No unused edited sample name is available".into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AudioRenderMode {
    Export,
    Session,
    SessionGraph,
}

#[allow(
    clippy::disallowed_types,
    reason = "Audio export owns the prepared FFmpeg child and staging descriptors"
)]
pub(super) fn audio_export_command(
    source: &Path,
    region: &AudioSaveRegion,
    output: std::fs::File,
    mode: AudioRenderMode,
    cancelled: &AtomicBool,
) -> Result<std::process::Command, String> {
    let extension = Path::new(&region.filename)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("wav")
        .to_ascii_lowercase();
    let format = match extension.as_str() {
        "m4a" | "m4b" => "ipod",
        "aac" => "adts",
        "oga" => "ogg",
        "aif" | "aifc" => "aiff",
        "wma" => "asf",
        "mka" | "mkv" => "matroska",
        value => value,
    };
    let input = little_clip_core::audio::open_tool_audio_input(source, cancelled)?;
    use little_clip_core::media_backend::{AudioFilter, AudioInput, AudioRender};
    let codec = match (format, mode) {
        ("wav", AudioRenderMode::Session | AudioRenderMode::SessionGraph) => Some("pcm_f32le"),
        ("wav", _) => Some("pcm_s16le"),
        ("flac", _) => Some("flac"),
        ("aiff", _) if extension == "aifc" => Some("pcm_f32be"),
        _ => None,
    };
    let filter = region.filter.as_ref().map(|filter| {
        if mode == AudioRenderMode::SessionGraph {
            AudioFilter::Graph {
                spec: filter.clone(),
                output: "out".into(),
            }
        } else {
            AudioFilter::Chain(filter.clone())
        }
    });
    let mut settings = AudioRender::new(
        vec![AudioInput {
            formats: if input.prepared_wav {
                "wav"
            } else {
                little_clip_core::media_backend::AUDIO_FORMATS
            }
            .into(),
            stream: None,
        }],
        format,
    );
    settings.codec = codec.map(str::to_owned);
    settings.range = (mode == AudioRenderMode::Export)
        .then_some((f64::from(region.start), f64::from(region.end)));
    settings.filter = filter;
    let request = little_clip_core::media_backend::render_audio_request(&settings)?
        .arg_owned_content_file(input.file)
        .map_err(|error| error.to_string())?;
    // The worker owns custom seekable AVIO over stdout, finalizing container
    // headers without resolving an output pathname in the child.
    let mut command = request.build_command();
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::from(output))
        .stderr(std::process::Stdio::null());
    Ok(command)
}

pub(super) fn plan_destination_name(path: &str) -> String {
    Path::new(path.trim())
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("folder")
        .to_owned()
}
