//! Browsing and installing themes from the Pling store (gnome-look.org / store.kde.org),
//! through the same public OCS API that KDE's "Get New Stuff" uses.
//!
//! Network and disk work here blocks, so call it from a worker thread.

use std::collections::HashSet;
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::themes;

const API: &str = "https://api.pling.com/ocs/v1/content/data";
const MAX_DOWNLOAD: u64 = 1024 * 1024 * 1024;
const MAX_IMAGE: u64 = 20 * 1024 * 1024;
const ARCHIVE_SUFFIXES: &[&str] = &[
    ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tbz", ".tar.zst", ".tar", ".zip",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Icons,
    Cursors,
}

impl Kind {
    fn category(self) -> &'static str {
        match self {
            Kind::Icons => "132",   // Full Icon Themes
            Kind::Cursors => "107", // Cursors
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Downloads,
    Rating,
    Newest,
}

impl Sort {
    fn mode(self) -> &'static str {
        match self {
            Sort::Downloads => "down",
            Sort::Rating => "high",
            Sort::Newest => "new",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub size_kb: u64,
    /// Position in the store's download list (downloadlink1, downloadlink2…).
    pub index: u32,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub downloads: u64,
    /// 0–100.
    pub score: u32,
    pub thumb: Option<String>,
    pub previews: Vec<String>,
    pub files: Vec<FileEntry>,
    pub page_url: String,
}

pub struct Page {
    pub items: Vec<Item>,
    pub total: u64,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .user_agent(concat!("Lookbook/", env!("CARGO_PKG_VERSION")))
        .build()
}

fn text(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn is_archive(name: &str) -> bool {
    let n = name.to_lowercase();
    ARCHIVE_SUFFIXES.iter().any(|s| n.ends_with(s))
}

fn parse_item(v: &Value) -> Item {
    let mut files = Vec::new();
    for i in 1.. {
        let key = format!("downloadlink{i}");
        if v.get(&key).is_none() {
            break;
        }
        let name = text(v, &format!("downloadname{i}"));
        if !text(v, &key).is_empty() && is_archive(&name) {
            files.push(FileEntry {
                size_kb: text(v, &format!("downloadsize{i}")).parse().unwrap_or(0),
                name,
                index: i,
            });
        }
    }
    let previews: Vec<String> = (1..=10)
        .map(|i| text(v, &format!("previewpic{i}")))
        .filter(|s| !s.is_empty())
        .collect();
    // The image server resizes on the fly; a smaller copy loads much faster for cards.
    let thumb = Some(text(v, "smallpreviewpic1"))
        .filter(|s| !s.is_empty())
        .or_else(|| previews.first().cloned())
        .map(|u| u.replace("/cache/770x540-4/", "/cache/400x250-2/"));
    Item {
        id: text(v, "id"),
        name: text(v, "name"),
        author: text(v, "personid"),
        description: strip_html(&text(v, "description")),
        downloads: text(v, "downloads").parse().unwrap_or(0),
        score: text(v, "score").parse().unwrap_or(0),
        thumb,
        previews,
        files,
        page_url: text(v, "detailpage"),
    }
}

fn get_json(req: ureq::Request) -> Result<Value, String> {
    let v: Value = req
        .call()
        .map_err(|e| format!("Could not reach the store: {e}"))?
        .into_json()
        .map_err(|e| format!("Unexpected reply from the store: {e}"))?;
    if v.get("status").and_then(Value::as_str) != Some("ok") {
        return Err(format!("The store returned an error: {}", text(&v, "message")));
    }
    Ok(v)
}

/// One page (10 items) of search results.
pub fn search(kind: Kind, sort: Sort, query: &str, page: u32) -> Result<Page, String> {
    let mut req = agent()
        .get(API)
        .query("categories", kind.category())
        .query("sortmode", sort.mode())
        .query("page", &page.to_string())
        .query("format", "json");
    if !query.trim().is_empty() {
        req = req.query("search", query.trim());
    }
    let v = get_json(req)?;
    let items = v
        .get("data")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(parse_item).collect())
        .unwrap_or_default();
    Ok(Page {
        items,
        total: text(&v, "totalitems").parse().unwrap_or(0),
    })
}

/// Fetches one item again. Download links are signed and expire, so this is done
/// right before downloading.
fn fetch_raw(id: &str) -> Result<Value, String> {
    let v = get_json(agent().get(&format!("{API}/{id}")).query("format", "json"))?;
    v.get("data")
        .and_then(|d| d.as_array().and_then(|a| a.first().cloned()).or(Some(d.clone())))
        .filter(Value::is_object)
        .ok_or_else(|| "The store did not return this item".to_string())
}

fn download_to(url: &str, dest: &Path, limit: u64) -> Result<(), String> {
    let resp = agent()
        .get(url)
        .call()
        .map_err(|e| format!("Download failed: {e}"))?;
    let mut reader = resp.into_reader().take(limit + 1);
    let mut file = File::create(dest).map_err(|e| e.to_string())?;
    let n = std::io::copy(&mut reader, &mut file).map_err(|e| format!("Download failed: {e}"))?;
    if n > limit {
        let _ = fs::remove_file(dest);
        return Err("Download is too large".into());
    }
    file.flush().map_err(|e| e.to_string())
}

fn cache_dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("lookbook")
}

fn data_dir() -> PathBuf {
    // Same filesystem as ~/.local/share/icons, so installed themes can be moved, not copied.
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from(".local/share"))
        .join("lookbook")
}

