//! Custom widgets: mixer knob and level meter. Drawing only; no business logic.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

use dj_core::mixer::{PassKind, channel_filter, noise_filter};
use dj_core::{ColorFx, LaneRange};
use dj_engine::{METER_MIN_DB, Meter};

/// Format a dB value for display, showing −∞ for silence.
pub fn fmt_db(range: &LaneRange, v: f64) -> String {
    if range.is_silent(v) {
        "−∞ dB".into()
    } else if v.abs() < 0.05 {
        "0 dB".into()
    } else {
        format!("{v:+.1} dB")
    }
}

/// Text for a lane value: dB, crossfader position, fader position, or the Color knob
/// (described for the effect `fx` it controls).
pub fn fmt_value(range: &LaneRange, v: f64, fx: ColorFx) -> String {
    if *range == LaneRange::CROSSFADER {
        format!("{v:+.2}")
    } else if *range == LaneRange::FADER {
        format!("{v:.1}")
    } else if *range == LaneRange::COLOR_FX {
        ColorFx::from_lane(v).label().to_string()
    } else if *range == LaneRange::FILTER {
        fmt_color(v, fx)
    } else {
        fmt_db(range, v)
    }
}

/// The Color knob's value for effect `fx`: a cutoff for Filter and Noise, otherwise which
/// side it's on and how far it's turned.
fn fmt_color(v: f64, fx: ColorFx) -> String {
    let pass = |p: Option<(PassKind, f64)>| match p {
        None => "Off".to_string(),
        Some((kind, f)) => {
            let k = match kind {
                PassKind::LowPass => "LP",
                PassKind::HighPass => "HP",
            };
            if f >= 1000.0 {
                format!("{k} {:.1}k", f / 1000.0)
            } else {
                format!("{k} {f:.0}")
            }
        }
    };
    let sided = |left: &str, right: &str| {
        if v == 0.0 {
            "Off".to_string()
        } else {
            format!("{} {:.0}%", if v < 0.0 { left } else { right }, v.abs())
        }
    };
    match fx {
        ColorFx::Filter => pass(channel_filter(v)),
        ColorFx::Noise => pass(noise_filter(v)),
        ColorFx::DubEcho => sided("Mid", "High"),
        ColorFx::Sweep => sided("Gate", "Band"),
    }
}

/// What turning the Color knob does for effect `fx`.
fn color_help(fx: ColorFx) -> &'static str {
    match fx {
        ColorFx::Filter => "Filter. Left: low-pass, right: high-pass, centre: off.",
        ColorFx::DubEcho => {
            "Dub Echo. Left: echoes the mid range, right: the high range. Further = more echo. \
             The repeats fade out after the knob returns to the centre."
        }
        ColorFx::Sweep => {
            "Sweep. Left: gate, tightening the sound. Right: band-pass, narrowing as you turn."
        }
        ColorFx::Noise => {
            "Noise. Mixes in white noise, low-passed (left) or high-passed (right); \
             it gets louder as you turn."
        }
    }
}

/// Knob size: label on top, then the dial (with its value arc and notch), then the value.
pub const KNOB_W: f32 = 56.0;
pub const KNOB_H: f32 = 78.0;
const LABEL_H: f32 = 13.0;
const KNOB_R: f32 = 17.0;
/// Room the value arc and centre notch need around the dial.
const ARC_MARGIN: f32 = 9.0;

