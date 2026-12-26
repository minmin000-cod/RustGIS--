# RustGIS 鸿蒙（HarmonyOS NEXT）适配工作文档（收尾版）

> 项目路径：`C:\Users\Harry potter\Desktop\RustGIS\RustGIS-main`
> 更新日期：2026-12-26
> 状态：**电脑端（HarmonyOS PC / 2in1）已适配并实测运行，桌面形态与 Windows 版一致**——绕开 winit 0.30 缺少 OpenHarmony 后端的问题，改为自研窗口宿主（XComponent → OHNativeWindow → wgpu GLES → egui_wgpu/egui）。用华为账号自动生成调试签名（p12/p7b/cer），构建出 **arm64-v8a 与 x86_64 两个 ABI 的签名 HAP**。`x86_64` 签名包在 D 盘 **MateBook Pro（PC/2in1）模拟器**上以 1480×920 vp 居中窗口打开，显示与 Windows 版 `E:\RustGIS` 相同的桌面界面（标题区、Project/Home/Data… 功能区 Ribbon、Layers/Browser/Data Sources 停靠面板与图例、地图标签、底部状态栏），并实测鼠标左/右键、滚轮缩放、Command Search 键盘输入、Ctrl+A、Esc、右键地图菜单、功能区切换（§4.8–§4.9）；同一包此前也在 Mate 90 Pro 手机模拟器上验证过（§4.7），手机/平板仍保持触摸界面。实体 arm64 真机（手机或鸿蒙电脑）尚未连接实测。

---

## 一、关键更正：门控条件由 `target_os = "harmony"` 改为 `target_env = "ohos"`

原文档的前提“自定义 target spec 声明 `target-os: "harmony"`，所有分支用 `cfg(target_os = "harmony")`”不成立：

1. `target_os` 由 rustc 内置目标定义，rustc 1.100 对 `target_os = "harmony"` 报 `unexpected_cfgs`（`-D warnings` 下失败）。
2. HarmonyOS NEXT 的官方 Rust 目标是 **`aarch64-unknown-linux-ohos`**：`target_os = "linux"`、`target_env = "ohos"`、`target_arch = "aarch64"`。能区分 HarmonyOS 的只有 `target_env = "ohos"`。

全库已把 `cfg`/`cfg!`/`cfg_attr` 与 `Cargo.toml` 的 `target_os = "harmony"` 替换为 `target_env = "ohos"`（现存 `target_os = "harmony"` 匹配数为 0），涉及 `crates/data`、`crates/engine`、`crates/plugins`、`crates/render`、`crates/ui-egui`、`crates/keychain`、`apps/rustgis-mobile`。`keychain` 的 Linux Secret Service 分支改为 `all(target_os = "linux", not(target_env = "ohos"))`，鸿蒙落回“无系统钥匙串”的兜底。`targets/harmony-ohos.json` 仅保留为官方 target 规格快照，不参与构建；构建直接用 rustup 的内置 target（`rustup target add aarch64-unknown-linux-ohos`）。

---

## 二、原 11 项未完成工作的完成情况

| # | 原事项 | 状态 | 说明 |
|---|---|---|---|
| 1 | `cargo check` 验证 | **完成** | 主机基线 `-D warnings` 通过；`aarch64-unknown-linux-ohos` 目标 `cargo check` 通过；见 §四 |
| 2 | target spec 核实 | **完成** | 见 §一 |
| 3 | winit 鸿蒙后端 | **已绕开（改为自研宿主）** | 不再依赖 winit/eframe 的 ohos 后端：`src/harmony/host.rs` 直接驱动 XComponent 的 `OHNativeWindow` + wgpu GLES + egui；见 §三.4、§六 |
| 4 | `harmony/platform.rs` 原生绑定 | **完成** | `HarmonyPhone` 实现 `Platform` 与 `shell::Phone`；经 N-API 桥调 ArkTS；事件协议复用 `Event::parse` |
| 5 | `harmony/secrets.rs` 密钥存储 | **完成** | ArkTS 用 `@ohos.security.asset`（Asset Store）；Rust 按 `vaultanswer::answer` 解析 |
| 6 | `harmony.rs` 入口 | **完成** | hilog 日志、`dirs::set_root`、outbox/inbox、内存预算、secrets、`shell::prepare` + `host::run`；不再调用 `eframe::run_native` |
| 7 | Java → ArkTS/Native C 7 文件 | **完成（含窗口绘制）** | `apps/rustgis-mobile/harmony/`：ArkTS 宿主 + N-API C++ shim + CMake + 资源；`Index.ets` 持有 `XComponent`，surface 与触摸经 NAPI 进 Rust |
| 8 | `build.rs` 鸿蒙图标 | **完成** | `target_env = "ohos"` 时生成 `$OUT_DIR/harmony/media/{app_icon,icon,startIcon}.png`，`build-hap.sh` 自动收集（已修正查找深度/模式） |
| 9 | `build-hap.sh` | **完成** | 支持 `--debug` / `--skip-rust` / `--staging-only` / `--help`；真实 Rust 交叉编译步骤已重写；脚本自动建无空格 SDK junction、自动选带 ohos target 的工具链；`HARMONY_TARGET=aarch64-unknown-linux-ohos`（默认，真机）或 `x86_64-unknown-linux-ohos`（模拟器）分别产出 `arm64-v8a` / `x86_64` 库；若 staging 下已有 DevEco 自动签名生成的 `.sign/sign-config.json5`，重建工程时会保留它并自动产出 signed HAP；见 §四.4、§五 |
| 10 | `module.json5` schema 核实 | **完成** | hvigor `MergeProfile/ProcessProfile/PackingCheck` 全部通过 |
| 11 | i18n 条目 | **完成** | 21 个 `crates/ui-egui/src/i18n/*.tsv` 各补 3 条 HarmonyOS 文案，测试通过（§4.5） |

新增：`apps/rustgis-mobile/sign-hap.sh`（HAP 签名脚本，需要华为签发的签名材料；尚未用真实材料执行）。

---

## 三、实现说明

### 3.1 Rust 侧（`apps/rustgis-mobile/src/`）

- **`harmony/host.rs`**（本轮新增，自研 HarmonyOS 窗口宿主）
  - `Gpu`：用 `wgpu::Instance`（`InstanceDescriptor::new_without_display_handle()`，`backends = GL`）创建 `Surface`（`SurfaceTargetUnsafe::RawHandle { raw_display_handle: Some(Ohos), raw_window_handle: RawWindowHandle::OhosNdk(window) }`，其中 `window` 是 ArkTS/`OH_NativeWindow_CreateNativeWindowFromSurfaceId` 得到的原生窗口指针），经 `egui_wgpu::RenderState::create(&WgpuConfiguration::default(), &instance, Some(&surface), RendererOptions::default())` 建立渲染状态；surface 格式取 `RenderState::target_format`，`PresentMode::AutoVsync`，`desired_maximum_frame_latency = 1`。
  - 每帧：`raw_input`（屏幕矩形 = 物理像素 ÷ `bridge::density()`，`native_pixels_per_point = density`，`safe_area_insets` 由 `shell` 的 `raw_input_hook` 写入）→ `egui::Context::run_ui(input, |ui| { app.logic(ui.ctx(), &frame); app.ui(ui, &frame); })` → `update_texture` / `update_buffers` / `render(&mut pass.forget_lifetime(), …)` / `submit(user_commands.chain(commands))` / `present`；释放 `textures_delta.free`。渲染用 `HostFrame::from_render_state(Some(state))`。
  - 帧循环：每轮先查 `bridge::exit_requested()`（有则 `app.on_exit(); return`）、`current_surface()`/`surface_release_requested()`、density 与 surface generation 变化（需要时重建 `Gpu`）；`draw` 返回 `Drawn::Next(repaint_delay)` 或 `Drawn::Recreate`（surface `Lost` 时置 `gpu = None` 下轮重建）；`catch_unwind` 包住绘制；空闲用 `bridge::wait_wake(since, min(delay, 250ms).max(1ms))` 等待，最长 250ms 自动醒来检查生命周期/退出。
  - 触摸：`Touches::push` 把 ArkTS 的 `touch(x, y, id, phase)`（phase 0/1/2/3 = down/move/up/cancel）转成 `egui::Event::Touch`，并合成 Primary 指针的 `PointerButton` down/move/up/gone，使 egui 的点击/拖拽/滚轮式交互可用。
  - 线程：`rustgis_harmony_start` 起的 `rustgis-main` 线程内创建 EGL surface 并渲染；ArkTS UI 线程通过 NAPI 只传递 surface 指针、尺寸、密度、触摸与退出标志。
