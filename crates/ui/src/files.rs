//! Project files, missing source files, export and settings.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};

use eframe::egui::{self, RichText};

use dj_core::mixer::{EQ_FREQ_RANGE, EQ_MAX_BOOST_DB, EQ_MAX_CUT_DB, EQ_Q_RANGE, FilterShape};
use dj_core::{
    BandSettings, ClipId, EXPORT_FADE_SECS, Editor, EqMode, EqSettings, ShelfSlope, SourceId,
};
use dj_engine::{MasterFx, Renderer};
use dj_io::{ExportFormat, ExportSettings, PROJECT_EXTENSION, VideoPrefs};

use crate::App;
use crate::timeline::fmt_time;

/// Something that would throw away unsaved changes, waiting for the user to decide.
#[derive(Clone, Debug)]
pub enum Pending {
    New,
    Open,
    /// Open this project (File → Open Recent).
    OpenRecent(PathBuf),
    Quit,
}

pub struct ExportDialog {
    pub settings: ExportSettings,
    pub whole: bool,
    pub from: String,
    pub to: String,
    /// Picture size and frame rate, for MP4.
    pub video: VideoPrefs,
    /// Write a tracklist (for a YouTube description) beside the export.
    pub tracklist: bool,
}

pub struct ExportJob {
    pub path: PathBuf,
    pub done: Arc<AtomicU64>,
    pub total: u64,
    pub cancel: Arc<AtomicBool>,
    /// For a video: which stage it's at ([`STAGES`]).
    pub stage: Option<Arc<AtomicU8>>,
    /// Where the tracklist is written, if one was asked for.
    pub tracklist: Option<PathBuf>,
    /// The result, and the export's master plugins (released on the main thread, where they
    /// were made).
    pub result: mpsc::Receiver<ExportDone>,
}

/// An export's result, and its master plugins.
pub type ExportDone = (Result<(), String>, Option<Box<dyn MasterFx>>);

/// How the export range's times are written, for its hover text.
const TIME_FORMAT_HELP: &str = "Minutes and seconds, e.g. 75:30.5 is 75 minutes 30.5 seconds \
     from the start of the timeline. Hours can be added in front (1:15:30.5).";

/// Parse "m:ss.s", "h:mm:ss" or plain seconds.
fn parse_time(s: &str) -> Option<f64> {
    let mut t = 0.0;
    for part in s.trim().split(':') {
        t = t * 60.0 + part.trim().parse::<f64>().ok()?;
    }
    (t.is_finite() && t >= 0.0).then_some(t)
}

impl App {
    // ------------------------------------------------------------------ project files

    pub fn is_dirty(&self) -> bool {
        self.editor.revision() != self.saved_revision
    }

    pub fn project_name(&self) -> String {
        self.project_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".into())
    }

    /// Run `action` now, or ask first if there are unsaved changes.
    pub fn request(&mut self, ctx: &egui::Context, action: Pending) {
        if self.is_dirty() {
            self.pending = Some(action);
        } else {
            self.run(ctx, action);
        }
    }

