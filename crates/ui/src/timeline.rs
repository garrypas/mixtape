//! The timeline: ruler, two tracks of clips with waveforms, and automation lanes.

use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};

use dj_core::editor::MIN_CLIP_LEN;
use dj_core::{Clip, ClipId, EqBand, LaneRange, LaneRef, Project, Source, TrackParam};

use crate::{App, fmt_lane_value};

const HEADER_W: f32 = 150.0;
const RULER_H: f32 = 26.0;
/// Clip rows grow into spare height between these sizes.
const CLIP_H_MIN: f32 = 90.0;
const CLIP_H_MAX: f32 = 170.0;
/// Default (and smallest) height of each track automation lane.
const TRACK_LANE_H: f32 = 38.0;
/// Default (and smallest) height of the crossfader and master lanes.
const GLOBAL_LANE_H: f32 = 48.0;
/// Default (and smallest) height of the Color FX lane: room for its 4 steps.
const COLOR_FX_LANE_H: f32 = 72.0;
/// Height of the Color FX row when it's folded away.
const FOLDED_H: f32 = 22.0;
/// Tallest a lane can be resized to.
const LANE_H_MAX: f32 = 400.0;
/// How close to the bottom edge of a lane's header a drag resizes the lane.
const RESIZE_GRAB: f32 = 4.0;
const TRACK_GAP: f32 = 6.0;
const HANDLE_H: f32 = 18.0;
const EDGE_GRAB: f32 = 7.0;
const POINT_GRAB: f32 = 7.0;
/// How close to an automation line a click must be to add a point there.
const LINE_GRAB: f32 = 5.0;

/// A time range selected in one automation lane, like Logic Pro's automation selection.
/// The points inside it are what Delete removes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneSel {
    pub lane: LaneRef,
    pub t0: f64,
    pub t1: f64,
}

const TRACK_COLOURS: [Color32; 2] = [
    Color32::from_rgb(70, 130, 220),
    Color32::from_rgb(225, 135, 55),
];
/// Automation colour per parameter, the same on both tracks.
fn param_colour(p: TrackParam) -> Color32 {
    match p {
        TrackParam::Volume => Color32::from_rgb(235, 235, 235),
        TrackParam::Eq(EqBand::Low) => Color32::from_rgb(70, 140, 255),
        TrackParam::Eq(EqBand::LowMid) => Color32::from_rgb(170, 100, 240),
        TrackParam::Eq(EqBand::Mid) => Color32::from_rgb(80, 210, 110),
        TrackParam::Eq(EqBand::High) => Color32::from_rgb(245, 215, 60),
        TrackParam::Filter => Color32::from_rgb(190, 195, 205),
    }
}

const COLOR_FX_COLOUR: Color32 = Color32::from_rgb(120, 210, 220);

/// Automation line colour of a lane.
fn lane_colour(lane: LaneRef) -> Color32 {
    match lane {
        LaneRef::Track(_, p) => param_colour(p),
        LaneRef::Crossfader => Color32::from_rgb(235, 110, 170),
        LaneRef::MasterVolume => param_colour(TrackParam::Volume),
        LaneRef::ColorFx => COLOR_FX_COLOUR,
    }
}

/// Lanes drawn upside down: crossfader side 1 and the first Color FX option at the top.
fn top_is_min(range: &LaneRange) -> bool {
    *range == LaneRange::CROSSFADER || *range == LaneRange::COLOR_FX
}

const CURSOR_COLOUR: Color32 = Color32::from_rgb(255, 230, 90);

// ------------------------------------------------------------------ view

/// Horizontal scroll position and zoom.
pub struct View {
    /// Timeline time at the left edge (seconds).
    pub start: f64,
    /// Vertical scroll of the rows below the ruler (pixels), when they don't all fit.
    pub y: f32,
    pub px_per_sec: f64,
    /// Width of the timeline area, updated every frame.
    pub width: f32,
}

impl Default for View {
    fn default() -> Self {
        View {
            start: 0.0,
            y: 0.0,
            px_per_sec: 8.0,
            width: 1000.0,
        }
    }
}

impl View {
    pub fn x(&self, left: f32, t: f64) -> f32 {
        left + ((t - self.start) * self.px_per_sec) as f32
    }

    pub fn t(&self, left: f32, x: f32) -> f64 {
        self.start + (x - left) as f64 / self.px_per_sec
    }

    fn visible(&self) -> f64 {
        self.width as f64 / self.px_per_sec
    }

    /// Zoom by `factor`, keeping time `anchor` at the same screen position.
    pub fn zoom_by(&mut self, factor: f64, anchor: f64) {
        let new = (self.px_per_sec * factor).clamp(0.2, 20_000.0);
        self.start = (anchor - (anchor - self.start) * self.px_per_sec / new).max(0.0);
        self.px_per_sec = new;
    }

    pub fn fit(&mut self, duration: f64) {
        self.start = 0.0;
        self.px_per_sec = (self.width as f64 / duration * 0.97).clamp(0.2, 20_000.0);
    }

    /// Scroll so `t` is visible.
    pub fn follow(&mut self, t: f64) {
        let vis = self.visible();
        if t < self.start || t > self.start + vis {
            self.start = (t - vis * 0.1).max(0.0);
        }
    }
}

pub fn fmt_time(t: f64) -> String {
    let t = t.max(0.0);
    let m = (t / 60.0).floor();
    format!("{}:{:04.1}", m as u64, t - m * 60.0)
}

pub fn fmt_time_long(t: f64) -> String {
    let t = t.max(0.0);
    let h = (t / 3600.0).floor();
    let m = ((t - h * 3600.0) / 60.0).floor();
    format!(
        "{:02}:{:02}:{:06.3}",
        h as u64,
        m as u64,
        t - h * 3600.0 - m * 60.0
    )
}

// ------------------------------------------------------------------ layout & hit testing

/// Files being dragged in from outside the app.
struct FileHover {
    /// (track, time) under the pointer, if it's over a track.
    target: Option<(usize, f64)>,
    /// Each hovered file's length, once known.
    lengths: Vec<Option<f64>>,
}

/// An in-progress drag on the timeline.
pub enum Drag {
    None,
    Cursor,
    /// Moving the selected clips together, by the handle of clip `id`.
    Move {
        id: ClipId,
        /// Where in clip `id` it was grabbed, in seconds from its start.
        grab: f64,
        /// Every clip being moved: (id, original track, original start).
        group: Vec<(ClipId, usize, f64)>,
        /// Time and track offsets applied to the whole group.
        dt: f64,
        dtrack: isize,
        ok: bool,
    },
    /// Dragging out a rectangle over the clip rows to select clips. `base` is the selection
    /// it adds to (Shift held), otherwise empty.
    Marquee {
        anchor: Pos2,
        current: Pos2,
        base: Vec<ClipId>,
    },
    Trim {
        id: ClipId,
        left: bool,
        source_start: f64,
        source_end: f64,
        ok: bool,
    },
    Point {
        lane: LaneRef,
        index: usize,
    },
    /// Dragging out a selection in an automation lane.
    Select {
        lane: LaneRef,
        anchor: f64,
    },
}

/// Default (and smallest) height of `lane`.
fn default_lane_h(lane: LaneRef) -> f32 {
    match lane {
        LaneRef::Track(..) => TRACK_LANE_H,
        LaneRef::ColorFx => COLOR_FX_LANE_H,
        _ => GLOBAL_LANE_H,
    }
}

/// Height of `lane`: the one saved in the project, or its default.
fn lane_h(p: &Project, lane: LaneRef) -> f32 {
    p.lane_heights.get(lane).map_or(default_lane_h(lane), |h| {
        h.clamp(default_lane_h(lane), LANE_H_MAX)
    })
}

/// One track's rows: the clip row, then its automation lanes.
struct TrackRows {
    clip: Rect,
    clip_header: Rect,
    /// (parameter, lane rect, header rect).
    lanes: Vec<(TrackParam, Rect, Rect)>,
}

impl TrackRows {
    fn rect(&self) -> Rect {
        let bottom = self
            .lanes
            .last()
            .map_or(self.clip.bottom(), |l| l.1.bottom());
        Rect::from_min_max(self.clip.min, Pos2::new(self.clip.right(), bottom))
    }
}

