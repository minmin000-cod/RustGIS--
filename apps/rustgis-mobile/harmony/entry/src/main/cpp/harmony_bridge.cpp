// The N-API module RustGIS's ArkTS half imports as `libentry.so`. It is a thin, synchronous
// bridge to `librustgis_mobile.so` (the Rust shell):
//
//  * ArkTS calls `setHandler(handler)` with a synchronous `(op, arg) => string` dispatcher, then
//    `start(filesDir, cacheDir)`.
//  * `start` calls Rust's `rustgis_harmony_start`, which spawns the `rustgis-main` thread.
//  * That thread calls back through `harmony_host_call`; the shim posts the request to the
//    threadsafe function above and blocks the native thread until the ArkTS handler answers.
//  * ArkTS reports asynchronous results with `pushEvent(line)` (tab-separated, the same protocol
//    as Android's Java half), and window state with `setBusy` / `setInsets` / `pressBack` /
//    `setMemory`.
//
// No ArkTS API is touched off the ArkTS thread: `CallJs` runs only on it (the threadsafe function's
// callback), and the exported `*Napi` functions are entered only from ArkTS.

#include "napi/native_api.h"

#include <hilog/log.h>
#include <native_window/external_window.h>

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string>
#include <unordered_map>

extern "C" {
// Implemented in apps/rustgis-mobile/src/harmony/bridge.rs.
int32_t rustgis_harmony_attach(const void* api);
int32_t rustgis_harmony_start(const char* files_dir, const char* cache_dir);
int32_t rustgis_harmony_push_event(const char* line);
void rustgis_harmony_set_state(int32_t key, int32_t value);
void rustgis_harmony_set_insets(int32_t left, int32_t top, int32_t right, int32_t bottom, int32_t keyboard, int32_t known);
void rustgis_harmony_press_back(void);
void rustgis_harmony_set_memory(uint64_t total, uint64_t available);
// The render host's surface, touches and density (src/harmony/bridge.rs, used by host.rs).
int32_t rustgis_harmony_surface_created(void* window, int32_t width, int32_t height);
void rustgis_harmony_surface_resized(int32_t width, int32_t height);
int32_t rustgis_harmony_surface_destroyed(void);
void rustgis_harmony_touch(double x, double y, int32_t id, int32_t phase);
void rustgis_harmony_mouse(double x, double y, int32_t phase);
void rustgis_harmony_mouse_button(double x, double y, int32_t button, int32_t pressed, int32_t modifiers);
void rustgis_harmony_wheel(double x, double y, double dx, double dy);
void rustgis_harmony_key(int32_t key_code, int32_t unicode, int32_t pressed, int32_t modifiers);
void rustgis_harmony_set_desktop(int32_t desktop);
void rustgis_harmony_set_density(double density);
void rustgis_harmony_exit(void);
}

