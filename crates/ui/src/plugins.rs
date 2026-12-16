//! The master channel's plugin slots: the slot list beside the master level, the plugin picker,
//! and keeping the running plugins in step with the project.

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use eframe::egui::{self, RichText};

use dj_core::{MAX_PLUGIN_SLOTS, PluginRef, PluginSlot, SlotId};
use dj_engine::MasterFx;
use dj_plugins::{Host, PluginInfo, SlotStatus};

use crate::App;
use crate::audio::ChainFx;

/// Width of a slot's name button.
const SLOT_W: f32 = 118.0;

pub struct Plugins {
    pub host: Host,
    /// The slots the host was last brought in line with: (id, plugin, bypass).
    synced: Vec<(SlotId, PluginRef, bool)>,
    scan: Option<mpsc::Receiver<Vec<PluginInfo>>>,
    /// The bundle the running scan is opening.
    scan_status: Arc<Mutex<String>>,
    /// Text typed into the picker's search field.
    search: String,
}

/// Drag payload: a slot being dragged to a new place in the chain, from its position.
struct SlotDrag(SlotId, usize);

impl Plugins {
    /// Starts with the plugins found last time, and looks for new ones in the background.
    pub fn new(ctx: &egui::Context) -> Self {
        let mut p = Plugins {
            host: Host::new(dj_plugins::cached_plugins()),
            synced: Vec::new(),
            scan: None,
            scan_status: Arc::default(),
            search: String::new(),
        };
        p.start_scan(ctx, false);
        p
    }

    /// Look for plugins on a background thread (only new or changed ones, unless `all`).
    fn start_scan(&mut self, ctx: &egui::Context, all: bool) {
        if self.scan.is_some() {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let status = self.scan_status.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let found = dj_plugins::scan(&exe, all, &|name| {
                *status.lock().unwrap() = name.to_string();
            });
            let _ = tx.send(found);
            ctx.request_repaint();
        });
        self.scan = Some(rx);
    }

    /// Release every running plugin (another project is being opened).
    pub fn clear(&mut self) {
        self.host.sync(&[]);
        self.synced.clear();
    }
}

fn label(info: &PluginInfo) -> String {
    format!("{} ({})", info.plugin.name, info.plugin.format.label())
}