- **`harmony/bridge.rs`**（扩展）
  - 既有：`HostApi { version, call, free_text, log }`；`rustgis_harmony_attach/start/push_event/set_state/set_insets/press_back/set_memory`；`take_lines()` 事件队列。
  - 新增 C ABI：`rustgis_harmony_surface_created(window, width, height)`（返回 0 成功 / -1 空指针或无效尺寸）、`rustgis_harmony_surface_resized(width, height)`、`rustgis_harmony_surface_destroyed()`（请求释放并最多等 3000ms 让 Rust 丢 surface）、`rustgis_harmony_touch(x, y, id, phase)`、`rustgis_harmony_set_density(density)`（>0.1 才接受）、`rustgis_harmony_exit()`。
  - 同步状态：`surface { window, width, height, generation, release, released }` + `Condvar surface_ready`；`current_surface()`、`surface_release_requested()`、`mark_surface_released()`；`wake()/wake_generation()/wait_wake(since, timeout)` 用于 egui repaint 回调唤醒；`EXIT: AtomicBool` + `request_exit()/exit_requested()`。只有新 surface created 才增加 generation；resize 只更新宽高交给 `Gpu::resize`。
  - 触摸队列容量 1024，满了丢最旧；x/y 非有限值被忽略。
- **`harmony.rs`**：`folders()` → `dirs::set_root` → `clear_outbox` / `inbox` → `HarmonyPhone::plan_memory` → `secrets` → `shell::front_end` → `say_memory_unsaid` → `shell::pushed` → `HarmonyPhone::new()` → `shell::prepare(...)` → `host::run(prepared)`。不再构造 eframe 的 `NativeOptions`，也不调用 `process::exit`（`host::run` 正常返回，线程结束）。
- **`harmony/platform.rs` / `harmony/secrets.rs`**：与上一版一致（文件/拍照/定位/剪贴板/文本/安全区/Asset Store 密钥），`Platform` 与 `Phone` 的接口随 `shell.rs` 去 eframe 做了调整（`bars_light` 改为接收 `&HostFrame<'_>`）。
- **`shell.rs`**（重构，使鸿蒙不经 eframe 也能复用同一套 UI）
  - 新增 `HostFrame<'_>`：`from_render_state(Option<&egui_wgpu::RenderState>)`、`wgpu_render_state()`；iOS 的 `winit_window()` 仅非 ohos 编译。
  - `App<P>` 的 `enable_native_font_downloads / on_exit / logic / ui / raw_input_hook / take_phone_events` 独立成方法；`impl eframe::App for App<P>` 只在 `#[cfg(not(target_env = "ohos"))]` 下委托给这些方法。
  - 新增 `pub fn prepare(app, phone, pushed)` 供非 eframe 宿主调用；`Phone` trait 的 `bars_light(&self, light, frame: &HostFrame<'_>)`。
  - `ui()`：设置系统栏明暗、绘制 pane 背景、在 `content_rect()` 中调用 `self.app.ui(ui)`、复制文本、`takes_back`、设置 poll/typing repaint；`raw_input_hook`：写 `raw_input.safe_area_insets`，处理键盘关闭时 `stop_text_input`、`take_phone_events`、Return→Enter。
- **`lib.rs`**：`mod typed` 仅在 `target_os = "ios"` 编译（ohos 下未使用）；`Queue::is_empty` 加 `#[cfg(test)]`；release 构建 `rustgis-mobile` 零 rustc warning。
- **`Cargo.toml` / `Cargo.lock`**：ohos 目标的依赖为 `wgpu`、`egui-wgpu`、`pollster`、`raw-window-handle` 等（无 `eframe`、无 `winit`）；desktop/Android/iOS 仍走 eframe。

### 3.2 ArkTS / Native C（`apps/rustgis-mobile/harmony/`）

目录结构：

```
apps/rustgis-mobile/harmony/
├── AppScope/
│   ├── app.json5                              # bundleName org.rustgis.mobile.harmony, icon $media:app_icon
│   └── resources/base/element/string.json     # app_name=RustGIS
└── entry/src/main/
    ├── ets/
    │   ├── entryability/RustGisAbility.ets    # UIAbility：loadContent、onForeground、onBackPressed、onDestroy→NativeBridge.exit()
    │   ├── pages/Index.ets                    # XComponent(XComponentType.SURFACE) + XComponentController 回调 + 启动页 + 文字输入浮层
    │   └── host/
    │       ├── AppContext.ets / Bridge.ets / Busy.ets / Dispatch.ets / Events.ets
    │       ├── Files.ets / Location.ets / Photo.ets / Secrets.ets
    │       ├── SystemHost.ets                 # 全屏 layout、avoidAreaChange 安全区、系统栏、剪贴板、takesBack、内存
    │       └── TextHost.ets                   # 文本输入会话：text / text-closed / 覆盖层状态
    ├── cpp/
    │   ├── CMakeLists.txt                     # entry(N-API shim)；IMPORTED_NO_SONAME 修正；链接 libace_napi.z.so/libhilog_ndk.z.so/libnative_window.so/librustgis_mobile.so
    │   └── harmony_bridge.cpp                 # N-API 导出 + threadsafe function
    └── resources/base/{element,profile,media}/
```

窗口与输入接入：

- **`Index.ets`**：`@State controller: XComponentController`（继承实现 `onSurfaceCreated/onSurfaceChanged/onSurfaceDestroyed`）；`aboutToAppear` 设置 `controller.onCreated/onChanged/onDestroyed`，设密度 `NativeBridge.setDensity(display.getDefaultDisplaySync().densityPixels)`，调用 `NativeBridge.start(filesDir, cacheDir)`。页面为 `Stack`：`XComponent({ id: 'rustgis-surface', type: XComponentType.SURFACE, controller })` 占满 100%×100%，`onTouch` 逐触点 `NativeBridge.touch(touch.x, touch.y, touch.id, phase)`（vp 坐标）；首次 `onChanged` 用 `rect.surfaceWidth/Height` 调 `NativeBridge.surfaceCreated(surfaceId, w, h)`，之后 `surfaceChanged`；`onDestroyed` 调 `NativeBridge.surfaceDestroyed()`。其上叠启动页与底部 `TextBar`（`TextHost` 驱动，`@StorageProp('rustgis.text.entry')` 控制显隐）。
- **`Bridge.ets`**：新增 `surfaceCreated/surfaceChanged/surfaceDestroyed/touch/setDensity/exit` 的强类型封装。
- **`harmony_bridge.cpp`**：新增 `surfaceCreated/surfaceChanged/surfaceDestroyed/touch/setDensity/exit` NAPI 导出；`surfaceCreated` 用 `OH_NativeWindow_CreateNativeWindowFromSurfaceId(strtoull(id), &window)` 取 `OHNativeWindow*` 并调 `rustgis_harmony_surface_created`；`surfaceDestroyed` 调 `rustgis_harmony_surface_destroyed`；`exit` 调 `rustgis_harmony_exit`。
- **`SystemHost.ets`**：`attachWindow` 中 `win.setWindowLayoutFullScreen(true)` 后刷新 insets（内容可绘制到状态栏/导航栏下，egui 通过 `safe_area_insets` 避让）。
- **`RustGisAbility.ets`**：新增 `onDestroy()` 调 `NativeBridge.exit()`；`onBackPressed()` 在 `SystemHost.takesBack` 为真时调 `NativeBridge.pressBack()` 并消费返回键。
- **`CMakeLists.txt`**：`rustgis_mobile` 为 IMPORTED SHARED，指向 `entry/libs/arm64-v8a/librustgis_mobile.so`；**必须设置 `IMPORTED_NO_SONAME TRUE`**——Rust cdylib 无 SONAME，否则 `libentry.so` 的 `DT_NEEDED` 会写入宿主绝对路径（如 `D:/Rust/build/.../librustgis_mobile.so`），真机加载失败。修复后 `DT_NEEDED` 为 `librustgis_mobile.so`。

