//! egui front end. Reads state and sends commands to the other layers; no business logic.

// Release builds on Windows are GUI apps: no console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio;
mod files;
mod os_pointer;
mod plugins;
mod timeline;
mod tracklist;
mod video_export;
mod widgets;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use eframe::egui::{self, Key, RichText};

use dj_core::{
    ClipId, ColorFx, CrossfaderCurve, DEFAULT_LOUDNESS_DB, EditError, Editor, EqMode, LaneRange,
    LaneRef, MAX_EFFECT_LEVEL, Oversampling, SourceId, TrackParam,
};
use dj_engine::{METER_HZ, Meter, Player, Snapshot, SourceOpener};
use dj_io::{Analysis, Ffmpeg, IoError, Settings, Waveform};

use files::{ExportDialog, ExportJob, Pending};

use timeline::{Drag, View};
use widgets::{crossfader, knob, level_meter};

fn main() -> eframe::Result {
    // Run as a plugin scanner: open one VST3 bundle, print what's in it, and exit.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if dj_plugins::scan_child_main(&args) {
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Mixtape")
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([1000.0, 640.0])
            .with_drag_and_drop(true)
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!(
                    "../../../packaging/icon/icon.png"
                ))
                .expect("app icon is a valid PNG"),
            ),
        ..Default::default()
    };
    // A project file can be passed on the command line (or by the OS when opening one).
    let open = std::env::args_os().nth(1).map(PathBuf::from);
    eframe::run_native(
        "Mixtape",
        options,
        Box::new(move |cc| {
            let mut app = App::new(&cc.egui_ctx);
            if let Some(p) = open {
                app.open_project(&cc.egui_ctx, p);
            }
            Ok(Box::new(app))
        }),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InspectorTab {
    Mixer,
    Clip,
}

/// Height of each channel's volume fader in the mixer.
const FADER_H: f32 = 150.0;

/// Result of analysing a file on a background thread.
type AnalysisMsg = (SourceId, Result<Analysis, IoError>);

pub struct App {
    editor: Editor,
    waves: HashMap<SourceId, Arc<Waveform>>,
    analysing: HashSet<SourceId>,
    tx: mpsc::Sender<AnalysisMsg>,
    rx: mpsc::Receiver<AnalysisMsg>,
    /// Lengths (seconds) of files being dragged in from outside, to outline where they'll land.
    /// `None` while being read, or if the file can't be read.
    drag_in_lengths: HashMap<PathBuf, Option<f64>>,
    drag_in_tx: mpsc::Sender<(PathBuf, Option<f64>)>,
    drag_in_rx: mpsc::Receiver<(PathBuf, Option<f64>)>,

    view: View,
    cursor: f64,
    playing: bool,
    /// Selected clips, on either track. The inspector shows the clip when there is one.
    selected: Vec<ClipId>,
    /// A time range selected in one automation lane (its points are the selection).
    lane_sel: Option<timeline::LaneSel>,
    /// Which page the right-hand panel shows.
    inspector_tab: InspectorTab,
    drag: Drag,
    alert: Option<String>,
    /// A non-error message (e.g. export finished).
    info: Option<String>,

    player: Player,
    opener: Arc<dyn SourceOpener>,
    /// Where the cursor was when playback started; Stop returns there.
    play_start: f64,
    /// Cursor position playback last set, to notice when the user moves the cursor.
    play_cursor: f64,
    /// Editor revision last handed to the player.
    sent_revision: u64,

    meter: Meter,
    meter_clock: f64,
    meter_due: f64,

    /// Text being typed into the clip inspector's BPM fields: (clip, override, target).
    bpm_text: Option<(ClipId, String, String)>,
    /// Text being typed into the clip inspector's loudness field.
    /// (clip, the loudness the text was made from, text), so undo/redo refresh it.
    loudness_text: Option<(ClipId, f64, String)>,

    project_path: Option<PathBuf>,
    saved_revision: u64,
    pending: Option<Pending>,
    quitting: bool,
    title: String,
    /// Sources loaded from a project: analysis supplies only the waveform, keeping the saved BPM.
    keep_bpm: HashSet<SourceId>,
    /// Sources whose files can't be found.
    missing: HashSet<SourceId>,
    /// A clip move waiting for the user to say whether the automation under the clips moves
    /// with them: (clip, track, timeline start) for each clip.
    move_prompt: Option<Vec<(ClipId, usize, f64)>>,
    /// Replacement source → (missing source, only this clip).
    replacing: HashMap<SourceId, (SourceId, Option<ClipId>)>,

    settings: Settings,
    ffmpeg: Option<Ffmpeg>,
    show_settings: bool,
    /// EQ settings changed and not yet written to disk (saved when a drag ends).
    eq_settings_unsaved: bool,
    export_dialog: Option<ExportDialog>,
    export_job: Option<ExportJob>,
    /// The master channel's plugins.
    plugins: plugins::Plugins,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        ctx.set_visuals(egui::Visuals::dark());
        let (tx, rx) = mpsc::channel();
        let (drag_in_tx, drag_in_rx) = mpsc::channel();
        let settings = Settings::load();
        let ffmpeg = dj_io::find_ffmpeg(settings.ffmpeg_path.as_deref());
        let editor = Editor::new();
        App {
            saved_revision: editor.revision(),
            editor,
            waves: HashMap::new(),
            analysing: HashSet::new(),
            tx,
            rx,
            drag_in_lengths: HashMap::new(),
            drag_in_tx,
            drag_in_rx,
            view: View::default(),
            cursor: 0.0,
            playing: false,
            selected: Vec::new(),
            lane_sel: None,
            inspector_tab: InspectorTab::Mixer,
            drag: Drag::None,
            alert: None,
            info: None,
            player: Player::new(),
            opener: Arc::new(audio::FileOpener),
            play_start: 0.0,
            play_cursor: 0.0,
            sent_revision: 0,
            meter: Meter::default(),
            meter_clock: 0.0,
            meter_due: 0.0,
            bpm_text: None,
            loudness_text: None,
            project_path: None,
            pending: None,
            quitting: false,
            title: String::new(),
            keep_bpm: HashSet::new(),
            missing: HashSet::new(),
            move_prompt: None,
            replacing: HashMap::new(),
            settings,
            ffmpeg,
            show_settings: false,
            eq_settings_unsaved: false,
            export_dialog: None,
            export_job: None,
            plugins: plugins::Plugins::new(ctx),
        }
    }

    fn report(&mut self, r: Result<(), EditError>) {
        if let Err(e) = r {
            self.alert = Some(e.to_string());
        }
    }

    /// Import files dropped onto `track`, placing the first at `time` and the rest after it.
    pub fn import(
        &mut self,
        ctx: &egui::Context,
        paths: Vec<PathBuf>,
        track: usize,
        mut time: f64,
    ) {
        for path in paths {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !dj_io::is_supported(&path) {
                self.alert = Some(format!(
                    "“{name}” isn't a supported format (MP3, FLAC, WAV, AIFF, M4A)."
                ));
                continue;
            }
            let info = match dj_io::probe(&path) {
                Ok(i) => i,
                Err(e) => {
                    self.alert = Some(format!("Couldn't read “{name}”: {e}"));
                    continue;
                }
            };
            let id = self.editor.add_source(
                path.clone(),
                info.duration,
                info.sample_rate,
                info.channels,
            );
            match self.editor.add_clip(track, id, time) {
                Ok(clip) => {
                    self.selected = vec![clip];
                    time += info.duration;
                    self.analyse(ctx, id, path);
                }
                Err(_) => {
                    self.alert = Some(format!(
                        "There isn't room for “{name}” on Channel {} at {}: it would overlap another clip.",
                        track + 1,
                        timeline::fmt_time(time)
                    ));
                }
            }
        }
    }

    /// Build the waveform and detect the tempo of a source on a background thread.
    pub fn analyse(&mut self, ctx: &egui::Context, id: SourceId, path: PathBuf) {
        self.analysing.insert(id);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send((id, dj_io::analyse(&path)));
            ctx.request_repaint();
        });
    }

    fn poll_analysis(&mut self) {
        while let Ok((id, result)) = self.rx.try_recv() {
            self.analysing.remove(&id);
            if !self.editor.sources().contains_key(&id) {
                continue; // from a project that has since been closed
            }
            match result {
                Ok(a) => {
                    let keep = self.keep_bpm.remove(&id);
                    self.editor.set_rms(id, a.rms_db);
                    if !keep {
                        self.editor.set_detected_bpm(id, a.bpm);
                    }
                    // The grid only lines up with the BPM it was measured with.
                    if !keep || self.editor.source(id).and_then(|s| s.detected_bpm) == a.bpm {
                        self.editor.set_downbeat(id, a.downbeat);
                    }
                    self.waves.insert(id, Arc::new(a.waveform));
                    self.finish_replacement(id);
                }
                Err(e) => {
                    let name = self
                        .editor
                        .source(id)
                        .map(|s| s.name.clone())
                        .unwrap_or_default();
                    self.alert = Some(format!("Couldn't analyse “{name}”: {e}"));
                    self.replacing.remove(&id);
                }
            }
        }
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        Arc::new(Snapshot {
            project: self.editor.project().clone(),
            sources: self.editor.sources().clone(),
            eq: self.settings.eq,
        })
    }

    /// Play from the cursor.
    fn start_playback(&mut self) {
        let was_playing = self.playing;
        if !was_playing {
            self.play_start = self.cursor;
        }
        let fx = self.master_fx();
        match self
            .player
            .play(self.snapshot(), self.opener.clone(), fx, self.cursor)
        {
            Ok(()) => {
                if !was_playing {
                    self.meter.reset();
                }
                self.playing = true;
                self.play_cursor = self.cursor;
                self.sent_revision = self.editor.revision();
            }
            Err(e) => {
                self.playing = false;
                self.alert = Some(e);
            }
        }
    }

    /// Stop playing. With `rewind`, the cursor goes back to where playback started (Stop);
    /// otherwise it stays where playback reached (Pause).
    fn stop_playback(&mut self, rewind: bool) {
        if !self.playing {
            return;
        }
        self.player.stop();
        self.playing = false;
        self.meter.stop();
        if rewind {
            self.cursor = self.play_start;
        }
    }

    fn advance_playback(&mut self, ctx: &egui::Context) {
        if !self.playing {
            return;
        }
        let user_moved = self.cursor != self.play_cursor;
        if user_moved && !matches!(self.drag, Drag::Cursor) {
            // Clicking the timeline while playing plays from there (like Audacity's Quick-Play).
            self.play_start = self.cursor;
            self.start_playback();
            if !self.playing {
                return;
            }
        }
        if self.editor.revision() != self.sent_revision {
            self.player.update(self.snapshot());
            self.sent_revision = self.editor.revision();
        }
        if !matches!(self.drag, Drag::Cursor)
            && let Some(pos) = self.player.position()
        {
            self.cursor = pos;
            self.play_cursor = pos;
            // Don't scroll away while the mouse is held (editing automation, turning a knob):
            // the view catches up with the playhead once it's released.
            if !ctx.input(|i| i.pointer.any_down()) {
                self.view.follow(self.cursor);
            }
        }
        let dt = ctx.input(|i| i.stable_dt).min(0.1) as f64;
        self.meter_clock += dt;
        if self.meter_clock >= self.meter_due {
            self.meter_due = self.meter_clock + 1.0 / METER_HZ;
            if let Some(tap) = self.player.take_levels() {
                self.meter.update(tap.levels(), self.meter_clock);
            }
        }
        if self.cursor > self.project_end() + 0.25 {
            self.stop_playback(true);
        }
        ctx.request_repaint();
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (save, save_as, open, new, export, pause) = ctx.input_mut(|i| {
            let cmd = egui::Modifiers::COMMAND;
            (
                i.consume_key(cmd, Key::S),
                i.consume_key(cmd | egui::Modifiers::SHIFT, Key::S),
                i.consume_key(cmd, Key::O),
                i.consume_key(cmd, Key::N),
                i.consume_key(cmd, Key::E),
                i.consume_key(egui::Modifiers::NONE, Key::P),
            )
        });
        if save_as {
            self.save(true);
        } else if save {
            self.save(false);
        }
        if open {
            self.request(ctx, Pending::Open);
        }
        if new {
            self.request(ctx, Pending::New);
        }
        if export {
            self.open_export();
        }
        if pause {
            self.toggle_pause();
        }
        let (redo, undo, play, del, split, home, end, zin, zout) = ctx.input_mut(|i| {
            let cmd = egui::Modifiers::COMMAND;
            (
                // Redo first: consume_key ignores extra Shift, so ⌘Z would also swallow ⇧⌘Z.
                i.consume_key(cmd | egui::Modifiers::SHIFT, Key::Z) || i.consume_key(cmd, Key::Y),
                i.consume_key(cmd, Key::Z),
                i.consume_key(egui::Modifiers::NONE, Key::Space),
                i.consume_key(egui::Modifiers::NONE, Key::Delete)
                    || i.consume_key(egui::Modifiers::NONE, Key::Backspace),
                i.consume_key(egui::Modifiers::NONE, Key::S),
                i.consume_key(egui::Modifiers::NONE, Key::Home),
                i.consume_key(egui::Modifiers::NONE, Key::End),
                i.consume_key(cmd, Key::Num1),
                i.consume_key(cmd, Key::Num3),
            )
        });
        if redo {
            self.editor.redo();
        } else if undo {
            self.editor.undo();
        }
        if play {
            // Space: play / stop, like Audacity.
            if self.playing {
                self.stop_playback(true);
            } else {
                self.start_playback();
            }
        }
        if del {
            self.delete_selected();
        }
        if split {
            self.split_selected();
        }
        if home {
            self.cursor = 0.0;
            self.view.follow(0.0);
        }
        if end {
            self.cursor = self.project_end();
            self.view.follow(self.cursor);
        }
        if zin {
            self.view.zoom_by(2.0, self.cursor);
        }
        if zout {
            self.view.zoom_by(0.5, self.cursor);
        }
    }

    fn toggle_pause(&mut self) {
        if self.playing {
            self.stop_playback(false);
        } else {
            self.start_playback();
        }
    }

    fn project_end(&self) -> f64 {
        let p = self.editor.project();
        p.tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| self.editor.clip_end(c))
            .fold(0.0, f64::max)
    }

    fn delete_selected(&mut self) {
        if let Some(sel) = self.lane_sel.take() {
            self.editor.remove_lane_points(sel.lane, sel.t0, sel.t1);
            return;
        }
        if !self.selected.is_empty() {
            let ids = std::mem::take(&mut self.selected);
            let r = self.editor.delete_clips(&ids);
            self.report(r);
        }
    }

    /// Split the selected clip at the cursor (or whichever clip is under the cursor).
    fn split_selected(&mut self) {
        let p = self.editor.project();
        let target = self.selected.iter().copied().find(|id| {
            p.clip(*id).is_some_and(|c| {
                c.timeline_start < self.cursor && self.editor.clip_end(c) > self.cursor
            })
        });
        let target = target.or_else(|| {
            p.tracks
                .iter()
                .flat_map(|t| &t.clips)
                .find(|c| c.timeline_start < self.cursor && self.editor.clip_end(c) > self.cursor)
                .map(|c| c.id)
        });
        match target {
            Some(id) => {
                let r = self.editor.split_clip(id, self.cursor).map(|_| ());
                self.report(r);
            }
            None => self.alert = Some("Place the cursor inside a clip to split it.".into()),
        }
    }

    // ---------------------------------------------------------------- toolbar

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let big = |s: &str| RichText::new(s).size(18.0);
            let ctx = ui.ctx().clone();
            ui.menu_button(big("☰"), |ui| {
                if ui.button("New").clicked() {
                    self.request(&ctx, Pending::New);
                }
                if ui.button("Open…").clicked() {
                    self.request(&ctx, Pending::Open);
                }
                ui.add_enabled_ui(!self.settings.recent.is_empty(), |ui| {
                    ui.menu_button("Open Recent", |ui| {
                        let mut open = None;
                        for path in &self.settings.recent {
                            let name = path
                                .file_stem()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_else(|| path.display().to_string());
                            if ui
                                .button(name)
                                .on_hover_text(path.display().to_string())
                                .clicked()
                            {
                                open = Some(path.clone());
                            }
                        }
                        ui.separator();
                        if ui.button("Clear Menu").clicked() {
                            self.settings.recent.clear();
                            self.settings.save();
                        }
                        if let Some(path) = open {
                            self.request(&ctx, Pending::OpenRecent(path));
                        }
                    });
                });
                if ui.button("Save").clicked() {
                    self.save(false);
                }
                if ui.button("Save as…").clicked() {
                    self.save(true);
                }
                ui.separator();
                if ui.button("Export…").clicked() {
                    self.open_export();
                }
                ui.separator();
                if ui.button("Settings…").clicked() {
                    self.show_settings = true;
                }
            })
            .response
            .on_hover_text("File: New ⌘N · Open ⌘O · Save ⌘S · Save as ⇧⌘S · Export ⌘E");
            ui.separator();
            if ui
                .button(big("⏮"))
                .on_hover_text("Skip to start (Home)")
                .clicked()
            {
                if self.playing {
                    self.stop_playback(false);
                }
                self.cursor = 0.0;
                self.view.follow(0.0);
            }
            if self.playing {
                if ui.button(big("⏸")).on_hover_text("Pause (P)").clicked() {
                    self.stop_playback(false);
                }
            } else if ui
                .button(big("▶"))
                .on_hover_text("Play from the cursor (Space)")
                .clicked()
            {
                self.start_playback();
            }
            if ui
                .button(big("⏹"))
                .on_hover_text("Stop and return to where playback started (Space)")
                .clicked()
            {
                self.stop_playback(true);
            }
            ui.label(
                RichText::new(timeline::fmt_time_long(self.cursor))
                    .monospace()
                    .size(18.0),
            );

            ui.separator();
            if ui
                .add_enabled(self.editor.can_undo(), egui::Button::new("↶ Undo"))
                .on_hover_text("⌘Z / Ctrl+Z")
                .clicked()
            {
                self.editor.undo();
            }
            if ui
                .add_enabled(self.editor.can_redo(), egui::Button::new("↷ Redo"))
                .on_hover_text("⇧⌘Z / Ctrl+Y")
                .clicked()
            {
                self.editor.redo();
            }

            ui.separator();
            if ui.button("🔍−").on_hover_text("Zoom out (⌘3)").clicked() {
                self.view.zoom_by(0.5, self.cursor);
            }
            if ui.button("🔍+").on_hover_text("Zoom in (⌘1)").clicked() {
                self.view.zoom_by(2.0, self.cursor);
            }
            if ui
                .button("Fit")
                .on_hover_text("Fit project to width")
                .clicked()
            {
                self.view.fit(self.project_end().max(30.0));
            }

            ui.separator();
            let p = self.editor.project();
            let (old_mode, old_curve, old_hiss) = (p.eq_mode, p.crossfader_curve, p.tape_hiss);
            let (mut mode, mut curve, mut hiss) = (old_mode, old_curve, old_hiss);
            egui::ComboBox::from_id_salt("eq_mode")
                .selected_text(format!("EQ: {}", mode.label()))
                .show_ui(ui, |ui| {
                    for m in [EqMode::FourBand, EqMode::ThreeBand] {
                        ui.selectable_value(&mut mode, m, m.label());
                    }
                });
            egui::ComboBox::from_id_salt("xf_curve")
                .selected_text(format!("Crossfader: {}", curve.label()))
                .show_ui(ui, |ui| {
                    for c in CrossfaderCurve::ALL {
                        ui.selectable_value(&mut curve, c, c.label());
                    }
                });
            level_combo(ui, "tape_hiss", "Tape Effect", &mut hiss)
                .on_hover_text("Tape effect: hiss over the whole mix");
            if hiss != old_hiss {
                self.editor.set_tape_hiss(hiss);
            }
            if mode != old_mode {
                self.editor.set_eq_mode(mode);
            }
            if curve != old_curve {
                self.editor.set_crossfader_curve(curve);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Export…").on_hover_text("⌘E").clicked() {
                    self.open_export();
                }
                if ui.button("Save").on_hover_text("⌘S").clicked() {
                    self.save(false);
                }
            });
        });
    }

    // ---------------------------------------------------------------- inspector

    fn inspector(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (tab, name) in [(InspectorTab::Mixer, "Mixer"), (InspectorTab::Clip, "Clip")] {
                ui.selectable_value(&mut self.inspector_tab, tab, RichText::new(name).size(16.0));
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            // Full width, so the scroll bar sits at the panel's edge rather than beside narrower
            // content.
            ui.set_min_width(ui.available_width());
            match self.inspector_tab {
                InspectorTab::Mixer => self.mixer(ui),
                InspectorTab::Clip => self.clip_inspector(ui),
            }
        });
    }

    fn mixer(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new(format!(
                "Values at cursor {}",
                timeline::fmt_time(self.cursor)
            ))
            .weak(),
        );
        ui.label(
            RichText::new("Moving a knob or fader writes an automation point at the cursor.")
                .weak()
                .small(),
        );
        ui.add_space(6.0);

        // The effect every channel's Color knob controls, like the DJM's SOUND COLOR FX buttons.
        // Shows the Color FX lane at the cursor (so it follows automation while playing);
        // choosing one writes an automation point at the cursor, like the knobs.
        // Boxed, to set it apart from the channel strips below.
        egui::Frame::group(ui.style())
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Color FX").strong());
                    ui.add_space(4.0);
                    let current = self.editor.project().color_fx_at(self.cursor);
                    for fx in ColorFx::ALL {
                        if ui.selectable_label(current == fx, fx.label()).clicked() && current != fx
                        {
                            self.editor.set_lane_point(
                                LaneRef::ColorFx,
                                self.cursor,
                                fx.lane_value(),
                            );
                        }
                    }
                });
            });
        ui.add_space(10.0);

        let bands = self.editor.project().eq_mode.bands();
        ui.horizontal(|ui| {
            for t in 0..2 {
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("Channel {}", t + 1)).strong());
                    self.gain_knob(ui, t);
                    for &b in bands.iter().rev() {
                        self.lane_knob(ui, LaneRef::Track(t, TrackParam::Eq(b)), b.label());
                    }
                    self.lane_knob(ui, LaneRef::Track(t, TrackParam::Filter), "Color");
                    self.fader(ui, t);
                });
                if t == 0 {
                    ui.separator();
                }
            }
            ui.separator();
            ui.vertical(|ui| {
                ui.label(RichText::new("Master").strong());
                self.lane_knob(ui, LaneRef::MasterVolume, "Volume");
                ui.add_space(4.0);
                // Fills the space beside the channels' knobs and faders.
                let knob_h = widgets::KNOB_H + ui.spacing().item_spacing.y;
                let h = (bands.len() + 1) as f32 * knob_h + FADER_H + 20.0;
                level_meter(ui, &self.meter, h);
            });
            ui.separator();
            ui.vertical(|ui| self.plugin_slots(ui));
        });

        ui.add_space(6.0);
        ui.label("Crossfader");
        let lane = LaneRef::Crossfader;
        let l = self.editor.project().lane(lane);
        let (resp, new) = crossfader(ui, &l.range, l.value_at(self.cursor));
        self.lane_widget_edit(&resp, lane, new);
    }

    /// A channel's gain (trim) knob. Not automated: one value for the whole mix.
    fn gain_knob(&mut self, ui: &mut egui::Ui, track: usize) {
        let value = self.editor.project().tracks[track].gain_db;
        let fx = self.editor.project().color_fx_at(self.cursor);
        let (resp, new) = knob(ui, "Gain", &LaneRange::VOLUME, value, false, false, fx);
        let resp = resp.on_hover_text("Channel gain. Not automated: applies to the whole mix.");
        if resp.drag_started() {
            self.editor.begin_gesture();
        }
        if let Some(v) = new {
            self.editor.set_gain(track, v);
        }
        if resp.drag_stopped() {
            self.editor.end_gesture();
        }
    }

    /// A channel's volume fader (0–10), automated like the knobs.
    fn fader(&mut self, ui: &mut egui::Ui, track: usize) {
        let lane = LaneRef::Track(track, TrackParam::Volume);
        let range = self.lane_range(lane);
        let old = range.clamp(self.editor.project().lane(lane).value_at(self.cursor));
        let mut v = old;
        ui.add_space(4.0);
        // Centred under the knobs (the column is as wide as its widest item so far).
        // egui lays a slider out left-aligned whatever the parent layout, so the rail
        // is drawn without its value, padded by its width from the last frame, and
        // the value box goes centred below it.
        let width = ui.min_rect().width().max(widgets::KNOB_W);
        let id = ui.scope_id().with(("fader_w", track));
        let rail_w: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
        let slider = ui
            .horizontal(|ui| {
                ui.add_space(((width - rail_w) / 2.0).max(0.0));
                ui.spacing_mut().slider_width = FADER_H;
                ui.add(
                    egui::Slider::new(&mut v, range.min..=range.max)
                        .vertical()
                        .show_value(false),
                )
            })
            .inner
            .on_hover_text("Volume");
        let w = slider.rect.width();
        if w != rail_w {
            ui.data_mut(|d| d.insert_temp(id, w));
            ui.ctx().request_repaint();
        }
        self.lane_widget_edit(&slider, lane, (v != old).then_some(v));
        let before = v;
        let value = ui
            .allocate_ui_with_layout(
                egui::vec2(width, ui.spacing().interact_size.y),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut v)
                            .range(range.min..=range.max)
                            .speed(0.05)
                            .fixed_decimals(1),
                    )
                },
            )
            .inner
            .on_hover_text("Volume");
        self.lane_widget_edit(&value, lane, (v != before).then_some(v));
    }

    /// The range `lane` uses (EQ lanes take theirs from the EQ settings).
    pub fn lane_range(&self, lane: LaneRef) -> LaneRange {
        self.editor.project().lane_range(lane, &self.settings.eq)
    }

    fn lane_knob(&mut self, ui: &mut egui::Ui, lane: LaneRef, label: &str) {
        let range = self.lane_range(lane);
        let value = range.clamp(self.editor.project().lane(lane).value_at(self.cursor));
        let silver = matches!(lane, LaneRef::Track(_, TrackParam::Filter));
        let eq = matches!(lane, LaneRef::Track(_, TrackParam::Eq(_)));
        let fx = self.editor.project().color_fx_at(self.cursor);
        let (resp, new) = knob(ui, label, &range, value, silver, eq, fx);
        self.lane_widget_edit(&resp, lane, new);
    }

    /// Write a knob/fader value into an automation lane at the cursor. One undo step per drag.
    fn lane_widget_edit(&mut self, resp: &egui::Response, lane: LaneRef, new: Option<f64>) {
        if resp.drag_started() {
            self.editor.begin_gesture();
        }
        if let Some(v) = new {
            self.editor.set_lane_point(lane, self.cursor, v);
        }
        if resp.drag_stopped() {
            self.editor.end_gesture();
        }
    }

    fn clip_inspector(&mut self, ui: &mut egui::Ui) {
        self.selected
            .retain(|id| self.editor.project().clip(*id).is_some());
        let id = match self.selected.as_slice() {
            [] => {
                ui.label(
                    RichText::new(
                        "Drag music files onto Track 1 or Track 2, then click a clip to select it.",
                    )
                    .weak(),
                );
                return;
            }
            [id] => *id,
            many => {
                ui.label(RichText::new(format!("{} clips selected", many.len())).strong());
                ui.label(
                    RichText::new("Drag any selected clip by its title bar to move them together.")
                        .weak(),
                );
                ui.add_space(6.0);
                if ui
                    .button("🗑 Delete")
                    .on_hover_text("Delete / Backspace")
                    .clicked()
                {
                    self.delete_selected();
                }
                return;
            }
        };
        let Some(clip) = self.editor.project().clip(id).cloned() else {
            return;
        };
        let src = self.editor.clip_source(&clip).clone();

        ui.label(RichText::new(&src.name).strong());
        ui.label(RichText::new(src.path.display().to_string()).weak().small());
        if self.missing.contains(&src.id) {
            ui.label(
                RichText::new("Source file missing: this clip plays as silence.")
                    .color(ui.visuals().error_fg_color),
            );
            ui.horizontal(|ui| self.missing_controls(ui, src.id, Some(id), false));
        } else if self.replacing.values().any(|(old, _)| *old == src.id) {
            ui.label(RichText::new("Checking the replacement file…").weak());
        }
        egui::Grid::new("clip_info")
            .num_columns(2)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                ui.label("Plays");
                ui.label(format!(
                    "{} – {} of {}",
                    timeline::fmt_time(clip.source_start),
                    timeline::fmt_time(clip.source_end),
                    timeline::fmt_time(src.duration)
                ));
                ui.end_row();
                ui.label("At");
                ui.label(format!(
                    "{} – {}",
                    timeline::fmt_time(clip.timeline_start),
                    timeline::fmt_time(self.editor.clip_end(&clip))
                ));
                ui.end_row();
                ui.label("Format");
                ui.label(format!("{} Hz, {} ch", src.sample_rate, src.channels));
                ui.end_row();
            });

        ui.add_space(6.0);
        ui.label(RichText::new("Tempo").strong());
        if self.bpm_text.as_ref().is_none_or(|(c, ..)| *c != id) {
            let fmt = |b: Option<f64>| b.map(fmt_bpm).unwrap_or_default();
            self.bpm_text = Some((id, fmt(clip.bpm_override), fmt(clip.target_bpm)));
        }
        let mut commit: Option<(bool, Option<f64>)> = None;
        let mut reset_text = false;
        egui::Grid::new("clip_tempo")
            .num_columns(3)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                let (_, override_text, target_text) = self.bpm_text.as_mut().unwrap();
                ui.label("Detected");
                ui.label(match src.detected_bpm {
                    Some(b) => format!("{} BPM", fmt_bpm(b)),
                    None if self.analysing.contains(&src.id) => "analysing…".into(),
                    None => "unknown".into(),
                });
                ui.end_row();

                ui.label("Override");
                let r = ui.add(
                    egui::TextEdit::singleline(override_text)
                        .desired_width(70.0)
                        .hint_text("BPM"),
                );
                if r.lost_focus() {
                    commit = Some((true, override_text.trim().parse().ok()));
                }
                if ui
                    .add_enabled(clip.bpm_override.is_some(), egui::Button::new("Clear"))
                    .on_hover_text("Use the detected BPM again")
                    .clicked()
                {
                    commit = Some((true, None));
                    reset_text = true;
                }
                ui.end_row();

                ui.label("Target");
                let r = ui.add(
                    egui::TextEdit::singleline(target_text)
                        .desired_width(70.0)
                        .hint_text("e.g. 150"),
                );
                if r.lost_focus() {
                    commit = Some((false, target_text.trim().parse().ok()));
                }
                if ui
                    .add_enabled(clip.target_bpm.is_some(), egui::Button::new("Clear"))
                    .on_hover_text("Play at original speed")
                    .clicked()
                {
                    commit = Some((false, None));
                    reset_text = true;
                }
                ui.end_row();
            });
        if let Some((is_override, bpm)) = commit {
            let r = if is_override {
                self.editor.set_bpm_override(id, bpm)
            } else {
                self.editor.set_target_bpm(id, bpm)
            };
            if r.is_err() || reset_text {
                self.bpm_text = None; // show the clip's actual values again
            }
            self.report(r);
        }
        if clip.target_bpm.is_some() && clip.base_bpm(&src).is_none() {
            ui.label(
                RichText::new("No BPM to scale from yet: set an override.")
                    .color(ui.visuals().warn_fg_color)
                    .small(),
            );
        }
        self.loudness_row(ui, &clip, &src);
        let speed = clip.speed(&src);
        if (speed - 1.0).abs() > 1e-9 {
            ui.label(RichText::new(format!("Speed {:+.2}%", (speed - 1.0) * 100.0)).weak());
        }

        let mut preserve = clip.preserve_key;
        if ui
            .checkbox(&mut preserve, "Preserve key")
            .on_hover_text("Time-stretch instead of turntable-style resampling")
            .changed()
        {
            let r = self.editor.set_preserve_key(id, preserve);
            self.report(r);
        }
        ui.horizontal(|ui| {
            ui.label("Resampling quality");
            for o in Oversampling::ALL {
                if ui
                    .selectable_label(clip.oversampling == o, o.label())
                    .clicked()
                    && clip.oversampling != o
                {
                    let r = self.editor.set_oversampling(id, o);
                    self.report(r);
                }
            }
        });
        let mut crackle = clip.vinyl_crackle;
        level_combo(ui, "vinyl_crackle", "Vinyl crackle", &mut crackle)
            .on_hover_text("Record surface noise, clicks and pops on this clip");
        if crackle != clip.vinyl_crackle {
            let r = self.editor.set_vinyl_crackle(id, crackle);
            self.report(r);
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("✂ Split at cursor").on_hover_text("S").clicked() {
                self.split_selected();
            }
            if ui
                .add_enabled(
                    !self.replacing.values().any(|(old, _)| *old == src.id),
                    egui::Button::new("⇄ Replace…"),
                )
                .on_hover_text(
                    "Play a different file in this clip, keeping its position, trims and settings",
                )
                .clicked()
            {
                let ctx = ui.ctx().clone();
                self.choose_replacement(&ctx, src.id, Some(id));
            }
            if ui
                .button("🗑 Delete")
                .on_hover_text("Delete / Backspace")
                .clicked()
            {
                self.delete_selected();
            }
        });
    }

    /// Loudness (RMS dBFS) the clip plays at; hovering shows the file's own loudness.
    fn loudness_row(&mut self, ui: &mut egui::Ui, clip: &dj_core::Clip, src: &dj_core::Source) {
        let id = clip.id;
        if self
            .loudness_text
            .as_ref()
            .is_none_or(|(c, v, _)| *c != id || *v != clip.loudness_db)
        {
            self.loudness_text = Some((id, clip.loudness_db, fmt_db(clip.loudness_db)));
        }
        let intrinsic = match src.rms_db {
            Some(db) => format!("RMS: {} dB", fmt_db(db)),
            None if self.analysing.contains(&src.id) => "RMS: analysing…".into(),
            None => "RMS: unknown".into(),
        };
        let mut commit: Option<f64> = None;
        let mut reset_text = false;
        ui.horizontal(|ui| {
            ui.label("Loudness");
            let text = &mut self.loudness_text.as_mut().unwrap().2;
            let r = ui
                .add(
                    egui::TextEdit::singleline(text)
                        .desired_width(50.0)
                        .hint_text("dB"),
                )
                .on_hover_text(&intrinsic);
            ui.label("dB RMS");
            if r.lost_focus() {
                match text.trim().replace('−', "-").parse::<f64>() {
                    Ok(v) => commit = Some(v),
                    Err(_) => reset_text = true,
                }
            }
            if ui
                .add_enabled(
                    clip.loudness_db != DEFAULT_LOUDNESS_DB,
                    egui::Button::new("Reset"),
                )
                .on_hover_text(format!("Back to {} dB RMS", fmt_db(DEFAULT_LOUDNESS_DB)))
                .clicked()
            {
                commit = Some(DEFAULT_LOUDNESS_DB);
                reset_text = true;
            }
        });
        if let Some(db) = commit.filter(|&db| db != clip.loudness_db) {
            let r = self.editor.set_loudness(id, db);
            if r.is_err() {
                reset_text = true;
            }
            self.report(r);
        }
        if reset_text {
            self.loudness_text = None; // show the clip's actual value again
        }
    }

    fn info_modal(&mut self, ctx: &egui::Context) {
        let Some(msg) = self.info.clone() else {
            return;
        };
        let resp = egui::Modal::new(egui::Id::unique("info")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading("Done");
            ui.add_space(4.0);
            ui.label(msg);
            ui.add_space(8.0);
            ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter))
        });
        if resp.inner || resp.should_close() {
            self.info = None;
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = format!(
            "{}{} — Mixtape",
            self.project_name(),
            if self.is_dirty() { " •" } else { "" }
        );
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    /// Asks whether a clip move takes the automation under the clips with it.
    fn move_prompt_modal(&mut self, ctx: &egui::Context) {
        let Some(moves) = self.move_prompt.clone() else {
            return;
        };
        let mut choice = None;
        egui::Modal::new(egui::Id::unique("move_automation")).show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.heading("Move automation too?");
            ui.add_space(4.0);
            ui.label("There is automation under the clips. Move it with them?");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Move automation").clicked() || ui.input(|i| i.key_pressed(Key::Enter))
                {
                    choice = Some(1);
                }
                if ui.button("Clips only").clicked() {
                    choice = Some(2);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    choice = Some(0);
                }
            });
        });
        let Some(choice) = choice else {
            return;
        };
        self.move_prompt = None;
        let r = match choice {
            1 => self.editor.move_clips_with_automation(&moves),
            2 => self.editor.move_clips(&moves),
            _ => Ok(()),
        };
        self.report(r);
    }

    fn alert_modal(&mut self, ctx: &egui::Context) {
        let Some(msg) = self.alert.clone() else {
            return;
        };
        let resp = egui::Modal::new(egui::Id::unique("alert")).show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.heading("Can't do that");
            ui.add_space(4.0);
            ui.label(msg);
            ui.add_space(8.0);
            ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter))
        });
        if resp.inner || resp.should_close() {
            self.alert = None;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_analysis();
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.is_dirty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.pending = Some(Pending::Quit);
            } else {
                self.player.stop();
            }
        }
        let modal_open = self.alert.is_some()
            || self.info.is_some()
            || self.pending.is_some()
            || self.move_prompt.is_some()
            || self.export_dialog.is_some()
            || self.export_job.is_some();
        if !modal_open {
            self.shortcuts(&ctx);
        }
        self.update_title(&ctx);
        self.update_plugins(&ctx);
        self.advance_playback(&ctx);

        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(4.0);
            self.toolbar(ui);
            ui.add_space(4.0);
        });
        egui::Panel::right("inspector")
            .default_size(400.0)
            .resizable(true)
            .show(ui, |ui| {
                ui.add_space(6.0);
                self.inspector(ui);
            });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(
                    "Drag files onto a track · drag a clip's top bar to move it · drag its edges to trim · S split · \
                     click a lane to add automation, right-click a point to delete · ⌘/Ctrl+scroll to zoom · Space play/stop · P pause",
                ).weak().small());
            });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            self.timeline(ui);
        });

        self.settings_window(&ctx);
        self.export_window(&ctx);
        self.unsaved_modal(&ctx);
        self.info_modal(&ctx);
        self.move_prompt_modal(&ctx);
        self.alert_modal(&ctx);
    }
}

/// A dB value with one decimal, without a trailing ".0" (e.g. "-16", "-8.4").
pub(crate) fn fmt_db(db: f64) -> String {
    let s = format!("{db:.1}");
    s.strip_suffix(".0").unwrap_or(&s).to_string()
}

/// A BPM with up to 3 decimals, without trailing zeros (e.g. "150", "159.979").
pub(crate) fn fmt_bpm(b: f64) -> String {
    let s = format!("{b:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub(crate) fn fmt_lane_value(range: &LaneRange, v: f64, fx: ColorFx) -> String {
    widgets::fmt_value(range, v, fx)
}

/// A drop-down for a 0 (Off) to [`MAX_EFFECT_LEVEL`] setting, labelled "`name`: level".
fn level_combo(ui: &mut egui::Ui, id: &str, name: &str, level: &mut u8) -> egui::Response {
    let text = |l: u8| {
        if l == 0 {
            "Off".to_string()
        } else {
            l.to_string()
        }
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(format!("{name}: {}", text(*level)))
        .show_ui(ui, |ui| {
            for l in 0..=MAX_EFFECT_LEVEL {
                ui.selectable_value(level, l, text(l));
            }
        })
        .response
}
