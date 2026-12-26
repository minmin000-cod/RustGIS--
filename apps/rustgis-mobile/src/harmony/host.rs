//! The HarmonyOS render host: egui drawn with `egui-wgpu`/wgpu onto the `OHNativeWindow` an
//! ArkUI `XComponent` hands over through the N-API shim (`Bridge.surfaceCreated` etc.).
//!
//! winit 0.30 has no OpenHarmony backend (and `eframe 0.38` is built on winit 0.30), so the app
//! does not run inside eframe here. It runs the very same shell and front end — `shell::prepare`
//! and the shell's inherent `logic`/`ui`/`raw_input_hook` methods — in this loop instead:
//!
//! * input: ArkTS turns the XComponent's `onTouch` into `bridge::Touch` entries (vp = egui points),
//!   which become egui's `Touch` events plus the primary-pointer emulation egui-winit does; the
//!   shell's `raw_input_hook` adds the phone's safe-area insets, Back, Return, dropped files and
//!   the text overlay's events. Touches are woken by the bridge's wake signal.
//! * output: egui's shapes are tessellated and painted by `egui_wgpu::Renderer` into a wgpu
//!   surface created from the `OHNativeWindow` as `raw_window_handle::OhosNdkWindowHandle`. wgpu's
//!   GLES/EGL backend consumes that handle directly, which is the one path wgpu 30 has for
//!   HarmonyOS; the device/queue and egui renderer are kept as an `egui_wgpu::RenderState` so the
//!   GPU map backend inside egui's pass gets it like it does under eframe.
//! * lifecycle: when ArkTS tears the XComponent's surface down it waits (in
//!   `bridge::rustgis_harmony_surface_destroyed`) until this thread has dropped the wgpu surface,
//!   then C++ destroys the native window. A new surface means a new wgpu surface, configured for
//!   the new size; a size change reconfigures it. The app keeps its state across surfaces, just as
//!   it does across rotations.
//!
//! What is not here (and why): winit's window features the phones don't use (multi-window,
//! clipboard integration, cursors, accessibility, hardware keyboard shortcuts). Text entry goes
//! through the ArkTS text overlay the shell already drives (`Bridge.text`), and Back through
//! `RustGisAbility.onBackPressed`. A hardware keyboard's Enter/Escape/volume keys are not forwarded
//! yet; see HARMONYOS-ADAPTATION.md §八.

use std::collections::HashSet;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect, TouchDeviceId, TouchId, TouchPhase, ViewportId, vec2};
use raw_window_handle::{OhosDisplayHandle, OhosNdkWindowHandle, RawDisplayHandle, RawWindowHandle};

use crate::shell::{App, HostFrame};
use super::bridge;
use super::platform::HarmonyPhone;

/// How long the loop sleeps when egui has nothing scheduled, at most. Touches, events and surface
/// changes wake it sooner through [`bridge::wait_wake`]; this only bounds polling for anything
/// that went around the bridge.
const IDLE_WAIT: Duration = Duration::from_millis(250);

/// The wgpu side for one XComponent surface.
struct Gpu {
    state: egui_wgpu::RenderState,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    /// The surface size the wgpu surface is configured for, in physical pixels.
    size: [u32; 2],
    /// Which native surface this is: a new value from the bridge means a fresh window/surface.
    generation: u64,
}