/// Size of the cached preview images, in kB.
pub fn image_cache_kb() -> u64 {
    let Ok(entries) = fs::read_dir(cache_dir().join("images")) else { return 0 };
    let bytes: u64 = entries
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum();
    bytes.div_ceil(1024)
}

/// Deletes the cached preview images; they are downloaded again when needed.
pub fn clear_image_cache() -> Result<(), String> {
    match fs::remove_dir_all(cache_dir().join("images")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Image bytes for a preview, cached on disk.
pub fn fetch_image(url: &str) -> Result<Vec<u8>, String> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut h);
    let dir = cache_dir().join("images");
    let path = dir.join(format!("{:016x}", h.finish()));
    if let Ok(bytes) = fs::read(&path) {
        return Ok(bytes);
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("part");
    download_to(url, &tmp, MAX_IMAGE)?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    fs::read(&path).map_err(|e| e.to_string())
}

fn untar<R: Read>(reader: R, dest: &Path) -> Result<(), String> {
    let mut archive = tar::Archive::new(reader);
    archive.set_overwrite(true);
    // `unpack` refuses entries that would land outside `dest`.
    archive.unpack(dest).map_err(|e| format!("Could not extract: {e}"))
}

fn extract(archive: &Path, dest: &Path) -> Result<(), String> {
    let mut file = File::open(archive).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 262];
    let n = file.read(&mut magic).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let m = &magic[..n];
    if m.starts_with(&[0x1f, 0x8b]) {
        untar(flate2::read::GzDecoder::new(file), dest)
    } else if m.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) {
        untar(xz2::read::XzDecoder::new_multi_decoder(file), dest)
    } else if m.starts_with(b"BZh") {
        untar(bzip2::read::MultiBzDecoder::new(file), dest)
    } else if m.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        untar(zstd::Decoder::new(file).map_err(|e| e.to_string())?, dest)
    } else if m.starts_with(b"PK\x03\x04") {
        zip::ZipArchive::new(file)
            .and_then(|mut z| z.extract(dest))
            .map_err(|e| format!("Could not extract: {e}"))
    } else if n >= 262 && &m[257..262] == b"ustar" {
        untar(file, dest)
    } else {
        Err("Unsupported archive format".into())
    }
}