struct Layout {
    /// The whole timeline, headers included.
    full: Rect,
    /// The timeline area right of the headers: ruler and rows.
    area: Rect,
    ruler: Rect,
    /// The visible part of the rows below the ruler (right of the headers); they scroll
    /// vertically inside it.
    body: Rect,
    /// The same, for the header column.
    header_body: Rect,
    tracks: [TrackRows; 2],
    crossfader: (Rect, Rect),
    master: (Rect, Rect),
    /// The Color FX row: (lane, header). Like the master row, just a header strip when folded.
    color_fx: (Rect, Rect),
    master_open: bool,
    color_fx_open: bool,
    /// Vertical scroll in use, and the most it can be.
    scroll: f32,
    max_scroll: f32,
}

impl Layout {
    fn new(full: Rect, project: &Project, scroll: f32) -> Layout {
        let master_open = project.lane_open(LaneRef::MasterVolume);
        let color_fx_open = project.lane_open(LaneRef::ColorFx);
        // Height of a folding row: its lane's when open, a header strip when folded.
        let fold_h = |lane: LaneRef, open: bool| {
            if open {
                lane_h(project, lane)
            } else {
                FOLDED_H
            }
        };
        let area_left = full.left() + HEADER_W;
        let bands = project.eq_mode.bands();
        let params: Vec<TrackParam> = std::iter::once(TrackParam::Volume)
            .chain(bands.iter().map(|&b| TrackParam::Eq(b)))
            .chain(std::iter::once(TrackParam::Filter))
            .collect();
        let view_top = full.top() + RULER_H;
        let view_h = full.bottom() - view_top;
        let master_h = fold_h(LaneRef::MasterVolume, master_open);
        let fx_h = fold_h(LaneRef::ColorFx, color_fx_open);
        let lanes_h: f32 = (0..2)
            .flat_map(|t| params.iter().map(move |&p| LaneRef::Track(t, p)))
            .chain([LaneRef::Crossfader])
            .map(|l| lane_h(project, l))
            .sum::<f32>()
            + master_h
            + fx_h;
        let fixed = 8.0 + 2.0 * TRACK_GAP;
        let clip_h = ((view_h - fixed - lanes_h) / 2.0).clamp(CLIP_H_MIN, CLIP_H_MAX);
        let content_h = 2.0 * clip_h + lanes_h + fixed;
        let max_scroll = (content_h - view_h).max(0.0);
        let scroll = scroll.clamp(0.0, max_scroll);

        let row = |y: f32, h: f32| {
            (
                Rect::from_min_max(Pos2::new(area_left, y), Pos2::new(full.right(), y + h)),
                Rect::from_min_max(Pos2::new(full.left(), y), Pos2::new(area_left - 4.0, y + h)),
            )
        };
        let mut y = view_top - scroll;
        let tracks = std::array::from_fn(|t| {
            let (clip, clip_header) = row(y, clip_h);
            y += clip_h;
            let lanes = params
                .iter()
                .map(|&p| {
                    let h = lane_h(project, LaneRef::Track(t, p));
                    let (lane, header) = row(y, h);
                    y += h;
                    (p, lane, header)
                })
                .collect();
            y += TRACK_GAP;
            TrackRows {
                clip,
                clip_header,
                lanes,
            }
        });
        let crossfader = row(y, lane_h(project, LaneRef::Crossfader));
        y = crossfader.0.bottom() + 4.0;
        let master = row(y, master_h);
        let color_fx = row(master.0.bottom() + 4.0, fx_h);
        let bottom = color_fx.0.bottom().min(full.bottom());
        Layout {
            full,
            area: Rect::from_min_max(
                Pos2::new(area_left, full.top()),
                Pos2::new(full.right(), bottom),
            ),
            ruler: Rect::from_min_max(
                Pos2::new(area_left, full.top()),
                Pos2::new(full.right(), view_top),
            ),
            body: Rect::from_min_max(
                Pos2::new(area_left, view_top),
                Pos2::new(full.right(), bottom),
            ),
            header_body: Rect::from_min_max(
                Pos2::new(full.left(), view_top),
                Pos2::new(area_left, bottom),
            ),
            tracks,
            crossfader,
            master,
            color_fx,
            master_open,
            color_fx_open,
            scroll,
            max_scroll,
        }
    }

    /// The track whose clip or lane rows contain `y`.
    fn track_at(&self, y: f32) -> Option<usize> {
        (0..2).find(|&t| {
            let r = self.tracks[t].rect();
            y >= r.top() && y <= r.bottom()
        })
    }

    /// Every automation lane: (lane, lane rect, header rect).
    fn lanes_with_headers(&self) -> Vec<(LaneRef, Rect, Rect)> {
        let mut out: Vec<(LaneRef, Rect, Rect)> = (0..2)
            .flat_map(|t| {
                self.tracks[t]
                    .lanes
                    .iter()
                    .map(move |(p, r, h)| (LaneRef::Track(t, *p), *r, *h))
            })
            .collect();
        out.push((LaneRef::Crossfader, self.crossfader.0, self.crossfader.1));
        if self.master_open {
            out.push((LaneRef::MasterVolume, self.master.0, self.master.1));
        }
        if self.color_fx_open {
            out.push((LaneRef::ColorFx, self.color_fx.0, self.color_fx.1));
        }
        out
    }

    /// Every automation lane.
    fn lanes(&self) -> Vec<(LaneRef, Rect)> {
        self.lanes_with_headers()
            .into_iter()
            .map(|(l, r, _)| (l, r))
            .collect()
    }
}

enum Hit {
    Ruler,
    ClipEdge {
        id: ClipId,
        left: bool,
    },
    ClipHandle {
        id: ClipId,
    },
    ClipBody {
        id: ClipId,
    },
    Point {
        lane: LaneRef,
        index: usize,
    },
    /// On (or very near) a lane's value line: a click adds a point.
    LaneLine {
        lane: LaneRef,
        rect: Rect,
    },
    /// Elsewhere in a lane: a drag selects a time range.
    Lane {
        lane: LaneRef,
        rect: Rect,
    },
    Empty,
}

/// Inner padding of lanes so points at the extremes stay visible.
const LANE_PAD: f32 = 6.0;

fn value_to_y(range: &LaneRange, v: f64, rect: Rect) -> f32 {
    // Values outside the range (EQ points beyond the current EQ settings) sit on its edge.
    let mut f = ((range.clamp(v) - range.min) / (range.max - range.min)) as f32;
    if top_is_min(range) {
        f = 1.0 - f; // Track 1 (−1) / the first option at the top.
    }
    rect.bottom() - LANE_PAD - f * (rect.height() - 2.0 * LANE_PAD)
}

fn y_to_value(range: &LaneRange, y: f32, rect: Rect) -> f64 {
    let mut f =
        ((rect.bottom() - LANE_PAD - y) / (rect.height() - 2.0 * LANE_PAD)).clamp(0.0, 1.0) as f64;
    if top_is_min(range) {
        f = 1.0 - f;
    }
    range.min + f * (range.max - range.min)
}

/// Snap tolerance equivalent to a few pixels in this lane.
fn snap_tol(range: &LaneRange, rect: Rect) -> f64 {
    3.0 / (rect.height() - 2.0 * LANE_PAD) as f64 * (range.max - range.min)
}

impl App {
    fn hit(&self, l: &Layout, pos: Pos2) -> Hit {
        if l.ruler.contains(pos) {
            return Hit::Ruler;
        }
        if !l.body.contains(pos) {
            return Hit::Empty;
        }
        let left = l.area.left();
        for t in 0..2 {
            let row = l.tracks[t].clip;
            if !row.contains(pos) {
                continue;
            }
            for c in &self.editor.project().tracks[t].clips {
                let x0 = self.view.x(left, c.timeline_start);
                let x1 = self.view.x(left, self.editor.clip_end(c));
                if pos.x < x0 - EDGE_GRAB || pos.x > x1 + EDGE_GRAB {
                    continue;
                }
                // Either side of a clip, at any height, trims it.
                if (pos.x - x0).abs() <= EDGE_GRAB {
                    return Hit::ClipEdge {
                        id: c.id,
                        left: true,
                    };
                }
                if (pos.x - x1).abs() <= EDGE_GRAB {
                    return Hit::ClipEdge {
                        id: c.id,
                        left: false,
                    };
                }
                if pos.x >= x0 && pos.x <= x1 {
                    return if pos.y < row.top() + 4.0 + HANDLE_H {
                        Hit::ClipHandle { id: c.id }
                    } else {
                        Hit::ClipBody { id: c.id }
                    };
                }
            }
            return Hit::Empty;
        }
        for (lane, rect) in l.lanes() {
            if !rect.contains(pos) {
                continue;
            }
            let ln = self.editor.project().lane(lane);
            let range = self.lane_range(lane);
            for (i, p) in ln.points.iter().enumerate() {
                let pp = Pos2::new(self.view.x(left, p.time), value_to_y(&range, p.value, rect));
                if pp.distance(pos) <= POINT_GRAB {
                    return Hit::Point { lane, index: i };
                }
            }
            let t = self.view.t(left, pos.x);
            let line_y = value_to_y(&range, ln.value_at(t), rect);
            if (line_y - pos.y).abs() <= LINE_GRAB {
                return Hit::LaneLine { lane, rect };
            }
            return Hit::Lane { lane, rect };
        }
        Hit::Empty
    }

