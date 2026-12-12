//! Embeds the app icon in the Windows executable, so the .exe shows it in
//! Explorer, on the desktop and in shortcuts (the window icon is set at
//! runtime by `main.rs`). The icon is drawn by `src/app_icon.rs`, the same
//! code the window uses, into a multi-size .ico in OUT_DIR.

#[allow(dead_code)]
#[path = "src/app_icon.rs"]
mod app_icon;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/app_icon.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(windows)]
        embed_windows_icon();
    }
}

#[cfg(windows)]
fn embed_windows_icon() {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = out.join("app.ico");
    std::fs::write(&ico, ico_bytes(&[16, 20, 24, 32, 40, 48, 64, 96, 128, 256])).unwrap();
    let rc = out.join("app.rc");
    let ico_path = ico.to_string_lossy().replace('\\', "/");
    std::fs::write(&rc, format!("1 ICON \"{ico_path}\"\n")).unwrap();
    embed_resource::compile(&rc, embed_resource::NONE).manifest_optional().unwrap();
}

/// A .ico with one 32-bit BMP image per size (alpha in the BGRA pixels, plus
/// the 1-bit AND mask the format still requires).
#[cfg(windows)]
fn ico_bytes(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|&n| bmp_image(n, &app_icon::render_style(n, app_icon::Style::Rust))).collect();
    let mut buf = Vec::new();
    buf.extend_from_slice(&[0, 0, 1, 0]);
    buf.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&n, img) in sizes.iter().zip(&images) {
        let dim = if n >= 256 { 0 } else { n as u8 };
        buf.extend_from_slice(&[dim, dim, 0, 0]);
        buf.extend_from_slice(&1u16.to_le_bytes()); // planes
        buf.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        buf.extend_from_slice(&(img.len() as u32).to_le_bytes());
        buf.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in images {
        buf.extend_from_slice(&img);
    }
    buf
}

#[cfg(windows)]
fn bmp_image(n: u32, rgba: &[u8]) -> Vec<u8> {
    let mask_stride = n.div_ceil(32) * 4;
    let mut buf = Vec::new();
    // BITMAPINFOHEADER; the height counts the XOR image and the AND mask.
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(n as i32).to_le_bytes());
    buf.extend_from_slice(&(2 * n as i32).to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&32u16.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    buf.extend_from_slice(&(n * n * 4 + mask_stride * n).to_le_bytes());
    buf.extend_from_slice(&[0; 16]);
    // Pixels, bottom-up, BGRA.
    for y in (0..n).rev() {
        for x in 0..n {
            let i = ((y * n + x) * 4) as usize;
            buf.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    // AND mask, bottom-up: 1 marks a fully transparent pixel.
    for y in (0..n).rev() {
        let mut row = vec![0u8; mask_stride as usize];
        for x in 0..n {
            if rgba[((y * n + x) * 4 + 3) as usize] == 0 {
                row[(x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
        buf.extend_from_slice(&row);
    }
    buf
}
