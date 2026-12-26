//! Draws the app's icons from the logo's code (`crates/render/src/logo.rs`), the same code as the
//! desktop's window icon, so there is no image file to keep in sync.
//!
//! - On iOS, `$OUT_DIR/AppIcon.png`, `AppIcon-Dark.png` and `AppIcon-Tinted.png`, 1024 pixels
//!   square, for `build-ios.sh` to put in the bundle: the logo on white (opaque, as the App Store
//!   requires of an app icon), on the dark background iOS supplies, and in one colour for iOS to
//!   tint.
//! - On Android, `$OUT_DIR/res`, the resources `build-apk.sh` links into the APK: an adaptive icon
//!   (`mipmap/ic_launcher`) of the logo on white, with a monochrome layer that themed icons (Android
//!   13 and later, and launchers that tint icons) draw in their own colour.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[expect(dead_code, reason = "the build script uses only the pixmaps")]
#[path = "../../crates/render/src/logo.rs"]
mod logo;

use std::path::Path;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

/// The iOS icon's size, in pixels: the one size the App Store asks for.
const IOS_SIZE: u32 = 1024;
/// The logo's size within it: iOS rounds the icon's corners, which would cut the cog's teeth.
const IOS_LOGO: u32 = 800;

/// Android's adaptive icon layers are 108 dp square, of which a launcher shows the middle 72 dp
/// at most, cut to its own shape, and only the middle 66 dp circle for certain.
const LAYER_DP: u32 = 108;
/// The logo's size on the foreground layer: the cog, 96% of it, fits the 66 dp circle.
const LOGO_DP: u32 = 64;
/// The logo's size on the monochrome layer: smaller, as themed icons are drawn.
const MONO_DP: u32 = 56;
/// Android's screen densities, with their scale over 1 px per dp.
const DENSITIES: [(&str, u32); 5] = [("mdpi", 4), ("hdpi", 6), ("xhdpi", 8), ("xxhdpi", 12), ("xxxhdpi", 16)];
/// HarmonyOS: the app icon's size in pixels, and the logo within it.
const HARMONY_SIZE: u32 = 512;
const HARMONY_LOGO: u32 = 400;
/// The starting window's icon and the logo within it.
const START_SIZE: u32 = 256;
const START_LOGO: u32 = 200;

fn main() -> Result {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../crates/render/src/logo.rs");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    match (target_env.as_str(), target_os.as_str()) {
        // HarmonyOS's Rust target is `aarch64-unknown-linux-ohos`: `target_env = "ohos"`, while
        // `target_os` stays `linux` (verified with rustc --print cfg), so gate on the env.
        ("ohos", _) => harmony(&out),
        (_, "ios") => ios(&out),
        (_, "android") => android(&out),
        _ => Ok(()),
    }
}

fn ios(out: &Path) -> Result {
    let white = tiny_skia::Color::WHITE;
    let logo = logo::pixmap(IOS_LOGO).ok_or("could not draw the logo")?;
    let mono = logo::monochrome(IOS_LOGO).ok_or("could not draw the logo")?;
    // RGB, with no alpha channel: App Store Connect refuses an icon that has one.
    write_rgb(&centred(IOS_SIZE, &logo, Some(white))?, &out.join("AppIcon.png"))?;
    // The dark and tinted icons may be clear: iOS draws them on a background of its own.
    centred(IOS_SIZE, &logo, None)?.save_png(out.join("AppIcon-Dark.png"))?;
    centred(IOS_SIZE, &mono, None)?.save_png(out.join("AppIcon-Tinted.png"))?;
    Ok(())
}

fn android(out: &Path) -> Result {
    let res = out.join("res");
    // A fresh folder: nothing left from an older build is linked in.
    if res.exists() {
        std::fs::remove_dir_all(&res)?;
    }
    for (density, px4) in DENSITIES {
        let dir = res.join(format!("mipmap-{density}"));
        std::fs::create_dir_all(&dir)?;
        let px = |dp: u32| dp * px4 / 4;
        let logo = logo::pixmap(px(LOGO_DP)).ok_or("could not draw the logo")?;
        let mono = logo::monochrome(px(MONO_DP)).ok_or("could not draw the logo")?;
        centred(px(LAYER_DP), &logo, None)?.save_png(dir.join("ic_launcher_foreground.png"))?;
        centred(px(LAYER_DP), &mono, None)?.save_png(dir.join("ic_launcher_monochrome.png"))?;
    }
    // Adaptive icons need Android 8.0 (API 26), the oldest the app runs on.
    let dir = res.join("mipmap-anydpi-v26");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("ic_launcher.xml"),
        r#"<?xml version="1.0" encoding="utf-8"?>
<!-- Drawn by build.rs from the logo's code. -->
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@android:color/white" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
    <monochrome android:drawable="@mipmap/ic_launcher_monochrome" />
</adaptive-icon>
"#,
    )?;
    Ok(())
}

/// HarmonyOS icons, drawn from the logo's code into `$OUT_DIR/harmony/media`, where
/// `build-hap.sh` picks them up for the AppScope and entry resources:
/// - `app_icon.png`: 512 px, opaque white ground (the launcher masks the corners itself).
/// - `icon.png`: the ability's icon, the same picture.
/// - `startIcon.png`: 256 px, the logo clear on transparency, for the starting window.
fn harmony(out: &Path) -> Result {
    let media = out.join("harmony").join("media");
    if media.exists() {
        std::fs::remove_dir_all(&media)?;
    }
    std::fs::create_dir_all(&media)?;
    let logo = logo::pixmap(HARMONY_LOGO).ok_or("could not draw the logo")?;
    let icon = centred(HARMONY_SIZE, &logo, Some(tiny_skia::Color::WHITE))?;
    write_rgb(&icon, &media.join("app_icon.png"))?;
    write_rgb(&icon, &media.join("icon.png"))?;
    let start = logo::pixmap(START_LOGO).ok_or("could not draw the logo")?;
    centred(START_SIZE, &start, None)?.save_png(media.join("startIcon.png"))?;
    Ok(())
}

/// `image` in the middle of a `size`-pixel square, filled with `background` or left clear.
fn centred(size: u32, image: &tiny_skia::Pixmap, background: Option<tiny_skia::Color>) -> Result<tiny_skia::Pixmap> {
    let mut canvas = tiny_skia::Pixmap::new(size, size).ok_or("could not make the icon's canvas")?;
    if let Some(colour) = background {
        canvas.fill(colour);
    }
    let at = (size.saturating_sub(image.width()) / 2) as i32;
    canvas.draw_pixmap(at, at, image.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
    Ok(canvas)
}

/// An opaque pixmap as an RGB PNG.
fn write_rgb(image: &tiny_skia::Pixmap, path: &Path) -> Result {
    let rgb: Vec<u8> = image.pixels().iter().flat_map(|p| [p.red(), p.green(), p.blue()]).collect();
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&rgb)?;
    Ok(())
}
