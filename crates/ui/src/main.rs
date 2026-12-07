//! egui front end. Reads state and sends commands to the other layers; no business logic.

mod timeline;
mod widgets;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use eframe::egui::{self, Key, RichText};

use dj_core::{
    ClipId, CrossfaderCurve, EditError, Editor, EqMode, LaneRange, LaneRef, Oversampling, SourceId,
    TrackParam,
};
use dj_engine::{LevelSource, METER_HZ, Meter, preview_levels};
use dj_io::{Analysis, IoError, Waveform};

use timeline::{Drag, View};
use widgets::{crossfader, fmt_db, knob, level_meter};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("DJ Mix")
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([1000.0, 640.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "DJ Mix",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))),
    )
}

/// Result of analysing a file on a background thread.
type AnalysisMsg = (SourceId, Result<Analysis, IoError>);

pub struct App {
    editor: Editor,
    waves: HashMap<SourceId, Arc<Waveform>>,
    analysing: HashSet<SourceId>,
    tx: mpsc::Sender<AnalysisMsg>,
    rx: mpsc::Receiver<AnalysisMsg>,

    view: View,
    cursor: f64,
    playing: bool,
    selected: Option<ClipId>,
    /// Which parameter each track's automation lane shows.
    lane_param: [TrackParam; 2],
    drag: Drag,
    alert: Option<String>,

    meter: Meter,
    meter_clock: f64,
    meter_due: f64,

    /// Text being typed into the clip inspector's BPM fields: (clip, override, target).
    bpm_text: Option<(ClipId, String, String)>,
}

/// Lets the engine read waveform summaries for the preview meter.
struct Waves<'a>(&'a HashMap<SourceId, Arc<Waveform>>);

