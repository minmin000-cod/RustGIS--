//! The C ABI between `librustgis_mobile.so` and the ArkTS N-API shim
//! (`harmony/entry/src/main/cpp/harmony_bridge.cpp`).
//!
//! The shim is a plain N-API module (`libentry.so`) that ArkTS imports. At module load it hands
//! Rust a small table of C functions ([`HostApi`]): one calls the synchronous ArkTS handler with
//! `(op, arg)` and returns its answer, one frees that answer, and one writes a line to hilog.
//! Rust calls into ArkTS only through that table, and ArkTS calls into Rust only through the
//! exported `rustgis_harmony_*` functions below, so neither side links against the other's
//! symbols at load time (no circular `DT_NEEDED`).
//!
//! Calls into ArkTS must never come from the ArkTS thread itself: the shim posts the request to
//! its threadsafe function and blocks the calling (native) thread until the handler answers. The
//! Rust render loop runs on its own `rustgis-main` thread, started by [`rustgis_harmony_start`].

use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, OnceLock};
use std::time::Duration;

/// A function the N-API shim exports to Rust: `(op, arg)` in, a NUL-terminated answer out (the
/// caller frees it with [`HostFree`]). Answers start with `ok` on success, or `err\t<reason>`.
pub type HostCall = unsafe extern "C" fn(op: *const c_char, arg: *const c_char) -> *mut c_char;

/// Releases an answer made by [`HostCall`].
pub type HostFree = unsafe extern "C" fn(text: *mut c_char);

/// Writes one line to hilog. `level` uses the hilog constants (3 debug … 6 error).
pub type HostLog = unsafe extern "C" fn(level: c_int, message: *const c_char);

/// The table the shim passes to [`rustgis_harmony_attach`]. Keep it in step with
/// `HarmonyHostApi` in `harmony_bridge.cpp`.
#[repr(C)]
pub struct HostApi {
    pub version: u32,
    pub call: Option<HostCall>,
    pub free: Option<HostFree>,
    pub log: Option<HostLog>,
}

static API: OnceLock<HostApi> = OnceLock::new();
static PATHS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
static LINES: LazyLock<Mutex<VecDeque<String>>> = LazyLock::new(|| Mutex::new(VecDeque::new()));

static BUSY: AtomicBool = AtomicBool::new(false);
static PICKING: AtomicBool = AtomicBool::new(false);
static BACK: AtomicBool = AtomicBool::new(false);
static TAKES_BACK: AtomicBool = AtomicBool::new(false);
static INSETS_KNOWN: AtomicBool = AtomicBool::new(false);
static INSET_LEFT: AtomicI32 = AtomicI32::new(0);
static INSET_TOP: AtomicI32 = AtomicI32::new(0);
static INSET_RIGHT: AtomicI32 = AtomicI32::new(0);
static INSET_BOTTOM: AtomicI32 = AtomicI32::new(0);
static INSET_KEYBOARD: AtomicI32 = AtomicI32::new(0);
static MEM_TOTAL: AtomicU64 = AtomicU64::new(0);
static MEM_AVAILABLE: AtomicU64 = AtomicU64::new(0);

/// Whether the N-API shim has handed over its call table.
pub fn attached() -> bool {
    API.get().is_some_and(|api| api.call.is_some() && api.free.is_some())
}

/// Calls the ArkTS handler and returns its raw answer (`ok…` or `err\t…`).
pub fn call(op: &str, arg: &str) -> Result<String, String> {
    let api = API.get().ok_or_else(|| "the HarmonyOS native layer isn't attached".to_string())?;
    let (Some(call), Some(free)) = (api.call, api.free) else {
        return Err("the HarmonyOS native layer has no call functions".to_string());
    };
    let op = CString::new(op).map_err(|_| "the request name holds a NUL byte".to_string())?;
    let arg = CString::new(arg).map_err(|_| "the request holds a NUL byte".to_string())?;
    // SAFETY: the shim's `harmony_host_call` accepts NUL-terminated UTF-8 strings and returns a
    // malloc'ed NUL-terminated string (or null), which `harmony_host_free` releases. Both are
    // valid for the life of the process, and the call blocks the calling native thread, never the
    // ArkTS thread.
    let raw = unsafe { call(op.as_ptr(), arg.as_ptr()) };
    if raw.is_null() {
        return Err("the HarmonyOS native layer gave no answer".to_string());
    }
    // SAFETY: `raw` is NUL-terminated and owned by us until `free` below; we copy before freeing.
    let answer = unsafe { CStr::from_ptr(raw) }.to_string_lossy().into_owned();
    // SAFETY: `raw` came from the shim's allocator and isn't used again.
    unsafe { free(raw) };
    Ok(answer)
}