impl App {
    /// Every frame: pick up a finished scan, follow the project's slots, and read back the
    /// settings of plugins whose windows are open.
    pub fn update_plugins(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.plugins.scan
            && let Ok(found) = rx.try_recv()
        {
            self.plugins.scan = None;
            self.plugins.host.set_catalog(found);
            // Slots whose plugin wasn't found get another try.
            self.plugins.synced.clear();
        }
        self.sync_plugins();
        for id in self.plugins.host.poll() {
            if let Some(state) = self.plugins.host.state(id) {
                self.editor.set_plugin_state(id, state);
            }
        }
        if self.plugins.host.any_editor_open() || self.plugins.scan.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn sync_plugins(&mut self) {
        let slots = &self.editor.project().master_plugins;
        let now: Vec<_> = slots
            .iter()
            .map(|s| (s.id, s.plugin.clone(), s.bypass))
            .collect();
        if now != self.plugins.synced {
            self.plugins.host.sync(slots);
            self.plugins.synced = now;
        }
    }

    /// Copy every running plugin's current settings into the project (before saving or
    /// exporting).
    pub fn refresh_plugin_states(&mut self) {
        let ids: Vec<SlotId> = self
            .editor
            .project()
            .master_plugins
            .iter()
            .map(|s| s.id)
            .collect();
        for id in ids {
            self.refresh_plugin_state(id);
        }
    }

    fn refresh_plugin_state(&mut self, id: SlotId) {
        if let Some(state) = self.plugins.host.state(id) {
            self.editor.set_plugin_state(id, state);
        }
    }

    /// The master plugins for playback, prepared for the output device's rate.
    pub fn master_fx(&mut self) -> Option<Box<dyn MasterFx>> {
        self.sync_plugins();
        if let Some(rate) = dj_engine::output_rate() {
            self.plugins.host.set_rate(rate);
        }
        Some(Box::new(ChainFx(self.plugins.host.chain())))
    }

    /// Separate copies of the master plugins for exporting at `rate`.
    pub fn export_fx(&mut self, rate: u32) -> Option<Box<dyn MasterFx>> {
        self.refresh_plugin_states();
        let slots = &self.editor.project().master_plugins;
        if slots.iter().all(|s| s.bypass) {
            return None;
        }
        let chain = self.plugins.host.offline_chain(slots, rate);
        Some(Box::new(ChainFx(chain)))
    }

    /// The master channel's plugin slots, beside its level meter.
    pub fn plugin_slots(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Plugins").strong());
        let slots = self.editor.project().master_plugins.clone();
        let rows: Vec<egui::Rect> = slots
            .iter()
            .enumerate()
            .map(|(i, slot)| self.plugin_slot(ui, i, slot, slots.len()))
            .collect();
        self.drag_slots(ui, &rows);
        if slots.len() < MAX_PLUGIN_SLOTS {
            ui.menu_button(RichText::new("＋").weak(), |ui| {
                self.plugin_picker(ui, slots.len())
            })
            .response
            .on_hover_text("Add a plugin to the master channel");
        }
    }

    /// Reorder by drag and drop: while a slot is dragged, a line shows where it will go;
    /// releasing moves it there (one undo step).
    fn drag_slots(&mut self, ui: &mut egui::Ui, rows: &[egui::Rect]) {
        let ctx = ui.ctx().clone();
        let Some(drag) = egui::DragAndDrop::payload::<SlotDrag>(&ctx) else {
            return;
        };
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
            return;
        };
        let Some(pos) = ctx.pointer_latest_pos() else {
            return;
        };
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        // Insertion point: before the first row whose middle is below the pointer.
        let to = rows.iter().filter(|r| r.center().y < pos.y).count();
        let y = match to {
            0 => first.top() - 1.0,
            n if n == rows.len() => last.bottom() + 1.0,
            n => (rows[n - 1].bottom() + rows[n].top()) / 2.0,
        };
        let x = first.left()..=first.left().max(last.right());
        ui.painter()
            .hline(x, y, egui::Stroke::new(2.0, ui.visuals().selection.bg_fill));
        if ctx.input(|i| i.pointer.any_released()) {
            egui::DragAndDrop::clear_payload(&ctx);
            let SlotDrag(id, from) = *drag;
            // Its place once it's taken out of the list.
            let to = if to > from { to - 1 } else { to };
            if to != from {
                let _ = self.editor.move_plugin(id, to);
            }
        }
    }