    fn run(&mut self, ctx: &egui::Context, action: Pending) {
        match action {
            Pending::New => self.reset(Editor::new(), None),
            Pending::Open => self.open_dialog(ctx),
            Pending::OpenRecent(path) => self.open_project(ctx, path),
            Pending::Quit => {
                self.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn reset(&mut self, editor: Editor, path: Option<PathBuf>) {
        self.stop_playback(false);
        // The new project's plugins start from their saved settings.
        self.plugins.clear();
        self.editor = editor;
        self.saved_revision = self.editor.revision();
        self.project_path = path;
        self.waves.clear();
        self.analysing.clear();
        self.keep_bpm.clear();
        self.missing.clear();
        self.replacing.clear();
        self.selected.clear();
        self.cursor = 0.0;
        self.bpm_text = None;
        self.loudness_text = None;
        self.meter.reset();
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Open project")
            .add_filter("Mixtape project", &[PROJECT_EXTENSION])
            .pick_file()
        else {
            return;
        };
        self.open_project(ctx, path);
    }

    pub fn open_project(&mut self, ctx: &egui::Context, path: PathBuf) {
        let (project, sources) = match dj_io::load_project(&path) {
            Ok(x) => x,
            Err(e) => {
                self.alert = Some(format!("Couldn't open “{}”: {e}", path.display()));
                self.settings.remove_recent(&path);
                self.settings.save();
                return;
            }
        };
        self.remember_recent(path.clone());
        self.reset(Editor::from_parts(project, sources), Some(path));
        let ids: Vec<SourceId> = self.editor.sources().keys().copied().collect();
        for id in ids {
            let p = self.editor.sources()[&id].path.clone();
            if p.is_file() {
                self.keep_bpm.insert(id);
                self.analyse(ctx, id, p);
            } else {
                self.missing.insert(id);
            }
        }
        self.view.fit(self.project_end().max(30.0));
        if !self.missing.is_empty() {
            self.alert = Some(format!(
                "{} source file{} can't be found. Their clips are marked as missing: check again or choose a replacement for each.",
                self.missing.len(),
                if self.missing.len() == 1 { "" } else { "s" }
            ));
        }
    }

    fn remember_recent(&mut self, path: PathBuf) {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        self.settings.add_recent(path);
        self.settings.save();
    }

    /// Save to the current file, or ask where. Returns true if saved.
    pub fn save(&mut self, save_as: bool) -> bool {
        let path = match (&self.project_path, save_as) {
            (Some(p), false) => p.clone(),
            _ => {
                let Some(mut p) = rfd::FileDialog::new()
                    .set_title("Save project")
                    .add_filter("Mixtape project", &[PROJECT_EXTENSION])
                    .set_file_name(format!("{}.{PROJECT_EXTENSION}", self.project_name()))
                    .save_file()
                else {
                    return false;
                };
                if p.extension().is_none_or(|e| e != PROJECT_EXTENSION) {
                    p.set_extension(PROJECT_EXTENSION);
                }
                p
            }
        };
        // Plugins' settings live in the running plugins: save what they are now.
        self.refresh_plugin_states();
        // Only sources that clips use (or could get back with undo) need saving; keep them all.
        match dj_io::save_project(&path, self.editor.project(), self.editor.sources().values()) {
            Ok(()) => {
                self.remember_recent(path.clone());
                self.project_path = Some(path);
                self.saved_revision = self.editor.revision();
                true
            }
            Err(e) => {
                self.alert = Some(format!("Couldn't save: {e}"));
                false
            }
        }
    }

    pub fn unsaved_modal(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending.clone() else {
            return;
        };
        let mut choice = None;
        egui::Modal::new(egui::Id::unique("unsaved")).show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.heading("Save changes?");
            ui.add_space(4.0);
            ui.label(format!("“{}” has unsaved changes.", self.project_name()));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    choice = Some(1);
                }
                if ui.button("Don't save").clicked() {
                    choice = Some(2);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    choice = Some(0);
                }
            });
        });
        match choice {
            Some(1) => {
                self.pending = None;
                if self.save(false) {
                    self.run(ctx, action);
                }
            }
            Some(2) => {
                self.pending = None;
                self.saved_revision = self.editor.revision();
                self.run(ctx, action);
            }
            Some(_) => self.pending = None,
            None => {}
        }
    }

    // ------------------------------------------------------------------ missing files

    /// Clips using `source`.
    pub fn clips_using(&self, source: SourceId) -> usize {
        self.editor
            .project()
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter(|c| c.source == source)
            .count()
    }

    /// Check the original path again.
    pub fn refresh_missing(&mut self, ctx: &egui::Context, source: SourceId) {
        let Some(path) = self.editor.source(source).map(|s| s.path.clone()) else {
            return;
        };
        if path.is_file() {
            self.missing.remove(&source);
            self.keep_bpm.insert(source);
            self.analyse(ctx, source, path);
        } else {
            self.alert = Some(format!("Still not found: {}", path.display()));
        }
    }

    /// Pick a replacement file (for a missing file, or to swap a clip's file), for one clip
    /// (`only`) or all the clips using `old`.
    pub fn choose_replacement(&mut self, ctx: &egui::Context, old: SourceId, only: Option<ClipId>) {
        let Some(src) = self.editor.source(old).cloned() else {
            return;
        };
        let mut dialog = rfd::FileDialog::new()
            .set_title(format!("Choose a replacement for “{}”", src.name))
            .add_filter("Audio", &dj_io::INPUT_EXTENSIONS);
        if let Some(dir) = src.path.parent().filter(|d| d.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.pick_file() else {
            return;
        };
        let info = match dj_io::probe(&path) {
            Ok(i) => i,
            Err(e) => {
                self.alert = Some(format!("Couldn't read “{}”: {e}", path.display()));
                return;
            }
        };
        let new =
            self.editor
                .add_source(path.clone(), info.duration, info.sample_rate, info.channels);
        // Applied once the file is analysed, so its tempo (and so the clips' length) is known.
        self.replacing.insert(new, (old, only));
        self.analyse(ctx, new, path);
    }

    /// Called when a replacement file has been analysed.
    pub fn finish_replacement(&mut self, new: SourceId) {
        let Some((old, only)) = self.replacing.remove(&new) else {
            return;
        };
        match self.editor.replace_source(old, new, only) {
            Ok(0) => {}
            Ok(n) => {
                self.alert = Some(format!(
                    "The replacement is shorter than the original. {n} clip{} played only beyond its end and {} removed. Undo to try another file.",
                    if n == 1 { "" } else { "s" },
                    if n == 1 { "was" } else { "were" },
                ))
            }
            Err(dj_core::EditError::Overlap) => {
                self.alert = Some(
                    "The replacement can't be used: with it, a clip would be longer and overlap the next clip on its track.".into(),
                )
            }
            Err(e) => self.alert = Some(e.to_string()),
        }
    }

    pub fn missing_controls(
        &mut self,
        ui: &mut egui::Ui,
        source: SourceId,
        clip: Option<ClipId>,
        compact: bool,
    ) {
        let ctx = ui.ctx().clone();
        let shared = self.clips_using(source) > 1;
        if ui
            .button(if compact { "⟳" } else { "⟳ Check again" })
            .on_hover_text("Look for the file at its original location again")
            .clicked()
        {
            self.refresh_missing(&ctx, source);
        }
        if ui
            .button(if compact {
                "Replace…"
            } else {
                "Choose replacement…"
            })
            .on_hover_text("Pick the file from its new location, for this clip")
            .clicked()
        {
            self.choose_replacement(&ctx, source, clip);
        }
        if shared
            && ui
                .button("Replace all…")
                .on_hover_text("Use the new file for every clip that uses this file")
                .clicked()
        {
            self.choose_replacement(&ctx, source, None);
        }
    }

    // ------------------------------------------------------------------ export

    pub fn open_export(&mut self) {
        if self.project_end() <= 0.0 {
            self.alert = Some("There's nothing to export yet: add some clips first.".into());
            return;
        }
        let mut settings = self.settings.export;
        if !settings.format.available(self.ffmpeg.as_ref()) {
            settings.format = ExportFormat::Flac;
        }
        settings.normalise();
        self.export_dialog = Some(ExportDialog {
            settings,
            whole: true,
            from: fmt_time(0.0),
            to: fmt_time(self.project_end()),
            video: self.video_prefs(),
            tracklist: false,
        });
    }

    /// The saved video settings, if they're ones the dialog offers (else the defaults).
    fn video_prefs(&self) -> VideoPrefs {
        let mut v = self.settings.video.clone();
        v.effects = effect_batch(&v).id().into();
        let size_ok = dj_video::RESOLUTIONS
            .iter()
            .any(|r| (r.0, r.1) == (v.width, v.height));
        if size_ok && dj_video::FRAME_RATES.contains(&v.fps) {
            v
        } else {
            VideoPrefs::default()
        }
    }

    pub fn export_window(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.export_job {
            let mut cancel = false;
            let frac = job.done.load(Ordering::Relaxed) as f32 / job.total.max(1) as f32;
            egui::Modal::new(egui::Id::unique("export_progress")).show(ctx, |ui| {
                ui.set_width(360.0);
                ui.heading("Exporting…");
                ui.label(job.path.display().to_string());
                if let Some(stage) = &job.stage {
                    let s = STAGES[(stage.load(Ordering::Relaxed) as usize).min(STAGES.len() - 1)];
                    ui.label(RichText::new(s).weak());
                }
                ui.add(egui::ProgressBar::new(frac).show_percentage());
                cancel = ui.button("Cancel").clicked();
            });
            if cancel {
                job.cancel.store(true, Ordering::Relaxed);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            if let Ok((r, fx)) = job.result.try_recv() {
                drop(fx);
                let path = job.path.clone();
                let tracklist = job.tracklist.clone();
                self.export_job = None;
                match r {
                    Ok(()) => {
                        let mut msg = format!("Exported to {}", path.display());
                        if let Some(t) = tracklist {
                            msg += &format!("\nTracklist: {}", t.display());
                        }
                        self.info = Some(msg);
                    }
                    Err(e) if e == CANCELLED => {}
                    Err(e) => self.alert = Some(format!("Export failed: {e}")),
                }
            }
            return;
        }

        let Some(d) = &mut self.export_dialog else {
            return;
        };
        let ff = self.ffmpeg.as_ref();
        let mut fades = self.editor.project().export_fades;
        let mut go = false;
        let mut close = false;
        egui::Modal::new(egui::Id::unique("export")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading("Export mix");
            ui.add_space(6.0);
            egui::Grid::new("export_grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Format");
                    let before = d.settings.format;
                    egui::ComboBox::from_id_salt("exp_fmt")
                        .selected_text(d.settings.format.label())
                        .show_ui(ui, |ui| {
                            for f in ExportFormat::ALL {
                                let ok = f.available(ff);
                                let r = ui.add_enabled(
                                    ok,
                                    egui::Button::selectable(d.settings.format == f, f.label()),
                                );
                                let r = if ok {
                                    r
                                } else {
                                    r.on_disabled_hover_text(dj_io::FFMPEG_INSTALL_HELP)
                                };
                                if r.clicked() {
                                    d.settings.format = f;
                                }
                            }
                        });
                    if d.settings.format != before {
                        d.settings.normalise();
                    }
                    ui.end_row();

                    ui.label("Sample rate");
                    let before = d.settings.sample_rate;
                    egui::ComboBox::from_id_salt("exp_rate")
                        .selected_text(format!("{} Hz", d.settings.sample_rate))
                        .show_ui(ui, |ui| {
                            for &r in d.settings.format.sample_rates() {
                                ui.selectable_value(
                                    &mut d.settings.sample_rate,
                                    r,
                                    format!("{r} Hz"),
                                );
                            }
                        });
                    if d.settings.sample_rate != before {
                        d.settings.normalise();
                    }
                    ui.end_row();

                    let depths = d.settings.format.bit_depths();
                    if !depths.is_empty() {
                        ui.label("Bit depth");
                        egui::ComboBox::from_id_salt("exp_depth")
                            .selected_text(d.settings.bit_depth.label())
                            .show_ui(ui, |ui| {
                                for &b in depths {
                                    ui.selectable_value(&mut d.settings.bit_depth, b, b.label());
                                }
                            });
                        ui.end_row();
                    }
                    let rates = d.settings.format.bitrates(d.settings.sample_rate);
                    if !rates.is_empty() {
                        ui.label("Bitrate");
                        egui::ComboBox::from_id_salt("exp_br")
                            .selected_text(format!("{} kbit/s", d.settings.bitrate))
                            .show_ui(ui, |ui| {
                                for &b in rates {
                                    ui.selectable_value(
                                        &mut d.settings.bitrate,
                                        b,
                                        format!("{b} kbit/s"),
                                    );
                                }
                            });
                        ui.end_row();
                    }

                    if d.settings.format.is_video() {
                        ui.label("Picture");
                        let size = (d.video.width, d.video.height);
                        let label = dj_video::RESOLUTIONS
                            .iter()
                            .find(|r| (r.0, r.1) == size)
                            .map_or("?", |r| r.2);
                        egui::ComboBox::from_id_salt("exp_size")
                            .selected_text(label)
                            .show_ui(ui, |ui| {
                                for (w, h, label) in dj_video::RESOLUTIONS {
                                    if ui.selectable_label(size == (w, h), label).clicked() {
                                        (d.video.width, d.video.height) = (w, h);
                                    }
                                }
                            });
                        ui.end_row();
                        ui.label("Frame rate");
                        egui::ComboBox::from_id_salt("exp_fps")
                            .selected_text(format!("{} fps", d.video.fps))
                            .show_ui(ui, |ui| {
                                for fps in dj_video::FRAME_RATES {
                                    ui.selectable_value(
                                        &mut d.video.fps,
                                        fps,
                                        format!("{fps} fps"),
                                    );
                                }
                            });
                        ui.end_row();
                        // A choice only if there's both a hardware encoder and a better software one.
                        if let Some(f) = ff.filter(|f| {
                            f.h264_hardware.is_some() && f.h264_encoder != f.h264_hardware
                        }) {
                            ui.label("Encoder");
                            ui.vertical(|ui| {
                                ui.radio_value(&mut d.video.hardware, true, "Hardware (much more efficient)")
                                    .on_hover_text(format!(
                                        "Encodes on this computer's video hardware ({}):                                          quiet and fast, with a little less picture quality                                          for the size.",
                                        f.h264_hardware.as_deref().unwrap_or_default()
                                    ));
                                ui.radio_value(&mut d.video.hardware, false, "Software (slightly higher quality)")
                                    .on_hover_text(format!(
                                        "Encodes on the CPU ({}): the best picture, but works                                          every core hard (expect the fans).",
                                        f.h264_encoder.as_deref().unwrap_or_default()
                                    ));
                            });
                            ui.end_row();
                        }
                        ui.label("Effects");
                        let batch = effect_batch(&d.video);
                        egui::ComboBox::from_id_salt("exp_effects")
                            .selected_text(batch.label())
                            .show_ui(ui, |ui| {
                                for b in dj_video::effects::Batch::ALL {
                                    if ui.selectable_label(b == batch, b.label()).clicked() {
                                        d.video.effects = b.id().into();
                                    }
                                }
                            });
                        ui.end_row();
                    }

                    ui.label("Range");
                    ui.vertical(|ui| {
                        ui.radio_value(&mut d.whole, true, "Whole timeline");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut d.whole, false, "From");
                            ui.add_enabled(
                                !d.whole,
                                egui::TextEdit::singleline(&mut d.from).desired_width(70.0),
                            );
                            ui.label("to");
                            ui.add_enabled(
                                !d.whole,
                                egui::TextEdit::singleline(&mut d.to).desired_width(70.0),
                            );
                            ui.weak("(min:sec)")
                                .on_hover_text(TIME_FORMAT_HELP);
                        });
                    });
                    ui.end_row();

                    ui.label("Fades");
                    ui.checkbox(
                        &mut fades,
                        format!("Fade in and out ({} s)", EXPORT_FADE_SECS),
                    )
                    .on_hover_text(
                        "Fade the master output up over the start of the range and down over \
                         the end (and a video's picture with it). Remembered with the project.",
                    );
                    ui.end_row();

                    ui.label("Tracklist");
                    ui.checkbox(&mut d.tracklist, "Export track metadata")
                        .on_hover_text(
                            "Also write a text file beside the export listing when each song \
                             comes in (\"05:55 - Artist - Title\", from its tags), ready to \
                             paste into a YouTube description.",
                        );
                    ui.end_row();
                });
            if ff.is_none() {
                ui.add_space(4.0);
                ui.label(RichText::new(dj_io::FFMPEG_INSTALL_HELP).weak().small());
            } else if !ExportFormat::Mp4.available(ff) {
                ui.add_space(4.0);
                ui.label(
                    RichText::new("MP4 video needs an FFmpeg with an H.264 encoder (libx264).")
                        .weak()
                        .small(),
                );
            }
            if d.settings.format.is_video() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Each song gets its own visual effect, moving with the music, and its \
                         title (and cover art) as it comes in.",
                    )
                    .weak()
                    .small(),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                go = ui.button("Export…").clicked();
                close =
                    ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
            });
        });
        // Saved with the project as soon as it's changed, so the next export starts with it.
        self.editor.set_export_fades(fades);
        if close {
            self.export_dialog = None;
        } else if go {
            self.start_export();
        }
    }

    fn start_export(&mut self) {
        let Some(d) = &self.export_dialog else { return };
        let settings = d.settings;
        let end = self.project_end();
        let (from, to) = if d.whole {
            (0.0, end)
        } else {
            match (parse_time(&d.from), parse_time(&d.to)) {
                (Some(a), Some(b)) if b > a => (a, b),
                _ => {
                    self.alert =
                        Some("Enter a time range in minutes and seconds, like 1:30 to 4:15 (end after start).".into());
                    return;
                }
            }
        };
        let video = d.video.clone();
        let want_tracklist = d.tracklist;
        let ext = settings.format.extension();
        let Some(mut path) = rfd::FileDialog::new()
            .set_title("Export mix")
            .add_filter(settings.format.label(), &[ext])
            .set_file_name(format!("{}.{ext}", self.project_name()))
            .save_file()
        else {
            return;
        };
        if path
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case(ext))
        {
            path.set_extension(ext);
        }
        self.export_dialog = None;
        self.settings.export = settings;
        if settings.format.is_video() {
            self.settings.video = video.clone();
        }
        self.settings.save();
        let tracklist = want_tracklist.then(|| self.tracklist(&path, from, to));
        if settings.format.is_video() {
            self.start_video_export(path, settings, video, from, to, tracklist);
            return;
        }

        let rate = settings.sample_rate;
        let total = ((to - from) * rate as f64).round() as u64;
        let done = Arc::new(AtomicU64::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        // Separate copies of the master plugins, so playback isn't disturbed.
        let fx = self.export_fx(rate);
        let mut renderer = Renderer::new(self.snapshot(), self.opener.clone(), rate);
        renderer.set_master_fx(fx);
        if self.editor.project().export_fades {
            renderer.set_fades(from, to, EXPORT_FADE_SECS);
        }
        renderer.seek(from);
        let protected: Vec<PathBuf> = self
            .editor
            .sources()
            .values()
            .map(|s| s.path.clone())
            .collect();
        let ffmpeg = self.ffmpeg.clone();
        let tracklist_path = tracklist.as_ref().map(|t| t.path.clone());
        let (job_done, job_cancel, job_path) = (done.clone(), cancel.clone(), path.clone());
        std::thread::spawn(move || {
            let mut left = total;
            let mut pull = |buf: &mut [f32]| -> Result<usize, String> {
                if job_cancel.load(Ordering::Relaxed) {
                    return Err(CANCELLED.into());
                }
                let n = ((buf.len() / 2) as u64).min(left) as usize;
                renderer.render(&mut buf[..n * 2]);
                left -= n as u64;
                job_done.fetch_add(n as u64, Ordering::Relaxed);
                Ok(n)
            };
            let r = dj_io::export(&job_path, &settings, ffmpeg.as_ref(), &protected, &mut pull)
                .map_err(|e| e.0)
                .and_then(|()| tracklist.as_ref().map_or(Ok(()), |t| t.write(&protected)));
            let _ = tx.send((r, renderer.take_master_fx()));
        });
        self.export_job = Some(ExportJob {
            path,
            done,
            total,
            cancel,
            stage: None,
            tracklist: tracklist_path,
            result: rx,
        });
    }

    // ------------------------------------------------------------------ settings

    pub fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        let mut changed = false;
        let eq_before = self.settings.eq;
        let project_mode = self.editor.project().eq_mode;
        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(RichText::new("FFmpeg (for MP3 and M4A export)").strong());
                match &self.ffmpeg {
                    Some(f) => {
                        ui.label(format!("Using {}", f.path.display()));
                        ui.label(RichText::new(&f.version).weak().small());
                        let enc = |e: &Option<String>| {
                            e.clone().unwrap_or_else(|| "not available".into())
                        };
                        ui.label(
                            RichText::new(format!(
                                "MP3 encoder: {} · AAC encoder: {} · H.264 encoders: {}, \
                                 hardware: {}",
                                enc(&f.mp3_encoder),
                                enc(&f.aac_encoder),
                                enc(&f.h264_encoder),
                                enc(&f.h264_hardware)
                            ))
                            .weak()
                            .small(),
                        );
                    }
                    None => {
                        ui.label(
                            RichText::new("FFmpeg wasn't found.").color(ui.visuals().warn_fg_color),
                        );
                        ui.label(RichText::new(dj_io::FFMPEG_INSTALL_HELP).weak().small());
                    }
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("Choose FFmpeg…").clicked()
                        && let Some(p) = rfd::FileDialog::new()
                            .set_title("Locate FFmpeg")
                            .pick_file()
                    {
                        self.settings.ffmpeg_path = Some(p);
                        changed = true;
                    }
                    if ui
                        .add_enabled(
                            self.settings.ffmpeg_path.is_some(),
                            egui::Button::new("Find automatically"),
                        )
                        .on_hover_text("Search the PATH instead of using a chosen location")
                        .clicked()
                    {
                        self.settings.ffmpeg_path = None;
                        changed = true;
                    }
                });
                if let Some(p) = &self.settings.ffmpeg_path {
                    ui.label(
                        RichText::new(format!("Chosen location: {}", p.display()))
                            .weak()
                            .small(),
                    );
                }

                ui.separator();
                ui.label(RichText::new("EQ").strong());
                ui.label(
                    RichText::new(
                        "Applies to every project, in playback and export. Automation outside \
                         a band's range is kept, and plays at the nearest limit.",
                    )
                    .weak()
                    .small(),
                );
                for mode in [EqMode::FourBand, EqMode::ThreeBand] {
                    eq_mode_settings(ui, mode, mode == project_mode, &mut self.settings.eq);
                }
            });
        self.show_settings = open;
        if self.settings.eq != eq_before {
            self.settings.eq = self.settings.eq.normalised();
            self.sent_revision = u64::MAX; // playback picks up the new EQ
            self.eq_settings_unsaved = true;
        }
        // Save once a drag has finished, not on every frame of it.
        if self.eq_settings_unsaved && !ctx.input(|i| i.pointer.any_down()) {
            self.eq_settings_unsaved = false;
            self.settings.save();
        }
        if changed {
            self.ffmpeg = dj_io::find_ffmpeg(self.settings.ffmpeg_path.as_deref());
            if self.ffmpeg.is_none() && self.settings.ffmpeg_path.is_some() {
                self.alert = Some("That file doesn't look like a working FFmpeg.".into());
            }
            self.settings.save();
        }
    }
}