impl Gpu {
    /// Creates a wgpu surface over `window` (the ArkTS XComponent's `OHNativeWindow*`) through
    /// wgpu's GLES/EGL backend and an `egui_wgpu::RenderState` for it.
    #[expect(unsafe_code, reason = "the wgpu surface is made from a raw OHNativeWindow pointer owned by the ArkTS XComponent; its lifetime is kept by the surface handshake in `bridge`")]
    fn new(window: usize, width: u32, height: u32, generation: u64) -> Result<Self, String> {
        let native_window = NonNull::new(window as *mut c_void)
            .ok_or_else(|| "the XComponent's native window is null".to_string())?;

        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        // wgpu 30's HarmonyOS surface path is GLES/EGL over the OHNativeWindow handle.
        descriptor.backends = wgpu::Backends::GL;
        let instance = wgpu::Instance::new(descriptor);

        // SAFETY: the pointer is the live OHNativeWindow* C++ created from the XComponent's
        // surface id; C++ keeps it alive until `rustgis_harmony_surface_destroyed` returns, and
        // this host drops the surface before acknowledging that call.
        let surface: wgpu::Surface<'static> = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(RawDisplayHandle::Ohos(OhosDisplayHandle::new())),
                raw_window_handle: RawWindowHandle::OhosNdk(OhosNdkWindowHandle::new(native_window)),
            })
        }
        .map_err(|e| format!("wgpu couldn't create a surface over the OHNativeWindow: {e}"))?;

        let state = pollster::block_on(egui_wgpu::RenderState::create(
            &egui_wgpu::WgpuConfiguration::default(),
            &instance,
            Some(&surface),
            egui_wgpu::RendererOptions::default(),
        ))
        .map_err(|e| format!("wgpu couldn't create a device for the OHNativeWindow: {e}"))?;

        let config = Self::configuration(&state, &surface, width, height)?;
        surface.configure(&state.device, &config);

        let info = state.adapter.get_info();
        log::info!(
            "HarmonyOS wgpu surface {}x{}: {:?} '{}' ({:?}), format {:?}",
            width,
            height,
            info.backend,
            info.name,
            info.device_type,
            config.format
        );
        Ok(Self { state, surface, config, size: [width, height], generation })
    }

    fn configuration(
        state: &egui_wgpu::RenderState,
        surface: &wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<wgpu::SurfaceConfiguration, String> {
        let mut config = surface
            .get_default_config(&state.adapter, width.max(1), height.max(1))
            .ok_or_else(|| "the adapter doesn't support the OHNativeWindow's surface".to_string())?;
        config.usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        // RenderState picked the sRGB-ish format egui prefers from the surface's formats.
        config.format = state.target_format;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        config.desired_maximum_frame_latency = 1;
        Ok(config)
    }

    /// Reconfigures the surface after ArkTS reported a new size.
    fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        if width == 0 || height == 0 || self.size == [width, height] {
            return Ok(());
        }
        let config = Self::configuration(&self.state, &self.surface, width, height)?;
        self.surface.configure(&self.state.device, &config);
        self.config = config;
        self.size = [width, height];
        log::info!("HarmonyOS wgpu surface resized to {width}x{height}");
        Ok(())
    }
}

/// Turns touches from ArkTS (vp = egui points) into egui events, keeping the primary-pointer
/// emulation egui-winit does: the first finger moves the pointer, presses and releases the left
/// button, and hides the pointer when it lifts.
struct Touches {
    primary: Option<u32>,
}

impl Touches {
    fn push(&mut self, events: &mut Vec<Event>, touch: bridge::Touch) {
        let phase = match touch.phase {
            0 => TouchPhase::Start,
            1 => TouchPhase::Move,
            2 => TouchPhase::End,
            _ => TouchPhase::Cancel,
        };
        let pos = Pos2::new(touch.x, touch.y);
        events.push(Event::Touch {
            device_id: TouchDeviceId(0),
            id: TouchId::from(touch.id),
            phase,
            pos,
            force: None,
        });
        if self.primary.is_some() && self.primary != Some(touch.id) {
            return;
        }
        match phase {
            TouchPhase::Start => {
                self.primary = Some(touch.id);
                events.push(Event::PointerMoved(pos));
                events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::default() });
            }
            TouchPhase::Move => events.push(Event::PointerMoved(pos)),
            TouchPhase::End => {
                self.primary = None;
                events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::default() });
                events.push(Event::PointerGone);
            }
            TouchPhase::Cancel => {
                self.primary = None;
                events.push(Event::PointerGone);
            }
        }
    }
}

/// Turns mouse movement, button presses (left, right and middle) and wheel/scroll axes from
/// ArkTS's `onMouse` / `onAxisEvent` (HarmonyOS PC / 2in1) into egui events. Unlike touch, the
/// pointer stays visible after a click so hover highlights keep working with a mouse.
struct PointerInput;

