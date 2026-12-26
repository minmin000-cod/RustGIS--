//! The HarmonyOS app: the shell ([`crate::shell`]) in a HarmonyOS window, with the system's
//! file picker, position, camera, text fields and secret store asked through the ArkTS half
//! ([`platform::HarmonyPhone`], [`secrets::HarmonySecret`], [`bridge`]).
//!
//! How it starts: `RustGisAbility` loads `pages/Index`, which registers the ArkTS request handler
//! with the N-API shim (`libentry.so`) and calls its `start(filesDir, cacheDir)`. The shim calls
//! [`bridge::rustgis_harmony_start`], which spawns the `rustgis-main` thread running [`main`].
//! Rust never runs on the ArkTS thread, so its synchronous requests through the shim's threadsafe
//! function can block until ArkTS answers without deadlocking the UI.
//!
//! The window is ours ([`host`]): winit 0.30 has no OpenHarmony backend, so instead of eframe's
//! window the shell runs in a loop that draws egui with `egui-wgpu`/wgpu onto the `OHNativeWindow`
//! an ArkUI `XComponent` hands over, with touches forwarded from ArkTS. Everything outside the
//! window — this entry's folders, logging, memory plan, secrets and the whole platform bridge —
//! is the same code the other phones use. See `HARMONYOS-ADAPTATION.md`.

#[expect(unsafe_code, reason = "the C ABI in `bridge` to the N-API shim is necessarily unsafe")]
mod bridge;
mod host;
mod platform;
mod secrets;

use std::path::PathBuf;
use std::sync::Arc;

use crate::shell;

/// `log`'s records, on hilog through the N-API shim (`OH_LOG_Print`, tag `rustgis`).
struct Logger;

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            bridge::log(record.level(), &format!("{}: {}", record.target(), record.args()));
        }
    }

    fn flush(&self) {}
}

/// The app's folders: its sandbox `files` directory (settings, caches, recovery) and `cache`.
struct Folders {
    support: PathBuf,
    _temporary: PathBuf,
}

/// The app's folders, as ArkTS handed them to `start`.
fn folders() -> Option<Folders> {
    let (files, cache) = bridge::paths()?;
    Some(Folders { support: files, _temporary: cache })
}

/// Removes files a previous run staged in `outbox` for ArkTS to copy to a chosen document; the
/// copies are the user's now, and the staged originals would otherwise pile up in app storage.
fn clear_outbox(folders: &Folders) {
    let outbox = folders.support.join("outbox");
    let Ok(entries) = std::fs::read_dir(&outbox) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && std::fs::remove_file(&path).is_err() {
            log::warn!("couldn't remove staged file {}", path.display());
        }
    }
}

/// The HarmonyOS entry point, re-exported as `harmony_main` for `main.rs`; the N-API shim starts
/// it on the `rustgis-main` thread.
pub fn main() {
    static LOGGER: Logger = Logger;
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    let Some(folders) = folders() else {
        log::error!("RustGIS on HarmonyOS started before ArkTS gave it its folders");
        return;
    };
    let made = std::fs::create_dir_all(&folders.support).is_ok() && rustgis_engine::data::dirs::set_root(folders.support.clone());
    clear_outbox(&folders);
    // Files put in the app's `inbox` folder (for instance with `hdc file send` on a debuggable
    // build) are opened once the window is up, as Android opens `adb push`ed files.
    let inbox = folders.support.join("inbox");
    let _ = std::fs::create_dir_all(&inbox);
    // Before anything plans a job: the limits follow what HarmonyOS reports (`hidebug`), with the
    // browser's floors.
    let said = platform::HarmonyPhone::plan_memory();
    // The Asset Store's secrets, through the ArkTS half (an unavailable store leaves them for the
    // session, as a computer without a keychain).
    let secrets: Option<Arc<dyn rustgis_engine::data::secrets::SecretStore>> = bridge::attached().then(|| Arc::new(secrets::HarmonySecret) as _);
    let mut app = shell::front_end(made.then_some(folders.support.as_path()), secrets);
    if !said {
        shell::say_memory_unsaid(&mut app);
    }
    let pushed = shell::pushed(inbox.is_dir().then_some(inbox), &mut app);
    let phone = platform::HarmonyPhone::new();
    let mut prepared = shell::prepare(app, phone, pushed);
    // HarmonyOS PC / 2in1 draws the same desktop interface as the Windows app (title area,
    // ribbon, docked panes, status bar); phones keep the touch interface.
    if bridge::desktop() {
        prepared.use_desktop_interface();
    }
    // Runs until the process ends (`host::run` never returns). The XComponent's surface comes and
    // goes through the bridge; the app's state stays with the shell throughout.
    host::run(prepared);
}