namespace {

constexpr uint32_t kHostApiVersion = 1;
constexpr int kStateBusy = 1;
constexpr int kStatePicking = 2;
constexpr int kStateTakesBack = 3;

// Mirrors `HostApi` in src/harmony/bridge.rs (same order, same layout).
struct HarmonyHostApi {
    uint32_t version;
    char* (*call)(const char* op, const char* arg);
    void (*free_text)(char* text);
    void (*log)(int32_t level, const char* message);
};

struct PendingCall {
    std::mutex mutex;
    std::condition_variable cv;
    std::string result;
    bool done = false;
};

struct CallPayload {
    uint64_t id;
    std::string op;
    std::string arg;
};

std::mutex g_pending_mutex;
std::unordered_map<uint64_t, PendingCall*> g_pending;
std::atomic<uint64_t> g_next_id{1};

std::mutex g_tsfn_mutex;
napi_threadsafe_function g_tsfn = nullptr;

// The XComponent's native window. ArkTS hands over the surface id; we turn it into an
// OHNativeWindow* that Rust's wgpu host renders into (via raw-window-handle's OhosNdk handle).
// Only touched on the ArkTS thread (NAPI calls), serialised by this mutex.
std::mutex g_surface_mutex;
OHNativeWindow* g_window = nullptr;

char* DupString(const std::string& text)
{
    char* out = static_cast<char*>(std::malloc(text.size() + 1));
    if (out == nullptr) {
        return nullptr;
    }
    std::memcpy(out, text.c_str(), text.size() + 1);
    return out;
}

std::string ArgToUtf8(napi_env env, napi_value value)
{
    napi_valuetype type = napi_undefined;
    if (napi_typeof(env, value, &type) != napi_ok || type != napi_string) {
        return std::string();
    }
    size_t length = 0;
    if (napi_get_value_string_utf8(env, value, nullptr, 0, &length) != napi_ok) {
        return std::string();
    }
    std::string out(length + 1, '\0');
    size_t written = 0;
    if (napi_get_value_string_utf8(env, value, &out[0], out.size(), &written) != napi_ok) {
        return std::string();
    }
    out.resize(written);
    return out;
}

bool ArgToBool(napi_env env, napi_value value, bool fallback)
{
    bool out = fallback;
    if (napi_get_value_bool(env, value, &out) != napi_ok) {
        return fallback;
    }
    return out;
}

int32_t ArgToInt32(napi_env env, napi_value value, int32_t fallback)
{
    int32_t out = fallback;
    double number = 0;
    if (napi_get_value_double(env, value, &number) == napi_ok) {
        return static_cast<int32_t>(number);
    }
    if (napi_get_value_int32(env, value, &out) == napi_ok) {
        return out;
    }
    return fallback;
}

double ArgToDouble(napi_env env, napi_value value, double fallback)
{
    double out = fallback;
    if (napi_get_value_double(env, value, &out) != napi_ok) {
        return fallback;
    }
    return out;
}

// --- Functions Rust calls (through the table handed to rustgis_harmony_attach) ---------------

char* HarmonyHostCall(const char* op, const char* arg)
{
    napi_threadsafe_function tsfn = nullptr;
    {
        std::lock_guard<std::mutex> lock(g_tsfn_mutex);
        tsfn = g_tsfn;
    }
    if (tsfn == nullptr) {
        return DupString("err\tthe ArkTS handler isn't registered yet");
    }
    PendingCall pending;
    const uint64_t id = g_next_id.fetch_add(1);
    {
        std::lock_guard<std::mutex> lock(g_pending_mutex);
        g_pending[id] = &pending;
    }
    auto* payload = new CallPayload{id, op != nullptr ? op : "", arg != nullptr ? arg : ""};
    napi_status status = napi_call_threadsafe_function(tsfn, payload, napi_tsfn_blocking);
    if (status != napi_ok) {
        delete payload;
        std::lock_guard<std::mutex> lock(g_pending_mutex);
        g_pending.erase(id);
        return DupString("err\tthe ArkTS thread isn't taking requests");
    }
    std::string result;
    {
        std::unique_lock<std::mutex> lock(pending.mutex);
        if (!pending.cv.wait_for(lock, std::chrono::seconds(30), [&pending] { return pending.done; })) {
            result = "err\tthe ArkTS handler didn't answer";
        } else {
            result = pending.result;
        }
    }
    {
        std::lock_guard<std::mutex> lock(g_pending_mutex);
        g_pending.erase(id);
    }
    return DupString(result);
}

void HarmonyHostFree(char* text)
{
    std::free(text);
}

void HarmonyHostLog(int32_t level, const char* message)
{
    OH_LOG_Print(LOG_APP, static_cast<LogLevel>(level), 0xD001, "rustgis", "%{public}s", message != nullptr ? message : "");
}

void CallJs(napi_env env, napi_value js_cb, void* /*context*/, void* data)
{
    auto* payload = static_cast<CallPayload*>(data);
    if (payload == nullptr) {
        return;
    }
    std::string result = "err\tthe ArkTS handler is unavailable";
    if (env != nullptr && js_cb != nullptr) {
        napi_value global = nullptr;
        napi_value op_value = nullptr;
        napi_value arg_value = nullptr;
        napi_value ret = nullptr;
        napi_get_global(env, &global);
        napi_create_string_utf8(env, payload->op.c_str(), payload->op.size(), &op_value);
        napi_create_string_utf8(env, payload->arg.c_str(), payload->arg.size(), &arg_value);
        napi_value argv[2] = {op_value, arg_value};
        if (napi_call_function(env, global, js_cb, 2, argv, &ret) == napi_ok) {
            napi_valuetype type = napi_undefined;
            napi_typeof(env, ret, &type);
            if (type == napi_string) {
                result = ArgToUtf8(env, ret);
            } else {
                result = "ok";
            }
        }
    }
    {
        std::lock_guard<std::mutex> lock(g_pending_mutex);
        auto it = g_pending.find(payload->id);
        if (it != g_pending.end()) {
            PendingCall* pending = it->second;
            {
                std::lock_guard<std::mutex> result_lock(pending->mutex);
                pending->result = result;
                pending->done = true;
            }
            pending->cv.notify_all();
        }
    }
    delete payload;
}

// --- Functions ArkTS calls (`libentry.so`) ---------------------------------------------------

napi_value SetHandler(napi_env env, napi_callback_info info)
{
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    napi_valuetype type = napi_undefined;
    if (argc < 1 || napi_typeof(env, args[0], &type) != napi_ok || type != napi_function) {
        napi_throw_type_error(env, nullptr, "setHandler expects a (op, arg) => string function");
        return nullptr;
    }
    napi_threadsafe_function previous = nullptr;
    {
        std::lock_guard<std::mutex> lock(g_tsfn_mutex);
        previous = g_tsfn;
        g_tsfn = nullptr;
    }
    if (previous != nullptr) {
        napi_release_threadsafe_function(previous, napi_tsfn_release);
    }
    napi_value name = nullptr;
    napi_create_string_utf8(env, "rustgis-harmony-call", NAPI_AUTO_LENGTH, &name);
    napi_threadsafe_function created = nullptr;
    napi_status status = napi_create_threadsafe_function(
        env, args[0], nullptr, name, 0, 1, nullptr, nullptr, nullptr, CallJs, &created);
    if (status != napi_ok || created == nullptr) {
        napi_throw_error(env, nullptr, "couldn't create the request channel to native code");
        return nullptr;
    }
    {
        std::lock_guard<std::mutex> lock(g_tsfn_mutex);
        g_tsfn = created;
    }
    return nullptr;
}

napi_value Start(napi_env env, napi_callback_info info)
{
    size_t argc = 2;
    napi_value args[2] = {nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    if (argc < 2) {
        napi_throw_type_error(env, nullptr, "start expects (filesDir, cacheDir)");
        return nullptr;
    }
    const std::string files_dir = ArgToUtf8(env, args[0]);
    const std::string cache_dir = ArgToUtf8(env, args[1]);
    napi_value out = nullptr;
    napi_create_int32(env, rustgis_harmony_start(files_dir.c_str(), cache_dir.c_str()), &out);
    return out;
}

napi_value PushEvent(napi_env env, napi_callback_info info)
{
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const std::string line = argc > 0 ? ArgToUtf8(env, args[0]) : std::string();
    napi_value out = nullptr;
    napi_create_int32(env, rustgis_harmony_push_event(line.c_str()), &out);
    return out;
}

napi_value SetBusy(napi_env env, napi_callback_info info)
{
    size_t argc = 2;
    napi_value args[2] = {nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const bool busy = argc > 0 && ArgToBool(env, args[0], false);
    const bool picking = argc > 1 && ArgToBool(env, args[1], false);
    rustgis_harmony_set_state(kStateBusy, busy ? 1 : 0);
    rustgis_harmony_set_state(kStatePicking, picking ? 1 : 0);
    return nullptr;
}

napi_value SetInsets(napi_env env, napi_callback_info info)
{
    size_t argc = 6;
    napi_value args[6] = {nullptr, nullptr, nullptr, nullptr, nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const int32_t left = argc > 0 ? ArgToInt32(env, args[0], 0) : 0;
    const int32_t top = argc > 1 ? ArgToInt32(env, args[1], 0) : 0;
    const int32_t right = argc > 2 ? ArgToInt32(env, args[2], 0) : 0;
    const int32_t bottom = argc > 3 ? ArgToInt32(env, args[3], 0) : 0;
    const int32_t keyboard = argc > 4 ? ArgToInt32(env, args[4], 0) : 0;
    const bool known = argc > 5 && ArgToBool(env, args[5], false);
    rustgis_harmony_set_insets(left, top, right, bottom, keyboard, known ? 1 : 0);
    return nullptr;
}

napi_value PressBack(napi_env env, napi_callback_info /*info*/)
{
    (void)env;
    rustgis_harmony_press_back();
    return nullptr;
}

napi_value SetMemory(napi_env env, napi_callback_info info)
{
    size_t argc = 2;
    napi_value args[2] = {nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const double total = argc > 0 ? ArgToDouble(env, args[0], 0.0) : 0.0;
    const double available = argc > 1 ? ArgToDouble(env, args[1], 0.0) : 0.0;
    rustgis_harmony_set_memory(total > 0.0 ? static_cast<uint64_t>(total) : 0, available > 0.0 ? static_cast<uint64_t>(available) : 0);
    return nullptr;
}

// --- The XComponent's surface and touches (ArkTS `Index.ets`) -------------------------------

napi_value SurfaceCreated(napi_env env, napi_callback_info info)
{
    size_t argc = 3;
    napi_value args[3] = {nullptr, nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const std::string surface_id = argc > 0 ? ArgToUtf8(env, args[0]) : std::string();
    const int32_t width = argc > 1 ? ArgToInt32(env, args[1], 0) : 0;
    const int32_t height = argc > 2 ? ArgToInt32(env, args[2], 0) : 0;
    bool attached = false;
    std::lock_guard<std::mutex> lock(g_surface_mutex);
    if (g_window != nullptr) {
        // A surface id may be replaced without a destroy callback (e.g. after a rebuild): let the
        // render thread release the old one before making the new native window.
        rustgis_harmony_surface_destroyed();
        OH_NativeWindow_DestroyNativeWindow(g_window);
        g_window = nullptr;
    }
    if (!surface_id.empty() && width > 0 && height > 0) {
        const uint64_t id = std::strtoull(surface_id.c_str(), nullptr, 10);
        OHNativeWindow* window = nullptr;
        const int32_t ret = OH_NativeWindow_CreateNativeWindowFromSurfaceId(id, &window);
        if (ret == 0 && window != nullptr) {
            if (rustgis_harmony_surface_created(window, width, height) == 0) {
                g_window = window;
                attached = true;
            } else {
                OH_NativeWindow_DestroyNativeWindow(window);
            }
        } else {
            OH_LOG_Print(LOG_APP, LOG_ERROR, 0xD001, "rustgis", "XComponent surface %{public}s: OH_NativeWindow_CreateNativeWindowFromSurfaceId failed (%{public}d)", surface_id.c_str(), ret);
        }
    }
    napi_value out = nullptr;
    napi_get_boolean(env, attached, &out);
    return out;
}

napi_value SurfaceChanged(napi_env env, napi_callback_info info)
{
    size_t argc = 2;
    napi_value args[2] = {nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const int32_t width = argc > 0 ? ArgToInt32(env, args[0], 0) : 0;
    const int32_t height = argc > 1 ? ArgToInt32(env, args[1], 0) : 0;
    rustgis_harmony_surface_resized(width, height);
    return nullptr;
}

napi_value SurfaceDestroyed(napi_env env, napi_callback_info /*info*/)
{
    (void)env;
    std::lock_guard<std::mutex> lock(g_surface_mutex);
    if (g_window == nullptr) {
        return nullptr;
    }
    // Rust's host drops its wgpu/EGL surface and acknowledges (or times out after 3 s) before the
    // native window goes: EGL must not keep using a window that has been destroyed.
    rustgis_harmony_surface_destroyed();
    OH_NativeWindow_DestroyNativeWindow(g_window);
    g_window = nullptr;
    return nullptr;
}

napi_value Touch(napi_env env, napi_callback_info info)
{
    size_t argc = 4;
    napi_value args[4] = {nullptr, nullptr, nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const double x = argc > 0 ? ArgToDouble(env, args[0], 0.0) : 0.0;
    const double y = argc > 1 ? ArgToDouble(env, args[1], 0.0) : 0.0;
    const int32_t id = argc > 2 ? ArgToInt32(env, args[2], 0) : 0;
    const int32_t phase = argc > 3 ? ArgToInt32(env, args[3], 0) : 0;
    rustgis_harmony_touch(x, y, id, phase);
    return nullptr;
}

napi_value Mouse(napi_env env, napi_callback_info info)
{
    size_t argc = 3;
    napi_value args[3] = {nullptr, nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const double x = argc > 0 ? ArgToDouble(env, args[0], 0.0) : 0.0;
    const double y = argc > 1 ? ArgToDouble(env, args[1], 0.0) : 0.0;
    const int32_t phase = argc > 2 ? ArgToInt32(env, args[2], 0) : 0;
    rustgis_harmony_mouse(x, y, phase);
    return nullptr;
}

napi_value Wheel(napi_env env, napi_callback_info info)
{
    size_t argc = 4;
    napi_value args[4] = {nullptr, nullptr, nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const double x = argc > 0 ? ArgToDouble(env, args[0], 0.0) : 0.0;
    const double y = argc > 1 ? ArgToDouble(env, args[1], 0.0) : 0.0;
    const double dx = argc > 2 ? ArgToDouble(env, args[2], 0.0) : 0.0;
    const double dy = argc > 3 ? ArgToDouble(env, args[3], 0.0) : 0.0;
    rustgis_harmony_wheel(x, y, dx, dy);
    return nullptr;
}

// A mouse button press/release from ArkTS `onMouse`: button 1 left, 2 right, 3 middle, plus the
// modifier bits the keyboard last reported (1 Ctrl, 2 Shift, 4 Alt, 8 Meta).
napi_value MouseButton(napi_env env, napi_callback_info info)
{
    size_t argc = 5;
    napi_value args[5] = {nullptr, nullptr, nullptr, nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const double x = argc > 0 ? ArgToDouble(env, args[0], 0.0) : 0.0;
    const double y = argc > 1 ? ArgToDouble(env, args[1], 0.0) : 0.0;
    const int32_t button = argc > 2 ? ArgToInt32(env, args[2], 0) : 0;
    const bool pressed = argc > 3 && ArgToBool(env, args[3], false);
    const int32_t modifiers = argc > 4 ? ArgToInt32(env, args[4], 0) : 0;
    rustgis_harmony_mouse_button(x, y, button, pressed ? 1 : 0, modifiers);
    return nullptr;
}

// A hardware key from ArkTS `onKeyEvent`: HarmonyOS key code, Unicode value (0 when none),
// pressed (down/up) and modifier bits (1 Ctrl, 2 Shift, 4 Alt, 8 Meta).
napi_value Key(napi_env env, napi_callback_info info)
{
    size_t argc = 4;
    napi_value args[4] = {nullptr, nullptr, nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const int32_t key_code = argc > 0 ? ArgToInt32(env, args[0], -1) : -1;
    const int32_t unicode = argc > 1 ? ArgToInt32(env, args[1], 0) : 0;
    const bool pressed = argc > 2 && ArgToBool(env, args[2], false);
    const int32_t modifiers = argc > 3 ? ArgToInt32(env, args[3], 0) : 0;
    rustgis_harmony_key(key_code, unicode, pressed ? 1 : 0, modifiers);
    return nullptr;
}

// Called before `start`: whether the device is a computer (HarmonyOS PC / 2in1), whose shell
// draws the desktop interface rather than the touch interface.
napi_value SetDesktop(napi_env env, napi_callback_info info)
{
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const bool desktop = argc > 0 && ArgToBool(env, args[0], false);
    rustgis_harmony_set_desktop(desktop ? 1 : 0);
    return nullptr;
}

napi_value SetDensity(napi_env env, napi_callback_info info)
{
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    const double density = argc > 0 ? ArgToDouble(env, args[0], 0.0) : 0.0;
    rustgis_harmony_set_density(density);
    return nullptr;
}

// The ability is being destroyed: the Rust render thread finishes its recovery copy/prefs and
// returns, ending the process cleanly.
napi_value Exit(napi_env env, napi_callback_info /*info*/)
{
    (void)env;
    rustgis_harmony_exit();
    return nullptr;
}

} // namespace

EXTERN_C_START
static napi_value Init(napi_env env, napi_value exports)
{
    HarmonyHostApi api{};
    api.version = kHostApiVersion;
    api.call = HarmonyHostCall;
    api.free_text = HarmonyHostFree;
    api.log = HarmonyHostLog;
    rustgis_harmony_attach(&api);

    napi_property_descriptor desc[] = {
        {"setHandler", nullptr, SetHandler, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"start", nullptr, Start, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"pushEvent", nullptr, PushEvent, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"setBusy", nullptr, SetBusy, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"setInsets", nullptr, SetInsets, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"pressBack", nullptr, PressBack, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"setMemory", nullptr, SetMemory, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"surfaceCreated", nullptr, SurfaceCreated, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"surfaceChanged", nullptr, SurfaceChanged, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"surfaceDestroyed", nullptr, SurfaceDestroyed, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"touch", nullptr, Touch, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"mouse", nullptr, Mouse, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"mouseButton", nullptr, MouseButton, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"wheel", nullptr, Wheel, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"key", nullptr, Key, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"setDesktop", nullptr, SetDesktop, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"setDensity", nullptr, SetDensity, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"exit", nullptr, Exit, nullptr, nullptr, nullptr, napi_default, nullptr},
    };
    napi_define_properties(env, exports, sizeof(desc) / sizeof(desc[0]), desc);
    return exports;
}
EXTERN_C_END

static napi_module rustgisEntryModule = {
    .nm_version = 1,
    .nm_flags = 0,
    .nm_filename = nullptr,
    .nm_register_func = Init,
    .nm_modname = "entry",
    .nm_priv = ((void*)0),
    .reserved = {0},
};

extern "C" __attribute__((constructor)) void RegisterRustGisEntryModule(void)
{
    napi_module_register(&rustgisEntryModule);
}