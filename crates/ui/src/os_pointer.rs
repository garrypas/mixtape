//! The pointer position straight from the OS.
//!
//! winit doesn't report where files are dropped, and sends no pointer movement while files
//! are dragged over the window, so egui's pointer position is stale during a drop.

use eframe::egui::{Context, Pos2};

/// Pointer position in egui points, relative to the window's content area.
pub fn pointer_pos(ctx: &Context) -> Option<Pos2> {
    let (inner, ppp) = ctx.input(|i| {
        (
            i.viewport().inner_rect,
            i.viewport().native_pixels_per_point,
        )
    });
    let screen = screen_pos(ppp.unwrap_or(1.0))?;
    Some(screen - inner?.min.to_vec2())
}

/// In screen points, origin at the top left of the main screen (egui's convention).
#[cfg(target_os = "macos")]
fn screen_pos(_ppp: f32) -> Option<Pos2> {
    use objc2_app_kit::{NSEvent, NSScreen};
    use objc2_foundation::MainThreadMarker;
    let mtm = MainThreadMarker::new()?;
    let loc = NSEvent::mouseLocation();
    // AppKit measures up from the bottom of the main (first) screen.
    let height = NSScreen::screens(mtm).firstObject()?.frame().size.height;
    Some(Pos2::new(loc.x as f32, (height - loc.y) as f32))
}

#[cfg(windows)]
fn screen_pos(ppp: f32) -> Option<Pos2> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: GetCursorPos writes into the POINT we pass.
    (unsafe { GetCursorPos(&mut p) } != 0).then(|| Pos2::new(p.x as f32 / ppp, p.y as f32 / ppp))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn screen_pos(_ppp: f32) -> Option<Pos2> {
    None
}
