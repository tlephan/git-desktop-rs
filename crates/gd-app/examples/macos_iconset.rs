//! Writes the PNGs of the macOS app icon into the folder given as the only
//! argument, named the way `iconutil -c icns` expects. Used by
//! `packaging/macos/build-dmg.sh`.

#[allow(dead_code)]
#[path = "../src/app_icon.rs"]
mod app_icon;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args_os().nth(1).expect("usage: macos_iconset <dir>.iconset"));
    std::fs::create_dir_all(&dir).unwrap();
    for points in [16, 32, 128, 256, 512] {
        for (scale, suffix) in [(1, ""), (2, "@2x")] {
            let px = points * scale;
            let file = dir.join(format!("icon_{points}x{points}{suffix}.png"));
            image::save_buffer(&file, &app_icon::render_macos(px), px, px, image::ColorType::Rgba8).unwrap();
        }
    }
}
