//! The app icon renderer: a toothed gear ring with five rivet holes around a
//! round face that carries a branch glyph. Two styles: rust orange (the
//! default, and the icon of the .exe) and dark, which the window uses while
//! the app shows its dark theme. The previous blue icon is kept as
//! `assets/logo-original.png` and `.svg`; `assets/logo.svg` and
//! `logo-dark.svg` are vector copies of this drawing.
//!
//! Plain std, no egui: `build.rs` includes this file too, to write the
//! Windows `.ico` embedded in the executable, and so does
//! `examples/macos_iconset.rs`, for the icon of the macOS app bundle. The
//! window icon and the file icon in Explorer, Finder and the Dock come from
//! the same drawing.

/// Colour scheme of the gear icon.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// Near-black gear, light face, dark glyph: closest to the Rust logo.
    Dark,
    /// Rust-orange gear, charcoal face, white glyph.
    Rust,
}

/// The macOS app icon: the rust-orange gear on a light rounded square, as
/// straight RGBA. Sizes follow Apple's icon grid (an 824 px plate with 185 px
/// corners on a 1024 px canvas); macOS puts icons of any other shape on a grey
/// plate of its own.
pub fn render_macos(size: u32) -> Vec<u8> {
    let s = size as f32;
    let half = 412.0 / 1024.0 * s;
    let corner = 185.4 / 1024.0 * s;
    let gear = (0.66 * s).round() as u32;
    let inset = (size - gear) / 2;
    let gear_px = render_style(gear, Style::Rust);
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = ((x as f32 + 0.5 - s / 2.0).abs() - half + corner, (y as f32 + 0.5 - s / 2.0).abs() - half + corner);
            let d = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0) - corner;
            let plate = (0.5 - d).clamp(0.0, 1.0);
            if plate <= 0.0 {
                continue;
            }
            // White at the top to light grey at the bottom, the gear over it.
            let base = 255.0 - 27.0 * y as f32 / s;
            let mut col = [base, base, base + 2.0];
            if (inset..inset + gear).contains(&x) && (inset..inset + gear).contains(&y) {
                let g = (((y - inset) * gear + x - inset) * 4) as usize;
                let a = gear_px[g + 3] as f32 / 255.0;
                col = [0, 1, 2].map(|i| col[i] + (gear_px[g + i] as f32 - col[i]) * a);
            }
            let i = ((y * size + x) * 4) as usize;
            for (out, c) in rgba[i..i + 3].iter_mut().zip(col) {
                *out = c.round() as u8;
            }
            rgba[i + 3] = (plate * 255.0).round() as u8;
        }
    }
    rgba
}