/// The modifier bits ArkTS sends: 1 Ctrl, 2 Shift, 4 Alt, 8 Meta. On HarmonyOS `command` is Ctrl.
fn modifiers(bits: i32) -> Modifiers {
    let ctrl = bits & 1 != 0;
    Modifiers { alt: bits & 4 != 0, ctrl, shift: bits & 2 != 0, mac_cmd: false, command: ctrl }
}

impl PointerInput {
    fn push_mouse(&mut self, events: &mut Vec<Event>, mouse: bridge::Mouse) {
        let pos = Pos2::new(mouse.x, mouse.y);
        events.push(Event::PointerMoved(pos));
        let button = match mouse.button {
            2 => PointerButton::Secondary,
            3 => PointerButton::Middle,
            _ => PointerButton::Primary,
        };
        let modifiers = modifiers(mouse.modifiers);
        match mouse.phase {
            1 => events.push(Event::PointerButton { pos, button, pressed: true, modifiers }),
            2 => events.push(Event::PointerButton { pos, button, pressed: false, modifiers }),
            _ => {}
        }
    }

    fn push_wheel(&mut self, events: &mut Vec<Event>, wheel: bridge::Wheel) {
        let pos = Pos2::new(wheel.x, wheel.y);
        events.push(Event::PointerMoved(pos));
        // ArkUI reports the wheel axis in vp; one wheel notch is 15 vp. egui's Line unit counts
        // notches, with positive y = wheel up / away from the user.
        let delta = vec2((wheel.dx / 15.0).clamp(-8.0, 8.0), (-wheel.dy / 15.0).clamp(-8.0, 8.0));
        events.push(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta,
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers: Modifiers::default(),
        });
    }
}

/// Turns the hardware keyboard's events from ArkTS's `onKeyEvent` (HarmonyOS PC / 2in1) into
/// egui keys and text, so the desktop interface's fields, shortcuts and dialogs take typing.
#[derive(Default)]
struct Keyboard {
    /// Keys currently held, so a repeated press is marked `repeat` as egui expects.
    held: HashSet<i32>,
}

impl Keyboard {
    fn push(&mut self, events: &mut Vec<Event>, key: bridge::KeyInput) {
        let mods = modifiers(key.modifiers);
        let repeat = if key.pressed {
            !self.held.insert(key.key_code)
        } else {
            self.held.remove(&key.key_code);
            false
        };
        // Ctrl/Shift/Alt/Meta on their own change no key or text: later events carry them.
        if matches!(key.key_code, 2045..=2048 | 2072 | 2073 | 2076 | 2077) {
            return;
        }
        let Some(egui_key) = egui_key(key.key_code) else {
            if key.pressed {
                self.push_text(events, key, mods);
            }
            return;
        };
        // The clipboard chords egui reads as commands, as eframe/egui-winit turns them on the desktop.
        if key.pressed && mods.command && !mods.alt {
            match egui_key {
                Key::C => {
                    events.push(Event::Copy);
                    return;
                }
                Key::X => {
                    events.push(Event::Cut);
                    return;
                }
                _ => {}
            }
        }
        events.push(Event::Key { key: egui_key, physical_key: Some(egui_key), pressed: key.pressed, repeat, modifiers: mods });
        if key.pressed {
            self.push_text(events, key, mods);
        }
    }

    /// Text for a key press: Ctrl/Alt/Meta chords type nothing, and keys without a character
    /// (arrows, Escape, Backspace, …) add no text.
    fn push_text(&self, events: &mut Vec<Event>, key: bridge::KeyInput, mods: Modifiers) {
        if mods.ctrl || mods.alt || mods.command {
            return;
        }
        if let Some(text) = key_text(key, mods.shift) {
            events.push(Event::Text(text));
        }
    }
}