/// Calls the handler for a request whose answer is only `ok` or `err\t<why>`.
pub fn request(op: &str, arg: &str) -> Result<(), String> {
    let answer = call(op, arg)?;
    if answer == "ok" || answer.starts_with("ok\t") {
        return Ok(());
    }
    match answer.strip_prefix("err\t") {
        Some(why) if !why.is_empty() => Err(why.to_string()),
        _ => Err(format!("the HarmonyOS native layer refused the request: {answer}")),
    }
}

/// Writes a line to hilog through the shim, when it has attached.
pub fn log(level: log::Level, message: &str) {
    let code: c_int = match level {
        log::Level::Error => 6,
        log::Level::Warn => 5,
        log::Level::Info => 4,
        log::Level::Debug | log::Level::Trace => 3,
    };
    if let Some(api) = API.get()
        && let Some(write) = api.log
        && let Ok(text) = CString::new(message)
    {
        // SAFETY: `write` is the shim's hilog wrapper; it reads the NUL-terminated string only
        // for the duration of the call and may be called from any thread.
        unsafe { write(code, text.as_ptr()) };
    }
}

/// The app's private and cache folders, as ArkTS passed them to `start`.
pub fn paths() -> Option<(PathBuf, PathBuf)> {
    PATHS.get().cloned()
}

/// Drains the event lines ArkTS pushed since the last call, oldest first.
pub fn take_lines() -> Vec<String> {
    let mut lines = LINES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    lines.drain(..).collect()
}

pub fn busy() -> bool {
    BUSY.load(Ordering::Acquire)
}

pub fn picking() -> bool {
    PICKING.load(Ordering::Acquire)
}

/// The window's edge insets in physical pixels: left, top, right, bottom, soft keyboard height.
pub fn insets() -> Option<(i32, i32, i32, i32, i32)> {
    if !INSETS_KNOWN.load(Ordering::Acquire) {
        return None;
    }
    Some((
        INSET_LEFT.load(Ordering::Acquire),
        INSET_TOP.load(Ordering::Acquire),
        INSET_RIGHT.load(Ordering::Acquire),
        INSET_BOTTOM.load(Ordering::Acquire),
        INSET_KEYBOARD.load(Ordering::Acquire),
    ))
}

/// Total memory the app may use and what is free, in bytes, as ArkTS last reported it.
pub fn memory() -> Option<(u64, u64)> {
    let total = MEM_TOTAL.load(Ordering::Acquire);
    (total > 0).then(|| (total, MEM_AVAILABLE.load(Ordering::Acquire)))
}

pub fn set_takes_back(on: bool) {
    TAKES_BACK.store(on, Ordering::Release);
}

/// Whether the system's Back was pressed since the last call while RustGIS takes Back.
pub fn take_back() -> bool {
    TAKES_BACK.load(Ordering::Acquire) && BACK.swap(false, Ordering::AcqRel)
}

/// Hands the shim's call table to Rust. Called once from the N-API module's `Init`.
///
/// # Safety
///
/// `api` must point to a valid, initialized `HarmonyHostApi` whose function pointers stay valid
/// for the life of the process.
#[expect(unsafe_code, reason = "reads the C call table the N-API shim passes in")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustgis_harmony_attach(api: *const HostApi) -> c_int {
    if api.is_null() {
        return -1;
    }
    // SAFETY: the caller (the shim's module `Init`, on the ArkTS thread at load time) passes a
    // pointer to a live `HostApi`; we copy its function pointers out immediately.
    let copy = unsafe { std::ptr::read(api) };
    if copy.version != 1 || copy.call.is_none() || copy.free.is_none() {
        return -2;
    }
    match API.set(copy) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

