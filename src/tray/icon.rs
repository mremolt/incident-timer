//! Renders icons as RGBA pixels: the 32×32 tray icons, and the same design
//! at any size for the app icon files (`icon_files`). Pure, so the pixels
//! are tested.
//!
//! Shapes are defined in a 32×32 design space; anti-aliasing is one real
//! pixel wide at every size, so large icons stay sharp.

use super::present::IconKind;

pub const SIZE: u16 = 32;

/// Badge fill colours (sRGB): blue while running, grey when stopped.
const RUNNING: [u8; 3] = [0x0b, 0x6b, 0xcb];
const STOPPED: [u8; 3] = [0x5f, 0x63, 0x68];

/// 3×5 bitmap font, one `u8` per row (bit 2 = left column).
fn glyph_rows(c: char) -> Option<[u8; 5]> {
    Some(match c {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b001, 0b001, 0b001],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        'h' => [0b100, 0b100, 0b111, 0b101, 0b101],
        _ => return None,
    })
}

/// Font pixels are drawn as `SCALE`×`SCALE` blocks: 12×20 per character.
const SCALE: u16 = 4;
const GAP: u16 = 2;

/// RGBA pixels, row-major, `SIZE`×`SIZE`.
pub fn render(kind: &IconKind) -> Vec<u8> {
    render_at(kind, SIZE)
}

/// RGBA pixels, row-major, `size`×`size`.
pub fn render_at(kind: &IconKind, size: u16) -> Vec<u8> {
    // Pixels per design unit.
    let scale = f32::from(size) / f32::from(SIZE);
    let glyphs: Vec<[u8; 5]> = match kind {
        IconKind::Badge {
            text: Some(text), ..
        } => text.chars().filter_map(glyph_rows).collect(),
        _ => Vec::new(),
    };
    let mut px = Vec::with_capacity(usize::from(size) * usize::from(size) * 4);
    for y in 0..size {
        for x in 0..size {
            // Pixel centre in design units.
            let (fx, fy) = ((f32::from(x) + 0.5) / scale, (f32::from(y) + 0.5) / scale);
            let rgba = match kind {
                IconKind::Glyph { active } => {
                    let alpha = if *active { 1.0 } else { 0.55 };
                    [255, 255, 255, unit_to_u8(clock(fx, fy, scale) * alpha)]
                }
                IconKind::Badge { running, text } => {
                    let bg = rounded_square(fx, fy, scale);
                    let fg = match text {
                        Some(_) => text_coverage(&glyphs, design(x, size), design(y, size)),
                        None => clock(fx, fy, scale),
                    };
                    let fill = if *running { RUNNING } else { STOPPED };
                    let [r, g, b] = fill.map(|c| mix(c, 255, fg));
                    [r, g, b, unit_to_u8(bg.max(fg))]
                }
            };
            px.extend_from_slice(&rgba);
        }
    }
    px
}

/// Coverage of a shape whose edge lies at `reach - 0.5` design units from
/// its centre line, `dist` away from it, with a one-pixel anti-aliased edge.
/// At scale 1 this is `reach - dist`.
fn coverage(reach: f32, dist: f32, scale: f32) -> f32 {
    ((reach - 0.5 - dist) * scale + 0.5).clamp(0.0, 1.0)
}

/// Coverage (0..=1) of the alarm-clock glyph: ring, hands, bells, legs.
fn clock(px: f32, py: f32, scale: f32) -> f32 {
    let n = f32::from(SIZE);
    let c = n / 2.0;
    let parts = [
        (2.0, ((px - c).hypot(py - c + 1.0) - 11.0).abs()), // ring
        (1.6, seg_dist(px, py, (c, c - 1.0), (c, c - 8.0))), // hand up
        (1.6, seg_dist(px, py, (c, c - 1.0), (c + 5.5, c - 1.0))), // hand right
        (1.6, seg_dist(px, py, (4.0, 7.0), (8.5, 2.5))),    // bells
        (1.6, seg_dist(px, py, (n - 4.0, 7.0), (n - 8.5, 2.5))),
        (1.4, seg_dist(px, py, (8.0, 27.0), (5.5, 30.0))), // legs
        (1.4, seg_dist(px, py, (n - 8.0, 27.0), (n - 5.5, 30.0))),
    ];
    parts
        .into_iter()
        .map(|(reach, dist)| coverage(reach, dist, scale))
        .fold(0.0f32, f32::max)
}

/// Coverage of a square with rounded corners filling the icon.
fn rounded_square(px: f32, py: f32, scale: f32) -> f32 {
    const RADIUS: f32 = 6.0;
    let half = f32::from(SIZE) / 2.0;
    let inner = half - RADIUS;
    let dx = ((px - half).abs() - inner).max(0.0);
    let dy = ((py - half).abs() - inner).max(0.0);
    coverage(RADIUS + 0.5, dx.hypot(dy), scale)
}

