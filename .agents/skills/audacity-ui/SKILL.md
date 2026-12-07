---
name: audacity-ui
description: How Audacity's UI behaves (clips, tracks, waveform display, zoom, timeline, transport, level meters, undo/redo, import). Use when AGENTS.md says a feature should work "like Audacity", or when designing timeline, waveform, meter or clip-editing UI.
---

# Audacity UI reference

Reference for features that AGENTS.md describes by analogy to Audacity. Facts come from the Audacity 3.x manual (manual.audacityteam.org), read on 2026-12-06. Source pages are listed per section.

**AGENTS.md always wins.** Where this app differs from Audacity, follow AGENTS.md. Known differences are listed at the end.

## Clips

Source: `man/audacity_tracks_and_clips.html`, `man/audio_tracks.html`

- All audio lives in clips. A track holds one or more clips.
- **Visuals:** a clip has rounded top corners marking its start and end. A light **clip-handle bar** across the top shows the clip name. The clip body shows the waveform.
- **Move:** drag the clip-handle bar. Yellow boundary snap guides appear when a clip edge lines up with clip edges on other tracks.
- **Move between tracks:** drag the clip-handle onto another track. There must be room: a clip can't be dropped into a gap smaller than itself.
- **Neighbours:** by default, editing a clip does not move other clips ("Editing a clip can move other clips" is off). An operation that doesn't fit fails rather than pushing clips along.
- **Trim:** drag near the upper corner of a clip's left or right edge. Trimmed audio is hidden, not deleted, and is not played or exported. It can be revealed again by dragging the edge back.
- **Split:** Edit > Audio Clips > Split, or right-click > Split clip. Splits at the cursor (or at the selection edges). **Join** reverses it.
- **Select:** clicking in the waveform selects the clip. Double-click selects the whole clip.
- **Speed:** Alt-drag the upper corner of an edge to change speed (pitch changes with it). Right-click > Pitch and Speed sets exact values.
- **Context menu** (right-click the clip body): Cut, Copy, Paste, Split/Join, Rename, Pitch and Speed, Render.
- Navigate clips: Alt+, (previous) and Alt+. (next).

## Tracks

Source: `man/audio_tracks.html`

- Layout, left to right: **Track Control Panel** (TCP), vertical scale, waveform area.
- TCP holds: track name/dropdown, Mute, Solo, gain slider, pan slider.
- Track-level settings (gain, pan, effects) apply to every clip on the track.
- Stereo tracks: left channel on top, right channel below.
- Track height is resized by dragging the boundary between tracks. Esc cancels the drag.

## Waveform display

Source: `man/audacity_waveform.html`, `man/audio_tracks.html`

- Default vertical scale is linear, +1.0 (top) to −1.0 (bottom), centred on zero. A dB (logarithmic) scale is available from the vertical scale's right-click menu.
- A peak of ±0.5 is about −6 dB.
- **Peak and RMS:** when RMS display is on, each pixel column draws two blues: darker for the peak, lighter for the RMS average, inside it. When zoomed in far enough, only the peak line remains. Individual sample dots appear at very high zoom (about 12x).
- **Clipping:** clipped regions can be shown as vertical red lines (off by default).

## Zoom

Source: `man/zooming.html`

- **Zoom In** doubles the zoom level. **Zoom Out** halves it. **Zoom Normal** shows roughly 5–10 seconds across the window.
- **Zoom to Selection** fits the selection to the window. **Fit Project to Width** fits the whole project.
- **Zoom Toggle** switches between two presets (default: normal zoom and 4 pixels per sample).
- Shortcuts (Cmd on Mac): Zoom In Ctrl+1, Zoom Normal Ctrl+2, Zoom Out Ctrl+3, Zoom to Selection Ctrl+E, Fit to Width Ctrl+F, Fit to Height Ctrl+Shift+F, Zoom Toggle Shift+Z.
- **Mouse wheel:** Ctrl+scroll zooms (up = in). Zoom anchors on the pointer. If the pointer is outside the selection, zoom anchors on the nearest selection edge instead.
- Projects save and restore their zoom level.

## Timeline (ruler)

Source: `man/timeline.html`

- Shows time from zero, in minutes and seconds by default.
- Markers: a black vertical line for the edit cursor (where playback starts), a green triangle for the playback position.
- **Click the timeline** to start playback from that point (Quick-Play).
- **Drag on the timeline** to create or move a loop region.
- Option to scroll the view to follow the playhead (on by default). **Continuous scrolling** (off by default) pins the playhead in the centre and moves the waveform under it.

## Transport

Source: `man/transport_toolbar.html`

- **Play** (Space): plays from the edit cursor. If there's a selection, only the selection plays.
- Pressing Play while playing or paused restarts from the cursor.
- **Pause:** click to pause, click again to resume from the same point.
- **Stop** (Space): stops immediately and cancels any pause.
- **Skip to Start** (Home) and **Skip to End** (End) move the cursor.
- **Loop** (L) toggles looping of the loop region.

## Level meter

Source: `man/meter_toolbar.html`

- Separate recording and playback meters. The playback meter shows the mix level after track gains, which is what an export would measure.
- **Scale:** dB by default (0 dB = clipping point), or linear (max 1.0). Horizontal by default, vertical when the meter is taller than it is wide.
- **Readings:**
  - **Current peak:** the end of the main bar.
  - **RMS:** a lighter shade within the bar.
  - **Recent peak:** a line marking the highest peak in the last few seconds. Cleared when playback stops.
  - **Maximum peak:** a blue line. Kept after stop, reset at the next playback session.
  - **Clipping:** a red block at the end of the channel, shown once 4 or more consecutive samples exceed the maximum. Stays lit for the session.
- **Colours (gradient style, default):** green, then yellow towards −6 dB, then warning colours approaching 0 dB.
- The refresh rate is adjustable. Too high a rate can cause audio dropouts on slow machines.

## Undo / redo

Source: `man/undo_redo_and_history.html`

- Undo: Ctrl+Z / Cmd+Z. Redo: Ctrl+Y (Windows), Cmd+Shift+Z (Mac).
- Unlimited undo back to the start of the session.
- A new action after undoing discards the redo steps.
- Not undoable: save, export, selection, cursor position, preferences.
- **History window** lists every action. Selecting one jumps straight to that state.
- History lasts while the project is open. Saving doesn't clear it; closing does.

## Import

Source: `man/file_menu_import.html`, `man/file_menu.html`

- File > Import > Audio (Ctrl+Shift+I) always adds each file as a new track.
- Files can also be dragged into the project window. The manual doesn't detail the per-file drop behaviour.

## Differences in this app (from AGENTS.md)

- There are exactly 2 tracks. Files are dropped onto track 1 or track 2; they don't create new tracks.
- A drop or move that would overlap a clip on the same track is refused. Clips never push other clips along.
- No snapping to beats or clip edges. Precise positioning comes from zooming in.
- Tempo is set per clip by typing a target BPM, not by Alt-dragging clip edges.
- Volume and EQ are per track and automated, with a 0 dB snap point.
- The output meter needs: dB scale, peak bar with RMS within it, a peak-hold marker, and a clipping indicator.

## Gaps

The manual pages read didn't state the meter's default refresh rate, the minimum of the dB scale, or how long "recent peak" is held. AGENTS.md uses 30 updates per second, −60 dB and about 3 seconds. These are believed to be Audacity's defaults but were not confirmed by the manual. Pick sensible values and record them in AGENTS.md.