/// The egui key for a HarmonyOS key code (`@ohos.multimodalInput.keyCode`), if egui names it.
fn egui_key(code: i32) -> Option<Key> {
    const LETTERS: [Key; 26] = [
        Key::A, Key::B, Key::C, Key::D, Key::E, Key::F, Key::G, Key::H, Key::I, Key::J, Key::K, Key::L, Key::M,
        Key::N, Key::O, Key::P, Key::Q, Key::R, Key::S, Key::T, Key::U, Key::V, Key::W, Key::X, Key::Y, Key::Z,
    ];
    const NUMS: [Key; 10] = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
    const FKEYS: [Key; 12] = [
        Key::F1, Key::F2, Key::F3, Key::F4, Key::F5, Key::F6, Key::F7, Key::F8, Key::F9, Key::F10, Key::F11, Key::F12,
    ];
    let index = |code: i32, first: i32, len: usize| usize::try_from(code - first).ok().filter(|i| *i < len);
    match code {
        2000..=2009 => index(code, 2000, NUMS.len()).map(|i| NUMS[i]),
        2012 => Some(Key::ArrowUp),
        2013 => Some(Key::ArrowDown),
        2014 => Some(Key::ArrowLeft),
        2015 => Some(Key::ArrowRight),
        2016 => Some(Key::Enter),
        2017..=2042 => index(code, 2017, LETTERS.len()).map(|i| LETTERS[i]),
        2043 => Some(Key::Comma),
        2044 => Some(Key::Period),
        2049 => Some(Key::Tab),
        2050 => Some(Key::Space),
        2054 => Some(Key::Enter),
        2055 => Some(Key::Backspace),
        2056 => Some(Key::Backtick),
        2057 => Some(Key::Minus),
        2058 => Some(Key::Equals),
        2059 => Some(Key::OpenBracket),
        2060 => Some(Key::CloseBracket),
        2061 => Some(Key::Backslash),
        2062 => Some(Key::Semicolon),
        2063 => Some(Key::Quote),
        2064 => Some(Key::Slash),
        2066 => Some(Key::Plus),
        2067 => Some(Key::Menu),
        2068 => Some(Key::PageUp),
        2069 => Some(Key::PageDown),
        2070 => Some(Key::Escape),
        2071 => Some(Key::Delete),
        2081 => Some(Key::Home),
        2082 => Some(Key::End),
        2083 => Some(Key::Insert),
        2090..=2101 => index(code, 2090, FKEYS.len()).map(|i| FKEYS[i]),
        2103..=2112 => index(code, 2103, NUMS.len()).map(|i| NUMS[i]),
        2113 => Some(Key::Slash),
        2115 => Some(Key::Minus),
        2116 => Some(Key::Plus),
        2117 => Some(Key::Period),
        2119 => Some(Key::Enter),
        _ => None,
    }
}

/// The text a key press types: ArkUI's `unicode` when it gives one, else the character the
/// HarmonyOS key code and Shift stand for on a US layout.
fn key_text(key: bridge::KeyInput, shift: bool) -> Option<String> {
    if key.unicode >= 0x20 && key.unicode != 0x7f {
        if let Some(c) = char::from_u32(key.unicode) {
            return Some(c.to_string());
        }
    }
    let letter = |offset: u32| char::from_u32(u32::from(if shift { b'A' } else { b'a' }) + offset);
    let digit = |d: u32| {
        let shifted = ['!', '@', '#', '$', '%', '^', '&', '*', '(', ')'];
        if shift {
            shifted.get(d as usize).copied()
        } else {
            char::from_u32(u32::from(b'0') + d)
        }
    };
    let c = match key.key_code {
        2000..=2009 => digit((key.key_code - 2000) as u32),
        2017..=2042 => letter((key.key_code - 2017) as u32),
        2043 => Some(if shift { '<' } else { ',' }),
        2044 => Some(if shift { '>' } else { '.' }),
        2050 => Some(' '),
        2056 => Some(if shift { '~' } else { '`' }),
        2057 => Some(if shift { '_' } else { '-' }),
        2058 => Some(if shift { '+' } else { '=' }),
        2059 => Some(if shift { '{' } else { '[' }),
        2060 => Some(if shift { '}' } else { ']' }),
        2061 => Some(if shift { '|' } else { '\\' }),
        2062 => Some(if shift { ':' } else { ';' }),
        2063 => Some(if shift { '"' } else { '\'' }),
        2064 => Some(if shift { '?' } else { '/' }),
        2103..=2112 => digit((key.key_code - 2103) as u32),
        2113 => Some('/'),
        2114 => Some('*'),
        2115 => Some('-'),
        2116 => Some('+'),
        2117 => Some('.'),
        _ => None,
    };
    c.map(|c| c.to_string())
}