/// Folders inside an extracted archive that are ready-to-use themes.
fn find_theme_roots(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 5 {
        return;
    }
    if themes::read_index(dir).is_some() || dir.join("cursors").is_dir() {
        out.push(dir.to_path_buf());
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut subdirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    subdirs.sort();
    for d in subdirs {
        find_theme_roots(&d, out, depth + 1);
    }
}

fn archive_stem(name: &str) -> String {
    let lower = name.to_lowercase();
    ARCHIVE_SUFFIXES
        .iter()
        .find(|s| lower.ends_with(*s))
        .map(|s| name[..name.len() - s.len()].to_string())
        .unwrap_or_else(|| name.to_string())
}

fn copy_tree(src: &Path, dest: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let (from, to) = (entry.path(), dest.join(entry.file_name()));
        let ft = entry.file_type()?;
        if ft.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(&from)?, &to)?;
        } else if ft.is_dir() {
            copy_tree(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn remove_path(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(_) => Ok(()),
    }
}

/// Downloads one file of a store item and installs every theme in it into
/// `~/.local/share/icons`. Returns the installed theme folder names.
pub fn install(item_id: &str, file_index: u32) -> Result<Vec<String>, String> {
    let raw = fetch_raw(item_id)?;
    let item = parse_item(&raw);
    let link = text(&raw, &format!("downloadlink{file_index}"));
    let file_name = text(&raw, &format!("downloadname{file_index}"));
    if link.is_empty() {
        return Err("This download is no longer available".into());
    }

    let work = data_dir().join("staging").join(format!("{item_id}-{file_index}"));
    let _ = remove_path(&work);
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = (|| {
        let archive = work.join("download");
        download_to(&link, &archive, MAX_DOWNLOAD)?;
        let out = work.join("out");
        fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        extract(&archive, &out)?;

        let mut roots = Vec::new();
        find_theme_roots(&out, &mut roots, 0);
        if roots.is_empty() {
            return Err("No ready-to-use theme found in this download. It may need to be built from source first.".to_string());
        }

        let icons_dir = themes::user_icons_dir();
        fs::create_dir_all(&icons_dir).map_err(|e| e.to_string())?;
        let mut installed = Vec::new();
        for root in roots {
            let name = if root == out {
                archive_stem(&file_name)
            } else {
                root.file_name().unwrap_or_default().to_string_lossy().to_string()
            };
            if name.is_empty() || name.starts_with('.') || name.contains('/') {
                continue;
            }
            let dest = icons_dir.join(&name);
            // Same folder name means the same theme: replace it (an update or reinstall).
            remove_path(&dest).map_err(|e| format!("Could not replace {name}: {e}"))?;
            if fs::rename(&root, &dest).is_err() {
                copy_tree(&root, &dest).map_err(|e| format!("Could not install {name}: {e}"))?;
            }
            installed.push(name);
        }
        if installed.is_empty() {
            return Err("No usable theme folders in this download".into());
        }
        // Caches are built only once every folder is in place, because themes in one
        // download may link into each other.
        for name in &installed {
            let dest = icons_dir.join(name);
            if themes::read_index(&dest).is_some_and(|m| m.contains_key("Directories")) {
                let _ = std::process::Command::new("gtk-update-icon-cache")
                    .args(["-q", "-t", "-f"])
                    .arg(&dest)
                    .status();
            }
        }
        Ok(installed)
    })();
    let _ = remove_path(&work);

    let installed = result?;
    record_install(&item.id, &item.name, &file_name, &installed);
    Ok(installed)
}

// --- Record of what was installed from the store ---------------------------------

fn manifest_path() -> PathBuf {
    data_dir().join("installed.json")
}

fn load_manifest() -> Value {
    fs::read_to_string(manifest_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}))
}

fn save_manifest(v: &Value) {
    let path = manifest_path();
    if let Some(p) = path.parent() {
        let _ = fs::create_dir_all(p);
    }
    if let Ok(s) = serde_json::to_string_pretty(v) {
        let _ = fs::write(path, s);
    }
}

fn record_install(item_id: &str, item_name: &str, file_name: &str, theme_ids: &[String]) {
    let mut m = load_manifest();
    let entry = m
        .as_object_mut()
        .unwrap()
        .entry(item_id)
        .or_insert_with(|| serde_json::json!({ "files": {} }));
    entry["name"] = serde_json::json!(item_name);
    if !entry["files"].is_object() {
        entry["files"] = serde_json::json!({});
    }
    entry["files"][file_name] = serde_json::json!(theme_ids);
    save_manifest(&m);
}

/// Store files of an item whose themes are still installed.
pub fn installed_files(item_id: &str) -> HashSet<String> {
    let icons_dir = themes::user_icons_dir();
    let m = load_manifest();
    let Some(files) = m.get(item_id).and_then(|e| e.get("files")).and_then(Value::as_object) else {
        return HashSet::new();
    };
    files
        .iter()
        .filter(|(_, ids)| {
            ids.as_array().is_some_and(|ids| {
                ids.iter()
                    .filter_map(Value::as_str)
                    .any(|id| icons_dir.join(id).exists())
            })
        })
        .map(|(f, _)| f.clone())
        .collect()
}

