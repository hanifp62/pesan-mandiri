//! QR codes as inline SVG and as a 1-bit PNG (no `image` crate).
//!
//! Both renderings come from the same `qrcode` module matrix with error correction M and a
//! 4-module quiet zone (05 1.2 proof). The SVG is built with maud from that matrix (one `<path>`
//! of `h1v1h-1z` runs, no XML declaration, no `style` attribute, no pre-escaped markup), so it is safe
//! to inline under the strict CSP. The PNG is served as a real image so phones offer "save
//! image" on long-press (02 C4 "Simpan Gambar QR").

use maud::{Markup, html};
use qrcode::{EcLevel, QrCode};

/// Quiet zone in modules on every side (QR specification minimum).
pub const QUIET_ZONE: u32 = 4;

/// Encodes `data` with error correction M. `None` when the payload does not fit a QR code.
fn encode(data: &str) -> Option<(u32, Vec<qrcode::Color>)> {
    let code = QrCode::with_error_correction_level(data.as_bytes(), EcLevel::M).ok()?;
    let modules = u32::try_from(code.width()).ok()?;
    Some((modules, code.to_colors()))
}

/// SVG path data drawing every dark module as a 1x1 square, merging horizontal runs.
fn path_data(modules: u32, colors: &[qrcode::Color]) -> Option<String> {
    let mut d = String::with_capacity(colors.len() * 3);
    for y in 0..modules {
        let mut x = 0;
        while x < modules {
            let idx = usize::try_from(y * modules + x).ok()?;
            if colors.get(idx) == Some(&qrcode::Color::Dark) {
                let start = x;
                while x < modules
                    && colors.get(usize::try_from(y * modules + x).ok()?)
                        == Some(&qrcode::Color::Dark)
                {
                    x += 1;
                }
                let run = x - start;
                d.push_str(&format!(
                    "M{} {}h{run}v1h-{run}z",
                    start + QUIET_ZONE,
                    y + QUIET_ZONE
                ));
            } else {
                x += 1;
            }
        }
    }
    Some(d)
}

/// The QR code as an inline `<svg>` element, at least `min_px` CSS pixels wide (the size is an
/// SVG attribute; CSS may scale it, crisp edges keep modules sharp). Dark modules are
/// `#101828` on a white `rect`, so the code stays scannable on dark themes too.
pub fn qr_svg(data: &str, min_px: u32) -> Option<Markup> {
    let (modules, colors) = encode(data)?;
    let side = modules + 2 * QUIET_ZONE;
    let scale = min_px.div_ceil(side).max(1);
    let px = side * scale;
    let d = path_data(modules, &colors)?;
    let view_box = format!("0 0 {side} {side}");
    Some(html! {
        svg xmlns="http://www.w3.org/2000/svg" class="qr-svg" viewBox=(view_box)
            width=(px) height=(px) shape-rendering="crispEdges" aria-hidden="true" focusable="false" {
            rect width=(side) height=(side) fill="#FFFFFF" {}
            path d=(d) fill="#101828" {}
        }
    })
}

/// 1-bit grayscale PNG: `scale` px per module, 4-module quiet zone (05 1.2 proven code).
pub fn qr_png_scale(data: &str, scale: u32) -> Option<Vec<u8>> {
    let code = QrCode::with_error_correction_level(data.as_bytes(), EcLevel::M).ok()?;
    let modules = u32::try_from(code.width()).ok()?;
    let colors = code.to_colors();
    let quiet = QUIET_ZONE;
    let scale = scale.max(1);
    let size = (modules + 2 * quiet) * scale;
    let row_bytes = usize::try_from(size.div_ceil(8)).ok()?;
    let mut pixels = vec![0xFF_u8; row_bytes * usize::try_from(size).ok()?];
    for y in 0..size {
        for x in 0..size {
            let (mx, my) = (x / scale, y / scale);
            let dark = mx >= quiet
                && my >= quiet
                && mx < quiet + modules
                && my < quiet + modules
                && colors[usize::try_from((my - quiet) * modules + (mx - quiet)).ok()?]
                    == qrcode::Color::Dark;
            if dark {
                let idx = usize::try_from(y).ok()? * row_bytes + usize::try_from(x / 8).ok()?;
                pixels[idx] &= !(0x80 >> (x % 8));
            }
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, size, size);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::One);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&pixels).ok()?;
    }
    Some(out)
}