/// Starts the RustGIS shell on its own `rustgis-main` thread. Called by ArkTS `start()` once the
/// handler is registered. Returns 0 when the thread started, 1 when it had already started, -1
/// when the paths aren't UTF-8 or the thread couldn't be created.
///
/// # Safety
///
/// `files_dir` and `cache_dir` must be valid NUL-terminated UTF-8 strings for the call.
#[expect(unsafe_code, reason = "reads C strings passed across the N-API boundary")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustgis_harmony_start(files_dir: *const c_char, cache_dir: *const c_char) -> c_int {
    if files_dir.is_null() || cache_dir.is_null() {
        return -1;
    }
    // SAFETY: the shim passes the ArkTS strings, NUL-terminated and valid for this call.
    let (Ok(files), Ok(cache)) = (unsafe { CStr::from_ptr(files_dir) }.to_str(), unsafe { CStr::from_ptr(cache_dir) }.to_str()) else {
        return -1;
    };
    if PATHS.set((PathBuf::from(files), PathBuf::from(cache))).is_err() {
        return 1;
    }
    let started = std::thread::Builder::new().name("rustgis-main".into()).spawn(crate::harmony::main);
    match started {
        Ok(_) => 0,
        Err(why) => {
            log::error!("couldn't start the RustGIS thread: {why}");
            -1
        }
    }
}

/// Queues one event line from ArkTS (`picked`, `saved`, `position`, …), parsed later by
/// `rustgis_engine::platform::Event::parse`. Returns the line's length, or -1 when unusable.
///
/// # Safety
///
/// `line` must be a valid NUL-terminated UTF-8 string for the call.
#[expect(unsafe_code, reason = "reads a C string passed across the N-API boundary")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustgis_harmony_push_event(line: *const c_char) -> c_int {
    if line.is_null() {
        return -1;
    }
    // SAFETY: ArkTS strings reach the shim as NUL-terminated UTF-8, valid for this call; we copy.
    let Ok(text) = unsafe { CStr::from_ptr(line) }.to_str() else {
        return -1;
    };
    let len = text.len();
    LINES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push_back(text.to_string());
    wake();
    len as c_int
}

/// Updates the flags the shell asks about each frame. Keys: 1 busy, 2 picking, 3 takes-back.
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_set_state(key: c_int, value: c_int) {
    let on = value != 0;
    match key {
        1 => BUSY.store(on, Ordering::Release),
        2 => PICKING.store(on, Ordering::Release),
        3 => TAKES_BACK.store(on, Ordering::Release),
        other => log::warn!("unknown HarmonyOS state key {other}"),
    }
    wake();
}

/// Updates the window's edge insets (physical pixels) ArkTS read from `window.getWindowAvoidArea`.
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_set_insets(left: c_int, top: c_int, right: c_int, bottom: c_int, keyboard: c_int, known: c_int) {
    INSET_LEFT.store(left.max(0), Ordering::Release);
    INSET_TOP.store(top.max(0), Ordering::Release);
    INSET_RIGHT.store(right.max(0), Ordering::Release);
    INSET_BOTTOM.store(bottom.max(0), Ordering::Release);
    INSET_KEYBOARD.store(keyboard.max(0), Ordering::Release);
    INSETS_KNOWN.store(known != 0, Ordering::Release);
    wake();
}

/// Records that the system's Back was pressed while RustGIS takes Back.
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_press_back() {
    BACK.store(true, Ordering::Release);
    wake();
}

/// Records the memory ArkTS read (`hidebug`): total the app may use and what is free, in bytes.
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_set_memory(total: u64, available: u64) {
    MEM_TOTAL.store(total, Ordering::Release);
    MEM_AVAILABLE.store(available.min(total), Ordering::Release);
    wake();
}

/// Set by the ability when HarmonyOS is destroying the app: the render loop finishes the latest
/// recovery copy and saves prefs, then returns.
static EXIT: AtomicBool = AtomicBool::new(false);

/// Asks the render loop to stop after its current frame and run the shell's exit duties.
pub fn request_exit() {
    EXIT.store(true, Ordering::Release);
    wake();
}

/// Whether [`request_exit`] was called.
pub fn exit_requested() -> bool {
    EXIT.load(Ordering::Acquire)
}