### 3.3 资源与清单

- `module.json5`：Stage 清单，`mainElement: RustGisAbility`，权限 `INTERNET`、`KEEP_BACKGROUND_RUNNING`、`LOCATION`、`APPROXIMATELY_LOCATION`、`LOCATION_IN_BACKGROUND`（`when: always` + reason）、`CAMERA`；`targetSdkVersion "26.0.1"`、`compatibleSdkVersion "26.0.0"`、`modelVersion "6.0.0"`。hvigor 的 `MergeProfile/ProcessProfile/PackingCheck` 通过。
- `harmony/AppScope/app.json5`：bundleName `org.rustgis.mobile.harmony`（相比 Android 的 `org.rustgis.mobile` 加 `.harmony`），versionCode 1000000、versionName 1.0.0、buildVersion "1"。
- 字符串、颜色、`main_pages.json` 已齐；图标由 `build.rs` 生成后由 `build-hap.sh` 复制到 `entry/.../media/{icon,startIcon}.png` 与 `AppScope/.../media/app_icon.png`。

### 3.4 窗口宿主方案：为什么不用 winit，以及现在的渲染路径

- **winit / eframe 现状**：`eframe 0.38.1` 依赖 `winit ^0.30.13`；winit 0.30 的 `platform_impl` 没有 `ohos` 后端，在 `aarch64-unknown-linux-ohos` 上无法编译 `eframe::run_native`。
- **为什么不用 `winit-ohos 0.31.0-beta.5`**：crates.io 上该预发布版绑定 `winit-core 0.31 beta` 与 `openharmony-ability` 的 ArkTS HAR 体系，与 eframe 0.38 锁定的 winit 0.30 不兼容；换它等于替换整个窗口/应用生命周期栈，且仍是 beta。
- **采用的方案**：`crates/ui-egui` 不直接依赖 eframe，`apps/rustgis-mobile` 中的 eframe 用法集中在 `shell.rs`，且本地 `wgpu-hal 30.0.1` 的 EGL 路径已支持 `RawWindowHandle::OhosNdk`、`egui-wgpu 0.38.1` 公开 `RenderState::create`、egui 0.38 提供 `Context::run_ui`。因此：
  1. ArkTS `XComponent`（`SURFACE` 类型）创建/改变/销毁时把 `surfaceId` 与尺寸、密度、触摸、退出经 NAPI 传给 Rust；
  2. Rust `host.rs` 用 `OHNativeWindow` 指针创建 wgpu GLES surface（`wgpu::Backends::GL`），`egui_wgpu` 在同一个 `egui::Context` 上运行 `shell.rs` 的 `logic/ui`；
  3. `shell.rs` 复用 Android/iOS 的 `Phone`/事件/文本/安全区逻辑，仅把 eframe 依赖拆成可选的 `HostFrame`/`prepare`；
  4. 渲染线程独立于 ArkUI 线程，通过 `bridge` 的原子状态/条件变量交换 surface 生命周期与帧唤醒；`onDestroy` 设退出标志，`host::run` 调 `app.on_exit()` 后退出循环。
- **尚未验证的部分**（无设备）：EGL surface 在 `rustgis-main` 线程从 `OHNativeWindow*` 创建是否被真机驱动接受、XComponent 回调顺序与尺寸单位、触摸坐标映射与软键盘、`setWindowLayoutFullScreen` 下的 insets、长时间后台/前台切换、Asset Store 与定位/相机等系统能力。这些只能等真机/模拟器日志（`hdc hilog | grep rustgis`）确认。

---

## 四、验证结果

### 4.1 主机基线 `cargo check`（现有 target 零破坏）

环境：`rustc/cargo 1.100.1`（`stable-x86_64-pc-windows-gnu`）+ `D:\Rust\mingw64\mingw64\bin`；`CARGO_HOME=D:\Rust\cargo`、`RUSTUP_HOME=D:\Rust\rustup`、`CARGO_TARGET_DIR=D:\Rust\build\RustGIS-target`。

```sh
cd 'C:\Users\Harry potter\Desktop\RustGIS\RustGIS-main'
RUSTFLAGS='-D warnings' cargo check --locked \
  -p rustgis-data -p rustgis-engine -p rustgis-ui-egui -p rustgis-mobile
```

结果：**通过**（`D:\Rust\check4.err`，`Finished dev profile` exit 0，4.01s，无 rustc 告警；仅有 cargo 自身的 workspace 清单告警）。

### 4.2 鸿蒙目标 `cargo check`

```sh
cargo check --locked --target aarch64-unknown-linux-ohos -p rustgis-mobile --lib
```

使用下方 §5 的交叉环境（SDK junction、NDK clang、CMake toolchain）。结果：**通过**（`D:\Rust\ohos-host3.err`，exit 0，9.06s）。

### 4.3 真实 `aarch64-unknown-linux-ohos` release 构建

手动构建记录（最终成功日志 `D:\Rust\ohos-build5.err`）：`cargo build --release --locked --target aarch64-unknown-linux-ohos -p rustgis-mobile --lib`，耗时 **10m51s**，`Finished release profile [optimized] target(s)`。

- 产物：`D:\Rust\build\RustGIS-ohos-target\aarch64-unknown-linux-ohos\release\librustgis_mobile.so`，193,489,680 B；`ELF 64-bit LSB shared object, ARM aarch64, DYN`。
- `DT_NEEDED` 仅 `libtime_service_ndk.so`、`libc.so`；EGL 通过 `dlopen/dlsym` 加载，无直接 `libEGL/libGLESv3` 未定义符号。
- 导出全部 13 个 `rustgis_harmony_*` C ABI：`attach、start、push_event、set_state、set_insets、press_back、set_memory、touch、surface_created、surface_resized、surface_destroyed、set_density、exit`。
- Rust release 构建 `rustgis-mobile` 无 rustc 告警（`lib.rs` 调整后）。
- 剥离后：`llvm-strip --strip-all` → 145,901,288 B（HAP 中使用此文件；Windows 上会留下同名 `.tmp0` 备份，`build-hap.sh` 已负责清理）。

**本轮交叉编译踩坑（均已在 `build-hap.sh` 里处理）：**

