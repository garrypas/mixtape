---
name: plugin-hosting
description: How the app hosts VST3 and Audio Unit plugins on the master channel (scanning, ids, threading, state, latency, editor windows, macOS signing), with the platform details found while building it. Use before changing the plugins crate or the master plugin slots, or when a plugin misbehaves.
---

# Plugin hosting

The `plugins` crate (`crates/plugins/src/`) hosts effects for the master channel's 16 slots. The code is the source of truth; this records why it is the way it is. Findings are from building and testing on macOS 14 with FabFilter (Pro-L 2, Pro-Q 4) and Apple AUs, December 2026. Windows code is compile-checked only.

## Crates

- VST3: `vst3` 0.3 (coupler-rs). Raw bindings generated from the SDK headers; `ComPtr`/`ComRef`/`ComWrapper` from `com-scrape-types`. Interface methods are called directly on a `ComPtr<I>`; host objects are Rust structs implementing `I…Trait` and `Class`, wrapped in `ComWrapper`.
- AU: `objc2-audio-toolbox`, `objc2-core-audio-types`, `objc2-core-foundation`, `objc2-app-kit`, `objc2-core-audio-kit` (generic view), all 0.3 with objc2 0.6.

## Signal chain and latency

- The renderer runs the chain (engine `MasterFx` → ui `ChainFx` → plugins `Chain`) after summing the channels, before the master volume (pre-fader, like Logic's Stereo Out inserts).
- Latency compensation lives in `engine::Renderer`: the mix runs ahead of the output by the chain's latency; on seek the first `latency` plugin output frames are dropped. A latency increase while playing drops more frames; a decrease inserts silence. The latency is checked before each block.
- Pro-L 2 reports 3115 frames at 48 kHz (its default look-ahead plus true-peak oversampling). AUPeakLimiter: 96.

## Threads

- Created, prepared (rate changes), editors opened and settings read on the **main thread**. `Host::sync` swaps the chain's plugin list under its mutex and releases removed plugins on the main thread.
- `Chain::process` runs on the render thread (playback) or the export thread, with the chain mutex held; each backend also has its own processing mutex. Lock order is always chain → backend.
- Export: `Host::offline_chain` makes new instances (offline mode, export rate) from the running plugins' current settings; the export thread hands them back with its result so they're released on the main thread.
- Reset (on seek, which happens on the main thread before playback): VST3 has no reset, so `setProcessing(0)`, `setActive(0)`, then set up and activate again. AU: `AudioUnitReset`.

## VST3 details

- Class ids are stored as 32 hex digits in the SDK's canonical order. On Windows the TUID bytes are laid out like a COM GUID (first three fields little-endian), so bytes 0–3, 4–5 and 6–7 are swapped when converting. This makes projects portable between macOS and Windows.
- Module loading: macOS `CFBundle` + `bundleEntry(CFBundleRef)` + `GetPluginFactory`; Windows `LoadLibraryW(<bundle>/Contents/x86_64-win/<name>.vst3)` (or a single-file DLL) + optional `InitDll`. Modules are never unloaded.
- Effects only: class category `Audio Module Class`, skipping subcategories with `Instrument` but not `Fx`. Bus check: needs an audio input bus.
- Controller: queried from the component (single-component plugins) or created from `getControllerClassId` and connected through `IConnectionPoint` both ways. Host `createInstance` supplies `IMessage` and `IAttributeList` for those connections.
- Edits from the plugin window arrive via `IComponentHandler::performEdit` and are passed to the next `process` as `IParameterChanges` (one point per parameter at offset 0).
- `restartComponent(kLatencyChanged | kIoChanged)` is handled in `Host::poll` by resetting, which re-reads `getLatencySamples`.
- A `ProcessContext` is always passed (some plugins crash without one): playing, sample position, 120 BPM 4/4 (the project has no tempo).
- Saved settings: `"MXV3"`, u32 LE length + component state, u32 LE length + controller state. Restored with `component.setState`, `controller.setComponentState` (same bytes), `controller.setState`.
- Editor: `createView("editor")`, platform type `NSView`/`HWND`, `getSize`, `setFrame(IPlugFrame)`, `attached(contentView/hwnd)`. `resizeView` resizes the window then calls `onSize`; user resizes are polled and passed through `checkSizeConstraint` + `onSize`.

## Audio Unit details

- FabFilter registers its AUs as **music effects (`aumf`)**, not `aufx`, so both types are listed. `AudioComponentFindNext` lists without loading.
- Ids: `"{type:08x}-{subtype:08x}-{manufacturer:08x}"` (hex, because four-char codes can contain spaces). Names come as "Maker: Plugin".
- v2 API (`AudioComponentInstanceNew`), which also runs v3 extensions. Format: 32-bit float, non-interleaved stereo, on input and output scopes; `MaximumFramesPerSlice` 1024; input through `SetRenderCallback`; `OfflineRender` set for export.
- Settings: `kAudioUnitProperty_ClassInfo` as a binary plist; after setting it, `AUParameterListenerNotify(AnyParameter)` so the view refreshes.
- View: `kAudioUnitProperty_CocoaUI` (bundle URL + factory class → `uiViewForAudioUnit:withSize:`), else CoreAudioKit's `AUGenericView` (Apple's AUs have no custom view). AUv3-only views (`requestViewController`) aren't used yet.

## Scanning

- VST3 bundles run arbitrary code when loaded, so each is opened in a child process: the app binary with `--scan-vst3 <bundle>` prints one line `MIXTAPE-SCAN <json>`. Four at a time, 60 s timeout. On this Mac, 119 bundles took 108 s on the first (debug) scan; Reaktor 6 and TheMasker timed out at 30 s. Results are cached per bundle and modification time in `<config>/Mixtape/plugins.json`; "Rescan plugins" ignores the cache.
- Folders: macOS `/Library/Audio/Plug-Ins/VST3`, `~/Library/Audio/Plug-Ins/VST3`; Windows `%CommonProgramFiles%\VST3`, `%LOCALAPPDATA%\Programs\Common\VST3`. Searched four levels deep (vendors use subfolders).

## Windows

- Native editor windows: `NSWindow` at floating level on macOS; a Win32 window owned by the active (main) window on Windows. Closing only hides it; the host notices and drops it.
- macOS hardened runtime refuses to load plugins signed by others unless the app has `com.apple.security.cs.disable-library-validation` ([packaging/macos/entitlements.plist](../../../packaging/macos/entitlements.plist)). Ad-hoc signed builds don't need it.

## Settings and undo

- The running plugin is the truth. The project's copy (`PluginSlot::state`) is refreshed once a second while its window is open, when the window closes, before removing it (so undo restores it), and before save and export. `Editor::set_plugin_state` isn't an undo step; undo/redo keep the current state of slots present in both versions.
- `Host::sync` matches slots by id. Opening another project calls `Plugins::clear` first, so plugins start from the new project's settings.

## Checking

`cargo run -p dj-plugins --example probe -- "<name>"` scans, then for each match: loads it, runs a +12 dBFS sine, prints status, latency, output peak, settings size, and the same for an offline copy.