/// One EQ mode's settings: a row per band, and a reset button.
fn eq_mode_settings(ui: &mut egui::Ui, mode: EqMode, open: bool, eq: &mut EqSettings) {
    egui::CollapsingHeader::new(mode.label())
        .id_salt(("eq_settings", mode as u8))
        .default_open(open)
        .show(ui, |ui| {
            egui::Grid::new(("eq_grid", mode as u8))
                .num_columns(5)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    for h in ["Band", "Frequency", "Slope", "Cut to", "Boost to"] {
                        ui.label(RichText::new(h).weak());
                    }
                    ui.end_row();
                    for &band in mode.bands().iter().rev() {
                        let b = &mut eq.mode_mut(mode)[band.index()];
                        ui.label(band.label());
                        let f = b.freq;
                        ui.add(
                            egui::DragValue::new(&mut b.freq)
                                .range(EQ_FREQ_RANGE.0..=EQ_FREQ_RANGE.1)
                                .speed(f * 0.005)
                                .fixed_decimals(0)
                                .suffix(" Hz"),
                        )
                        .on_hover_text(match band.shape() {
                            FilterShape::Peak => "Centre frequency",
                            _ => "Turnover: where the shelf is at half its boost or cut",
                        });
                        if band.shape() == FilterShape::Peak {
                            ui.add(
                                egui::DragValue::new(&mut b.q)
                                    .range(EQ_Q_RANGE.0..=EQ_Q_RANGE.1)
                                    .speed(0.01)
                                    .fixed_decimals(2)
                                    .prefix("Q "),
                            )
                            .on_hover_text("Width of the band: higher is narrower");
                        } else {
                            egui::ComboBox::from_id_salt(("eq_slope", mode as u8, band.index()))
                                .selected_text(b.slope.label())
                                .show_ui(ui, |ui| {
                                    for sl in ShelfSlope::ALL {
                                        ui.selectable_value(&mut b.slope, sl, sl.label());
                                    }
                                });
                        }
                        ui.add(
                            egui::DragValue::new(&mut b.min_db)
                                .range(EQ_MAX_CUT_DB..=0.0)
                                .speed(0.1)
                                .fixed_decimals(1)
                                .suffix(" dB"),
                        )
                        .on_hover_text("Deepest cut the knob and automation reach");
                        ui.add(
                            egui::DragValue::new(&mut b.max_db)
                                .range(0.0..=EQ_MAX_BOOST_DB)
                                .speed(0.1)
                                .fixed_decimals(1)
                                .suffix(" dB"),
                        )
                        .on_hover_text("Biggest boost the knob and automation reach");
                        ui.end_row();
                    }
                });
            let defaults = EqSettings::defaults(mode);
            let used = |a: &[BandSettings; 4]| {
                mode.bands()
                    .iter()
                    .map(|b| a[b.index()])
                    .collect::<Vec<_>>()
            };
            let is_default = used(eq.mode(mode)) == used(&defaults);
            if ui
                .add_enabled(!is_default, egui::Button::new("Reset to defaults"))
                .clicked()
            {
                *eq.mode_mut(mode) = defaults;
            }
        });
}

pub const CANCELLED: &str = "Export cancelled.";

/// The batch of visual effects a video export uses (Rave if the setting is unknown).
pub fn effect_batch(video: &VideoPrefs) -> dj_video::effects::Batch {
    dj_video::effects::Batch::from_id(&video.effects).unwrap_or(dj_video::effects::Batch::Rave)
}

/// What a video export is doing, by stage.
pub const STAGES: [&str; 2] = ["Rendering the audio…", "Drawing the video…"];

#[cfg(test)]
mod tests {
    use super::parse_time;

    #[test]
    fn parses_times() {
        assert_eq!(parse_time("90"), Some(90.0));
        assert_eq!(parse_time("1:30.5"), Some(90.5));
        assert_eq!(parse_time("1:00:00"), Some(3600.0));
        assert_eq!(parse_time("x"), None);
    }
}