/// ArkTS's ability is being destroyed (`RustGisAbility.onDestroy`): finish and let the process end.
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_exit() {
    request_exit();
}

// ---------------------------------------------------------------------------------------------
// The render host's side: the XComponent's surface, its touches, the screen density and a wake
// signal. ArkTS/C++ writes these while the Rust render thread (`super::host`) reads them.
// ---------------------------------------------------------------------------------------------

/// One touch ArkTS sent, in egui's points (vp on HarmonyOS): `phase` is 0 down, 1 move, 2 up,
/// 3 cancel.
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    pub x: f32,
    pub y: f32,
    pub id: u32,
    pub phase: i32,
}

static TOUCHES: LazyLock<Mutex<VecDeque<Touch>>> = LazyLock::new(|| Mutex::new(VecDeque::new()));

/// One mouse update from ArkTS's `onMouse` (HarmonyOS PC/2in1): `phase` is 0 move (including
/// hover), 1 press, 2 release. Coordinates are vp like touches; `button` is 1 left, 2 right,
/// 3 middle; `modifiers` is the keyboard's last modifier bits (1 Ctrl, 2 Shift, 4 Alt, 8 Meta).
#[derive(Clone, Copy, Debug)]
pub struct Mouse {
    pub x: f32,
    pub y: f32,
    pub phase: i32,
    pub button: i32,
    pub modifiers: i32,
}

/// One hardware key from ArkTS's `onKeyEvent` (HarmonyOS PC/2in1): the HarmonyOS key code, the
/// key's Unicode value (0 when none), pressed (down/up) and modifier bits (1 Ctrl, 2 Shift,
/// 4 Alt, 8 Meta).
#[derive(Clone, Copy, Debug)]
pub struct KeyInput {
    pub key_code: i32,
    pub unicode: u32,
    pub pressed: bool,
    pub modifiers: i32,
}

/// One mouse-wheel / trackpad scroll from ArkTS's `onAxisEvent`, in points (vp).
#[derive(Clone, Copy, Debug)]
pub struct Wheel {
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
}

static MOUSE: LazyLock<Mutex<VecDeque<Mouse>>> = LazyLock::new(|| Mutex::new(VecDeque::new()));
static WHEEL: LazyLock<Mutex<VecDeque<Wheel>>> = LazyLock::new(|| Mutex::new(VecDeque::new()));
static KEYS: LazyLock<Mutex<VecDeque<KeyInput>>> = LazyLock::new(|| Mutex::new(VecDeque::new()));
/// Whether ArkTS said this device is a computer (HarmonyOS PC / 2in1): the shell draws the
/// desktop interface (title area, ribbon, docked panes, status bar) instead of the touch one.
static DESKTOP: AtomicBool = AtomicBool::new(false);
/// Physical pixels per logical point, as ArkTS reports it (`display.densityPixels`).
static DENSITY: AtomicU32 = AtomicU32::new(0);

/// Whether the device is a HarmonyOS PC / 2in1. Set before `start` by ArkTS's `setDesktop`.
pub fn desktop() -> bool {
    DESKTOP.load(Ordering::Acquire)
}

/// Records whether this device is a computer (HarmonyOS PC / 2in1), from ArkTS `deviceInfo`.
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_set_desktop(desktop: c_int) {
    DESKTOP.store(desktop != 0, Ordering::Release);
    wake();
}

/// The wake-up signal between the ArkTS thread and the render thread: every push, touch, state or
/// surface change bumps the generation and wakes the render thread waiting on it.
fn wake_pair() -> &'static (Mutex<u64>, Condvar) {
    static PAIR: OnceLock<(Mutex<u64>, Condvar)> = OnceLock::new();
    PAIR.get_or_init(|| (Mutex::new(0), Condvar::new()))
}

/// Wakes the render thread: something it waits for happened.
pub fn wake() {
    let (lock, ready) = wake_pair();
    let mut generation = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *generation = generation.wrapping_add(1);
    ready.notify_all();
}