/// Builds this frame's raw input from the surface, the screen density and the touches, then lets
/// the shell add the phone's insets, Back, Return, dropped files and text-overlay events.
fn raw_input(
    ctx: &egui::Context,
    app: &mut App<HarmonyPhone>,
    touches: &mut Touches,
    pointer: &mut PointerInput,
    keyboard: &mut Keyboard,
    size: [u32; 2],
    start: Instant,
    max_texture_side: usize,
) -> egui::RawInput {
    let density = bridge::density().max(0.1);
    let size_in_points = vec2(size[0] as f32 / density, size[1] as f32 / density);
    let mut raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size_in_points)),
        max_texture_side: Some(max_texture_side),
        time: Some(start.elapsed().as_secs_f64()),
        predicted_dt: 1.0 / 60.0,
        focused: true,
        ..Default::default()
    };
    raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(density);
    for touch in bridge::take_touches() {
        touches.push(&mut raw.events, touch);
    }
    for mouse in bridge::take_mouse() {
        pointer.push_mouse(&mut raw.events, mouse);
    }
    for wheel in bridge::take_wheel() {
        pointer.push_wheel(&mut raw.events, wheel);
    }
    for key in bridge::take_keys() {
        keyboard.push(&mut raw.events, key);
    }
    app.raw_input_hook(ctx, &mut raw);
    raw
}

/// What one draw pass asks the loop to do next.
enum Drawn {
    /// Draw again after this long (egui's `repaint_delay`, or a short retry delay).
    Next(Duration),
    /// The wgpu surface is gone: drop it and make a fresh one for the same native window.
    Recreate,
}

/// Draws one egui frame for `app` into `gpu` and returns what the loop should do next.
fn draw(app: &mut App<HarmonyPhone>, ctx: &egui::Context, gpu: &mut Gpu, touches: &mut Touches, pointer: &mut PointerInput, keyboard: &mut Keyboard, start: Instant) -> Drawn {
    let state = &gpu.state;
    let input = raw_input(ctx, app, touches, pointer, keyboard, gpu.size, start, state.device.limits().max_texture_dimension_2d as usize);

    let frame = HostFrame::from_render_state(Some(state));
    let mut output = ctx.run_ui(input, |ui| {
        app.logic(ui.ctx(), &frame);
        app.ui(ui, &frame);
    });
    let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
    let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: gpu.size, pixels_per_point: output.pixels_per_point };

    let current = gpu.surface.get_current_texture();
    let texture = match current {
        wgpu::CurrentSurfaceTexture::Success(texture) => texture,
        wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
            // Still draw it; the next frame's configure tidies the surface up.
            if let Ok(config) = Gpu::configuration(state, &gpu.surface, gpu.size[0], gpu.size[1]) {
                gpu.surface.configure(&state.device, &config);
                gpu.config = config;
            }
            texture
        }
        wgpu::CurrentSurfaceTexture::Outdated => {
            if let Ok(config) = Gpu::configuration(state, &gpu.surface, gpu.size[0], gpu.size[1]) {
                gpu.surface.configure(&state.device, &config);
                gpu.config = config;
            }
            log::warn!("HarmonyOS surface was outdated; reconfigured it");
            return Drawn::Next(Duration::ZERO);
        }
        wgpu::CurrentSurfaceTexture::Lost => {
            log::warn!("HarmonyOS wgpu surface was lost; dropping it for a fresh one");
            return Drawn::Recreate;
        }
        other => {
            log::warn!("HarmonyOS surface gave no frame this pass: {other:?}");
            return Drawn::Next(Duration::from_millis(16));
        }
    };

    let mut encoder = state.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("rustgis-harmony-frame") });
    let user_commands = {
        let mut renderer = state.renderer.write();
        for (id, deltas) in output.textures_delta.set.drain() {
            for delta in deltas {
                renderer.update_texture(&state.device, &state.queue, id, &delta);
            }
        }
        renderer.update_buffers(&state.device, &state.queue, &mut encoder, &primitives, &screen)
    };

    {
        let renderer = state.renderer.read();
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rustgis-harmony-egui"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        renderer.render(&mut pass.forget_lifetime(), &primitives, &screen);
    }

    let commands = encoder.finish();
    state.queue.submit(user_commands.into_iter().chain(std::iter::once(commands)));
    {
        let mut renderer = state.renderer.write();
        for id in output.textures_delta.free.drain() {
            renderer.free_texture(&id);
        }
    }
    state.queue.present(texture);

    let delay = output
        .viewport_output
        .get(&ViewportId::ROOT)
        .map_or(Duration::from_millis(16), |viewport| viewport.repaint_delay);
    Drawn::Next(delay)
}

