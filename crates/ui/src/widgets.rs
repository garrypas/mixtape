//! Custom widgets: mixer knob and level meter. Drawing only; no business logic.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

use dj_core::LaneRange;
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

/// A rotary knob. Drag up/down to change; double-click to return to 0.
/// Snaps to 0 dB near the centre notch. Returns the response and a new value if changed.
pub fn knob(ui: &mut Ui, label: &str, range: &LaneRange, value: f64) -> (Response, Option<f64>) {
    let size = Vec2::new(52.0, 66.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let span = range.max - range.min;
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
        let raw = range.clamp(raw - dy * span / 160.0 * fine);
        ui.data_mut(|d| d.insert_temp(raw_id, raw));
        // Detent width: about 5% of the knob's travel either side of the default.
        new = Some(range.snap(raw, span * 0.05));
    }
    if resp.double_clicked() {
        new = Some(range.default);
    }
    let shown = new.unwrap_or(value);

    let painter = ui.painter_at(rect);
    let centre = Pos2::new(rect.center().x, rect.top() + 24.0);
    let r = 17.0;
    let visuals = ui.style().interact(&resp);
    painter.circle_filled(centre, r, Color32::from_gray(45));
    painter.circle_stroke(centre, r, visuals.fg_stroke);

    // Arc from −135° to +135°, filled from the zero point (or the minimum for volume) to the value.
    let frac = |v: f64| ((v - range.min) / span) as f32;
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
    painter.line_segment(
        [centre, centre + Vec2::angled(a) * (r - 3.0)],
        Stroke::new(2.5, Color32::WHITE),
    );

    painter.text(
        Pos2::new(rect.center().x, rect.top() + 2.0),
        Align2::CENTER_TOP,
        label,
        FontId::proportional(10.0),
        ui.visuals().weak_text_color(),
    );
    painter.text(
        Pos2::new(rect.center().x, rect.bottom()),
        Align2::CENTER_BOTTOM,
        fmt_db(range, shown),
        FontId::monospace(10.0),
        ui.visuals().text_color(),
    );
    let resp = resp.on_hover_text("Drag up/down (Shift = fine). Double-click for 0 dB.");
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

/// Stereo horizontal level meter, styled after Audacity's playback meter.
pub fn level_meter(ui: &mut Ui, meter: &Meter, width: f32) {
    let bar_h = 9.0;
    let scale_h = 12.0;
    let clip_w = 10.0;
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(width, bar_h * 2.0 + 3.0 + scale_h),
        Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    let bars_w = width - clip_w - 18.0;
    let x0 = rect.left() + 14.0;
    let x_of =
        |db: f64| x0 + (((db - METER_MIN_DB) / -METER_MIN_DB).clamp(0.0, 1.0) as f32) * bars_w;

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
        let y = rect.top() + i as f32 * (bar_h + 3.0);
        let bar = Rect::from_min_max(Pos2::new(x0, y), Pos2::new(x0 + bars_w, y + bar_h));
        painter.text(
            Pos2::new(rect.left() + 2.0, bar.center().y),
            Align2::LEFT_CENTER,
            *label,
            FontId::monospace(9.0),
            Color32::GRAY,
        );
        painter.rect_filled(bar, 1.0, Color32::from_gray(30));

        // Peak bar (darker), then RMS within it (lighter).
        for (level, light) in [(ch.peak, false), (ch.rms, true)] {
            let db = amp_to_db(level);
            for (lo, hi) in segments {
                if db <= lo {
                    break;
                }
                let r = Rect::from_min_max(
                    Pos2::new(x_of(lo), y),
                    Pos2::new(x_of(db.min(hi)), y + bar_h),
                );
                painter.rect_filled(r, 0.0, colour(lo, light));
            }
        }
        // Peak-hold marker.
        if ch.hold > 0.0 {
            let x = x_of(amp_to_db(ch.hold));
            painter.line_segment(
                [Pos2::new(x, y), Pos2::new(x, y + bar_h)],
                Stroke::new(2.0, colour(amp_to_db(ch.hold), true)),
            );
        }
        // Clipping indicator.
        let clip = Rect::from_min_size(Pos2::new(x0 + bars_w + 3.0, y), Vec2::new(clip_w, bar_h));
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
    let y = rect.top() + 2.0 * (bar_h + 3.0);
    for db in [-60.0, -48.0, -36.0, -24.0, -12.0, -6.0, 0.0] {
        let x = x_of(db);
        painter.line_segment(
            [Pos2::new(x, y - 2.0), Pos2::new(x, y + 1.0)],
            Stroke::new(1.0, Color32::GRAY),
        );
        painter.text(
            Pos2::new(x, y + 1.0),
            Align2::CENTER_TOP,
            format!("{db:.0}"),
            FontId::monospace(8.0),
            Color32::GRAY,
        );
    }
}