    fn lane_rect(&self, l: &Layout, lane: LaneRef) -> Rect {
        l.lanes()
            .into_iter()
            .find(|(r, _)| *r == lane)
            .map(|(_, rect)| rect)
            .unwrap_or(l.crossfader.0)
    }

    // ------------------------------------------------------------------ main entry

    pub fn timeline(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        let l = Layout::new(full, self.editor.project(), self.view.y);
        self.view.y = l.scroll;
        ui.allocate_rect(
            Rect::from_min_max(full.min, Pos2::new(full.right(), l.area.bottom())),
            Sense::hover(),
        );
        self.view.width = l.area.width();

        self.headers(ui, &l);
        let resp = ui.interact(
            l.area,
            ui.scope_id().with("timeline"),
            Sense::click_and_drag(),
        );
        self.scroll_and_zoom(ui, &l, &resp);
        self.pointer(ui, &l, &resp);
        let file_hover = self.file_drop(ui, &l);
        self.paint(ui, &l);
        if let Some(h) = &file_hover {
            self.paint_file_drop(ui, &l, h);
        }
        self.missing_buttons(ui, &l);
    }

    /// Refresh / replace buttons on clips whose source file is missing.
    fn missing_buttons(&mut self, ui: &mut Ui, l: &Layout) {
        if self.missing.is_empty() {
            return;
        }
        let left = l.area.left();
        let mut spots = Vec::new();
        for (rows, track) in l.tracks.iter().zip(&self.editor.project().tracks) {
            let row = rows.clip;
            for c in &track.clips {
                if !self.missing.contains(&c.source) {
                    continue;
                }
                let x0 = self.view.x(left, c.timeline_start).max(left);
                let x1 = self
                    .view
                    .x(left, self.editor.clip_end(c))
                    .min(l.area.right());
                let r = Rect::from_x_y_ranges(
                    x0 + 6.0..=x1 - 6.0,
                    row.bottom() - 34.0..=row.bottom() - 10.0,
                );
                if r.width() > 90.0 {
                    spots.push((r, c.source, c.id));
                }
            }
        }
        for (r, source, id) in spots {
            ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(l.body));
                ui.horizontal(|ui| self.missing_controls(ui, source, Some(id), true));
            });
        }
    }

    fn headers(&mut self, ui: &mut Ui, l: &Layout) {
        // Headers scroll with their rows, below the ruler.
        let painter = ui.painter_at(l.header_body);
        for t in 0..2 {
            let rows = &l.tracks[t];
            let clip_h = rows.clip_header;
            painter.rect_filled(clip_h, 4.0, Color32::from_gray(38));
            painter.rect_filled(
                Rect::from_min_size(clip_h.min, Vec2::new(4.0, clip_h.height())),
                2.0,
                TRACK_COLOURS[t],
            );
            ui.scope_builder(UiBuilder::new().max_rect(clip_h.shrink(10.0)), |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(l.header_body));
                ui.label(
                    egui::RichText::new(format!("Channel {}", t + 1))
                        .strong()
                        .size(15.0),
                );
                ui.label(
                    egui::RichText::new(if t == 0 {
                        "Crossfader side 1"
                    } else {
                        "Crossfader side 2"
                    })
                    .weak()
                    .small(),
                );
            });
            for (param, _, header) in &rows.lanes {
                painter.rect_filled(*header, 2.0, Color32::from_gray(32));
                painter.rect_filled(
                    Rect::from_min_size(header.min, Vec2::new(4.0, header.height())),
                    0.0,
                    TRACK_COLOURS[t].gamma_multiply(0.5),
                );
                painter.text(
                    header.left_center() + Vec2::new(12.0, 0.0),
                    Align2::LEFT_CENTER,
                    param.label(),
                    FontId::proportional(12.5),
                    param_colour(*param),
                );
            }
        }
        let rect = l.crossfader.1;
        painter.rect_filled(rect, 4.0, Color32::from_gray(32));
        painter.text(
            rect.left_center() + Vec2::new(10.0, 0.0),
            Align2::LEFT_CENTER,
            "Crossfader",
            FontId::proportional(13.0),
            ui.visuals().text_color(),
        );
        self.fold_header(
            ui,
            l,
            &painter,
            LaneRef::MasterVolume,
            "Master volume",
            l.master.1,
            l.master_open,
        );
        self.fold_header(
            ui,
            l,
            &painter,
            LaneRef::ColorFx,
            "Color FX",
            l.color_fx.1,
            l.color_fx_open,
        );
        self.lane_resize_handles(ui, l);
    }

    /// The header of a folding row (master volume, Color FX): an accordion that shows or
    /// hides its automation lane. Whether it's open is saved with the project.
    #[allow(clippy::too_many_arguments)]
    fn fold_header(
        &mut self,
        ui: &mut Ui,
        l: &Layout,
        painter: &egui::Painter,
        lane: LaneRef,
        name: &str,
        header: Rect,
        open: bool,
    ) {
        painter.rect_filled(header, 4.0, Color32::from_gray(32));
        // The top strip toggles (below it, the lane's bottom edge resizes it).
        let toggle = Rect::from_min_size(header.min, Vec2::new(header.width(), FOLDED_H))
            .intersect(l.header_body);
        let resp = toggle.is_positive().then(|| {
            ui.interact(toggle, ui.scope_id().with(("fold", lane)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(if open {
                    format!("Hide the {name} automation lane")
                } else {
                    format!("Show the {name} automation lane")
                })
        });
        let text_colour = if resp.as_ref().is_some_and(|r| r.hovered()) {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().text_color()
        };
        let arrow = if open { "⏷" } else { "⏵" };
        painter.text(
            Pos2::new(header.left() + 10.0, header.top() + FOLDED_H / 2.0),
            Align2::LEFT_CENTER,
            format!("{arrow} {name}"),
            FontId::proportional(13.0),
            text_colour,
        );
        if !open {
            // Folded: the value at the cursor, so it's clear what's in use.
            let p = self.editor.project();
            let range = self.lane_range(lane);
            let v = range.clamp(p.lane(lane).value_at(self.cursor));
            painter.text(
                Pos2::new(header.right() - 8.0, header.top() + FOLDED_H / 2.0),
                Align2::RIGHT_CENTER,
                fmt_lane_value(&range, v, p.color_fx_at(self.cursor)),
                FontId::proportional(11.0),
                lane_colour(lane),
            );
        }
        if resp.is_some_and(|r| r.clicked()) {
            self.editor.set_lane_open(lane, !open);
            if self.lane_sel.is_some_and(|s| s.lane == lane) {
                self.lane_sel = None;
            }
        }
    }

    /// Drag the bottom edge of a lane's header to change the lane's height (no smaller than
    /// its default); double-click it to return to the default.
    fn lane_resize_handles(&mut self, ui: &mut Ui, l: &Layout) {
        for (lane, rect, header) in l.lanes_with_headers() {
            let edge = Rect::from_x_y_ranges(
                header.x_range(),
                header.bottom() - RESIZE_GRAB..=header.bottom() + RESIZE_GRAB,
            )
            .intersect(l.header_body);
            if !edge.is_positive() {
                continue;
            }
            let resp = ui
                .interact(
                    edge,
                    ui.scope_id().with(("lane_resize", lane)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(egui::CursorIcon::ResizeVertical);
            // Resize relative to the height when the drag started, so a click (or the
            // clicks of a double-click) never changes it.
            let start_id = resp.id.with("start_h");
            if resp.drag_started() {
                ui.data_mut(|d| d.insert_temp(start_id, rect.height()));
            }
            if resp.dragged()
                && let Some(start) = ui.data(|d| d.get_temp::<f32>(start_id))
                && let Some(dy) = resp.total_drag_delta().map(|d| d.y)
            {
                let h = (start + dy).clamp(default_lane_h(lane), LANE_H_MAX);
                self.editor.set_lane_height(lane, h);
            }
            let double_clicked = resp.double_clicked()
                || (resp.hovered()
                    && ui.input(|i| {
                        i.pointer
                            .button_double_clicked(egui::PointerButton::Primary)
                    }));
            if double_clicked {
                ui.data_mut(|d| d.remove::<f32>(start_id));
                self.editor.set_lane_height(lane, default_lane_h(lane));
            }
            if resp.hovered() || resp.dragged() {
                ui.painter_at(l.header_body).line_segment(
                    [header.left_bottom(), header.right_bottom()],
                    Stroke::new(2.0, Color32::from_gray(140)),
                );
            }
        }
    }

    fn scroll_and_zoom(&mut self, ui: &Ui, l: &Layout, resp: &egui::Response) {
        if !ui.rect_contains_pointer(l.full) {
            return;
        }
        let (zoom, scroll, pos) = ui.input(|i| {
            (
                i.zoom_delta(),
                i.smooth_scroll_delta(),
                i.pointer.hover_pos(),
            )
        });
        if zoom != 1.0 {
            if resp.hovered() {
                let anchor = pos.map_or(self.cursor, |p| self.view.t(l.area.left(), p.x));
                self.view.zoom_by(zoom as f64, anchor);
            }
        } else if l.max_scroll > 0.0 && scroll.y.abs() > scroll.x.abs() {
            // The rows don't all fit: vertical scrolling scrolls them, horizontal scrolling
            // (or Shift + wheel) scrolls the timeline.
            self.view.y = (self.view.y - scroll.y).clamp(0.0, l.max_scroll);
        } else if resp.hovered() {
            let dx = if scroll.x.abs() > scroll.y.abs() {
                scroll.x
            } else {
                scroll.y
            };
            if dx != 0.0 {
                self.view.start = (self.view.start - dx as f64 / self.view.px_per_sec).max(0.0);
            }
        }
    }

    // ------------------------------------------------------------------ pointer interaction

    fn pointer(&mut self, ui: &Ui, l: &Layout, resp: &egui::Response) {
        let left = l.area.left();
        let pos = resp.interact_pointer_pos();

        let shift = ui.input(|i| i.modifiers.shift);

        if resp.drag_started() {
            let origin = ui
                .input(|i| i.pointer.press_origin())
                .or(pos)
                .unwrap_or_default();
            let t = self.view.t(left, origin.x);
            let in_clip_row = l.tracks.iter().any(|r| r.clip.contains(origin));
            self.drag = match self.hit(l, origin) {
                Hit::ClipHandle { id } => {
                    if !self.selected.contains(&id) {
                        if !shift {
                            self.selected.clear();
                        }
                        self.selected.push(id);
                    }
                    self.lane_sel = None;
                    let p = self.editor.project();
                    let group = self
                        .selected
                        .iter()
                        .filter_map(|&s| {
                            let (track, _) = p.find_clip(s)?;
                            Some((s, track, p.clip(s)?.timeline_start))
                        })
                        .collect();
                    let c = p.clip(id).unwrap();
                    Drag::Move {
                        id,
                        grab: t - c.timeline_start,
                        group,
                        dt: 0.0,
                        dtrack: 0,
                        ok: true,
                    }
                }
                Hit::ClipEdge { id, left } => {
                    self.selected = vec![id];
                    let c = self.editor.project().clip(id).unwrap();
                    Drag::Trim {
                        id,
                        left,
                        source_start: c.source_start,
                        source_end: c.source_end,
                        ok: true,
                    }
                }
                Hit::Point { lane, index } => {
                    self.select_point(lane, index);
                    self.editor.begin_gesture();
                    Drag::Point { lane, index }
                }
                Hit::LaneLine { lane, rect } => {
                    self.editor.begin_gesture();
                    let range = self.lane_range(lane);
                    let v = range.snap(y_to_value(&range, origin.y, rect), snap_tol(&range, rect));
                    let index = self.editor.set_lane_point(lane, t, v);
                    self.select_point(lane, index);
                    Drag::Point { lane, index }
                }
                Hit::Lane { lane, .. } => {
                    let t = t.max(0.0);
                    self.selected.clear();
                    self.lane_sel = Some(LaneSel { lane, t0: t, t1: t });
                    Drag::Select { lane, anchor: t }
                }
                Hit::ClipBody { .. } | Hit::Empty if in_clip_row => {
                    self.lane_sel = None;
                    let base = if shift {
                        self.selected.clone()
                    } else {
                        Vec::new()
                    };
                    self.selected = base.clone();
                    Drag::Marquee {
                        anchor: origin,
                        current: origin,
                        base,
                    }
                }
                Hit::Ruler | Hit::ClipBody { .. } | Hit::Empty => {
                    self.cursor = t.max(0.0);
                    Drag::Cursor
                }
            };
        }

        if resp.dragged()
            && let Some(p) = pos
        {
            self.drag_update(l, p);
        }

        if resp.drag_stopped() {
            self.drag_commit();
        }

        if resp.clicked()
            && let Some(p) = pos
        {
            let t = self.view.t(left, p.x).max(0.0);
            match self.hit(l, p) {
                Hit::ClipHandle { id } | Hit::ClipBody { id } | Hit::ClipEdge { id, .. } => {
                    self.lane_sel = None;
                    if shift {
                        // Shift-click adds a clip to the selection, or takes it out.
                        if let Some(i) = self.selected.iter().position(|s| *s == id) {
                            self.selected.remove(i);
                        } else {
                            self.selected.push(id);
                        }
                    } else {
                        self.selected = vec![id];
                        self.cursor = t;
                    }
                }
                Hit::LaneLine { lane, rect } => {
                    let range = self.lane_range(lane);
                    let v = range.snap(y_to_value(&range, p.y, rect), snap_tol(&range, rect));
                    let index = self.editor.set_lane_point(lane, t, v);
                    self.select_point(lane, index);
                }
                Hit::Lane { .. } => {
                    self.lane_sel = None;
                    self.cursor = t;
                }
                Hit::Point { lane, index } => self.select_point(lane, index),
                Hit::Ruler => self.cursor = t,
                Hit::Empty => {
                    self.cursor = t;
                    if !shift {
                        self.selected.clear();
                    }
                    self.lane_sel = None;
                }
            }
        }

        // Double-click on a point removes it; anywhere else in a lane adds a point there.
        if resp.double_clicked()
            && let Some(p) = pos
        {
            match self.hit(l, p) {
                Hit::Point { lane, index } => {
                    self.editor.remove_lane_point(lane, index);
                    self.lane_sel = None;
                }
                Hit::Lane { lane, rect } => {
                    let t = self.view.t(left, p.x).max(0.0);
                    let range = self.lane_range(lane);
                    let v = range.snap(y_to_value(&range, p.y, rect), snap_tol(&range, rect));
                    let index = self.editor.set_lane_point(lane, t, v);
                    self.select_point(lane, index);
                }
                _ => {}
            }
        }

        if resp.secondary_clicked()
            && let Some(p) = pos
            && let Hit::Point { lane, index } = self.hit(l, p)
        {
            self.editor.remove_lane_point(lane, index);
        }

        // Cursor icon feedback.
        if let Some(h) = resp.hover_pos() {
            let icon = match &self.drag {
                Drag::Move { .. } => Some(egui::CursorIcon::Grabbing),
                Drag::Trim { .. } => Some(egui::CursorIcon::ResizeHorizontal),
                Drag::Select { .. } => Some(egui::CursorIcon::Text),
                Drag::Marquee { .. } => Some(egui::CursorIcon::Default),
                Drag::None => match self.hit(l, h) {
                    Hit::ClipEdge { .. } => Some(egui::CursorIcon::ResizeHorizontal),
                    Hit::ClipHandle { .. } => Some(egui::CursorIcon::Grab),
                    Hit::Point { .. } => Some(egui::CursorIcon::PointingHand),
                    Hit::LaneLine { .. } => Some(egui::CursorIcon::Crosshair),
                    Hit::Lane { .. } => Some(egui::CursorIcon::Text),
                    // Dragging in a clip row selects clips.
                    Hit::ClipBody { .. } => Some(egui::CursorIcon::Default),
                    Hit::Empty if l.tracks.iter().any(|r| r.clip.contains(h)) => {
                        Some(egui::CursorIcon::Default)
                    }
                    _ => Some(egui::CursorIcon::Text),
                },
                _ => None,
            };
            if let Some(i) = icon {
                ui.ctx().set_cursor_icon(i);
            }
        }
    }

    fn drag_update(&mut self, l: &Layout, p: Pos2) {
        let left = l.area.left();
        let t = self.view.t(left, p.x);
        match &mut self.drag {
            Drag::None => {}
            Drag::Cursor => self.cursor = t.max(0.0),
            Drag::Move {
                id,
                grab,
                group,
                dt,
                dtrack,
                ok,
            } => {
                let &(_, track0, start0) = group.iter().find(|g| g.0 == *id).unwrap();
                // The whole group changes track only if every clip still lands on a track.
                if let Some(tr) = l.track_at(p.y) {
                    let d = tr as isize - track0 as isize;
                    let fits = group.iter().all(|g| (0..2).contains(&(g.1 as isize + d)));
                    *dtrack = if fits { d } else { 0 };
                }
                let earliest = group.iter().map(|g| g.2).fold(f64::INFINITY, f64::min);
                *dt = (t - *grab - start0).max(-earliest);
                *ok = self
                    .editor
                    .can_move_clips(&group_moves(group, *dt, *dtrack));
            }
            Drag::Marquee {
                anchor,
                current,
                base,
            } => {
                *current = p;
                let r = Rect::from_two_pos(*anchor, p);
                let (t0, t1) = (self.view.t(left, r.left()), self.view.t(left, r.right()));
                let mut sel = base.clone();
                for (tr, rows) in l.tracks.iter().enumerate() {
                    if rows.clip.bottom() < r.top() || rows.clip.top() > r.bottom() {
                        continue;
                    }
                    for c in &self.editor.project().tracks[tr].clips {
                        let hit = c.timeline_start <= t1 && self.editor.clip_end(c) >= t0;
                        if hit && !sel.contains(&c.id) {
                            sel.push(c.id);
                        }
                    }
                }
                self.selected = sel;
            }
            Drag::Trim {
                id,
                left,
                source_start,
                source_end,
                ok,
            } => {
                let c = self.editor.project().clip(*id).unwrap();
                let src = self.editor.clip_source(c);
                let (track, _) = self.editor.project().find_clip(*id).unwrap();
                let s = c.source_time_at(src, t);
                let speed = c.speed(src);
                let (tl0, tl1) = if *left {
                    *source_start = s.clamp(0.0, c.source_end - MIN_CLIP_LEN);
                    (
                        c.timeline_start + (*source_start - c.source_start) / speed,
                        self.editor.clip_end(c),
                    )
                } else {
                    *source_end = s.clamp(c.source_start + MIN_CLIP_LEN, src.duration);
                    (
                        c.timeline_start,
                        c.timeline_start + (*source_end - c.source_start) / speed,
                    )
                };
                *ok = tl0 >= 0.0 && self.editor.fits(track, tl0, tl1, Some(*id));
            }
            Drag::Point { lane, index } => {
                let (lane, index) = (*lane, *index);
                let rect = self.lane_rect(l, lane);
                let range = self.lane_range(lane);
                let v = range.snap(y_to_value(&range, p.y, rect), snap_tol(&range, rect));
                self.editor.move_lane_point(lane, index, t.max(0.0), v);
                self.select_point(lane, index);
            }
            Drag::Select { lane, anchor } => {
                let (lane, a, t) = (*lane, *anchor, t.max(0.0));
                self.lane_sel = Some(LaneSel {
                    lane,
                    t0: a.min(t),
                    t1: a.max(t),
                });
            }
        }
    }

    /// Make one automation point the selection.
    fn select_point(&mut self, lane: LaneRef, index: usize) {
        if let Some(pt) = self.editor.project().lane(lane).points.get(index) {
            self.selected.clear();
            self.lane_sel = Some(LaneSel {
                lane,
                t0: pt.time,
                t1: pt.time,
            });
        }
    }

    fn drag_commit(&mut self) {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Move {
                group,
                dt,
                dtrack,
                ok,
                ..
            } => {
                if ok {
                    let moves = group_moves(&group, dt, dtrack);
                    if self.editor.automation_under(&moves) {
                        self.move_prompt = Some(moves); // asked in App::move_prompt_modal
                    } else {
                        let r = self.editor.move_clips(&moves);
                        self.report(r);
                    }
                }
                // An invalid drop is simply not allowed: the clip stays where it was.
            }
            Drag::Trim {
                id,
                source_start,
                source_end,
                ok,
                ..
            } => {
                if ok {
                    let r = self.editor.trim_clip(id, source_start, source_end);
                    self.report(r);
                }
            }
            Drag::Point { .. } => self.editor.end_gesture(),
            Drag::Select { .. } | Drag::Marquee { .. } | Drag::Cursor | Drag::None => {}
        }
    }

    // ------------------------------------------------------------------ drag and drop from the OS

    /// Files dragged in from outside: returns the hovered files and where they'd land, so
    /// [`App::paint_file_drop`] can draw it over the timeline. Imports them when dropped.
    fn file_drop(&mut self, ui: &Ui, l: &Layout) -> Option<FileHover> {
        let (hovered, dropped, pos) = ui.input(|i| {
            (
                i.raw
                    .hovered_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect::<Vec<_>>(),
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .collect::<Vec<_>>(),
                i.pointer.latest_pos(),
            )
        });
        let hovering = ui.input(|i| !i.raw.hovered_files.is_empty());
        // During a file drag egui's pointer position is stale (see os_pointer); ask the OS.
        let pos = if hovering || !dropped.is_empty() {
            crate::os_pointer::pointer_pos(ui.ctx()).or(pos)
        } else {
            pos
        };
        let target = pos.and_then(|p| {
            l.track_at(p.y)
                .map(|t| (t, self.view.t(l.area.left(), p.x).max(0.0)))
        });

        if !dropped.is_empty() {
            self.drag_in_lengths.clear();
            // If the pointer position can't be found, fall back to Track 1 at the cursor.
            let (track, time) = target.unwrap_or((0, self.cursor));
            let ctx = ui.ctx().clone();
            self.import(&ctx, dropped, track, time);
            return None;
        }
        if !hovering {
            self.drag_in_lengths.clear();
            return None;
        }

        // Read the lengths of newly hovered files in the background.
        while let Ok((path, len)) = self.drag_in_rx.try_recv() {
            if let Some(slot) = self.drag_in_lengths.get_mut(&path) {
                *slot = len;
            }
        }
        for path in &hovered {
            if !self.drag_in_lengths.contains_key(path) && dj_io::is_supported(path) {
                self.drag_in_lengths.insert(path.clone(), None);
                let (tx, path) = (self.drag_in_tx.clone(), path.clone());
                std::thread::spawn(move || {
                    let len = dj_io::probe(&path).ok().map(|i| i.duration);
                    let _ = tx.send((path, len));
                });
            }
        }
        // No pointer events arrive during a drag, so redraw to keep the highlight under it.
        ui.ctx().request_repaint();
        Some(FileHover {
            target,
            lengths: hovered
                .iter()
                .map(|p| self.drag_in_lengths.get(p).copied().flatten())
                .collect(),
        })
    }

    /// The drop highlight and outlines of where dragged-in files will land.
    fn paint_file_drop(&self, ui: &Ui, l: &Layout, hover: &FileHover) {
        let painter = ui.painter_at(l.area);
        let Some((t, time)) = hover.target else {
            for t in 0..2 {
                let c = l.tracks[t].clip;
                painter.rect_stroke(
                    l.tracks[t].rect(),
                    4.0,
                    Stroke::new(2.0, TRACK_COLOURS[t]),
                    StrokeKind::Inside,
                );
                painter.text(
                    c.center(),
                    Align2::CENTER_CENTER,
                    format!("Drop onto Channel {}", t + 1),
                    FontId::proportional(18.0),
                    Color32::WHITE,
                );
            }
            return;
        };
        let left = l.area.left();
        let c = l.tracks[t].clip;
        painter.rect_filled(
            l.tracks[t].rect(),
            4.0,
            TRACK_COLOURS[t].gamma_multiply(0.12),
        );
        painter.rect_stroke(
            l.tracks[t].rect(),
            4.0,
            Stroke::new(2.0, TRACK_COLOURS[t]),
            StrokeKind::Inside,
        );
        // One outline per file, placed one after another as the import will place them.
        let mut start = time;
        let mut all_ok = true;
        for len in &hover.lengths {
            let Some(len) = *len else {
                continue;
            };
            let ok = self.editor.fits(t, start, start + len, None);
            all_ok &= ok;
            let r = Rect::from_x_y_ranges(
                self.view.x(left, start)..=self.view.x(left, start + len),
                c.top() + 4.0..=c.bottom() - 4.0,
            );
            painter.rect_filled(r, 6.0, TRACK_COLOURS[t].gamma_multiply(0.25));
            painter.rect_stroke(
                r,
                6.0,
                Stroke::new(
                    2.0,
                    if ok {
                        Color32::from_rgb(80, 220, 110)
                    } else {
                        Color32::from_rgb(240, 70, 60)
                    },
                ),
                StrokeKind::Outside,
            );
            start += len;
        }
        let x = self.view.x(left, time);
        painter.line_segment(
            [Pos2::new(x, c.top()), Pos2::new(x, c.bottom())],
            Stroke::new(2.0, Color32::WHITE),
        );
        let label = if all_ok {
            format!("Drop to add to Channel {} at {}", t + 1, fmt_time(time))
        } else {
            "Overlaps another clip".to_string()
        };
        painter.text(
            Pos2::new(x + 8.0, c.top() + 8.0),
            Align2::LEFT_TOP,
            label,
            FontId::proportional(15.0),
            if all_ok {
                Color32::WHITE
            } else {
                Color32::from_rgb(240, 70, 60)
            },
        );
    }

    // ------------------------------------------------------------------ painting

    fn paint(&self, ui: &Ui, l: &Layout) {
        // Rows scroll under the ruler, so they're clipped to the area below it.
        let painter = ui.painter_at(l.body);
        let area_painter = ui.painter_at(l.area);
        let left = l.area.left();

        // Backgrounds.
        for rows in &l.tracks {
            painter.rect_filled(rows.clip, 0.0, Color32::from_gray(24));
            for (i, (_, r, _)) in rows.lanes.iter().enumerate() {
                painter.rect_filled(
                    *r,
                    0.0,
                    Color32::from_gray(if i % 2 == 0 { 20 } else { 23 }),
                );
                painter.line_segment(
                    [r.left_top(), r.right_top()],
                    Stroke::new(1.0, Color32::from_gray(34)),
                );
            }
        }
        // Tinted slightly so the crossfader lane stands apart from the others.
        painter.rect_filled(l.crossfader.0, 0.0, Color32::from_rgb(27, 20, 25));
        painter.rect_filled(
            l.master.0,
            0.0,
            Color32::from_gray(if l.master_open { 20 } else { 26 }),
        );
        painter.rect_filled(
            l.color_fx.0,
            0.0,
            Color32::from_gray(if l.color_fx_open { 20 } else { 26 }),
        );

        self.paint_ruler(&area_painter, l);

        // Clips.
        for t in 0..2 {
            let row = l.tracks[t].clip;
            for c in &self.editor.project().tracks[t].clips {
                let moving = matches!(&self.drag, Drag::Move { group, .. }
                    if group.iter().any(|g| g.0 == c.id));
                let x0 = self.view.x(left, c.timeline_start);
                let x1 = self.view.x(left, self.editor.clip_end(c));
                self.paint_clip(
                    &painter,
                    c,
                    t,
                    Rect::from_x_y_ranges(x0..=x1, row.top() + 4.0..=row.bottom() - 4.0),
                    if moving { 0.35 } else { 1.0 },
                );
            }
        }

        // Drag ghosts.
        match &self.drag {
            Drag::Move {
                group,
                dt,
                dtrack,
                ok,
                ..
            } => {
                for (id, track, start) in group_moves(group, *dt, *dtrack) {
                    let c = self.editor.project().clip(id).unwrap();
                    let len = c.timeline_len(self.editor.clip_source(c));
                    let row = l.tracks[track].clip;
                    let r = Rect::from_x_y_ranges(
                        self.view.x(left, start)..=self.view.x(left, start + len),
                        row.top() + 4.0..=row.bottom() - 4.0,
                    );
                    // Waveform and beat grid are drawn from the clip's position, so draw a
                    // copy placed where it's being dragged to.
                    let mut ghost = c.clone();
                    ghost.timeline_start = start;
                    self.paint_clip(&painter, &ghost, track, r, 0.85);
                    // Superimpose its beat grid on the other channel's clips (those staying
                    // put) where they overlap, to line the beats up.
                    let other = 1 - track;
                    let row = l.tracks[other].clip;
                    let (g0, g1) = (start, start + len);
                    for oc in &self.editor.project().tracks[other].clips {
                        if group.iter().any(|g| g.0 == oc.id) {
                            continue;
                        }
                        let (o0, o1) =
                            (oc.timeline_start.max(g0), self.editor.clip_end(oc).min(g1));
                        if o1 <= o0 {
                            continue;
                        }
                        let body = Rect::from_x_y_ranges(
                            self.view.x(left, o0)..=self.view.x(left, o1),
                            row.top() + 4.0 + HANDLE_H..=row.bottom() - 4.0,
                        );
                        self.paint_beat_grid(
                            &painter,
                            &ghost,
                            self.editor.clip_source(c),
                            body,
                            1.0,
                            Some(TRACK_COLOURS[track]),
                        );
                    }
                    ghost_outline(&painter, r, *ok);
                }
            }
            Drag::Marquee {
                anchor, current, ..
            } => {
                let r = Rect::from_two_pos(*anchor, *current);
                painter.rect_filled(r, 0.0, Color32::from_white_alpha(18));
                painter.rect_stroke(
                    r,
                    0.0,
                    Stroke::new(1.0, Color32::from_white_alpha(140)),
                    StrokeKind::Inside,
                );
            }
            Drag::Trim {
                id,
                left: is_left,
                source_start,
                source_end,
                ok,
            } => {
                let c = self.editor.project().clip(*id).unwrap();
                let src = self.editor.clip_source(c);
                let (track, _) = self.editor.project().find_clip(*id).unwrap();
                let speed = c.speed(src);
                let (t0, t1) = if *is_left {
                    (
                        c.timeline_start + (source_start - c.source_start) / speed,
                        self.editor.clip_end(c),
                    )
                } else {
                    (
                        c.timeline_start,
                        c.timeline_start + (source_end - c.source_start) / speed,
                    )
                };
                let row = l.tracks[track].clip;
                ghost_outline(
                    &painter,
                    Rect::from_x_y_ranges(
                        self.view.x(left, t0)..=self.view.x(left, t1),
                        row.top() + 4.0..=row.bottom() - 4.0,
                    ),
                    *ok,
                );
            }
            _ => {}
        }

        // Automation lanes.
        for (lane, rect) in l.lanes() {
            self.paint_lane(&painter, lane, rect);
        }

        // While a point is dragged, a guide line through every row, to line it up with
        // points and beats on the other tracks.
        if let Drag::Point { lane, index } = &self.drag
            && let Some(pt) = self.editor.project().lane(*lane).points.get(*index)
        {
            let x = self.view.x(left, pt.time);
            painter.line_segment(
                [
                    Pos2::new(x, l.ruler.bottom()),
                    Pos2::new(x, l.area.bottom()),
                ],
                Stroke::new(1.0, Color32::from_white_alpha(140)),
            );
        }

        // Scrollbar, when the rows don't all fit.
        if l.max_scroll > 0.0 {
            let h = l.body.height();
            let content = h + l.max_scroll;
            let thumb_h = (h * h / content).max(24.0);
            let top = l.body.top() + (h - thumb_h) * l.scroll / l.max_scroll;
            painter.rect_filled(
                Rect::from_x_y_ranges(
                    l.body.right() - 6.0..=l.body.right() - 2.0,
                    top..=top + thumb_h,
                ),
                2.0,
                Color32::from_white_alpha(70),
            );
        }

        // Cursor / playhead.
        let painter = area_painter;
        let x = self.view.x(left, self.cursor);
        if x >= left {
            painter.line_segment(
                [Pos2::new(x, l.area.top()), Pos2::new(x, l.area.bottom())],
                Stroke::new(1.5, CURSOR_COLOUR),
            );
            let tri = vec![
                Pos2::new(x - 6.0, l.ruler.top()),
                Pos2::new(x + 6.0, l.ruler.top()),
                Pos2::new(x, l.ruler.top() + 9.0),
            ];
            painter.add(egui::Shape::convex_polygon(
                tri,
                if self.playing {
                    Color32::from_rgb(60, 200, 90)
                } else {
                    CURSOR_COLOUR
                },
                Stroke::NONE,
            ));
        }
    }

    fn paint_ruler(&self, painter: &egui::Painter, l: &Layout) {
        let r = l.ruler;
        painter.rect_filled(r, 0.0, Color32::from_gray(40));
        let steps = [
            0.01, 0.05, 0.1, 0.5, 1.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0,
        ];
        let step = steps
            .iter()
            .copied()
            .find(|s| s * self.view.px_per_sec >= 80.0)
            .unwrap_or(1200.0);
        let minor = step / 5.0;
        let mut t = (self.view.start / minor).floor() * minor;
        let end = self.view.t(r.left(), r.right());
        while t <= end {
            let x = self.view.x(r.left(), t);
            let major = ((t / step).round() * step - t).abs() < minor * 0.01;
            let h = if major { 10.0 } else { 4.0 };
            painter.line_segment(
                [Pos2::new(x, r.bottom() - h), Pos2::new(x, r.bottom())],
                Stroke::new(1.0, Color32::GRAY),
            );
            if major {
                let label = if step < 1.0 {
                    fmt_precise(t).to_string()
                } else {
                    fmt_time(t).trim_end_matches(".0").to_string()
                };
                painter.text(
                    Pos2::new(x + 3.0, r.top() + 3.0),
                    Align2::LEFT_TOP,
                    label,
                    FontId::monospace(10.0),
                    Color32::LIGHT_GRAY,
                );
            }
            t += minor;
        }
    }

    fn paint_clip(&self, painter: &egui::Painter, c: &Clip, track: usize, r: Rect, alpha: f32) {
        let area = painter.clip_rect();
        if r.right() < area.left() || r.left() > area.right() {
            return;
        }
        let src = self.editor.clip_source(c);
        let colour = TRACK_COLOURS[track];
        let selected = self.selected.contains(&c.id);
        let rounding = egui::CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        };

        let missing = self.missing.contains(&src.id);
        let body_fill = if missing {
            Color32::from_rgb(70, 24, 24)
        } else {
            Color32::from_gray(32)
        };
        painter.rect_filled(r, rounding, body_fill.gamma_multiply(alpha));
        let handle = Rect::from_min_max(r.min, Pos2::new(r.right(), r.top() + HANDLE_H));
        let handle_fill = if selected {
            Color32::from_gray(200)
        } else {
            Color32::from_gray(140)
        };
        painter.rect_filled(handle, rounding, handle_fill.gamma_multiply(alpha));

        // Title: name and tempo.
        let mut title = src.name.clone();
        if missing {
            title = format!("⚠ Missing: {title}");
        }
        match (c.base_bpm(src), c.target_bpm) {
            (Some(b), Some(t)) => {
                title += &format!("  ·  {} → {} BPM", crate::fmt_bpm(b), crate::fmt_bpm(t))
            }
            (Some(b), None) => title += &format!("  ·  {} BPM", crate::fmt_bpm(b)),
            (None, _) if self.analysing.contains(&src.id) => title += "  ·  analysing…",
            _ => {}
        }
        if c.preserve_key {
            title += "  ·  key locked";
        }
        let text_painter = painter.with_clip_rect(handle.intersect(area));
        text_painter.text(
            Pos2::new(handle.left().max(area.left()) + 6.0, handle.center().y),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(11.5),
            Color32::BLACK.gamma_multiply(alpha),
        );

        // Waveform: two channels, peak (darker) with RMS (lighter) inside, like Audacity.
        let body = Rect::from_min_max(Pos2::new(r.left(), handle.bottom()), r.max);
        match self.waves.get(&src.id) {
            Some(w) => {
                let x_start = body.left().max(area.left()).floor();
                let x_end = body.right().min(area.right()).ceil();
                let ch_h = body.height() / 2.0;
                let peak_col = colour.gamma_multiply(0.85 * alpha);
                let rms_col = colour.gamma_multiply(1.4 * alpha);
                let left = area.left();
                for ch in 0..2 {
                    let mid = body.top() + ch_h * (ch as f32 + 0.5);
                    let amp = ch_h * 0.47;
                    painter.line_segment(
                        [Pos2::new(x_start, mid), Pos2::new(x_end, mid)],
                        Stroke::new(1.0, colour.gamma_multiply(0.3 * alpha)),
                    );
                    let mut x = x_start;
                    while x < x_end {
                        let t0 = self.view.t(left, x);
                        let t1 = self.view.t(left, x + 1.0);
                        let (s0, s1) = (c.source_time_at(src, t0), c.source_time_at(src, t1));
                        if let Some(b) = w.summary(ch, s0.max(c.source_start), s1.min(c.source_end))
                        {
                            let y_max = mid - b.max.clamp(-1.0, 1.0) * amp;
                            let y_min = mid - b.min.clamp(-1.0, 1.0) * amp;
                            painter.line_segment(
                                [
                                    Pos2::new(x + 0.5, y_max),
                                    Pos2::new(x + 0.5, y_min.max(y_max + 1.0)),
                                ],
                                Stroke::new(1.0, peak_col),
                            );
                            let rms = b.rms().min(1.0) * amp;
                            let (ry0, ry1) = ((mid - rms).max(y_max), (mid + rms).min(y_min));
                            if ry1 > ry0 {
                                painter.line_segment(
                                    [Pos2::new(x + 0.5, ry0), Pos2::new(x + 0.5, ry1)],
                                    Stroke::new(1.0, rms_col),
                                );
                            }
                        }
                        x += 1.0;
                    }
                }
            }
            None if missing => {
                let text_painter = painter.with_clip_rect(body.intersect(area));
                text_painter.text(
                    Pos2::new(body.left().max(area.left()) + 8.0, body.top() + 14.0),
                    Align2::LEFT_CENTER,
                    format!("File not found: {}", src.path.display()),
                    FontId::proportional(12.0),
                    Color32::from_rgb(255, 140, 140),
                );
            }
            None => {
                painter.text(
                    body.center(),
                    Align2::CENTER_CENTER,
                    if self.analysing.contains(&src.id) {
                        "Reading waveform…"
                    } else {
                        "No waveform"
                    },
                    FontId::proportional(12.0),
                    Color32::GRAY,
                );
            }
        }

        if !missing {
            self.paint_beat_grid(painter, c, src, body, alpha, None);
        }

        let border = if missing {
            Stroke::new(2.0, Color32::from_rgb(220, 60, 60))
        } else if selected {
            Stroke::new(2.0, Color32::WHITE)
        } else {
            Stroke::new(1.0, colour.gamma_multiply(alpha))
        };
        painter.rect_stroke(r, rounding, border, StrokeKind::Inside);
    }

    /// Approximate kick positions: a line per bar with its number, and per beat when zoomed in.
    /// Bars count from the first detected bar start in the file, so the numbers stay with the
    /// music however the clip is trimmed.
    ///
    /// With `overlay`, draws just the lines, in that colour, over another clip (see the move
    /// preview); `body` is then the part of the other clip to draw on.
    fn paint_beat_grid(
        &self,
        painter: &egui::Painter,
        c: &Clip,
        src: &Source,
        body: Rect,
        alpha: f32,
        overlay: Option<Color32>,
    ) {
        let (Some(bpm), Some(first)) = (c.base_bpm(src), src.downbeat) else {
            return;
        };
        let area = painter.clip_rect().intersect(body);
        if area.width() <= 0.0 || bpm <= 0.0 {
            return;
        }
        let left = painter.clip_rect().left();
        let speed = c.speed(src);
        let beat = 60.0 / bpm; // in source seconds
        let bar = 4.0 * beat;
        let px_beat = (beat / speed * self.view.px_per_sec) as f32;
        let px_bar = 4.0 * px_beat;
        if px_bar < 3.0 {
            return;
        }
        // Label often enough to read, in phrase-friendly steps (1, 5, 9… or 1, 9, 17…).
        let label_every = [1, 2, 4, 8, 16, 32, 64, 128]
            .into_iter()
            .find(|n| *n as f32 * px_bar >= 28.0)
            .unwrap_or(256);
        let x_of = |s: f64| {
            self.view
                .x(left, c.timeline_start + (s - c.source_start) / speed)
        };
        let s0 = c
            .source_time_at(src, self.view.t(left, area.left()))
            .max(c.source_start);
        let s1 = c
            .source_time_at(src, self.view.t(left, area.right()))
            .min(c.source_end);
        let white = |a: f32| Color32::from_white_alpha((a * alpha) as u8);
        // Bars before the first detected one (k < 0) are drawn too, unnumbered.
        let k0 = ((s0 - first) / bar).floor() as i64;
        let k1 = ((s1 - first) / bar).ceil() as i64;
        for k in k0..=k1 {
            for b in 0..4 {
                if b > 0 && px_beat < 8.0 {
                    break;
                }
                let s = first + k as f64 * bar + b as f64 * beat;
                if s < c.source_start || s > c.source_end {
                    continue;
                }
                let x = x_of(s);
                if x < area.left() || x > area.right() {
                    continue;
                }
                let stroke = match (overlay, b == 0) {
                    (Some(col), true) => Stroke::new(1.5, col),
                    (Some(col), false) => Stroke::new(1.0, col.gamma_multiply(0.6)),
                    (None, true) => Stroke::new(1.0, white(90.0)),
                    (None, false) => Stroke::new(1.0, white(35.0)),
                };
                painter.line_segment(
                    [Pos2::new(x, body.top()), Pos2::new(x, body.bottom())],
                    stroke,
                );
                if overlay.is_none() && b == 0 && k >= 0 && k % label_every == 0 {
                    painter.text(
                        Pos2::new(x + 3.0, body.top() + 2.0),
                        Align2::LEFT_TOP,
                        (k + 1).to_string(),
                        FontId::proportional(10.0),
                        white(200.0),
                    );
                }
            }
        }
    }

    fn paint_lane(&self, painter: &egui::Painter, lane: LaneRef, rect: Rect) {
        let p = self.editor.project();
        let ln = p.lane(lane);
        let range = self.lane_range(lane);
        let left = painter.clip_rect().left();
        let colour = lane_colour(lane);

        // Zero line (the snap point).
        if range.snap_zero {
            let zy = value_to_y(&range, 0.0, rect);
            painter.line_segment(
                [Pos2::new(rect.left(), zy), Pos2::new(rect.right(), zy)],
                Stroke::new(1.0, Color32::from_gray(55)),
            );
        }
        // The Color knob's values are described for the effect in use at the cursor.
        let fx = p.color_fx_at(self.cursor);
        if range.stepped {
            // A faint line and a name for every step.
            let mut v = range.min;
            while v <= range.max {
                let y = value_to_y(&range, v, rect);
                painter.line_segment(
                    [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                    Stroke::new(1.0, Color32::from_gray(38)),
                );
                painter.text(
                    Pos2::new(rect.right() - 4.0, y),
                    Align2::RIGHT_CENTER,
                    fmt_lane_value(&range, v, fx),
                    FontId::monospace(9.0),
                    Color32::from_gray(110),
                );
                v += 1.0;
            }
        }
        let (top_label, bottom_label) = if range.stepped {
            (String::new(), String::new())
        } else if range == LaneRange::CROSSFADER {
            ("1".to_string(), "2".to_string())
        } else {
            (
                fmt_lane_value(&range, range.max, fx),
                fmt_lane_value(&range, range.min, fx),
            )
        };
        painter.text(
            rect.right_top() + Vec2::new(-4.0, 2.0),
            Align2::RIGHT_TOP,
            top_label,
            FontId::monospace(9.0),
            Color32::from_gray(110),
        );
        painter.text(
            rect.right_bottom() + Vec2::new(-4.0, -2.0),
            Align2::RIGHT_BOTTOM,
            bottom_label,
            FontId::monospace(9.0),
            Color32::from_gray(110),
        );

        // The value line across the visible range.
        let t_start = self.view.t(left, rect.left());
        let t_end = self.view.t(left, rect.right());
        let mut pts = vec![Pos2::new(
            rect.left(),
            value_to_y(&range, ln.value_at(t_start), rect),
        )];
        for pt in &ln.points {
            if pt.time > t_start && pt.time < t_end {
                let x = self.view.x(left, pt.time);
                // Stepped lanes hold each value until the next point, then jump.
                if range.stepped
                    && let Some(prev) = pts.last().copied()
                {
                    pts.push(Pos2::new(x, prev.y));
                }
                pts.push(Pos2::new(x, value_to_y(&range, pt.value, rect)));
            }
        }
        if range.stepped
            && let Some(prev) = pts.last().copied()
        {
            pts.push(Pos2::new(rect.right(), prev.y));
        }
        pts.push(Pos2::new(
            rect.right(),
            value_to_y(&range, ln.value_at(t_end), rect),
        ));
        // The selected time range, behind the line.
        let sel = self.lane_sel.filter(|s| s.lane == lane);
        if let Some(s) = sel
            && s.t1 > s.t0
        {
            let x0 = self.view.x(left, s.t0).max(rect.left());
            let x1 = self.view.x(left, s.t1).min(rect.right());
            if x1 > x0 {
                let r = Rect::from_x_y_ranges(x0..=x1, rect.y_range());
                painter.rect_filled(r, 0.0, Color32::from_white_alpha(28));
            }
        }
        painter.add(egui::Shape::line(pts, Stroke::new(2.0, colour)));

        let picked = sel.map(|s| ln.points_in(s.t0, s.t1));
        for (i, pt) in ln.points.iter().enumerate() {
            let pos = Pos2::new(
                self.view.x(left, pt.time),
                value_to_y(&range, pt.value, rect),
            );
            if rect.expand(5.0).contains(pos) {
                if picked.as_ref().is_some_and(|r| r.contains(&i)) {
                    painter.circle_filled(pos, 3.5, Color32::WHITE);
                    painter.circle_stroke(pos, 3.5, Stroke::new(1.5, colour));
                } else {
                    painter.circle_filled(pos, 2.5, colour);
                    painter.circle_stroke(pos, 2.5, Stroke::new(1.0, Color32::WHITE));
                }
            }
        }
        if let Drag::Point { lane: dl, index } = &self.drag
            && *dl == lane
            && let Some(pt) = ln.points.get(*index)
        {
            let pos = Pos2::new(
                self.view.x(left, pt.time),
                value_to_y(&range, pt.value, rect),
            );
            painter.text(
                pos + Vec2::new(8.0, -8.0),
                Align2::LEFT_BOTTOM,
                format!(
                    "{} @ {}",
                    fmt_lane_value(&range, pt.value, p.color_fx_at(pt.time)),
                    fmt_time(pt.time)
                ),
                FontId::monospace(10.0),
                Color32::WHITE,
            );
        }
    }
}

/// Where each clip of a moving group lands: (id, track, timeline start).
fn group_moves(
    group: &[(ClipId, usize, f64)],
    dt: f64,
    dtrack: isize,
) -> Vec<(ClipId, usize, f64)> {
    group
        .iter()
        .map(|&(id, track, start)| (id, (track as isize + dtrack) as usize, start + dt))
        .collect()
}

fn ghost_outline(painter: &egui::Painter, r: Rect, ok: bool) {
    let c = if ok {
        Color32::from_rgb(80, 220, 110)
    } else {
        Color32::from_rgb(240, 70, 60)
    };
    painter.rect_stroke(r, 6.0, Stroke::new(2.0, c), StrokeKind::Outside);
    if !ok {
        painter.text(
            r.center_top() + Vec2::new(0.0, 30.0),
            Align2::CENTER_TOP,
            "Overlaps another clip",
            FontId::proportional(13.0),
            c,
        );
    }
}

fn fmt_precise(t: f64) -> String {
    let m = (t / 60.0).floor();
    format!("{}:{:05.2}", m as u64, t - m * 60.0)
}
