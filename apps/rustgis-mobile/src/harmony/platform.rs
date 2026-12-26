//! The HarmonyOS phone as a [`Platform`]: the system's file picker, position, camera and text
//! fields, asked through the ArkTS handler ([`super::bridge`]).
//!
//! Every request is one synchronous call `(op, arg)` into ArkTS that answers `ok` once the
//! request was accepted, or `err\t<why>` when it wasn't. What happens later (the picked files,
//! the saved project, a position, the text typed) comes back as event lines pushed into
//! [`super::bridge`] and parsed by `rustgis_engine::platform::Event::parse` — the same
//! tab-separated protocol Android's Java half speaks.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::LazyLock;

use egui;

use rustgis_engine::platform::{Event, Platform, TextEntry};
use rustgis_ui_egui::tl;

use super::bridge;
use crate::Queue;

/// Positions kept while RustGIS is out of sight, as on iOS: the oldest go past this.
const MOST_POSITIONS: usize = 200_000;

static EVENTS: LazyLock<Mutex<Queue>> = LazyLock::new(|| Mutex::new(Queue::new(MOST_POSITIONS)));
/// Files `save_file` / `write_back` staged for ArkTS to copy to the user's chosen document.
static STAGED: AtomicU64 = AtomicU64::new(0);

/// The phone on HarmonyOS.
pub struct HarmonyPhone;

impl HarmonyPhone {
    /// The phone, or why the native layer can't be reached: without the N-API shim attached no
    /// request could be answered, so the app says that instead of offering dead controls.
    pub fn new() -> Result<Self, String> {
        if !bridge::attached() {
            return Err(tl!("HarmonyOS native layer isn't attached: the app's ArkTS half didn't load.").to_string());
        }
        Ok(HarmonyPhone)
    }

    /// Tells the engine what HarmonyOS lets the app use (`rustgis_data::memory::set_phone`):
    /// the RSS limit ArkTS reads from `hidebug.getAppMemoryLimit()` stands for the total, and
    /// what is left of it after the app's PSS is the free part, asked again each time a job
    /// plans. Without a report from ArkTS [`crate::shell::MEMORY_UNSAID`] stands in. Returns
    /// whether ArkTS said.
    pub fn plan_memory() -> bool {
        let left = || bridge::memory().map(|(_, available)| available);
        let said = bridge::memory().is_some();
        let taken = if said {
            rustgis_engine::data::memory::set_phone(bridge::memory().map(|(total, _)| total).unwrap_or(0), left)
        } else {
            rustgis_engine::data::memory::set_phone(crate::shell::MEMORY_UNSAID, || None)
        };
        if !taken {
            log::warn!("the memory limits were read before HarmonyOS's were set");
        }
        said
    }

    /// Stages `bytes` under `name` in the app's outbox for ArkTS to copy to the chosen document.
    fn stage(name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
        let (files, _) = bridge::paths().ok_or_else(|| tl!("the app's folders aren't known yet.").to_string())?;
        let outbox = files.join("outbox");
        std::fs::create_dir_all(&outbox).map_err(|e| format!("{e}"))?;
        let clean = std::path::Path::new(name).file_name().and_then(|n| n.to_str()).filter(|n| !n.is_empty()).unwrap_or("file");
        let serial = STAGED.fetch_add(1, Ordering::Relaxed);
        let path = outbox.join(format!("{serial}-{clean}"));
        std::fs::write(&path, bytes).map_err(|e| format!("{e}"))?;
        Ok(path)
    }
}

impl Platform for HarmonyPhone {
    fn pick_files(&self, purpose: &str) -> Result<(), String> {
        bridge::request("pick", purpose)
    }

    fn save_file(&self, name: &str, bytes: Vec<u8>, project: bool) -> Result<(), String> {
        let temp = Self::stage(name, &bytes)?;
        let arg = serde_json::json!({ "name": name, "tempPath": temp.to_string_lossy(), "project": project }).to_string();
        bridge::request("save", &arg)
    }

    fn write_back(&self, document: &str, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        let temp = Self::stage(name, &bytes)?;
        let arg = serde_json::json!({ "document": document, "name": name, "tempPath": temp.to_string_lossy() }).to_string();
        bridge::request("write_back", &arg)
    }

    fn locate(&self, on: bool) -> Result<(), String> {
        bridge::request("locate", if on { "1" } else { "0" })
    }

    fn keep_locating(&self, on: bool) -> Result<(), String> {
        bridge::request("keep_locating", if on { "1" } else { "0" })
    }

    fn take_photo(&self) -> Result<(), String> {
        bridge::request("photo", "")
    }

    fn enters_text(&self) -> bool {
        true
    }

    fn enter_text(&self, entry: &TextEntry) -> Result<(), String> {
        let arg = serde_json::json!({
            "id": entry.id,
            "value": entry.value,
            "label": entry.label,
            "kind": entry.kind.word(),
            "done": entry.done,
        })
        .to_string();
        bridge::request("text", &arg)
    }

    fn take_events(&self) -> Vec<Event> {
        let mut queue = EVENTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        for line in bridge::take_lines() {
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                continue;
            }
            match Event::parse(line) {
                // A position the system gives no accuracy for isn't one RustGIS uses: counted and
                // said when events are taken, as on iOS.
                Event::Position(fix) => match fix.accuracy {
                    Some(accuracy) if accuracy.is_finite() && accuracy >= 0.0 && fix.lon.is_finite() && fix.lat.is_finite() => {
                        queue.add(Event::Position(fix));
                    }
                    _ => queue.reject(),
                },
                other => queue.add(other),
            }
        }
        queue.take()
    }
}

impl crate::shell::Phone for HarmonyPhone {
    fn insets(&self, pixels_per_point: f32) -> Option<(egui::SafeAreaInsets, Option<bool>)> {
        let (left, top, right, bottom, keyboard) = bridge::insets()?;
        // ArkTS reports physical pixels (window.getWindowAvoidArea); egui's points are pixels over
        // its own zoom, as on iOS.
        let points = |edge: i32| (edge.max(0) as f32) / pixels_per_point.max(0.1);
        let edges = egui::SafeAreaInsets(egui::epaint::MarginF32 {
            left: points(left),
            top: points(top),
            right: points(right),
            // The soft keyboard, while it is up, takes the bottom too: what is typed in is kept
            // above it.
            bottom: points(bottom.max(keyboard)),
        });
        Some((edges, Some(keyboard > 0)))
    }

    fn bars_light(&self, light: bool, _frame: &crate::shell::HostFrame<'_>) {
        if let Err(why) = bridge::request("bars_light", if light { "1" } else { "0" }) {
            log::warn!("the system bars' icons weren't restyled: {why}");
        }
    }

    fn busy(&self) -> bool {
        bridge::busy()
    }

    fn picking(&self) -> bool {
        bridge::picking()
    }

    /// The memory report comes from ArkTS on its own timer and when it asks; an idle window looks
    /// again every 5 s as Android's does, so limits and low-memory warnings stay current.
    fn idle_look(&self) -> Option<u64> {
        Some(5000)
    }

    fn copy_text(&self, text: &str) -> Result<(), String> {
        bridge::request("copy_text", text)
    }

    fn takes_back(&self, on: bool) {
        bridge::set_takes_back(on);
        if let Err(why) = bridge::request("takes_back", if on { "1" } else { "0" }) {
            log::warn!("HarmonyOS wasn't told about Back: {why}");
        }
    }

    fn take_back(&self) -> bool {
        bridge::take_back()
    }
}