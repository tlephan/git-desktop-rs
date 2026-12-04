//! The app icon renderer: a white branch glyph with a soft drop shadow on a
//! blue rounded square with a light vertical gradient.
//!
//! Plain std, no egui: `build.rs` includes this file too, to write the
//! Windows `.ico` embedded in the executable, so the window icon and the
//! file icon in Explorer come from the same drawing.

/// Renders the icon at `size` x `size` pixels as straight (not
/// premultiplied) RGBA, row by row from the top.
///
/// Drawn from signed distance fields, so edges are anti-aliased at any size.
/// The square fills almost the whole canvas and the glyph spans most of the
/// square, so the icon reads large in the taskbar.
pub fn render(size: u32) -> Vec<u8> {
    let s = size as f32;

    // Distance from `p` to the segment `a`-`b`.
    fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
    }
    fn mix(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t
    }

    // Glyph geometry in pixels.
    let dot_r = 0.088 * s;
    let line_w = 0.042 * s;
    let top = (0.36 * s, 0.25 * s);
    let bottom = (0.36 * s, 0.75 * s);
    let side = (0.66 * s, 0.36 * s);
    // The branch: a quadratic curve from the side dot down into the trunk,
    // flattened into a polyline.
    let (c0, c1, c2) = (side, (0.66 * s, 0.58 * s), (0.36 * s, 0.64 * s));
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
        for c in [top, bottom, side] {
            d = d.min(((p.0 - c.0).powi(2) + (p.1 - c.1).powi(2)).sqrt() - dot_r);
        }
        d
    };

    // Rounded square background.
    let margin = 0.03 * s;
    let radius = 0.22 * s;
    let half = s / 2.0 - margin;
    let bg_sdf = |p: (f32, f32)| -> f32 {
        let qx = (p.0 - s / 2.0).abs() - (half - radius);
        let qy = (p.1 - s / 2.0).abs() - (half - radius);
        (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius
    };

    let top_color = [0x3a as f32, 0x9a as f32, 0xff as f32];
    let bottom_color = [0x03 as f32, 0x52 as f32, 0xc4 as f32];
    let shadow_offset = (0.022 * s, 0.03 * s);
    let shadow_blur = 0.05 * s;

    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let bg_cov = (0.5 - bg_sdf(p)).clamp(0.0, 1.0);
            if bg_cov <= 0.0 {
                continue;
            }
            // Vertical gradient, slightly tilted so the light falls from the top left.
            let t = ((p.1 + 0.25 * p.0) / (1.25 * s)).clamp(0.0, 1.0);
            let mut col = [0, 1, 2].map(|k| mix(top_color[k], bottom_color[k], t));

            let sd = glyph_sdf((p.0 - shadow_offset.0, p.1 - shadow_offset.1));
            let sh = (0.5 - sd / shadow_blur).clamp(0.0, 1.0);
            let sh = sh * sh * (3.0 - 2.0 * sh) * 0.45;
            col = col.map(|c| mix(c, 0.0, sh));

            let g = (0.5 - glyph_sdf(p)).clamp(0.0, 1.0);
            col = col.map(|c| mix(c, 255.0, g));

            let i = ((y * size + x) * 4) as usize;
            rgba[i] = col[0].round() as u8;
            rgba[i + 1] = col[1].round() as u8;
            rgba[i + 2] = col[2].round() as u8;
            rgba[i + 3] = (bg_cov * 255.0).round() as u8;
        }
    }
    rgba
}