/// A rotary knob. Drag up/down to change; double-click to return to 0.
/// Snaps to 0 near the centre notch. `silver` gives it a brushed-metal cap (filter knob).
/// With `centre_zero`, 0 sits at 12 o'clock and each side is scaled separately, like an EQ
/// knob with more cut than boost. Returns the response and a new value if changed.
pub fn knob(
    ui: &mut Ui,
    label: &str,
    range: &LaneRange,
    value: f64,
    silver: bool,
    centre_zero: bool,
    fx: ColorFx,
) -> (Response, Option<f64>) {
    let size = Vec2::new(KNOB_W, KNOB_H);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let span = range.max - range.min;
    let split = centre_zero && range.min < 0.0 && range.max > 0.0;
    // Knob travel (0..=1) for a value, and back.
    let frac = |v: f64| -> f32 {
        if split {
            if v < 0.0 {
                (0.5 - 0.5 * v / range.min) as f32
            } else {
                (0.5 + 0.5 * v / range.max) as f32
            }
        } else {
            ((v - range.min) / span) as f32
        }
    };
    let value_at = |f: f64| -> f64 {
        if split {
            if f < 0.5 {
                range.min * (0.5 - f) / 0.5
            } else {
                range.max * (f - 0.5) / 0.5
            }
        } else {
            range.min + f * span
        }
    };
    let mut new = None;
    // Track the unsnapped position through the drag, so the knob clicks into its default
    // (0 dB) like a detent and can be dragged back out of it.
    let raw_id = resp.id.with("raw");
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(raw_id, value));
    }
    if resp.dragged() {
        let dy = resp.drag_delta().y as f64;
        let fine = if ui.input(|i| i.modifiers.shift) {
            0.2
        } else {
            1.0
        };
        let raw = ui.data(|d| d.get_temp::<f64>(raw_id)).unwrap_or(value);
        let travel = (frac(raw) as f64 - dy / 160.0 * fine).clamp(0.0, 1.0);
        let raw = range.clamp(value_at(travel));
        ui.data_mut(|d| d.insert_temp(raw_id, raw));
        // Detent: about 5% of the knob's travel either side of 0.
        let zero = frac(0.0) as f64;
        new = Some(if range.snap_zero && (travel - zero).abs() <= 0.05 {
            0.0
        } else {
            raw
        });
    }
    if resp.double_clicked() {
        new = Some(range.default);
    }
    let shown = new.unwrap_or(value);

    let painter = ui.painter_at(rect);
    let r = KNOB_R;
    let centre = Pos2::new(rect.center().x, rect.top() + LABEL_H + ARC_MARGIN + r);
    let visuals = ui.style().interact(&resp);
    if silver {
        // Brushed metal: light rim, a slightly darker face, and a highlight up and to the left.
        painter.circle_filled(centre, r, Color32::from_gray(200));
        painter.circle_filled(centre, r - 3.0, Color32::from_gray(175));
        painter.circle_filled(
            centre + Vec2::new(-4.0, -5.0),
            r * 0.45,
            Color32::from_gray(205),
        );
        painter.circle_filled(
            centre + Vec2::new(-4.0, -5.0),
            r * 0.25,
            Color32::from_gray(225),
        );
        painter.circle_stroke(centre, r, Stroke::new(1.0, Color32::from_gray(120)));
        if resp.hovered() || resp.dragged() {
            painter.circle_stroke(centre, r + 1.0, visuals.fg_stroke);
        }
    } else {
        painter.circle_filled(centre, r, Color32::from_gray(45));
        painter.circle_stroke(centre, r, visuals.fg_stroke);
    }

    // Arc from −135° to +135°, filled from the zero point (or the minimum for volume) to the value.
    let angle = |f: f32| (-135.0 + 270.0 * f).to_radians() - std::f32::consts::FRAC_PI_2;
    let from = if range.min < 0.0 && range.max > 0.0 {
        frac(0.0)
    } else {
        0.0
    };
    let to = frac(shown);
    let (a0, a1) = if from < to { (from, to) } else { (to, from) };
    let steps = 24;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = angle(a0 + (a1 - a0) * i as f32 / steps as f32);
            centre + Vec2::angled(a) * (r + 4.0)
        })
        .collect();
    painter.add(egui::Shape::line(
        pts,
        Stroke::new(3.0, Color32::from_rgb(90, 170, 255)),
    ));
    // Centre notch mark.
    let notch = centre + Vec2::angled(angle(frac(0.0).clamp(0.0, 1.0))) * (r + 7.0);
    painter.circle_filled(notch, 1.5, Color32::GRAY);
    // Pointer.
    let a = angle(to);
    let pointer = if silver {
        Color32::from_gray(30)
    } else {
        Color32::WHITE
    };
    painter.line_segment(
        [centre, centre + Vec2::angled(a) * (r - 3.0)],
        Stroke::new(2.5, pointer),
    );

    painter.text(
        Pos2::new(rect.center().x, rect.top()),
        Align2::CENTER_TOP,
        label,
        FontId::proportional(10.0),
        ui.visuals().weak_text_color(),
    );
    painter.text(
        Pos2::new(rect.center().x, rect.bottom()),
        Align2::CENTER_BOTTOM,
        fmt_value(range, shown, fx),
        FontId::monospace(10.0),
        ui.visuals().text_color(),
    );
    let resp = resp.on_hover_text(if *range == LaneRange::FILTER {
        format!(
            "{}\nDrag up/down (Shift = fine). Double-click for off.",
            color_help(fx)
        )
    } else {
        "Drag up/down (Shift = fine). Double-click for 0 dB.".to_string()
    });
    (resp, new)
}