1. `aws-lc-sys` 的 CMake 需要 OHOS toolchain 与 Ninja：`CMAKE_TOOLCHAIN_FILE=<sdk>/default/openharmony/native/build/cmake/ohos.toolchain.cmake`、`OHOS_ARCH=arm64-v8a`、`CMAKE_GENERATOR=Ninja`、`AWS_LC_SYS_CMAKE_GENERATOR=Ninja`；旧 CMakeCache 若是 NMake 生成器必须先删 `release/build/aws-lc-sys` 与 `aws-lc-rs`。
2. 不能设置全局 `CC`/`CXX`（会覆盖 cc-rs 的 target 变量，或让 MSYS2 gcc 参与编译）；应设 `CC_aarch64_unknown_linux_ohos`、`CXX_aarch64_unknown_linux_ohos`、`AR_aarch64_unknown_linux_ohos` 指向 NDK 的 `clang.exe` / `clang++.exe` / `llvm-ar.exe`，`CFLAGS/CXXFLAGS_aarch64_unknown_linux_ohos` 带 `--target=aarch64-linux-ohos --sysroot=...`。
3. `rustc` 链接必须指定 `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_LINKER=<ndk>/llvm/bin/clang.exe` 且 `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_RUSTFLAGS="-C link-arg=--target=aarch64-linux-ohos -C link-arg=--sysroot=<sdk>/default/openharmony/native/sysroot"`；不能用 NDK 的 `aarch64-unknown-linux-ohos-clang` sh 包装脚本（路径含空格且 rustc 在 Windows 上不能直接执行）。
4. SDK 路径 `D:\DevEco Studio\sdk` 含空格：`--sysroot=...` 在 cc-rs/CMake 中会被拆开；`build-hap.sh` 在 `$CARGO_TARGET_DIR/ohos-sdk` 建 junction 指向真实 SDK，用无空格路径传给工具链。Git Bash 下创建 junction 需 `MSYS2_ARG_CONV_EXCL='*' cmd.exe /c mklink /J "<link>" "<target>"`（不要用 `cmd //c`）。
5. 工具链选择：本机 PATH 中默认 `cargo` 是 MSVC 工具链（没有 ohos target）；`build-hap.sh` 会自动优先 `$RUSTUP_HOME/toolchains/*windows-gnu` 中带 `lib/rustlib/aarch64-unknown-linux-ohos` 的 cargo，并把其 `bin` 放到 PATH 前面；也可用 `HARMONY_CARGO` 指定。

### 4.4 HAP 打包结果

- 用真实 `.so` 先执行 `build-hap.sh --skip-rust`（`D:\Rust\hap-real4.log`）：hvigor 34 tasks，`BUILD SUCCESSFUL in 40 s 340 ms`。
- 产物：`D:\Rust\build\harmony-real\entry\build\default\outputs\default\entry-default-unsigned.hap`，**147,382,861 B**（未签名）。
- 包内已核对：
  - `libs/arm64-v8a/librustgis_mobile.so`（145,901,288 B，真实 stripped 库）
  - `libs/arm64-v8a/libentry.so`（65,488 B，N-API shim）
  - `libs/arm64-v8a/libc++_shared.so`
  - `ets/modules.abc`、`module.json`、`pack.info`、`pkgContextInfo.json`、`resources.index`、三张图标、`main_pages.json`
- `libentry.so` 的 `DT_NEEDED`：`libace_napi.z.so`、`libhilog_ndk.z.so`、`libnative_window.so`、`librustgis_mobile.so`、`libc++_shared.so`、`libc.so`；`libentry.so` 中所有 `rustgis_harmony_*` 未定义符号均可在 `librustgis_mobile.so` 的导出表中找到。
- 完整脚本 `build-hap.sh`（含 Rust 构建）端到端结果见 §4.6。

### 4.5 i18n

21 个 `crates/ui-egui/src/i18n/*.tsv` 各追加 3 条 HarmonyOS 文案（与 `crates/ui-egui/src/lib.rs` 的 `tl!` 英文键逐字一致，译文由 Android 同文案替换得到）。测试：`cargo test --locked -p rustgis-ui-egui --lib i18n::`，结果 `65 passed; 0 failed`（含 21 个 catalog 解析/占位符校验）；详见 `D:\Rust\i18n-run.log`。

### 4.6 `build-hap.sh` 端到端（含 Rust 交叉构建）

已完整重跑（不带 `--skip-rust`）：

```sh
export DEVECO_SDK_HOME="/d/DevEco Studio/sdk"
export CARGO_TARGET_DIR="D:/Rust/build/RustGIS-ohos-target"
export HARMONY_OUT="D:/Rust/build/harmony-final"
bash apps/rustgis-mobile/build-hap.sh
```

结果：**exit 0**（日志 `D:\Rust\hap-final1.log`）。脚本自动选中带 ohos target 的 GNU 工具链 cargo、在 `$CARGO_TARGET_DIR/ohos-sdk` 建无空格 junction、完成 Rust release 交叉编译后运行 hvigor（`BUILD SUCCESSFUL in 32 s 376 ms`，34 tasks，0 failed；`SignHap` 提示无签名配置，产物为 unsigned）。

- 产物：`D:\Rust\build\harmony-final\entry\build\default\outputs\default\entry-default-unsigned.hap`，**147,382,861 B**（与 `--skip-rust` 的 harmony-real 包同尺寸）。
- 解包核对：`librustgis_mobile.so` 145,901,288 B、`libentry.so` 65,488 B、`libc++_shared.so` 1,262,504 B、`ets/modules.abc` 50,388 B、`module.json`、三张图标、`main_pages.json`；`libentry.so` 的 `DT_NEEDED` 为 `libace_napi.z.so / libhilog_ndk.z.so / libnative_window.so / librustgis_mobile.so / libc++_shared.so / libc.so`（相对名，无宿主绝对路径）；`librustgis_mobile.so` 的 `DT_NEEDED` 为 `libtime_service_ndk.so / libc.so`，导出 13 个 `rustgis_harmony_*` 符号。
- 唯一编译告警是 hvigor 侧 clang++ 的 `--gcc-toolchain` 未使用提示与 cargo 的 workspace 清单告警，不影响构建。

### 4.7 签名与本地模拟器实机验证（2026-12-26）

1. **自动签名**：DevEco Studio 26.0.1 打开 staging 工程 `D:\Rust\build\harmony-final`，在 `File > Project Structure > Signing Configs` 勾选“自动生成签名文件”。系统自动在 `C:\Users\Harry potter\.ohos\config\` 生成 `default_harmony-final_*.p12/.cer/.p7b/.csr`（别名 `debugKey`，算法 `SHA256withECDSA`），并把签名配置写入 `harmony-final\.sign\sign-config.json5`。`build-profile.json5` 的 product 需要引用 `"signingConfig": "default"`，hvigor 会自动优先读取 `.sign/sign-config.json5`（日志：`A configuration with the same name 'default' exists in sign-config.json5...takes precedence`）。
2. **模拟器**：DevEco 本地模拟器位置设为 `D:\HarmonyOSEmulator`，手动下载并解压 x86_64 系统镜像 `system-image\HarmonyOS-7.0.1\phone_all_x86`。启动 `D:\DevEco Studio\tools\emulator\Emulator.exe -start "Mate 90 Pro" -instancePath "D:\HarmonyOSEmulator" -imageRoot "D:\HarmonyOSEmulator\sdk"` 后，`hdc list targets` 为 `127.0.0.1:5555`，`bootevent.boot.completed=true`。
3. **ABI 问题与解决**：模拟器镜像为 x86_64，最初只有 arm64-v8a 库的 HAP 安装报 `code:9568347 install parse native so failed ... Abi type does not match`。从 `https://static.rust-lang.org/dist/rust-std-1.100.1-x86_64-unknown-linux-ohos.tar.xz` 下载官方 x86_64 OHOS std 并解压到 `D:\Rust\rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-unknown-linux-ohos`，用 `HARMONY_TARGET=x86_64-unknown-linux-ohos` 构建出 `librustgis_mobile.so`（205,493,696 B，stripped 后 167,069,320 B），CMake/Ninja 用同一 NDK 的 `x86_64-linux-ohos` sysroot 编出 x86_64 `libentry.so`，打包装入 `libs/x86_64/`。
4. **产物**：
   - `D:\Rust\build\harmony-x86\entry\build\default\outputs\default\entry-default-signed.hap`（`x86_64`，**170,110,480 B**，已复制到 `D:\Rust\deliver\RustGIS-HarmonyOS-emulator-x86_64-signed.hap`）；
   - `D:\Rust\build\harmony-arm64\entry\build\default\outputs\default\entry-default-signed.hap`（`arm64-v8a`，**148,740,207 B**，已复制到 `D:\Rust\deliver\RustGIS-HarmonyOS-arm64-signed.hap`）。
   - 两者均带 `libs/<abi>/{libc++_shared.so,libentry.so,librustgis_mobile.so}`。