/// Forget a theme folder that was removed.
pub fn forget_theme(theme_id: &str) {
    let mut m = load_manifest();
    let Some(items) = m.as_object_mut() else { return };
    for entry in items.values_mut() {
        if let Some(files) = entry.get_mut("files").and_then(Value::as_object_mut) {
            for ids in files.values_mut() {
                if let Some(a) = ids.as_array_mut() {
                    a.retain(|v| v.as_str() != Some(theme_id));
                }
            }
            files.retain(|_, ids| ids.as_array().is_some_and(|a| !a.is_empty()));
        }
    }
    items.retain(|_, e| e.get("files").and_then(Value::as_object).is_some_and(|f| !f.is_empty()));
    save_manifest(&m);
}

// --- Formatting helpers -------------------------------------------------------------

/// Turns the store's HTML descriptions into plain text.
pub fn strip_html(html: &str) -> String {
    let mut out = String::new();
    let mut tag = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        if in_tag {
            if c == '>' {
                in_tag = false;
                let t = tag.trim().to_lowercase();
                if t.starts_with("br") || ["/p", "/li", "/div", "/h1", "/h2", "/h3", "/h4", "/ul"].iter().any(|x| t.starts_with(x)) {
                    out.push('\n');
                } else if t == "li" || t.starts_with("li ") {
                    out.push_str("• ");
                }
                tag.clear();
            } else {
                tag.push(c);
            }
        } else if c == '<' {
            in_tag = true;
        } else {
            out.push(c);
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&amp;", "&");
    let mut cleaned = String::new();
    let mut blank = 0;
    for line in out.lines().map(str::trim_end) {
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        cleaned.push_str(line);
        cleaned.push('\n');
    }
    cleaned.trim().to_string()
}

pub fn format_count(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}K", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

pub fn format_size(kb: u64) -> String {
    if kb == 0 {
        String::new()
    } else if kb < 1024 {
        format!("{kb} KB")
    } else {
        format!("{:.1} MB", kb as f64 / 1024.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::tests::tempdir;

    fn tar_entry(builder: &mut tar::Builder<Vec<u8>>, raw_name: &[u8], data: &[u8]) {
        let mut header = tar::Header::new_old();
        // Written straight into the header so names like "../x" can be produced.
        header.as_old_mut().name[..raw_name.len()].copy_from_slice(raw_name);
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::Regular);
        header.set_cksum();
        builder.append(&header, data).unwrap();
    }

    #[test]
    fn extraction_stays_inside_its_folder() {
        let dir = tempdir("extract");
        let mut b = tar::Builder::new(Vec::new());
        tar_entry(&mut b, b"Theme/index.theme", b"[Icon Theme]\nName=T\nDirectories=apps\n");
        tar_entry(&mut b, b"../escaped.txt", b"bad");
        tar_entry(&mut b, b"/tmp/absolute-escape.txt", b"bad");
        let tar_bytes = b.into_inner().unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&tar_bytes).unwrap();
        let archive = dir.join("a.tar.gz");
        fs::write(&archive, gz.finish().unwrap()).unwrap();

        let out = dir.join("out");
        fs::create_dir_all(&out).unwrap();
        let _ = extract(&archive, &out);
        assert!(out.join("Theme/index.theme").is_file());
        assert!(!dir.join("escaped.txt").exists());
        assert!(!Path::new("/tmp/absolute-escape.txt").exists());
    }

    #[test]
    fn finds_ready_to_use_themes() {
        let dir = tempdir("roots");
        fs::create_dir_all(dir.join("Pack/Light/apps")).unwrap();
        fs::write(dir.join("Pack/Light/index.theme"), "[Icon Theme]\nName=L\nDirectories=apps\n").unwrap();
        fs::create_dir_all(dir.join("Pack/Cursor/cursors")).unwrap();
        fs::create_dir_all(dir.join("Pack/src")).unwrap();
        fs::write(dir.join("Pack/README.md"), "hi").unwrap();
        let mut roots = Vec::new();
        find_theme_roots(&dir, &mut roots, 0);
        let names: Vec<_> = roots.iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(names, ["Cursor", "Light"]);
    }

    #[test]
    fn helpers() {
        assert_eq!(archive_stem("Colloid-Green.tar.xz"), "Colloid-Green");
        assert_eq!(archive_stem("pack.ZIP"), "pack");
        assert!(is_archive("x.tar.zst") && !is_archive("x.deb"));
        assert_eq!(strip_html("<p>Hi &amp; bye</p><ul><li>one</li></ul>"), "Hi & bye\n• one");
        assert_eq!(format_count(3_118_105), "3.1M");
        assert_eq!(format_size(4503), "4.4 MB");
    }
}