/// Horizontal crossfader: Track 1 on the left, Track 2 on the right.
/// Clicks into the centre like a detent. Double-click to centre.
pub fn crossfader(ui: &mut Ui, range: &LaneRange, value: f64) -> (Response, Option<f64>) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(240.0, 34.0), Sense::click_and_drag());
    let span = range.max - range.min;
    let track = rect.shrink2(Vec2::new(22.0, 0.0));
    let mut new = None;
    let raw_id = resp.id.with("raw");
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(raw_id, value));
    }
    if resp.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) {
            0.2
        } else {
            1.0
        };
        let raw = ui.data(|d| d.get_temp::<f64>(raw_id)).unwrap_or(value);
        let raw =
            range.clamp(raw + resp.drag_delta().x as f64 * span / track.width() as f64 * fine);
        ui.data_mut(|d| d.insert_temp(raw_id, raw));
        new = Some(range.snap(raw, span * 0.05));
    }
    if resp.double_clicked() {
        new = Some(range.default);
    }
    let shown = new.unwrap_or(value);

    let painter = ui.painter_at(rect);
    let cy = rect.center().y;
    let weak = ui.visuals().weak_text_color();
    painter.text(
        Pos2::new(rect.left() + 6.0, cy),
        Align2::LEFT_CENTER,
        "1",
        FontId::proportional(13.0),
        weak,
    );
    painter.text(
        Pos2::new(rect.right() - 6.0, cy),
        Align2::RIGHT_CENTER,
        "2",
        FontId::proportional(13.0),
        weak,
    );
    let slot = Rect::from_center_size(
        Pos2::new(track.center().x, cy),
        Vec2::new(track.width(), 4.0),
    );
    painter.rect_filled(slot, 2.0, Color32::from_gray(25));
    let x_of = |v: f64| track.left() + ((v - range.min) / span) as f32 * track.width();
    // Centre notch.
    let cx = x_of(range.default);
    painter.line_segment(
        [Pos2::new(cx, cy - 9.0), Pos2::new(cx, cy + 9.0)],
        Stroke::new(1.0, Color32::GRAY),
    );
    // Fader cap.
    let cap = Rect::from_center_size(Pos2::new(x_of(shown), cy), Vec2::new(14.0, 26.0));
    let visuals = ui.style().interact(&resp);
    painter.rect_filled(cap, 3.0, Color32::from_gray(200));
    painter.rect_stroke(cap, 3.0, visuals.fg_stroke, egui::StrokeKind::Inside);
    painter.line_segment(
        [
            Pos2::new(cap.center().x, cap.top() + 4.0),
            Pos2::new(cap.center().x, cap.bottom() - 4.0),
        ],
        Stroke::new(2.0, Color32::BLACK),
    );

    let resp = resp.on_hover_text("Drag left/right (Shift = fine). Double-click to centre.");
    (resp, new)
}