5. **安装与启动（x86_64 包）**：
   - `hdc -t 127.0.0.1:5555 install ...entry-default-signed.hap` → `install bundle successfully`；
   - `hdc -t 127.0.0.1:5555 shell aa start -a RustGisAbility -b org.rustgis.mobile.harmony` → `start ability successfully`；
   - 进程存活（`ps -A` 可见 `.mobile.harmony`），hilog 出现 `rustgis_mobile::harmony::host: HarmonyOS wgpu surface 1280x2832: Gl 'Mali-G77' (IntegratedGpu), format Rgba8Unorm`；
   - 屏幕截图确认 RustGIS 地图界面正常渲染（欧洲/非洲底图、缩放比例尺、底部 `Add Data / Capture / More` 栏），截图在 `D:\Rust\deliver\rustgis-emulator-running.jpeg`。
6. **说明**：自动生成的调试 profile 绑定当前模拟器设备（UDID），因此 arm64 签名包可作真机安装前的签名验证产物，但换到实体手机前仍应在连接手机后重新执行一次自动签名（生成包含该手机 UDID 的 p7b）；`sign-hap.sh` 仍未用这套真实材料独立执行过（本次签名由 hvigor 的 `SignHap` 任务读取 `.sign/sign-config.json5` 完成）。

### 4.8 电脑端（HarmonyOS PC / 2in1）适配与验证（2026-12-26，首要目标）

用户明确首要适配目标为**电脑端**（HarmonyOS PC / 2in1，如 MateBook Pro），手机只是顺带保留。本轮改动：

1. **清单**：`apps/rustgis-mobile/module.json5` 的 `deviceTypes` 增加 `"2in1"`（保留 `phone`、`tablet`）；`RustGisAbility` 增加 `"supportWindowMode": ["fullscreen", "split", "floating"]`、`"minWindowWidth": 640`、`"minWindowHeight": 480`，使 PC 上以可自由缩放/最大化的窗口打开。
2. **鼠标/滚轮输入**：PC 上鼠标左键也会合成一个 `TouchEvent`（实测 `event.source === SourceType.Mouse`），因此：
   - `Index.ets`：`handleTouch` 忽略 `SourceType.Mouse` 的触摸，避免一次点击被当成两次按下；新增 `handleMouse`（move/press/release → `NativeBridge.mouse`）与 `handleAxis`（`getVerticalAxisValue/getHorizontalAxisValue` → `NativeBridge.wheel`），XComponent 绑定 `.onMouse` / `.onAxisEvent`。
   - `Bridge.ets` → `harmony_bridge.cpp`（新增 N-API `mouse`/`wheel`）→ `bridge.rs`（`Mouse`/`Wheel` 队列、`rustgis_harmony_mouse`/`rustgis_harmony_wheel`）→ `host.rs`：`PointerInput` 把鼠标事件转成 egui 的 `PointerMoved`/`PointerButton`（释放后不触发 `PointerGone`，保留悬停高亮）和 `MouseWheel { unit: Line, phase: Move, source: Unknown }`（ArkUI 每格滚轮约 15 vp，`dy/15` 转成 egui 行数，方向取负使滚轮向上为放大/向前）。
   - 手机触摸路径保持不变（`handleTouch` 继续转发非 Mouse 来源的 TouchEvent）。
3. **PC 模拟器镜像**：在 DevEco 设备管理器触发 MateBook Pro（PC/2in1）镜像下载，SDK 向导直接装到 `D:/HarmonyOSEmulator/sdk`，解压为 `D:\HarmonyOSEmulator\sdk\system-image\HarmonyOS-7.0.1\pc_all_x86`（下载 URL：`https://update.dbankcdn.com/download/data/pub_13/HWHOTA_hota_900_9/d7/v3/aOmdC5YEQO-y41T9dTUlPQ/system-image-pc_all-x86.zip`，2.33 GB）。CLI 启动：`Emulator.exe -start "MateBook Pro" -instancePath "D:\HarmonyOSEmulator" -imageRoot "D:\HarmonyOSEmulator\sdk"`；`hdc` 设备 `127.0.0.1:5555`，`param get const.product.devicetype` = `2in1`。
4. **电脑端实测结果（MateBook Pro 2in1，3120×2080，HarmonyOS 7.0.0(26.0.1)）**：
   - 安装更新后的 `x86_64` 签名包：`install bundle successfully`；`aa start -a RustGisAbility -b org.rustgis.mobile.harmony` 成功；系统询问“是否将应用自动添加至桌面”，点“添加”后桌面出现 RustGIS 图标。
   - hilog：`HarmonyOS surface attached: 2090x1324 (1.9x)`、`HarmonyOS wgpu surface 2090x1324: Gl 'Mali-G77' (IntegratedGpu), format Rgba8Unorm`；应用以约 1100×697 vp 的自由窗口打开，标题栏为 RustGIS，地图、比例尺、`Add Data / Capture / More` 栏完整渲染；截图 `D:\Rust\deliver\rustgis-pc-running.jpeg`。
   - 用宿主真实鼠标在模拟器窗口内操作验证：悬停 `More` 出现工具提示与高亮；左键点击打开 `More`（Map：Full Extent / Undo / Redo；Project：Open Project）面板；点击 `Full Extent` 正常执行；在地图上拖动可平移；滚轮向上可缩放；点击窗口最大化按钮后 XComponent 收到新尺寸并重新配置 surface 继续渲染，再点还原回自由窗口，应用未崩溃。
   - 诊断日志曾确认真实鼠标点击会同时产生 `source=Mouse` 的 `touch down` 与 `onMouse`；加上 `SourceType.Mouse` 过滤后只走 `onMouse`，消除重复按压。
5. **产物**（2026-12-26 18:16 更新为桌面界面版）：`D:\Rust\deliver\RustGIS-HarmonyOS-PC-x86_64-signed.hap`（**254,097,672 B**，x86_64 dev 配置，含桌面界面 + 键盘/三键鼠标，已在 MateBook Pro 模拟器实测）；`D:\Rust\deliver\RustGIS-HarmonyOS-emulator-x86_64-signed.hap` 为同一包；`D:\Rust\deliver\RustGIS-HarmonyOS-arm64-signed.hap`（**148,659,115 B**，arm64-v8a release 优化，`Finished release profile [optimized] target(s) in 31.73s`，日志 `D:\Rust\hap-arm64-desktop-build.log`，`BUILD SUCCESSFUL in 49s`）包含同一套桌面界面/输入源码与 2in1 清单，供实体鸿蒙电脑/手机在刷新签名后安装。`x86_64` 模拟器包重编约 40 s（ArkTS+NAPI）；arm64 因 release 缓存命中仅增量 31.7 s。`D:\Rust\deliver\rustgis-pc-desktop.jpeg` 为桌面界面干净截图，`rustgis-pc-running.jpeg` 为旧的触摸界面版截图（保留作 §4.8 对照）。

### 4.9 电脑端桌面界面：与 Windows 版一致（2026-12-26，对比 `E:\RustGIS` 的 Windows 版）

用户要求鸿蒙电脑的桌面形态与 Windows 版一致。此前 §4.8 的 2in1 仍在使用手机触摸界面（底部 `Add Data / Capture / More` 操作栏），本轮改为在 2in1 上直接运行桌面版 `RustGisApp` 的完整桌面外壳：