impl LevelSource for Waves<'_> {
    fn levels(&self, source: SourceId, ch: usize, from: f64, to: f64) -> Option<(f32, f32)> {
        self.0
            .get(&source)?
            .summary(ch, from, to)
            .map(|b| (b.peak(), b.rms()))
    }
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        ctx.set_visuals(egui::Visuals::dark());
        let (tx, rx) = mpsc::channel();
        App {
            editor: Editor::new(),
            waves: HashMap::new(),
            analysing: HashSet::new(),
            tx,
            rx,
            view: View::default(),
            cursor: 0.0,
            playing: false,
            selected: None,
            lane_param: [TrackParam::Volume; 2],
            drag: Drag::None,
            alert: None,
            meter: Meter::default(),
            meter_clock: 0.0,
            meter_due: 0.0,
            bpm_text: None,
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
                    self.selected = Some(clip);
                    time += info.duration;
                    self.analysing.insert(id);
                    let (tx, ctx) = (self.tx.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send((id, dj_io::analyse(&path)));
                        ctx.request_repaint();
                    });
                }
                Err(_) => {
                    self.alert = Some(format!(
                        "There isn't room for “{name}” on Track {} at {}: it would overlap another clip.",
                        track + 1,
                        timeline::fmt_time(time)
                    ));
                }
            }
        }
    }

    fn poll_analysis(&mut self) {
        while let Ok((id, result)) = self.rx.try_recv() {
            self.analysing.remove(&id);
            match result {
                Ok(a) => {
                    self.editor.set_detected_bpm(id, a.bpm);
                    self.waves.insert(id, Arc::new(a.waveform));
                }
                Err(e) => {
                    let name = self
                        .editor
                        .source(id)
                        .map(|s| s.name.clone())
                        .unwrap_or_default();
                    self.alert = Some(format!("Couldn't analyse “{name}”: {e}"));
                }
            }
        }
    }

    fn set_playing(&mut self, play: bool) {
        if play && !self.playing {
            self.meter.reset();
        }
        if !play {
            self.meter.stop();
        }
        self.playing = play;
    }

    fn advance_playback(&mut self, ctx: &egui::Context) {
        if !self.playing {
            return;
        }
        let dt = ctx.input(|i| i.stable_dt).min(0.1) as f64;
        self.cursor += dt;
        self.meter_clock += dt;
        if self.meter_clock >= self.meter_due {
            self.meter_due = self.meter_clock + 1.0 / METER_HZ;
            let levels = preview_levels(
                &self.editor,
                &Waves(&self.waves),
                self.cursor - 1.0 / METER_HZ,
                self.cursor,
            );
            self.meter.update(levels, self.meter_clock);
        }
        self.view.follow(self.cursor);
        ctx.request_repaint();
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (undo, redo, play, del, split, home, end, zin, zout) = ctx.input_mut(|i| {
            let cmd = egui::Modifiers::COMMAND;
            (
                i.consume_key(cmd, Key::Z),
                i.consume_key(cmd | egui::Modifiers::SHIFT, Key::Z) || i.consume_key(cmd, Key::Y),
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
            self.set_playing(!self.playing);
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

    fn project_end(&self) -> f64 {
        let p = self.editor.project();
        p.tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| self.editor.clip_end(c))
            .fold(0.0, f64::max)
    }

    fn delete_selected(&mut self) {
        if let Some(id) = self.selected.take() {
            let r = self.editor.delete_clip(id);
            self.report(r);
        }
    }

    /// Split the selected clip at the cursor (or whichever clip is under the cursor).
    fn split_selected(&mut self) {
        let p = self.editor.project();
        let target = self.selected.filter(|id| {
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
            if ui
                .button(big("⏮"))
                .on_hover_text("Skip to start (Home)")
                .clicked()
            {
                self.cursor = 0.0;
                self.view.follow(0.0);
            }
            let play_label = if self.playing { "⏸" } else { "▶" };
            if ui
                .button(big(play_label))
                .on_hover_text("Play / pause (Space). Visual preview only: no audio yet.")
                .clicked()
            {
                self.set_playing(!self.playing);
            }
            if ui.button(big("⏹")).on_hover_text("Stop").clicked() {
                self.set_playing(false);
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
            let (old_mode, old_curve) = (p.eq_mode, p.crossfader_curve);
            let (mut mode, mut curve) = (old_mode, old_curve);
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
            if mode != old_mode {
                self.editor.set_eq_mode(mode);
            }
            if curve != old_curve {
                self.editor.set_crossfader_curve(curve);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled(false, egui::Button::new("Export…"))
                    .on_disabled_hover_text("Not built yet");
                ui.add_enabled(false, egui::Button::new("Save"))
                    .on_disabled_hover_text("Not built yet");
                ui.separator();
                level_meter(ui, &self.meter, 340.0);
            });
        });
    }

    // ---------------------------------------------------------------- inspector

    fn inspector(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Mixer");
            ui.label(
                RichText::new(format!(
                    "Values at cursor {}",
                    timeline::fmt_time(self.cursor)
                ))
                .weak(),
            );
            ui.label(
                RichText::new("Turning a knob writes an automation point at the cursor.")
                    .weak()
                    .small(),
            );
            ui.add_space(6.0);

            let bands = self.editor.project().eq_mode.bands();
            ui.horizontal(|ui| {
                for t in 0..2 {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(format!("Track {}", t + 1)).strong());
                        for &b in bands.iter().rev() {
                            self.lane_knob(ui, LaneRef::Track(t, TrackParam::Eq(b)), b.label());
                        }
                        self.lane_knob(ui, LaneRef::Track(t, TrackParam::Volume), "Volume");
                    });
                    if t == 0 {
                        ui.separator();
                    }
                }
                ui.separator();
                ui.vertical(|ui| {
                    ui.label(RichText::new("Master").strong());
                    self.lane_knob(ui, LaneRef::MasterVolume, "Volume");
                });
            });

            ui.add_space(6.0);
            ui.label("Crossfader");
            let lane = LaneRef::Crossfader;
            let l = self.editor.project().lane(lane);
            let (resp, new) = crossfader(ui, &l.range, l.value_at(self.cursor));
            self.lane_widget_edit(&resp, lane, new);

            ui.separator();
            self.clip_inspector(ui);
        });
    }

    fn lane_knob(&mut self, ui: &mut egui::Ui, lane: LaneRef, label: &str) {
        let l = self.editor.project().lane(lane);
        let range = l.range;
        let (resp, new) = knob(ui, label, &range, l.value_at(self.cursor));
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
        ui.heading("Clip");
        let Some(id) = self.selected else {
            ui.label(
                RichText::new(
                    "Drag music files onto Track 1 or Track 2, then click a clip to select it.",
                )
                .weak(),
            );
            return;
        };
        let Some(clip) = self.editor.project().clip(id).cloned() else {
            self.selected = None;
            return;
        };
        let src = self.editor.clip_source(&clip).clone();

        ui.label(RichText::new(&src.name).strong());
        ui.label(RichText::new(src.path.display().to_string()).weak().small());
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
            let fmt = |b: Option<f64>| b.map(|b| format!("{b:.1}")).unwrap_or_default();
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
                    Some(b) => format!("{b:.1} BPM"),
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

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("✂ Split at cursor").on_hover_text("S").clicked() {
                self.split_selected();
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
        if self.alert.is_none() {
            self.shortcuts(&ctx);
        }
        self.advance_playback(&ctx);

        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(4.0);
            self.toolbar(ui);
            ui.add_space(4.0);
        });
        egui::Panel::right("inspector")
            .default_size(330.0)
            .resizable(true)
            .show(ui, |ui| {
                ui.add_space(6.0);
                self.inspector(ui);
            });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(
                    "Drag files onto a track · drag a clip's top bar to move it · drag its edges to trim · S split · \
                     click a lane to add automation, right-click a point to delete · ⌘/Ctrl+scroll to zoom",
                ).weak().small());
            });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            self.timeline(ui);
        });

        self.alert_modal(&ctx);
    }
}

pub(crate) fn fmt_lane_value(range: &LaneRange, v: f64) -> String {
    if *range == LaneRange::CROSSFADER {
        format!("{v:+.2}")
    } else {
        fmt_db(range, v)
    }
}