/// A 1-bit PNG whose side is the smallest module multiple at or above `min_px` (BUILD_SPEC 9.6;
/// QRIS images use at least 768 px, D-34), so "Simpan Gambar QR" saves a predictable size.
pub fn qr_png(data: &str, min_px: u32) -> Option<Vec<u8>> {
    let (modules, _) = encode(data)?;
    let side = modules + 2 * QUIET_ZONE;
    qr_png_scale(data, min_px.div_ceil(side).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_inline_svg_without_style_attributes() {
        let svg = qr_svg(
            "00020101021226620014COM.GO-JEK.WWW0119936009143490526303",
            240,
        )
        .unwrap()
        .into_string();
        assert!(svg.starts_with("<svg"));
        assert!(!svg.contains("<?xml"));
        assert!(
            !svg.contains(crate::STYLE_ATTR),
            "inline style would violate the CSP"
        );
    }

    #[test]
    fn renders_png_with_signature() {
        let png = qr_png_scale("PM-K7P-4Q2", 8).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let path = std::env::var("PM_QR_PROOF_PATH").unwrap_or_default();
        if !path.is_empty() {
            std::fs::write(path, &png).unwrap();
        }
    }

    /// Decodes a 1-bit grayscale PNG back to a bitmap (dark = true).
    fn png_bitmap(bytes: &[u8]) -> (u32, Vec<bool>) {
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!(info.bit_depth, png::BitDepth::One);
        let (w, h) = (info.width, info.height);
        assert_eq!(w, h);
        let row = info.line_size;
        let mut out = Vec::new();
        for y in 0..h as usize {
            for x in 0..w as usize {
                let byte = buf[y * row + x / 8];
                out.push(byte & (0x80 >> (x % 8)) == 0);
            }
        }
        (w, out)
    }

    #[test]
    fn png_and_svg_match_the_module_matrix() {
        let data = "PM-K7P-4Q2";
        let (modules, colors) = encode(data).unwrap();
        let scale = 3;
        let (w, bitmap) = png_bitmap(&qr_png_scale(data, scale).unwrap());
        assert_eq!(w, (modules + 2 * QUIET_ZONE) * scale);
        for my in 0..modules {
            for mx in 0..modules {
                let expected = colors[(my * modules + mx) as usize] == qrcode::Color::Dark;
                let (px, py) = ((mx + QUIET_ZONE) * scale + 1, (my + QUIET_ZONE) * scale + 1);
                assert_eq!(bitmap[(py * w + px) as usize], expected, "module {mx},{my}");
            }
        }
        // quiet zone is white
        assert!(!bitmap[0] && !bitmap[(w * w - 1) as usize]);
        // SVG: rebuild the module set from the path runs and compare
        let svg = qr_svg(data, 200).unwrap().into_string();
        let d_start = svg.find(" d=\"").unwrap() + 4;
        let d_end = d_start + svg[d_start..].find('"').unwrap();
        let mut dark = vec![false; (modules * modules) as usize];
        for cmd in svg[d_start..d_end].split('M').filter(|c| !c.is_empty()) {
            let (xy, rest) = cmd.split_once('h').unwrap();
            let (x, y) = xy.split_once(' ').unwrap();
            let run: u32 = rest.split_once('v').unwrap().0.parse().unwrap();
            let (x, y): (u32, u32) = (x.parse().unwrap(), y.parse().unwrap());
            for dx in 0..run {
                dark[((y - QUIET_ZONE) * modules + (x - QUIET_ZONE + dx)) as usize] = true;
            }
        }
        let expected: Vec<bool> = colors.iter().map(|c| *c == qrcode::Color::Dark).collect();
        assert_eq!(dark, expected);
        assert!(svg.contains("shape-rendering=\"crispEdges\""));
    }

    #[test]
    fn png_min_size_is_the_smallest_module_multiple() {
        let (modules, _) = encode("PM-K7P-4Q2").unwrap();
        let side = modules + 2 * QUIET_ZONE;
        let (w, _) = png_bitmap(&qr_png("PM-K7P-4Q2", 256).unwrap());
        assert!(w >= 256 && w - side < 256, "{w}");
        assert_eq!(w % side, 0);
        let (w768, bitmap) = png_bitmap(&qr_png("PM-K7P-4Q2", 768).unwrap());
        assert!(w768 >= 768 && w768 % side == 0);
        let scale = w768 / side;
        let (_, colors) = encode("PM-K7P-4Q2").unwrap();
        for my in 0..modules {
            for mx in 0..modules {
                let expected = colors[(my * modules + mx) as usize] == qrcode::Color::Dark;
                let (px, py) = (
                    (mx + QUIET_ZONE) * scale + scale / 2,
                    (my + QUIET_ZONE) * scale + scale / 2,
                );
                assert_eq!(
                    bitmap[(py * w768 + px) as usize],
                    expected,
                    "module {mx},{my} at 768 px"
                );
            }
        }
        assert!(
            qr_svg(&"x".repeat(5000), 100).is_none(),
            "too long for a QR code"
        );
    }
}