/// The wake generation now, to pass to [`wait_wake`].
pub fn wake_generation() -> u64 {
    *wake_pair().0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Waits for a wake after `since`, or until `timeout` passes. Returns the generation seen.
pub fn wait_wake(since: u64, timeout: Duration) -> u64 {
    let (lock, ready) = wake_pair();
    let generation = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let (generation, _) = ready
        .wait_timeout_while(generation, timeout, |seen| *seen == since)
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *generation
}

/// The screen density (physical pixels per logical point); 1.0 until ArkTS says.
pub fn density() -> f32 {
    let bits = DENSITY.load(Ordering::Acquire);
    if bits == 0 { 1.0 } else { f32::from_bits(bits) }
}

/// Updates the screen density from ArkTS. Values that aren't a positive, finite number are
/// ignored.
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_set_density(density: f64) {
    let density = density as f32;
    if density.is_finite() && density > 0.1 {
        DENSITY.store(density.to_bits(), Ordering::Release);
        wake();
    }
}

/// Queues one touch from ArkTS's `onTouch`; coordinates are vp (egui points).
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_touch(x: f64, y: f64, id: c_int, phase: c_int) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    let touch = Touch { x: x as f32, y: y as f32, id: id.max(0) as u32, phase };
    let mut queue = TOUCHES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // A frame that never comes (no surface yet) shouldn't grow the queue without bound.
    if queue.len() >= 1024 {
        queue.pop_front();
    }
    queue.push_back(touch);
    drop(queue);
    wake();
}

/// Drains the touches ArkTS sent since the last frame.
pub fn take_touches() -> Vec<Touch> {
    let mut queue = TOUCHES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    queue.drain(..).collect()
}

/// Queues one mouse update from ArkTS's `onMouse`; coordinates are vp (egui points).
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_mouse(x: f64, y: f64, phase: c_int) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    let event = Mouse { x: x as f32, y: y as f32, phase, button: 1, modifiers: 0 };
    let mut queue = MOUSE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if queue.len() >= 1024 {
        queue.pop_front();
    }
    queue.push_back(event);
    drop(queue);
    wake();
}

/// Queues a mouse button press (phase 1) or release (phase 2) from ArkTS's `onMouse`; `button`
/// is 1 left, 2 right, 3 middle and `modifiers` the keyboard's last modifier bits. Coordinates
/// are vp (egui points).
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_mouse_button(x: f64, y: f64, button: c_int, pressed: c_int, modifiers: c_int) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    let event = Mouse { x: x as f32, y: y as f32, phase: if pressed != 0 { 1 } else { 2 }, button, modifiers };
    let mut queue = MOUSE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if queue.len() >= 1024 {
        queue.pop_front();
    }
    queue.push_back(event);
    drop(queue);
    wake();
}

/// Drains the mouse updates ArkTS sent since the last frame.
pub fn take_mouse() -> Vec<Mouse> {
    let mut queue = MOUSE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    queue.drain(..).collect()
}

/// Queues one scroll/zoom delta from ArkTS's `onAxisEvent`, in vp.
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_wheel(x: f64, y: f64, dx: f64, dy: f64) {
    if !x.is_finite() || !y.is_finite() || !dx.is_finite() || !dy.is_finite() {
        return;
    }
    let event = Wheel { x: x as f32, y: y as f32, dx: dx as f32, dy: dy as f32 };
    let mut queue = WHEEL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if queue.len() >= 256 {
        queue.pop_front();
    }
    queue.push_back(event);
    drop(queue);
    wake();
}

/// Drains the scroll deltas ArkTS sent since the last frame.
pub fn take_wheel() -> Vec<Wheel> {
    let mut queue = WHEEL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    queue.drain(..).collect()
}

/// Queues one hardware key from ArkTS's `onKeyEvent` (HarmonyOS PC / 2in1).
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_key(key_code: c_int, unicode: c_int, pressed: c_int, modifiers: c_int) {
    if key_code < 0 {
        return;
    }
    let event = KeyInput {
        key_code,
        unicode: unicode.max(0) as u32,
        pressed: pressed != 0,
        modifiers,
    };
    let mut queue = KEYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if queue.len() >= 512 {
        queue.pop_front();
    }
    queue.push_back(event);
    drop(queue);
    wake();
}

/// Drains the hardware keys ArkTS sent since the last frame.
pub fn take_keys() -> Vec<KeyInput> {
    let mut queue = KEYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    queue.drain(..).collect()
}