    /// One slot's row. Returns its area, for drag and drop.
    fn plugin_slot(
        &mut self,
        ui: &mut egui::Ui,
        i: usize,
        slot: &PluginSlot,
        count: usize,
    ) -> egui::Rect {
        let status = self.plugins.host.status(slot.id);
        let failed = match &status {
            Some(SlotStatus::Failed(e)) => Some(e.clone()),
            _ => None,
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let dragging =
                egui::DragAndDrop::payload::<SlotDrag>(ui.ctx()).is_some_and(|d| d.0 == slot.id);
            if dragging {
                ui.set_opacity(0.4);
            }
            let on = !slot.bypass;
            let power =
                ui.selectable_label(on, "⏻")
                    .on_hover_text(if on { "Bypass" } else { "Switch on" });
            if power.clicked() {
                let _ = self.editor.set_plugin_bypass(slot.id, on);
            }
            let mut text = RichText::new(&slot.plugin.name);
            if failed.is_some() {
                text = text.color(ui.visuals().error_fg_color).strikethrough();
            } else if slot.bypass {
                text = text.weak();
            }
            let open = self.plugins.host.editor_open(slot.id);
            let resp = ui.add(
                egui::Button::new(text)
                    .truncate()
                    .selected(open)
                    .min_size(egui::vec2(SLOT_W, 0.0))
                    .sense(egui::Sense::click_and_drag()),
            );
            if resp.drag_started() {
                resp.dnd_set_drag_payload(SlotDrag(slot.id, i));
            }
            let mut tip = format!(
                "{} · {} ({})",
                slot.plugin.name,
                slot.plugin.vendor,
                slot.plugin.format.label()
            );
            match &failed {
                Some(e) => tip += &format!("\n{e} Its settings are kept."),
                None => tip += "\nClick to open · drag to reorder · right-click for more",
            }
            let resp = resp.on_hover_text(tip);
            if resp.clicked() && failed.is_none() {
                if open {
                    self.plugins.host.close_editor(slot.id);
                } else if let Err(e) = self.plugins.host.open_editor(slot.id) {
                    self.alert = Some(e);
                }
            }
            resp.context_menu(|ui| {
                if failed.is_none() && ui.button("Open").clicked() {
                    if let Err(e) = self.plugins.host.open_editor(slot.id) {
                        self.alert = Some(e);
                    }
                    ui.close();
                }
                let bypass = if slot.bypass { "Switch on" } else { "Bypass" };
                if ui.button(bypass).clicked() {
                    let _ = self.editor.set_plugin_bypass(slot.id, !slot.bypass);
                    ui.close();
                }
                ui.separator();
                if i > 0 && ui.button("Move up").clicked() {
                    let _ = self.editor.move_plugin(slot.id, i - 1);
                    ui.close();
                }
                if i + 1 < count && ui.button("Move down").clicked() {
                    let _ = self.editor.move_plugin(slot.id, i + 1);
                    ui.close();
                }
                ui.separator();
                if ui.button("Remove").clicked() {
                    // Undo brings it back with the settings it has now.
                    self.refresh_plugin_state(slot.id);
                    let _ = self.editor.remove_plugin(slot.id);
                    ui.close();
                }
            });
        })
        .response
        .rect
    }

    /// Menu contents for choosing a plugin to insert at `index`: by maker, or by searching.
    fn plugin_picker(&mut self, ui: &mut egui::Ui, index: usize) {
        ui.set_min_width(220.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.plugins.search)
                .hint_text("Search")
                .desired_width(200.0),
        );
        let catalog = self.plugins.host.catalog();
        let query = self.plugins.search.trim().to_lowercase();
        let mut chosen: Option<PluginRef> = None;
        if catalog.is_empty() {
            ui.label(RichText::new("No plugins found yet.").weak());
        } else if query.is_empty() {
            let mut vendors: Vec<&str> = catalog.iter().map(|i| i.plugin.vendor.as_str()).collect();
            vendors.dedup();
            for v in vendors {
                ui.menu_button(if v.is_empty() { "Other" } else { v }, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(480.0)
                        .show(ui, |ui| {
                            for info in catalog.iter().filter(|i| i.plugin.vendor == v) {
                                if ui.button(label(info)).clicked() {
                                    chosen = Some(info.plugin.clone());
                                }
                            }
                        });
                });
            }
        } else {
            let found: Vec<&PluginInfo> = catalog
                .iter()
                .filter(|i| {
                    i.plugin.name.to_lowercase().contains(&query)
                        || i.plugin.vendor.to_lowercase().contains(&query)
                })
                .collect();
            if found.is_empty() {
                ui.label(RichText::new("No plugins match.").weak());
            }
            egui::ScrollArea::vertical()
                .max_height(400.0)
                .show(ui, |ui| {
                    for info in found {
                        let text = format!("{} — {}", label(info), info.plugin.vendor);
                        if ui.button(text).clicked() {
                            chosen = Some(info.plugin.clone());
                        }
                    }
                });
        }
        ui.separator();
        if self.plugins.scan.is_some() {
            let status = self.plugins.scan_status.lock().unwrap().clone();
            ui.label(
                RichText::new(format!("Looking for plugins… {status}"))
                    .weak()
                    .small(),
            );
        } else if ui
            .button("Rescan plugins")
            .on_hover_text("Look for plugins again, including ones that were skipped")
            .clicked()
        {
            let ctx = ui.ctx().clone();
            self.plugins.start_scan(&ctx, true);
        }
        let Some(plugin) = chosen else { return };
        ui.close();
        self.plugins.search.clear();
        let added = self.editor.insert_plugin(index, plugin, Vec::new());
        match added {
            Ok(id) => {
                // Like Logic: a new plugin opens its window.
                self.sync_plugins();
                match self.plugins.host.status(id) {
                    Some(SlotStatus::Failed(e)) => self.alert = Some(e),
                    _ => {
                        let _ = self.plugins.host.open_editor(id);
                    }
                }
            }
            Err(e) => self.alert = Some(e.to_string()),
        }
    }
}
