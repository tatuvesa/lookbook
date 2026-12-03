//! Loading cursor images from XCursor themes for previews.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use gtk::{gdk, glib};

/// The cursor states shown in the preview. Each lists the modern (CSS) name first,
/// then older X11 names that themes may use instead.
pub const STATES: &[(&str, &[&str])] = &[
    ("Default", &["default", "left_ptr", "arrow", "top_left_arrow"]),
    ("Pointer", &["pointer", "hand2", "hand1", "pointing_hand"]),
    ("Text", &["text", "xterm", "ibeam"]),
    ("Busy", &["wait", "watch"]),
    ("Working", &["progress", "left_ptr_watch", "half-busy"]),
    ("Help", &["help", "question_arrow", "left_ptr_help", "whats_this"]),
    ("Crosshair", &["crosshair", "cross", "tcross"]),
    // "move" is the drag-and-drop arrow in many themes, so the four-way arrows come first.
    ("Move", &["all-scroll", "fleur", "size_all", "move"]),
    ("Grab", &["grab", "openhand"]),
    ("Grabbing", &["grabbing", "closedhand", "dnd-move"]),
    ("Not allowed", &["not-allowed", "crossed_circle", "forbidden"]),
    ("Resize", &["ew-resize", "col-resize", "sb_h_double_arrow", "h_double_arrow", "size_hor"]),
    ("Resize corner", &["nwse-resize", "bd_double_arrow", "size_fdiag"]),
];

/// One image from a cursor file. Plain data, so it can cross threads.
pub struct RawImage {
    /// Nominal size the image was drawn for (24, 32, 48…).
    pub size: u32,
    pub width: u32,
    pub height: u32,
    pub xhot: u32,
    pub yhot: u32,
    pub delay: u32,
    /// Premultiplied BGRA, as stored in XCursor files.
    pub pixels: Vec<u8>,
}

pub struct RawCursor {
    pub images: Vec<RawImage>,
    /// The nominal size whose animation frames were read, for the preview.
    pub preview_size: u32,
    /// The theme lacks this cursor and it came from a theme it inherits from.
    pub inherited: bool,
}

/// Chunk type of an image in an XCursor file. Every size and every animation frame is
/// its own image.
const IMAGE_CHUNK: u32 = 0xfffd_0002;
/// The largest width or height XCursor allows.
const MAX_SIDE: u32 = 0x7fff;

/// Finds the first available name for a cursor state and reads what the previews need:
/// every animation frame at the size that suits `target` pixels, plus the first frame at
/// each other size for the hover cursor. Animated cursors can be several megabytes of
/// frames at sizes that are never shown, so the rest of the file isn't read. Blocking.
pub fn load(theme: &str, names: &[&str], target: u32) -> Option<RawCursor> {
    let t = xcursor::CursorTheme::load(theme);
    let (path, depth) = names.iter().find_map(|n| t.load_icon_with_depth(n))?;
    let (images, preview_size) = read_images(&path, target).ok()?;
    (!images.is_empty()).then_some(RawCursor { images, preview_size, inherited: depth > 0 })
}

fn read_images(path: &Path, target: u32) -> io::Result<(Vec<RawImage>, u32)> {
    let mut file = BufReader::new(File::open(path)?);
    let [magic, header_len, _version, entries] = read_u32s(&mut file)?;
    if magic != u32::from_le_bytes(*b"Xcur") {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not an XCursor file"));
    }
    file.seek(SeekFrom::Start(header_len.into()))?;
    // (nominal size, file position) of every image, in file order.
    let mut toc = Vec::new();
    for _ in 0..entries.min(1 << 16) {
        let [kind, size, position] = read_u32s(&mut file)?;
        if kind == IMAGE_CHUNK {
            toc.push((size, position));
        }
    }
    let mut sizes: Vec<u32> = toc.iter().map(|(size, _)| *size).collect();
    sizes.sort_unstable();
    sizes.dedup();
    let preview_size = pick_size(&sizes, target);

    let mut images = Vec::new();
    let mut seen = Vec::new();
    for (size, position) in toc {
        let first = !seen.contains(&size);
        seen.push(size);
        if !first && size != preview_size {
            continue;
        }
        file.seek(SeekFrom::Start(position.into()))?;
        let [_, kind, _, _, width, height, xhot, yhot, delay] = read_u32s(&mut file)?;
        let bad_size = width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE;
        if kind != IMAGE_CHUNK || bad_size || xhot > width || yhot > height {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "bad cursor image"));
        }
        let mut pixels = vec![0; width as usize * height as usize * 4];
        file.read_exact(&mut pixels)?;
        images.push(RawImage { size, width, height, xhot, yhot, delay, pixels });
    }
    Ok((images, preview_size))
}

