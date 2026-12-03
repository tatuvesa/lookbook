//! Loading cursor images from XCursor themes for previews.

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
    /// The theme lacks this cursor and it came from a theme it inherits from.
    pub inherited: bool,
}

/// Finds and parses the first available name for a cursor state. Blocking.
pub fn load(theme: &str, names: &[&str]) -> Option<RawCursor> {
    let t = xcursor::CursorTheme::load(theme);
    let (path, depth) = names.iter().find_map(|n| t.load_icon_with_depth(n))?;
    let bytes = std::fs::read(path).ok()?;
    let images = xcursor::parser::parse_xcursor(&bytes)?
        .into_iter()
        .map(|i| RawImage {
            size: i.size,
            width: i.width,
            height: i.height,
            xhot: i.xhot,
            yhot: i.yhot,
            delay: i.delay,
            pixels: i.pixels_rgba,
        })
        .collect::<Vec<_>>();
    (!images.is_empty()).then_some(RawCursor { images, inherited: depth > 0 })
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
/// that big, or the largest available.
pub fn pick_size(cursor: &RawCursor, target: u32) -> u32 {
    let mut sizes: Vec<u32> = cursor.images.iter().map(|i| i.size).collect();
    sizes.sort_unstable();
    sizes.dedup();
    sizes
        .iter()
        .copied()
        .find(|s| *s >= target)
        .or(sizes.last().copied())
        .unwrap_or(0)
}

/// Animation frames (texture, delay in ms) at one nominal size.
pub fn frames(cursor: &RawCursor, size: u32) -> Vec<(gdk::Texture, u32)> {
    cursor
        .images
        .iter()
        .filter(|i| i.size == size)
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