1. **设备判定与切换**：`Index.ets` 在 `start()` 前读取 `deviceInfo.deviceType`（2in1 / pc / desktop）并调用新的 `NativeBridge.setDesktop(desktop)`；Rust `harmony.rs` 在 `shell::prepare` 之后调用 `prepared.use_desktop_interface()`（`shell.rs` 中把 `app.chrome = None; app.touch = None;`）。于是 `RustGisApp` 走桌面外壳而不是 `rustgis_ui_touch::chrome`：**顶部标题区（RustGIS 标志、新建/打开/保存/撤销/重做/历史快捷按钮、项目标题 `World Atlas — World`、Command Search `Ctrl+K`）、功能区标签（Project / Home / Data / Style / Labeling / Edit / Analyze / View / Publish / Plugins / Settings / Help）、带分组的功能区、地图标签页 `World +`、左侧停靠的 Layers / Browser / Data Sources 面板（Drawing Order 图层树 + 分级图例：Cities `pop_max`、Rivers、Lakes、Countries `pop_est`、Basemap · Ocean）、右侧缩放浮动按钮、底部状态栏（比例尺 1:88,312,391、Zoom 1.6、Bearing 0°、Pitch 0°、WGS 84 / Web Mercator、Selected Features、Messages、帧耗时、fps、CPU）**。手机/平板（phone/tablet）仍保持原触摸界面，不受影响。
2. **窗口初始尺寸与居中**：电脑端把窗口调到桌面默认 `1480 × 920 vp`（按 `display.densityPixels` 换算为物理像素，模拟器上为 2812 × 1678 内容区），再用 `win.moveWindowTo` 把窗口在屏幕可用区（留出底部 Dock 与标题栏余量）居中；实测若只 `resize` 不移动，窗口会从旧左上角向右下扩张并溢出屏幕。清单最小窗口改为 `900 × 560`（与桌面外壳的最小尺寸一致）。
3. **鼠标三键 + 滚轮**：`Index.ets` 的 `handleMouse` 对 Press/Release 调 `NativeBridge.mouseButton(x, y, button, pressed, modifiers)`（1 左、2 右、3 中，带最近一次键盘修饰位），Move 仍走 `NativeBridge.mouse(x, y, 0)`；`host.rs` 的 `PointerInput` 按 `button` 映射到 egui 的 `PointerButton::Primary / Secondary / Middle`，滚轮仍为 `MouseWheel`。
4. **硬件键盘**：XComponent 设 `focusable(true) / focusOnTouch(true) / defaultFocus(true)` 并绑定 `.onKeyEvent`；`handleKey` 读取 `KeyEvent.keyCode`、`unicode`、`type`（Down/Up）、`getModifierKeyState(['Ctrl'|'Shift'|'Alt'])`、`metaKey`，调 `NativeBridge.key(keyCode, unicode, pressed, modifiers)` → `bridge.rs` 的 `KeyInput` 队列 → `host.rs` 的 `Keyboard`：映射 HarmonyOS 键码到 `egui::Key`（字母 A–Z、数字、方向键、Enter、Tab、Space、Backspace、Delete、Esc、Home/End/PageUp/PageDown、Insert、F1–F12、小键盘等），按 `unicode`（缺省时按美式布局 + Shift 回退）生成 `Event::Text`；修饰键本身不下发；按住重复标记 `repeat`；Ctrl+C/X 转成 egui 的 `Event::Copy / Cut`，带 Ctrl/Alt 的组合键不产生文本。因此桌面外壳的 egui 文本框、Command Search、对话框可直接用实体键盘输入，不需要 ArkTS `TextInput` 覆盖层。
5. **MateBook Pro（2in1，3120×2080，HarmonyOS 7.0.0）模拟器实测**：
   - hilog：`rustgis: deviceType=2in1, desktop=true`；`HarmonyOS wgpu surface 2090x1324` → 窗口 resize 后 `HarmonyOS wgpu surface resized to 2812x1678`；应用以 1480×920 vp 桌面窗口居中打开，系统标题栏 `RustGIS`，整窗完整显示在屏幕内（左下角露出桌面 RustGIS 图标），界面与 Windows 版一致；干净截图 `D:\Rust\deliver\rustgis-pc-desktop.jpeg`。
   - 鼠标：点击功能区 `Data` 标签成功切换到 Data 功能区；点击 `Layer Templates` 弹出下拉菜单（Points/Lines/Polygons/...）；右击地图打开上下文菜单（`Convert to Shape…`、坐标 `4568459 mE 2874316 mN Web Mercator`、`Copy As GeoJSON`、`Center Map Here`、`Zoom In Here`、`Directions To/From Here`、`Quick Analysis`、`View In Google Maps`、`View In Google Earth`）；滚轮向上缩放使比例尺从 1:88,312,391 → 1:62,344,911（Zoom 1.6 → 2.1）；`Esc` 关闭右键菜单。
   - 键盘：点击 `Command Search` 打开命令面板；依次按 `c/h/i/n/a` 在搜索框正确显示 `chian`（模拟器键盘事件顺序略有延迟），`Ctrl+A` + `Backspace` 可清空，`Esc` 可关闭命令面板；说明键码、文本、修饰键、Escape 均到达 egui。
   - 说明：模拟器软件渲染只有约 6–7 fps（状态栏显示 CPU 兜底），所以截图/画面比输入滞后约 1 帧，这是模拟器性能而非逻辑问题；实体鸿蒙电脑的 GPU 会明显更快。
6. **产物与重新构建**：`x86_64` 桌面版 HAP（日志 `D:\Rust\hap-pc-desktop-build2.log`，`BUILD SUCCESSFUL`）已安装到 MateBook Pro 模拟器验证；`arm64` 版用同一份源码重新编译 release 库并重新打包签名（`D:\Rust\hap-arm64-desktop-build.log`），产物见 §4.8 第 5 条/交付清单。`build-hap.sh` 在 x86_64 下因 `RUSTFLAGS` 指纹变化做了一次全量 dev 构建（约 16 分钟），之后同环境增量约 40 秒。

---

## 五、环境与复现

本机已有 DevEco Studio 26.0.1（`D:\DevEco Studio`：SDK `sdk\default`、OpenHarmony NDK、node、hvigor、ohpm、jbr、hdc）。其余组件都在 D 盘：

| 组件 | 位置 |
|---|---|
| Rust 工具链 | `D:\Rust\rustup`、`D:\Rust\cargo`（`stable 1.100.1 x86_64-pc-windows-gnu` 已加 `aarch64-unknown-linux-ohos` 与 `x86_64-unknown-linux-ohos` 两份 std；后者从 `rust-std-1.100.1-x86_64-unknown-linux-ohos.tar.xz` 解压到 `lib\rustlib\x86_64-unknown-linux-ohos`；`nightly-x86_64-pc-windows-msvc` 仅作存档） |
| MSYS2 mingw-w64 工具链 | `D:\Rust\mingw64\mingw64\bin`（宿主 windows-gnu 的 build-script/proc-macro 需要） |
| Cargo 镜像与缓存 | `D:\Rust\cargo\config.toml`、`D:\Rust\cargo\registry`（SJTU sparse index） |
| SDK junction | `$CARGO_TARGET_DIR/ohos-sdk` → `D:\DevEco Studio\sdk`（脚本自动创建） |
| 构建输出 | `D:\Rust\build\RustGIS-ohos-target`（arm64 Rust target）、`D:\Rust\build\RustGIS-ohos-x86-target`（x86_64 Rust target）、`D:\Rust\build\harmony-final` / `harmony-arm64` / `harmony-x86`（staging 工程与 HAP） |
| 模拟器 | `D:\HarmonyOSEmulator`（实例 + `sdk\system-image\HarmonyOS-7.0.1\phone_all_x86` 镜像）；CLI 配置 `C:\Users\Harry potter\AppData\Local\Huawei\Emulator26.0\.emu_config` |
| 签名材料 | `C:\Users\Harry potter\.ohos\config\default_harmony-final_*.{p12,p7b,cer}`；staging 内 `.sign\sign-config.json5` |