fn read_u32s<const N: usize>(r: &mut impl Read) -> io::Result<[u32; N]> {
    let mut out = [0; N];
    for v in &mut out {
        let mut b = [0; 4];
        r.read_exact(&mut b)?;
        *v = u32::from_le_bytes(b);
    }
    Ok(out)
}

pub fn texture(img: &RawImage) -> gdk::Texture {
    let bytes = glib::Bytes::from(&img.pixels[..]);
    gdk::MemoryTexture::new(
        img.width as i32,
        img.height as i32,
        gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &bytes,
        img.width as usize * 4,
    )
    .into()
}

/// The nominal size to use for drawing at `target` pixels: the smallest one at least
/// that big, or the largest available. `sizes` is sorted.
fn pick_size(sizes: &[u32], target: u32) -> u32 {
    sizes
        .iter()
        .copied()
        .find(|s| *s >= target)
        .or(sizes.last().copied())
        .unwrap_or(0)
}

/// The preview's animation frames: (texture, delay in ms).
pub fn frames(cursor: &RawCursor) -> Vec<(gdk::Texture, u32)> {
    cursor
        .images
        .iter()
        .filter(|i| i.size == cursor.preview_size)
        .map(|i| (texture(i), i.delay))
        .collect()
}

/// A real mouse cursor built from the first frame, scaled correctly for HiDPI, so
/// hovering a preview shows the actual cursor.
pub fn gdk_cursor(cursor: &RawCursor) -> Option<gdk::Cursor> {
    let mut seen = Vec::new();
    let variants: Vec<(u32, gdk::Texture, u32, u32, u32, u32)> = cursor
        .images
        .iter()
        .filter(|i| {
            let first = !seen.contains(&i.size);
            seen.push(i.size);
            first
        })
        .map(|i| (i.size, texture(i), i.width, i.height, i.xhot, i.yhot))
        .collect();
    let fallback = variants.first()?.1.clone();
    gdk::Cursor::from_callback(
        move |_, size, scale, w, h, hx, hy| {
            let target = (size as f64 * scale).round() as u32;
            let best = variants
                .iter()
                .filter(|v| v.0 >= target)
                .min_by_key(|v| v.0)
                .or_else(|| variants.iter().max_by_key(|v| v.0));
            let Some((nominal, tex, iw, ih, ix, iy)) = best else {
                return fallback.clone();
            };
            // Image pixels per logical pixel.
            let ratio = *nominal as f64 / size.max(1) as f64;
            *w = (*iw as f64 / ratio).round() as i32;
            *h = (*ih as f64 / ratio).round() as i32;
            *hx = (*ix as f64 / ratio).round() as i32;
            *hy = (*iy as f64 / ratio).round() as i32;
            tex.clone()
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An XCursor file with the given (nominal size, side, delay) images, each filled
    /// with its own index so they can be told apart.
    fn xcursor(images: &[(u32, u32, u32)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |out: &mut Vec<u8>, vals: &[u32]| vals.iter().for_each(|v| out.extend(v.to_le_bytes()));
        put(&mut out, &[u32::from_le_bytes(*b"Xcur"), 16, 0x1_0000, images.len() as u32]);
        let mut pos = 16 + 12 * images.len() as u32;
        for (size, side, _) in images {
            put(&mut out, &[IMAGE_CHUNK, *size, pos]);
            pos += 36 + side * side * 4;
        }
        for (i, (size, side, delay)) in images.iter().enumerate() {
            put(&mut out, &[36, IMAGE_CHUNK, *size, 1, *side, *side, 0, 0, *delay]);
            out.extend(std::iter::repeat_n(i as u8, (side * side * 4) as usize));
        }
        out
    }

    #[test]
    fn reads_only_the_needed_images() {
        // Two sizes with three frames each.
        let file = xcursor(&[(24, 24, 50), (24, 24, 60), (24, 24, 70), (48, 48, 50), (48, 48, 60), (48, 48, 70)]);
        let path = std::env::temp_dir().join(format!("lookbook-test-{}.xcur", std::process::id()));
        std::fs::write(&path, file).unwrap();

        let (images, preview) = read_images(&path, 40).unwrap();
        assert_eq!(preview, 48);
        let got: Vec<(u32, u32, u8)> = images.iter().map(|i| (i.size, i.delay, i.pixels[0])).collect();
        // The first 24px frame for the hover cursor, and every 48px frame.
        assert_eq!(got, [(24, 50, 0), (48, 50, 3), (48, 60, 4), (48, 70, 5)]);
        assert_eq!(images[1].pixels.len(), 48 * 48 * 4);

        // Too big for every size: the largest is used.
        assert_eq!(read_images(&path, 200).unwrap().1, 48);
        std::fs::remove_file(&path).unwrap();
    }
}