fn amp_to_db(a: f32) -> f64 {
    if a <= 0.0 {
        f64::NEG_INFINITY
    } else {
        20.0 * (a as f64).log10()
    }
}

/// Stereo vertical level meter, styled after Audacity's playback meter: dB scale, peak bar
/// with RMS inside it, peak-hold marker and clip indicators on top.
pub fn level_meter(ui: &mut Ui, meter: &Meter, height: f32) {
    let bar_w = 9.0;
    let gap = 3.0;
    let scale_w = 22.0;
    let clip_h = 8.0;
    let label_h = 11.0;
    let width = scale_w + 2.0 * bar_w + gap;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    resp.on_hover_text(
        "Output level: peak (bar), RMS (lighter), recent peak (line), clipping (top)",
    );
    let painter = ui.painter_at(rect);
    let x0 = rect.left() + scale_w;
    let top = rect.top() + clip_h + 3.0;
    let bottom = rect.bottom() - label_h;
    let y_of = |db: f64| {
        bottom - (((db - METER_MIN_DB) / -METER_MIN_DB).clamp(0.0, 1.0) as f32) * (bottom - top)
    };

    // Colour by level: green, yellow towards −6 dB, red approaching 0 dB.
    let colour = |db: f64, light: bool| {
        let c = if db < -12.0 {
            Color32::from_rgb(40, 190, 70)
        } else if db < -3.0 {
            Color32::from_rgb(230, 200, 40)
        } else {
            Color32::from_rgb(230, 60, 40)
        };
        if light {
            c.gamma_multiply(1.6)
        } else {
            c.gamma_multiply(0.75)
        }
    };
    let segments = [(METER_MIN_DB, -12.0), (-12.0, -3.0), (-3.0, 0.0)];

    for (i, (label, ch)) in ["L", "R"].iter().zip(&meter.channels).enumerate() {
        let x = x0 + i as f32 * (bar_w + gap);
        let bar = Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + bar_w, bottom));
        painter.rect_filled(bar, 1.0, Color32::from_gray(30));
        painter.text(
            Pos2::new(bar.center().x, bottom + 1.0),
            Align2::CENTER_TOP,
            *label,
            FontId::monospace(9.0),
            Color32::GRAY,
        );

        // Peak bar (darker), then RMS within it (lighter).
        for (level, light) in [(ch.peak, false), (ch.rms, true)] {
            let db = amp_to_db(level);
            for (lo, hi) in segments {
                if db <= lo {
                    break;
                }
                let r = Rect::from_min_max(
                    Pos2::new(x, y_of(db.min(hi))),
                    Pos2::new(x + bar_w, y_of(lo)),
                );
                painter.rect_filled(r, 0.0, colour(lo, light));
            }
        }
        // Peak-hold marker.
        if ch.hold > 0.0 {
            let y = y_of(amp_to_db(ch.hold));
            painter.line_segment(
                [Pos2::new(x, y), Pos2::new(x + bar_w, y)],
                Stroke::new(2.0, colour(amp_to_db(ch.hold), true)),
            );
        }
        // Clipping indicator.
        let clip = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(bar_w, clip_h));
        painter.rect_filled(
            clip,
            1.0,
            if ch.clipped {
                Color32::RED
            } else {
                Color32::from_gray(50)
            },
        );
    }

    // dB scale.
    for db in [-60.0, -48.0, -36.0, -24.0, -18.0, -12.0, -6.0, -3.0, 0.0] {
        let y = y_of(db);
        painter.line_segment(
            [Pos2::new(x0 - 3.0, y), Pos2::new(x0 - 1.0, y)],
            Stroke::new(1.0, Color32::GRAY),
        );
        painter.text(
            Pos2::new(x0 - 4.0, y),
            Align2::RIGHT_CENTER,
            format!("{db:.0}"),
            FontId::monospace(8.0),
            Color32::GRAY,
        );
    }
}