DevEco 的 hvigor 自身 pnpm 缓存位于 `C:\Users\Harry potter\.hvigor`（工具缓存，非应用安装）；应用、SDK、Rust 与工具链本体均未装到 C 盘。

### 一条命令构建 HAP（Git Bash）

```sh
export DEVECO_SDK_HOME="/d/DevEco Studio/sdk"
export CARGO_TARGET_DIR="D:/Rust/build/RustGIS-ohos-target"
export HARMONY_OUT="D:/Rust/build/harmony-final"
bash apps/rustgis-mobile/build-hap.sh            # 加 --debug 可保留符号；--skip-rust 复用已有 .so
```

脚本流程：① 交叉编译 Rust（自动 junction、设 CMake/Ninja/CC/AR/linker、清理 `.tmp0`）；② 查找 `build.rs` 生成的图标；③ 在 `$HARMONY_OUT` 装配 hvigor 工程并复制 `module.json5`、ArkTS、C++、图标与 `librustgis_mobile.so`；④ `node hvigorw.js assembleHap` 编译 `libentry.so`/ArkTS 并打 HAP。产物在 `$HARMONY_OUT/entry/build/default/outputs/default/` 下。若 `$HARMONY_OUT/.sign/sign-config.json5` 存在，脚本会先备份、重建 staging 后恢复 `.sign`，并给 product 加 `"signingConfig": "default"`，hvigor 会直接产出 `entry-default-signed.hap`；否则产出 unsigned 包。

模拟器（x86_64）构建：

```sh
export HARMONY_TARGET="x86_64-unknown-linux-ohos"
export CARGO_TARGET_DIR="D:/Rust/build/RustGIS-ohos-x86-target"
export HARMONY_OUT="D:/Rust/build/harmony-x86"
bash apps/rustgis-mobile/build-hap.sh --debug   # 首次约 13 分钟；之后可加 --skip-rust
```

> 本机没有 `rustup.exe`，x86_64 的 std 是手动补的：下载 `https://static.rust-lang.org/dist/rust-std-1.100.1-x86_64-unknown-linux-ohos.tar.xz`，解压后把 `lib/rustlib/x86_64-unknown-linux-ohos` 放进 `D:\Rust\rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\` 即可（`rustc --print target-libdir --target x86_64-unknown-linux-ohos` 可确认）。

### 签名与安装

```sh
# 方式 A（已实测）：用华为账号在 DevEco Studio 打开 $HARMONY_OUT 工程，
# File > Project Structure > Signing Configs > Automatically generate signature
# （需要已连接模拟器/真机以获取调试证书与 UDID；生成 .sign/sign-config.json5 与 ~/.ohos/config 下的 p12/cer/p7b）
# 之后用 build-hap.sh 重建 staging 会保留 .sign 并直接签出 signed HAP（本机已在 harmony-x86 / harmony-arm64 验证）。

# 方式 B：已有华为签发的签名材料时，用脚本本地签名（尚未实测）
export HARMONY_KEYSTORE=/path/app.p12 HARMONY_KEY_ALIAS=debugKey \
       HARMONY_KEYSTORE_PWD=*** HARMONY_APP_CERT=/path/app.cer \
       HARMONY_PROFILE=/path/app.p7b
bash apps/rustgis-mobile/sign-hap.sh \
  "$HARMONY_OUT/entry/build/default/outputs/default/entry-default-unsigned.hap" \
  --out "$HARMONY_OUT/entry/build/default/outputs/default/entry-default-signed.hap"