/// The XComponent's surface, as ArkTS/C++ last handed it over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface {
    /// The `OHNativeWindow*`, kept alive by the C++ shim until it asks for release.
    pub window: usize,
    pub width: u32,
    pub height: u32,
    /// Changes whenever ArkTS reports a new surface or a new size.
    pub generation: u64,
}

struct SurfaceState {
    window: usize,
    width: u32,
    height: u32,
    generation: u64,
    /// C++ asked the render thread to drop its wgpu surface because the window is going.
    release: bool,
    /// The render thread dropped the wgpu surface: C++ may destroy the window now.
    released: bool,
}

static SURFACE: LazyLock<Mutex<SurfaceState>> = LazyLock::new(|| {
    Mutex::new(SurfaceState { window: 0, width: 0, height: 0, generation: 0, release: false, released: false })
});

fn surface_ready() -> &'static Condvar {
    static READY: OnceLock<Condvar> = OnceLock::new();
    READY.get_or_init(Condvar::new)
}

/// The surface the render thread should draw to, or `None` while there is none (or it is being
/// released).
pub fn current_surface() -> Option<Surface> {
    let surface = SURFACE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    (surface.window != 0 && !surface.release).then_some(Surface {
        window: surface.window,
        width: surface.width,
        height: surface.height,
        generation: surface.generation,
    })
}

/// Whether the C++ shim asked the render thread to drop the wgpu surface for its window.
pub fn surface_release_requested() -> bool {
    SURFACE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).release
}

/// The render thread dropped the wgpu surface: the C++ shim waiting in
/// [`rustgis_harmony_surface_destroyed`] may destroy the native window.
pub fn mark_surface_released() {
    let mut surface = SURFACE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    surface.released = true;
    surface_ready().notify_all();
}

/// ArkTS's XComponent was created (`onSurfaceCreated` + the first `onSurfaceChanged`): attaches
/// the `OHNativeWindow*` C++ made from the surface id. Returns 0 on success, -1 for a null window
/// or an empty size. Called on the ArkTS thread through the N-API shim.
///
/// # Safety
///
/// `window` must be a live `OHNativeWindow*` that the shim keeps alive until it calls
/// [`rustgis_harmony_surface_destroyed`].
#[expect(unsafe_code, reason = "the shim passes the OHNativeWindow pointer C++ created")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustgis_harmony_surface_created(window: *mut c_void, width: c_int, height: c_int) -> c_int {
    if window.is_null() || width <= 0 || height <= 0 {
        return -1;
    }
    let mut surface = SURFACE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    surface.window = window as usize;
    surface.width = width as u32;
    surface.height = height as u32;
    surface.generation = surface.generation.wrapping_add(1);
    surface.release = false;
    surface.released = false;
    drop(surface);
    log::info!("HarmonyOS surface attached: {}x{} ({}x)", width, height, density());
    wake();
    0
}

/// The XComponent's surface changed size: the render thread reconfigures its wgpu surface.
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_surface_resized(width: c_int, height: c_int) {
    if width <= 0 || height <= 0 {
        return;
    }
    let mut surface = SURFACE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if surface.window == 0 {
        return;
    }
    if surface.width != width as u32 || surface.height != height as u32 {
        surface.width = width as u32;
        surface.height = height as u32;
        drop(surface);
        wake();
    }
}

/// ArkTS's XComponent is going away: asks the render thread to drop its wgpu surface and waits
/// (briefly) until it has, so C++ can destroy the native window safely. Called on the ArkTS
/// thread; returns 0 when released (or nothing was attached), 1 when the wait timed out.
#[unsafe(no_mangle)]
pub extern "C" fn rustgis_harmony_surface_destroyed() -> c_int {
    let mut surface = SURFACE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if surface.window == 0 {
        return 0;
    }
    surface.release = true;
    surface.released = false;
    drop(surface);
    wake();
    let surface = SURFACE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let (mut surface, _) = surface_ready()
        .wait_timeout_while(surface, Duration::from_millis(3000), |state| !state.released)
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !surface.released {
        log::error!("the HarmonyOS render thread didn't release its surface within 3 s");
    }
    let released = surface.released;
    surface.window = 0;
    surface.width = 0;
    surface.height = 0;
    surface.release = false;
    surface.released = false;
    drop(surface);
    wake();
    i32::from(!released)
}