/// The design-space column/row (0..32) of pixel `p` at `size`.
fn design(p: u16, size: u16) -> u16 {
    let d = u32::from(p) * u32::from(SIZE) / u32::from(size);
    u16::try_from(d).unwrap_or(SIZE)
}

/// 1.0 where pixel (x, y) is inside one of the `glyphs`, centred.
/// (Characters the font doesn't have were already skipped.)
fn text_coverage(glyphs: &[[u8; 5]], x: u16, y: u16) -> f32 {
    let Ok(count) = u16::try_from(glyphs.len()) else {
        return 0.0;
    };
    if count == 0 {
        return 0.0;
    }
    let (w, h) = (3 * SCALE, 5 * SCALE);
    let total = count * w + (count - 1) * GAP;
    let left = SIZE.saturating_sub(total) / 2;
    let top = (SIZE - h) / 2;
    if x < left || y < top || y >= top + h {
        return 0.0;
    }
    let (rx, row) = (x - left, (y - top) / SCALE);
    let (index, col) = (rx / (w + GAP), rx % (w + GAP));
    if col >= w {
        return 0.0; // in the gap
    }
    let Some(rows) = glyphs.get(usize::from(index)) else {
        return 0.0;
    };
    let bit = 2 - col / SCALE;
    if (rows[usize::from(row)] >> bit) & 1 == 1 {
        1.0
    } else {
        0.0
    }
}

/// Linear blend from `a` (t = 0) to `b` (t = 1).
fn mix(a: u8, b: u8, t: f32) -> u8 {
    unit_to_u8((f32::from(a) + (f32::from(b) - f32::from(a)) * t) / 255.0)
}

/// Maps 0.0..=1.0 to 0..=255 (input outside the range saturates).
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0.0..=255.0 first; f32 -> u8 `as` saturates anyway"
)]
fn unit_to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn seg_dist(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((px - a.0) * dx + (py - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (px - (a.0 + t * dx)).hypot(py - (a.1 + t * dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(img: &[u8], x: u16, y: u16) -> [u8; 4] {
        let i = (usize::from(y) * usize::from(SIZE) + usize::from(x)) * 4;
        img[i..i + 4].try_into().unwrap()
    }

    fn badge(text: Option<&str>) -> Vec<u8> {
        render(&IconKind::Badge {
            running: true,
            text: text.map(str::to_owned),
        })
    }

    #[test]
    fn has_the_expected_size() {
        for kind in [
            IconKind::Glyph { active: true },
            IconKind::Badge {
                running: false,
                text: None,
            },
        ] {
            assert_eq!(render(&kind).len(), 32 * 32 * 4);
        }
    }

    #[test]
    fn glyph_is_white_and_dimmed_when_stopped() {
        let on = render(&IconKind::Glyph { active: true });
        let off = render(&IconKind::Glyph { active: false });
        // Top of the ring, centre column.
        assert_eq!(pixel(&on, 16, 4), [255, 255, 255, 255]);
        assert_eq!(pixel(&off, 16, 4)[3], 140);
        // Corners stay transparent.
        assert_eq!(pixel(&on, 0, 31)[3], 0);
    }

    #[test]
    fn badge_is_opaque_inside_with_round_corners() {
        let img = badge(Some("5"));
        assert_eq!(pixel(&img, 0, 0)[3], 0);
        assert_eq!(pixel(&img, 31, 31)[3], 0);
        assert_eq!(pixel(&img, 1, 16), [0x0b, 0x6b, 0xcb, 255]);
        let stopped = render(&IconKind::Badge {
            running: false,
            text: None,
        });
        assert_eq!(pixel(&stopped, 1, 16), [0x5f, 0x63, 0x68, 255]);
    }

    #[test]
    fn draws_digits_centred() {
        // "1" alone: 12 px wide, starting at x = 10; rows start at y = 6.
        let img = badge(Some("1"));
        // Middle column of "1" is set in every row.
        for y in [6, 13, 25] {
            assert_eq!(pixel(&img, 15, y), [255, 255, 255, 255], "y = {y}");
        }
        // Its right column is only set in the bottom row.
        assert_eq!(pixel(&img, 20, 10)[..3], [0x0b, 0x6b, 0xcb]);
        assert_eq!(pixel(&img, 20, 24), [255, 255, 255, 255]);
    }

    #[test]
    fn two_characters_fit_and_differ() {
        let twelve = badge(Some("12"));
        let thirteen = badge(Some("13"));
        assert_ne!(twelve, thirteen);
        // "12" spans 3..29: the gap column between them stays background.
        assert_eq!(pixel(&twelve, 15, 6)[..3], [0x0b, 0x6b, 0xcb]);
        assert_eq!(pixel(&twelve, 3, 10), [255, 255, 255, 255]);
        assert_eq!(pixel(&twelve, 28, 6), [255, 255, 255, 255]);
        assert_ne!(badge(Some("3h")), badge(Some("3")));
    }

    #[test]
    fn unknown_characters_are_ignored() {
        assert_eq!(badge(Some("x1")), badge(Some("1")));
        assert_eq!(badge(Some("")), badge(Some("?")));
    }
}
