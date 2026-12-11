//! App icon files, generated from the same renderer as the tray icons and
//! committed under `packaging/icons/`: `.ico` (Windows exe and MSI), `.icns`
//! (macOS bundle) and PNGs (Linux menus). Test-only: the test fails when the
//! committed files are stale; `UPDATE_ICONS=1 cargo test icon_files`
//! rewrites them.

use super::icon::render_at;
use super::present::IconKind;

/// Blue badge with the white alarm clock: readable on light and dark
/// backgrounds (unlike the white tray glyph).
const APP: IconKind = IconKind::Badge {
    running: true,
    text: None,
};

fn png(size: u16) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, u32::from(size), u32::from(size));
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&render_at(&APP, size)).unwrap();
    writer.finish().unwrap();
    out
}

/// Uncompressed 32-bit DIB for an `.ico` entry: header with doubled height,
/// bottom-up BGRA rows, then an all-zero AND mask (alpha decides).
fn dib(size: u16) -> Vec<u8> {
    let s = u32::from(size);
    let mask_row = s.div_ceil(32) * 4;
    let mut out = Vec::new();
    for v in [40, s, s * 2] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    for v in [0, s * s * 4 + mask_row * s, 0, 0, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    let rgba = render_at(&APP, size);
    for row in rgba.chunks_exact(usize::from(size) * 4).rev() {
        for p in row.as_chunks::<4>().0 {
            out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    out.resize(out.len() + usize::try_from(mask_row * s).unwrap(), 0);
    out
}

/// Windows icon: BMP entries up to 48 px, PNG for 256 px.
fn ico() -> Vec<u8> {
    let entries: Vec<(u16, Vec<u8>)> = [16, 24, 32, 48, 64]
        .into_iter()
        .map(|s| (s, dib(s)))
        .chain([(256, png(256))])
        .collect();
    let mut out = Vec::new();
    for v in [0u16, 1, u16::try_from(entries.len()).unwrap()] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    let mut offset = u32::try_from(6 + 16 * entries.len()).unwrap();
    for (size, data) in &entries {
        // 256 is stored as 0.
        let dim = u8::try_from(*size).unwrap_or(0);
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        let len = u32::try_from(data.len()).unwrap();
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += len;
    }
    for (_, data) in entries {
        out.extend_from_slice(&data);
    }
    out
}

/// macOS icon: PNG entries from 16 to 1024 px (macOS 10.7+).
fn icns() -> Vec<u8> {
    let entries = [
        (*b"icp4", 16),
        (*b"icp5", 32),
        (*b"icp6", 64),
        (*b"ic07", 128),
        (*b"ic08", 256),
        (*b"ic09", 512),
        (*b"ic10", 1024),
    ];
    let mut body = Vec::new();
    for (kind, size) in entries {
        let data = png(size);
        body.extend_from_slice(&kind);
        body.extend_from_slice(&u32::try_from(data.len() + 8).unwrap().to_be_bytes());
        body.extend_from_slice(&data);
    }
    let mut out = b"icns".to_vec();
    out.extend_from_slice(&u32::try_from(body.len() + 8).unwrap().to_be_bytes());
    out.extend_from_slice(&body);
    out
}

#[cfg(target_os = "linux")]
fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("packaging/icons/incident-timer.ico", ico()),
        ("packaging/icons/AppIcon.icns", icns()),
        ("packaging/icons/incident-timer-48.png", png(48)),
        ("packaging/icons/incident-timer-256.png", png(256)),
    ]
}

/// Generated on Linux (float rounding in other libms may differ by a bit).
#[cfg(target_os = "linux")]
#[test]
fn icon_files_are_up_to_date() {
    use std::path::Path;
    let update = std::env::var_os("UPDATE_ICONS").is_some();
    for (rel, bytes) in files() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
        if update {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &bytes).unwrap();
        } else {
            let committed = std::fs::read(&path).unwrap_or_default();
            assert!(
                committed == bytes,
                "{rel} is stale: run `UPDATE_ICONS=1 cargo test icon_files`"
            );
        }
    }
}

#[test]
fn ico_directory_is_consistent() {
    let ico = ico();
    assert_eq!(&ico[..6], &[0, 0, 1, 0, 6, 0]);
    // Each entry's offset + length stays inside the file; the last ends it.
    let mut end = 0;
    for i in 0..6 {
        let e = &ico[6 + 16 * i..6 + 16 * (i + 1)];
        let len = u32::from_le_bytes(e[8..12].try_into().unwrap());
        let offset = u32::from_le_bytes(e[12..16].try_into().unwrap());
        end = offset + len;
        assert!(usize::try_from(end).unwrap() <= ico.len());
    }
    assert_eq!(usize::try_from(end).unwrap(), ico.len());
    // 256 px is stored as 0 and is a PNG.
    assert_eq!(ico[6 + 16 * 5], 0);
}

#[test]
fn icns_length_matches() {
    let icns = icns();
    assert_eq!(&icns[..4], b"icns");
    let len = u32::from_be_bytes(icns[4..8].try_into().unwrap());
    assert_eq!(usize::try_from(len).unwrap(), icns.len());
    assert_eq!(&icns[8..12], b"icp4");
}

#[test]
fn large_icons_have_sharp_edges() {
    // Across the middle row of a 256 px icon, only the two outer edges are
    // partly transparent: one pixel each.
    let px = render_at(&APP, 256);
    let row = &px[128 * 256 * 4..129 * 256 * 4];
    let partial = row
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] != 0 && p[3] != 255)
        .count();
    assert!(partial <= 2, "{partial} partly transparent pixels");
}