/// Runs the app in this host until the process ends. Called on the `rustgis-main` thread by
/// `harmony::harmony_main`; ArkTS wakes it through [`bridge`] and stops it by ending the process.
pub fn run(mut app: App<HarmonyPhone>) {
    let ctx = egui::Context::default();
    app.enable_native_font_downloads(&ctx);
    // Repaints asked from background jobs (file reads, long computations) wake this thread.
    ctx.set_request_repaint_callback(|_info| bridge::wake());

    let start = Instant::now();
    let mut touches = Touches { primary: None };
    let mut pointer = PointerInput;
    let mut keyboard = Keyboard::default();
    let mut gpu: Option<Gpu> = None;
    let mut since_wake = bridge::wake_generation();
    let mut last_density = bridge::density();

    loop {
        if bridge::exit_requested() {
            // The ability is going away: let the recovery copy and prefs save finish first, as
            // eframe's on_exit does on the other phones.
            app.on_exit();
            return;
        }

        // ArkTS is taking the XComponent's surface away: drop our wgpu surface and let C++ destroy
        // the native window (the device and egui renderer are remade with the next surface).
        if bridge::surface_release_requested() {
            gpu = None;
            bridge::mark_surface_released();
            since_wake = bridge::wake_generation();
            continue;
        }

        let Some(surface) = bridge::current_surface() else {
            // No surface yet (or between two): wait for ArkTS to attach one.
            gpu = None;
            since_wake = bridge::wait_wake(since_wake, IDLE_WAIT);
            continue;
        };

        // A new surface (first one, or after the XComponent was rebuilt) or a density change:
        // a fresh wgpu surface and render state, fixed to the new density.
        let density = bridge::density();
        let need_new = gpu
            .as_ref()
            .is_none_or(|gpu| gpu.generation != surface.generation || last_density != density);
        if need_new {
            // A surface we already hold for another generation is dropped before the new one is
            // made: two live wgpu surfaces on the same window confuse EGL.
            gpu = None;
            last_density = density;
            match Gpu::new(surface.window, surface.width, surface.height, surface.generation) {
                Ok(made) => gpu = Some(made),
                Err(why) => {
                    log::error!("HarmonyOS renderer could not start: {why}");
                    // Don't spin on a surface wgpu can't use: wait for a new one.
                    since_wake = bridge::wait_wake(bridge::wake_generation(), IDLE_WAIT);
                    continue;
                }
            }
        } else {
            // A new size on the same native surface reconfigures the wgpu surface in place.
            let mut broken = None;
            if let Some(gpu) = gpu.as_mut()
                && gpu.size != [surface.width, surface.height]
                && let Err(why) = gpu.resize(surface.width, surface.height)
            {
                broken = Some(why);
            }
            if let Some(why) = broken {
                log::error!("HarmonyOS surface couldn't be reconfigured: {why}");
                gpu = None;
                since_wake = bridge::wait_wake(bridge::wake_generation(), IDLE_WAIT);
                continue;
            }
        }
        let Some(gpu_ref) = gpu.as_mut() else { continue };

        let delay = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| draw(&mut app, &ctx, gpu_ref, &mut touches, &mut pointer, &mut keyboard, start))) {
            Ok(Drawn::Next(delay)) => delay,
            Ok(Drawn::Recreate) => {
                gpu = None;
                continue;
            }
            Err(_) => {
                log::error!("the UI pass panicked; the app keeps running and will draw again");
                Duration::from_millis(100)
            }
        };
        let wait = if delay == Duration::MAX { IDLE_WAIT } else { delay.min(IDLE_WAIT).max(Duration::from_millis(1)) };
        since_wake = bridge::wait_wake(since_wake, wait);
    }
}