# 安装与运行（模拟器 127.0.0.1:5555 已验证；真机把 -t 换成 hdc list targets 显示的序列号）
HDC="/d/DevEco Studio/sdk/default/openharmony/toolchains/hdc.exe"
"$HDC" list targets
"$HDC" -t 127.0.0.1:5555 install "D:/Rust/build/harmony-x86/entry/build/default/outputs/default/entry-default-signed.hap"
"$HDC" -t 127.0.0.1:5555 shell aa start -a RustGisAbility -b org.rustgis.mobile.harmony
"$HDC" -t 127.0.0.1:5555 shell hilog -x | grep -i rustgis
```

`sign-hap.sh` 调用 SDK 的 `hap-sign-tool.jar`（`D:\DevEco Studio\sdk\default\openharmony\toolchains\lib\hap-sign-tool.jar`，java 用 `D:\DevEco Studio\jbr\bin\java.exe`），参数 `-mode localSign -keyAlias … -keyPwd … -keystorePwd … -signAlg … -appCertFile … -profileFile … -inFile … -outFile … -compatibleVersion … -signCode … -pwdInputMode 0`；bundleName 必须与 `module.json5`/`app.json5` 的 `org.rustgis.mobile.harmony` 一致。脚本已通过 `bash -n` 语法检查；本机已有 DevEco 自动签名生成的真实材料，但实际签名走的是 hvigor `SignHap` + `.sign/sign-config.json5`，`sign-hap.sh` 尚未独立执行过（其加密密码格式与自动签名配置不同，不能直接复用 `.sign/sign-config.json5` 的加密串）。

---

## 六、winit 问题的结论

- **根因**：eframe 0.38 锁定 winit 0.30，而 winit 0.30 的 `platform_impl` 没有 OpenHarmony 后端；`winit-ohos 0.31.0-beta.5` 属于 winit 0.31 beta + ArkTS HAR 体系，不能直接替换。
- **解决**：不再让 winit 管理 HarmonyOS 窗口。改为仓库内自研宿主：ArkTS `XComponent` → `OHNativeWindow` → wgpu GLES（`RawWindowHandle::OhosNdk`）→ `egui_wgpu` + `egui::Context::run_ui`；`shell.rs` 用 `HostFrame`/`prepare` 抽出与 eframe 无关的 UI 逻辑，Android/iOS/桌面保持原路径不受影响。`build-hap.sh` 现在调用 `cargo build --target aarch64-unknown-linux-ohos -p rustgis-mobile --lib`（ohos 下不编译 eframe/winit），已能产出真实 `.so` 与 HAP。
- **边界**：代码、打包、签名与**本地 x86_64 模拟器运行**均已验证（1280×2832 wgpu GLES surface 正常创建并渲染地图界面，见 §4.7）；**实体 arm64 真机运行未验证**。如果真机启动黑屏/白屏/闪退，按 `hdc hilog | grep rustgis` 与 `hdc shell hilog | grep -E 'RustGis|entry|EGL|wgpu'` 排查，常见排查点：XComponent `onChanged` 是否触发、`surfaceCreated` 返回码、`OH_NativeWindow` 指针是否非空、EGL 创建 surface 是否在渲染线程失败、`density` 是否为 1.0（ArkTS 未上报时的默认值，见 `bridge.rs`）。

---

## 七、文件变更清单

### 新增

- `apps/rustgis-mobile/src/harmony/host.rs`（自研 wgpu GLES + egui 宿主）
- `apps/rustgis-mobile/src/harmony/bridge.rs`（既有，本轮扩展 surface/touch/density/exit/wake）
- `apps/rustgis-mobile/sign-hap.sh`（新增）
- `apps/rustgis-mobile/harmony/` 整个 ArkTS/Native 工程（见 §3.2）
- `HARMONYOS-ADAPTATION.md`（仓库根；桌面 `C:\Users\Harry potter\Desktop\HARMONYOS-ADAPTATION.md` 为同步副本）

### 本轮修改

- `apps/rustgis-mobile/src/shell.rs`（抽出 `HostFrame`、`prepare`、`App` 方法；eframe impl 仅非 ohos）
- `apps/rustgis-mobile/src/harmony.rs`（改走 `shell::prepare` + `host::run`）
- `apps/rustgis-mobile/src/harmony/platform.rs`（`Phone::bars_light` 等适配新接口）
- `apps/rustgis-mobile/src/lib.rs`（`typed` 仅 iOS；`Queue::is_empty` 仅 test）
- `apps/rustgis-mobile/src/harmony/bridge.rs`（新 C ABI 与 surface/exit/wake 同步状态）
- `apps/rustgis-mobile/Cargo.toml` / `Cargo.lock`（ohos 依赖：wgpu/egui-wgpu/pollster/raw-window-handle 等，无 eframe/winit）
- `apps/rustgis-mobile/harmony/entry/src/main/ets/pages/Index.ets`（XComponent + surface/触摸回调 + TextBar；PC 端新增 `onMouse`/`onAxisEvent`，过滤 `SourceType.Mouse` 的重复 TouchEvent）
- `apps/rustgis-mobile/harmony/entry/src/main/ets/host/Bridge.ets`（新增 NAPI 方法封装；新增 `mouse`/`wheel`）
- `apps/rustgis-mobile/src/harmony/host.rs`（新增 `PointerInput`：鼠标移动/按下/释放、滚轮 `MouseWheel`）
- `apps/rustgis-mobile/src/harmony/bridge.rs`（新增 `Mouse`/`Wheel` 队列与 `rustgis_harmony_mouse`/`rustgis_harmony_wheel`）
- `apps/rustgis-mobile/harmony/entry/src/main/ets/host/SystemHost.ets`（全屏 layout + insets 刷新）
- `apps/rustgis-mobile/harmony/entry/src/main/ets/entryability/RustGisAbility.ets`（`onDestroy` 退出钩子）
- `apps/rustgis-mobile/harmony/entry/src/main/cpp/harmony_bridge.cpp`（surface/touch/density/exit 导出；新增 N-API `mouse`/`wheel`）
- `apps/rustgis-mobile/harmony/entry/src/main/cpp/CMakeLists.txt`（`IMPORTED_NO_SONAME TRUE` 等）
- `apps/rustgis-mobile/build-hap.sh`（真实 Rust 构建环境、junction、工具链选择、图标查找、strip 清理、帮助范围；新增 `HARMONY_TARGET=x86_64-unknown-linux-ohos` 模拟器 ABI 支持、`.sign` 自动保留与 `signingConfig` 启用）
- `apps/rustgis-mobile/README.md`（HarmonyOS 章节更新为自研宿主与真实构建）
- `apps/rustgis-mobile/module.json5`（`deviceTypes` 增加 `2in1`；`supportWindowMode`/最小窗口尺寸）

### 前轮已改（保留）

- `apps/rustgis-mobile/src/harmony/{platform,secrets}.rs`、`apps/rustgis-mobile/src/main.rs`、`apps/rustgis-mobile/build.rs`、`apps/rustgis-mobile/module.json5`
- `crates/data`、`crates/engine`、`crates/plugins`、`crates/render`、`crates/keychain`、`crates/ui-egui` 的 `target_env = "ohos"` 迁移与 21 个 i18n TSV
- `targets/harmony-ohos.json`

---

## 八、剩余 TODO / 真机前需确认

1. **实体鸿蒙电脑（arm64）安装与运行**（首要目标的唯一未实测环节）：当前无真机连接，自动签名 profile 绑定的是本地模拟器 UDID。把鸿蒙电脑/HarmonyOS PC 设备连接电脑并开启开发者模式后，在 DevEco Studio 对 `harmony-arm64` 重新点一次自动签名以刷新 p7b，再 `hdc install` 即可；`D:\Rust\deliver\RustGIS-HarmonyOS-arm64-signed.hap` 已重新打包并包含桌面界面与 PC 键盘/鼠标代码（大小见 §4.8 第 5 条与交付清单）。
2. **电脑端（2in1）已验证 / 待补测项**：桌面界面（§4.9）已验证安装、1480×920 vp 居中窗口、桌面外壳与地图渲染、功能区切换（Data/Home）、`Layer Templates` 下拉、右击地图上下文菜单、滚轮缩放、Command Search 点击打开与实体按键输入（字母、Ctrl+A、Backspace、Esc）；此前的触摸界面版（§4.8）也验证过鼠标悬停/点击/拖动、最大化/还原与 surface 随窗口重建。以下尚未逐项测试：
   - 中文输入法组合（IME 候选/提交）与 `Ctrl+V` 粘贴：当前 `Event::Text` 来自 `KeyEvent.unicode`（基本拉丁字符），`Ctrl+C/X` 已转成 `Copy/Cut`，`Ctrl+V` 尚未读取系统剪贴板并生成 `Event::Paste`；中文可先用标题区/文件对话框外的其他方式，或后续补 ArkTS pasteboard → Rust 的 `Event::Paste`；
   - `Ctrl+K` 等全局快捷键已可用（点击搜索框会打开同一面板），但尚未逐一测试所有 Ribbon 快捷键（Ctrl+N/O/S/P 等）；
   - 窗口拖到最小尺寸（900×560）、多窗口并排/分屏、关闭窗口时的 `onDestroy` 保存与重启恢复；
   - 触控板双指滚动/缩放（目前只接了垂直/水平轴滚动，`getPinchAxisScaleValue` 未接）；
   - 桌面外壳下的文件对话框（Open Project / Save Project As）与系统文件选择器 `DocumentViewPicker` 联动尚未点测；
   - 手机形态触摸路径（Mate 90 Pro 模拟器）在新增 `onMouse`/桌面分支后回归：`SourceType.TouchScreen` 的触摸应仍走 `onTouch`，`phone` 设备不调用 `use_desktop_interface()`；
   - 高 DPI/缩放变化、外接显示器移动窗口等 PC 场景。
3. **模拟器已验证 / 待补测的交互项**（手机形态）：已验证安装、启动、wgpu GLES surface 创建与地图首屏渲染（§4.7）；`Add Data / Capture / More` 按钮点击、软键盘与 `TextInput` 覆盖层、`avoidAreaChange` 安全区、后台/前台与返回键、Asset Store、`hidebug`、`DocumentViewPicker`、`cameraPicker`、`geoLocationManager` 连续定位与后台权限仍未逐项点测（PC 端 More 菜单已验证，Open Project 文件选择未点测）。
4. **ArkTS 编译仍有既有 WARN**（不阻塞）：`libentry.so` 缺 `index.d.ts` 导致 NAPI 未校验告警、同步 `fs` 调用可能抛异常、`geoLocationManager` syscap 提示；后续可补类型声明与 try/catch。
5. **`build-hap.sh` 已更新**：`bash -n` 通过；已在 `HARMONY_TARGET=aarch64-unknown-linux-ohos`（harmony-arm64）与 `x86_64-unknown-linux-ohos`（harmony-x86）上分别用 `--debug --skip-rust` 实测，自动保留 `.sign` 并产出 signed HAP。
6. **`cargo xtask notices` / `THIRD-PARTY-LICENSES.txt`**：未针对 `aarch64-unknown-linux-ohos` / `x86_64-unknown-linux-ohos` 更新；`harmony/` 未内嵌 LICENSE/THIRD-PARTY 拷贝。
7. **性能/内存与临时产物**：stripped 后的 `librustgis_mobile.so` 约 146 MB（arm64）/ 167 MB（x86_64），HAP 约 149 / 170 MB，可考虑 release `lto`/`opt-level` 继续瘦身；可清理 `D:\Rust\build\harmony-local`、`harmony-out`、`hap-inspect`、`hap-final-inspect`、`D:\HarmonyOSEmulator\sdk\.temp`（2.15 GB 镜像 zip）、`C:\Users\Harry potter\AppData\Local\Huawei\Sdk\.temp`（181 MB 残留）、`D:\Rust\cache\rust-std-x86` / `.tar`；`harmony/entry/src/main/resources/base/media/` 与 `AppScope/resources/base/media/` 在仓库中为空目录（图标构建时生成）。