/// Renders `style` at `size` x `size` pixels as straight (not premultiplied)
/// RGBA, row by row from the top. Drawn from signed distance fields, so edges
/// are anti-aliased at any size.
pub fn render_style(size: u32, style: Style) -> Vec<u8> {
    let s = size as f32;
    let c = (s / 2.0, s / 2.0);

    fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
    }
    fn mix(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t
    }
    fn len(x: f32, y: f32) -> f32 {
        (x * x + y * y).sqrt()
    }

    // Gear: a band between `band_in` and `band_out`, with `teeth` trapezoid
    // teeth of height `tooth_h` on the outside and five rivet holes in it.
    let teeth = 24.0_f32;
    let band_out = 0.405 * s;
    let tooth_h = 0.075 * s;
    let band_in = 0.325 * s;
    let face_r = 0.300 * s;
    let hole_r = 0.024 * s;
    let hole_ring = 0.5 * (band_in + band_out);
    let holes: Vec<(f32, f32)> = (0..5)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / 5.0;
            (c.0 + hole_ring * a.cos(), c.1 + hole_ring * a.sin())
        })
        .collect();
    let gear_sdf = |p: (f32, f32)| -> f32 {
        let (dx, dy) = (p.0 - c.0, p.1 - c.1);
        let r = len(dx, dy);
        // Offset by half a tooth so a tooth, not a gap, sits at the top.
        let f = (dy.atan2(dx) / std::f32::consts::TAU * teeth + 0.25 * teeth + 0.5).rem_euclid(1.0);
        let a = (f - 0.5).abs() * 2.0; // 0 at a tooth's centre, 1 mid-gap
        let tooth = ((0.72 - a) / 0.22).clamp(0.0, 1.0);
        let mut d = (r - (band_out + tooth_h * tooth)).max(band_in - r);
        for h in &holes {
            d = d.max(hole_r - len(p.0 - h.0, p.1 - h.1));
        }
        d
    };
    let face_sdf = |p: (f32, f32)| -> f32 { len(p.0 - c.0, p.1 - c.1) - face_r };

    // The branch glyph, scaled by `k` about its centre into the face.
    let k = 0.70;
    let g = |x: f32, y: f32| (c.0 + (x - 0.51) * k * s, c.1 + (y - 0.5) * k * s);
    let dot_r = 0.088 * k * s;
    let line_w = 0.042 * k * s;
    let (top, bottom, side) = (g(0.36, 0.25), g(0.36, 0.75), g(0.66, 0.36));
    let (c0, c1, c2) = (side, g(0.66, 0.58), g(0.36, 0.64));
    let curve: Vec<(f32, f32)> = (0..=16)
        .map(|i| {
            let t = i as f32 / 16.0;
            let u = 1.0 - t;
            (u * u * c0.0 + 2.0 * u * t * c1.0 + t * t * c2.0, u * u * c0.1 + 2.0 * u * t * c1.1 + t * t * c2.1)
        })
        .collect();
    let glyph_sdf = |p: (f32, f32)| -> f32 {
        let mut d = seg_dist(p, top, bottom) - line_w;
        for w in curve.windows(2) {
            d = d.min(seg_dist(p, w[0], w[1]) - line_w);
        }
        for q in [top, bottom, side] {
            d = d.min(len(p.0 - q.0, p.1 - q.1) - dot_r);
        }
        d
    };

    let hex = |v: u32| [(v >> 16 & 0xff) as f32, (v >> 8 & 0xff) as f32, (v & 0xff) as f32];
    // (gear top, gear bottom, face top, face bottom, glyph, glyph shadow strength)
    let (gear_a, gear_b, face_a, face_b, glyph, shadow) = match style {
        Style::Dark => (hex(0x3a3a3c), hex(0x0e0e10), hex(0xffffff), hex(0xe4e4e7), hex(0x161618), 0.0),
        Style::Rust => (hex(0xf7743a), hex(0xb2400f), hex(0x34363b), hex(0x1b1c1f), hex(0xffffff), 0.5),
    };
    let shadow_offset = (0.018 * s, 0.024 * s);
    let shadow_blur = 0.045 * s;

    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let t = ((p.1 + 0.25 * p.0) / (1.25 * s)).clamp(0.0, 1.0);
            let gear_cov = (0.5 - gear_sdf(p)).clamp(0.0, 1.0);
            let face_cov = (0.5 - face_sdf(p)).clamp(0.0, 1.0);
            let alpha = gear_cov + face_cov * (1.0 - gear_cov);
            if alpha <= 0.0 {
                continue;
            }
            let gear_col = [0, 1, 2].map(|i| mix(gear_a[i], gear_b[i], t));
            let mut face_col = [0, 1, 2].map(|i| mix(face_a[i], face_b[i], t));
            if shadow > 0.0 {
                let sd = glyph_sdf((p.0 - shadow_offset.0, p.1 - shadow_offset.1));
                let sh = (0.5 - sd / shadow_blur).clamp(0.0, 1.0);
                let sh = sh * sh * (3.0 - 2.0 * sh) * shadow;
                face_col = face_col.map(|v| mix(v, 0.0, sh));
            }
            let gc = (0.5 - glyph_sdf(p)).clamp(0.0, 1.0);
            face_col = [0, 1, 2].map(|i| mix(face_col[i], glyph[i], gc));
            // Gear over face, un-premultiplied by the combined coverage.
            let col = [0, 1, 2].map(|i| (gear_col[i] * gear_cov + face_col[i] * face_cov * (1.0 - gear_cov)) / alpha);

            let i = ((y * size + x) * 4) as usize;
            rgba[i] = col[0].round() as u8;
            rgba[i + 1] = col[1].round() as u8;
            rgba[i + 2] = col[2].round() as u8;
            rgba[i + 3] = (alpha * 255.0).round() as u8;
        }
    }
    rgba
}
