//! File Manager S1 — cermin persis `FileStore.kt`.
//!
//! Root kerja: `<external-files-dir>/SenzSpace` (path absolut diterima
//! dari Kotlin — `ctx.getExternalFilesDir(ROOT)`; modul ini tidak
//! memanggil API Android). Semua operasi file memakai path yang sama.
//!
//! Semantik Java yang direplikasi (bukan padanan Rust mentah):
//! - `File.nameWithoutExtension` / `File.extension` Kotlin:
//!   tanpa '.' -> nama utuh / ""; ".gitignore" -> "" / "gitignore"
//!   (diverifikasi dari bytecode kotlin-stdlib 1.9.21).
//! - `File(parent, child)`: child absolut -> child; selain itu gabung +
//!   normalisasi (buang "//" dan "."; ".." dipertahankan).
//! - `File.getCanonicalFile`: symlink diselesaikan per komponen;
//!   ".." sesudah symlink merujuk induk TARGET symlink.
//! - `String.trim()` Kotlin: buang karakter berkode <= U+0020.
//! - `String.format("%.1f")` Java: HALF-UP + pemisah desimal locale
//!   (diterima sebagai parameter dari Kotlin).
//! - `SimpleDateFormat("dd MMM HH:mm", id_ID)`: bulan Jan..Des.
//!
//! Yang TIDAK di-port (tetap Kotlin, butuh framework Android):
//! ekspor SAF/MediaStore, SharedPreferences custom-export, `R.drawable`.

use crate::jsonx::{java_format_fixed, kotlin_trim};
use serde::Serialize;
use std::path::{Component, Path, PathBuf};

pub const ROOT: &str = "SenzSpace";
pub const LIVE: &str = "_live";

/// Satu folder kerja (cermin `FileStore.Folder`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Folder {
    pub key: String,
    pub name: String,
    pub color: String,
}

impl Folder {
    fn new(key: &str, name: &str, color: &str) -> Self {
        Self {
            key: key.to_string(),
            name: name.to_string(),
            color: color.to_string(),
        }
    }
}

/// Daftar folder kerja (cermin `FileStore.FOLDERS`, urutan sama).
pub fn folders() -> Vec<Folder> {
    vec![
        Folder::new("space1", "Claude 1", "#5B5BD6"),
        Folder::new("space2", "Claude 2", "#0EA5A5"),
        Folder::new("space3", "Claude 3", "#E07A5F"),
        Folder::new("space4", "Claude 4", "#E5B567"),
        Folder::new("space5", "Claude 5", "#7BC47F"),
        Folder::new("space6", "Claude 6", "#D66BA5"),
        Folder::new("aistudio", "AI Studio", "#38BDF8"),
        Folder::new("space8", "Space 8", "#A78BFA"),
        Folder::new("space9", "Space 9", "#22D3EE"),
        Folder::new("space10", "Space 10", "#FB7185"),
        Folder::new("space11", "Space 11", "#5B5BD6"),
        Folder::new("space12", "Space 12", "#0EA5A5"),
        Folder::new("space13", "Space 13", "#E07A5F"),
        Folder::new("space14", "Space 14", "#E5B567"),
        Folder::new("space15", "Space 15", "#7BC47F"),
        Folder::new("space16", "Space 16", "#D66BA5"),
        Folder::new("space17", "Space 17", "#38BDF8"),
        Folder::new("space18", "Space 18", "#A78BFA"),
        Folder::new("space19", "Space 19", "#22D3EE"),
        Folder::new("space20", "Space 20", "#FB7185"),
        Folder::new("space21", "Space 21", "#5B5BD6"),
        Folder::new("space22", "Space 22", "#0EA5A5"),
        Folder::new("space23", "Space 23", "#E07A5F"),
        Folder::new("space24", "Space 24", "#E5B567"),
        Folder::new("space25", "Space 25", "#7BC47F"),
        Folder::new("space26", "Space 26", "#D66BA5"),
        Folder::new("space27", "Space 27", "#38BDF8"),
        Folder::new("space28", "Space 28", "#A78BFA"),
        Folder::new("space29", "Space 29", "#22D3EE"),
        Folder::new("space30", "Space 30", "#FB7185"),
        Folder::new("_inbox", "_Inbox-Bersama", "#8A94A6"),
        Folder::new("_arsip", "_Arsip-Episode", "#8A94A6"),
        Folder::new("_log-crash", "_Log-Crash", "#8A94A6"),
        Folder::new("_log-blob", "_Log-Blob", "#8A94A6"),
        Folder::new("_log-api", "_Log-Api", "#8A94A6"),
        Folder::new(LIVE, "_Live (thumbnail)", "#8A94A6"),
    ]
}

pub fn folder_by_key(key: &str) -> Option<Folder> {
    folders().into_iter().find(|f| f.key == key)
}

/// Folder bersama (selalu ada, bukan milik Space): kunci berawalan `_`
/// (_inbox, _arsip, _log-crash, _log-blob, _log-api, _live).
pub fn is_shared_key(key: &str) -> bool {
    key.starts_with('_')
}

/// Folder yang DITAMPILKAN: folder Space terdaftar (suffix ada di
/// registry) + folder bersama. Registry satu-satunya sumber kebenaran
/// tampilan — Space yang belum dibuat/dihapus tidak ditampilkan.
/// `folders()` penuh tetap untuk validasi API (permisif).
pub fn visible_folders(registered_suffixes: &[String]) -> Vec<Folder> {
    folders()
        .into_iter()
        .filter(|f| is_shared_key(&f.key) || registered_suffixes.iter().any(|s| s == &f.key))
        .collect()
}

/// Metadata satu entri file (untuk JSON ke Kotlin).
#[derive(Debug, Clone, Serialize)]
pub struct FileMeta {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub modified: i64,
}

fn meta_of(path: &Path) -> Option<FileMeta> {
    let md = std::fs::metadata(path).ok()?;
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let modified = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Some(FileMeta {
        name,
        dir: md.is_dir(),
        size: if md.is_file() { md.len() } else { 0 },
        modified,
    })
}

/// Nama file (komponen terakhir path) — cermin `File.name`.
pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `File.nameWithoutExtension` Kotlin (terverifikasi dari bytecode):
/// tanpa '.' -> nama utuh; ".gitignore" -> "".
pub fn name_without_extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(idx) => &name[..idx],
        None => name,
    }
}

/// `File.extension` Kotlin: tanpa '.' -> ""; ".gitignore" -> "gitignore".
pub fn extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(idx) => &name[idx + 1..],
        None => "",
    }
}

/// Normalisasi ala `java.io.File`: buang pemisah ganda + "."; ".."
/// dipertahankan (seperti `FileSystem.normalize` Unix).
pub fn java_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    let mut absolute = false;
    for comp in path.components() {
        match comp {
            Component::RootDir => absolute = true,
            Component::CurDir => {}
            Component::ParentDir => out.push(".."),
            Component::Normal(s) => out.push(s),
            Component::Prefix(_) => {}
        }
    }
    if absolute {
        let mut abs = PathBuf::from("/");
        abs.push(out);
        abs
    } else {
        out
    }
}

/// Gabung ala `new File(parent, child)`: child absolut -> child saja.
pub fn java_join(parent: &Path, child: &str) -> PathBuf {
    if child.starts_with('/') {
        java_normalize(Path::new(child))
    } else {
        java_normalize(&parent.join(child))
    }
}

/// `File.getCanonicalFile` Java: symlink diselesaikan per komponen
/// (termasuk komponen akhir); ".." merujuk induk target symlink.
/// Komponen yang belum ada dipertahankan leksikal (seperti Java).
pub fn java_canonical(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(path)
    };
    let mut out = PathBuf::from("/");
    for comp in abs.components() {
        match comp {
            Component::RootDir => {}
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(s) => {
                out.push(s);
                if let Ok(canon) = std::fs::canonicalize(&out) {
                    out = canon;
                }
            }
            Component::Prefix(_) => {}
        }
    }
    out
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// SATU gerbang path (v0.1.75): canonicalize, wajib di bawah root.
/// `None` bila keluar root.
pub fn resolve_under_root(root: &Path, parts: &[&str]) -> Option<PathBuf> {
    let root_canon = java_canonical(root);
    let mut cur = root_canon.clone();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        cur = java_join(&cur, part);
    }
    let canon = java_canonical(&cur);
    let root_s = path_str(&root_canon);
    let canon_s = path_str(&canon);
    let root_prefix = format!("{}/", root_s);
    if canon_s != root_s && !canon_s.starts_with(&root_prefix) {
        return None;
    }
    Some(canon)
}

/// File HARUS di bawah rootDir (canonical).
pub fn is_under_root(root: &Path, file: &Path) -> bool {
    let root_canon = java_canonical(root);
    let canon = java_canonical(file);
    let root_s = path_str(&root_canon);
    let canon_s = path_str(&canon);
    let root_prefix = format!("{}/", root_s);
    canon_s == root_s || canon_s.starts_with(&root_prefix)
}

/// Folder per kunci; kunci tidak valid -> sentinel di bawah root.
pub fn folder_dir(root: &Path, key: &str) -> PathBuf {
    resolve_under_root(root, &[key]).unwrap_or_else(|| root.join("invalid-key"))
}

pub fn live_dir(root: &Path) -> PathBuf {
    root.join(LIVE)
}

pub fn live_thumb_file(root: &Path, suffix: &str) -> PathBuf {
    live_dir(root).join(format!("{}.jpg", suffix))
}

pub fn live_status_file(root: &Path, suffix: &str) -> PathBuf {
    live_dir(root).join(format!("{}-status.txt", suffix))
}

pub fn snap_stuck_file(root: &Path, suffix: &str) -> PathBuf {
    live_dir(root).join(format!("{}-snapstuck.txt", suffix))
}

/// Buat folder yang ditampilkan (Space terdaftar + bersama) bila
/// belum ada. Folder Space tak terdaftar TIDAK dibuatkan; yang sudah
/// ada di disk (sisa Space dihapus) tidak disentuh — tampil lagi
/// beserta isinya bila Space dibuat lagi di slot yang sama.
pub fn ensure_visible(root: &Path, registered_suffixes: &[String]) {
    for f in visible_folders(registered_suffixes) {
        let _ = std::fs::create_dir_all(folder_dir(root, &f.key));
    }
    let _ = std::fs::create_dir_all(live_dir(root));
}

fn read_dir_sorted(dir: &Path) -> Vec<PathBuf> {
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return Vec::new(),
    };
    rd.filter_map(|e| e.ok().map(|e| e.path())).collect()
}

/// File saja, terbaru dulu (cermin `listFiles`).
pub fn list_files(root: &Path, key: &str) -> Vec<FileMeta> {
    let dir = folder_dir(root, key);
    if !dir.exists() {
        return Vec::new();
    }
    let mut out: Vec<FileMeta> = read_dir_sorted(&dir)
        .iter()
        .filter(|p| p.is_file())
        .filter_map(|p| meta_of(p))
        .collect();
    // sortedByDescending stabil (Rust sort_by stabil).
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}

/// Subfolder dulu (nama A-Z, tanpa peduli huruf), lalu file terbaru dulu.
pub fn list_entries(dir: &Path) -> Vec<FileMeta> {
    if !dir.exists() {
        return Vec::new();
    }
    let all = read_dir_sorted(dir);
    let mut folders: Vec<FileMeta> = all
        .iter()
        .filter(|p| p.is_dir())
        .filter_map(|p| meta_of(p))
        .collect();
    folders.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    let mut files: Vec<FileMeta> = all
        .iter()
        .filter(|p| p.is_file())
        .filter_map(|p| meta_of(p))
        .collect();
    files.sort_by(|a, b| b.modified.cmp(&a.modified));
    folders.extend(files);
    folders
}

/// File terbaru di folder (nama + modified), atau None.
pub fn newest_file(root: &Path, key: &str) -> Option<FileMeta> {
    let files = list_files(root, key);
    let mut best: Option<&FileMeta> = None;
    for f in &files {
        // maxByOrNull Kotlin: yang PERTAMA di antara yang terbesar.
        if best.is_none_or(|b| f.modified > b.modified) {
            best = Some(f);
        }
    }
    best.cloned()
}

/// Nama file aman sebagai SATU nama file (v0.1.85 CODE-01 + CODE-07).
pub fn is_safe_file_name(name: &str) -> bool {
    if crate::jsonx::is_blank_java(name) {
        return false;
    }
    if name == "." || name == ".." {
        return false;
    }
    if name.contains("..") {
        return false;
    }
    if name.contains('/') || name.contains('\\') {
        return false;
    }
    if name.contains('\u{0000}') || name.contains('\r') || name.contains('\n') || name.contains('"')
    {
        return false;
    }
    if name.starts_with('/') {
        return false;
    }
    true
}

/// Nama aman untuk header Content-Disposition (v0.1.85 CODE-07).
pub fn sanitize_file_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c == '\u{0000}' || c == '\r' || c == '\n' || c == '"' {
                '_'
            } else {
                c
            }
        })
        .collect();
    while s.contains("..") {
        s = s.replace("..", "__");
    }
    let t = kotlin_trim(&s);
    if t.is_empty() || t == "." || t == ".." {
        return "file".to_string();
    }
    t.to_string()
}

/// Nama file yang belum dipakai di folder. Err = nama tidak valid
/// (Kotlin melempar IllegalArgumentException — JANGAN disanitasi diam-diam).
pub fn unique_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if !is_safe_file_name(name) {
        return Err(format!("nama file tidak valid: {}", name));
    }
    let dir_canon = java_canonical(dir);
    let mut dest = dir_canon.join(name);
    let dest_canon = java_canonical(&dest);
    if dest_canon.parent().map(|p| p.to_path_buf()) != Some(dir_canon.clone()) {
        return Err(format!("nama file keluar dari folder: {}", name));
    }
    if !dest.exists() {
        return Ok(dest);
    }
    let base = name_without_extension(name);
    let ext = extension(name);
    let ext = if ext.is_empty() {
        String::new()
    } else {
        format!(".{}", ext)
    };
    let mut i = 1;
    loop {
        dest = dir_canon.join(format!("{} ({}){}", base, i, ext));
        if !dest.exists() {
            return Ok(dest);
        }
        i += 1;
    }
}

/// "nama (1).ext" berikutnya untuk nama yang bentrok (dipakai copy/move/
/// rename/export — persis pola Kotlin di keempat tempat itu).
fn next_unique_name(dir: &Path, name: &str) -> PathBuf {
    let base = name_without_extension(name);
    let ext = extension(name);
    let ext = if ext.is_empty() {
        String::new()
    } else {
        format!(".{}", ext)
    };
    let mut dest = dir.join(name);
    let mut i = 1;
    while dest.exists() {
        dest = dir.join(format!("{} ({}){}", base, i, ext));
        i += 1;
    }
    dest
}

fn copy_dir_recursive(src: &Path, dest: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dest)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dest_path = dest.join(entry.file_name());
        // Cermin FileTreeWalk (followLinks=false) + copyRecursively:
        // direktori ASLI -> rekursi; symlink -> JANGAN diikuti sebagai
        // direktori (symlink-ke-dir jadi folder KOSONG di tujuan,
        // symlink-ke-file disalin isinya).
        let sm = std::fs::symlink_metadata(&src_path)?;
        if sm.is_dir() {
            copy_dir_recursive(&src_path, &dest_path)?;
        } else if sm.file_type().is_symlink() {
            match std::fs::metadata(&src_path) {
                Ok(m) if m.is_dir() => {
                    std::fs::create_dir_all(&dest_path)?;
                }
                _ => {
                    std::fs::copy(&src_path, &dest_path)?;
                }
            }
        } else {
            std::fs::copy(&src_path, &dest_path)?;
        }
    }
    Ok(())
}

/// Salin file/folder ke folder tujuan (nama bentrok -> tambah (1), (2)).
/// None bila sumber di luar root / gagal.
pub fn copy_file(root: &Path, file: &Path, dest_key: &str) -> Option<PathBuf> {
    if !is_under_root(root, file) {
        return None;
    }
    let dest_dir = folder_dir(root, dest_key);
    if std::fs::create_dir_all(&dest_dir).is_err() {
        return None;
    }
    let name = file_name(file);
    let dest = next_unique_name(&dest_dir, &name);
    let ok = if file.is_dir() {
        copy_dir_recursive(file, &dest).is_ok()
    } else {
        if dest.exists() {
            return None;
        }
        std::fs::copy(file, &dest).is_ok()
    };
    if ok {
        Some(dest)
    } else {
        None
    }
}

/// Ganti nama file di tempat (nama bentrok -> tambah (1), (2)).
pub fn rename_file(root: &Path, file: &Path, new_name: &str) -> Option<PathBuf> {
    if !is_under_root(root, file) {
        return None;
    }
    let clean = kotlin_trim(new_name);
    if clean.is_empty() || clean.contains('/') || clean.contains('\\') {
        return None;
    }
    let parent = file.parent()?;
    let mut dest = parent.join(clean);
    if dest.exists() && path_str(&dest) != path_str(file) {
        dest = next_unique_name(parent, clean);
    }
    match std::fs::rename(file, &dest) {
        Ok(()) => Some(dest),
        Err(_) => None,
    }
}

/// Buat subfolder di dalam folder kerja.
pub fn new_folder(root: &Path, parent: &Path, name: &str) -> Option<PathBuf> {
    if !is_under_root(root, parent) {
        return None;
    }
    let clean = kotlin_trim(name);
    if clean.is_empty() || clean.contains('/') || clean.contains('\\') {
        return None;
    }
    let dir = parent.join(clean);
    if dir.exists() {
        return None;
    }
    match std::fs::create_dir_all(&dir) {
        Ok(()) => Some(dir),
        Err(_) => None,
    }
}

/// Total ukuran semua file di bawah satu folder (rekursif).
/// Cermin `walkTopDown` (followLinks=false): direktori ASLI saja yang
/// dijelajahi; symlink-ke-dir TIDAK dijelajahi dan TIDAK dihitung;
/// symlink-ke-file dihitung sebesar targetnya.
pub fn total_bytes_recursive(dir: &Path) -> u64 {
    if !dir.exists() {
        return 0;
    }
    let mut total: u64 = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in read_dir_sorted(&d) {
            let sm = match std::fs::symlink_metadata(&entry) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if sm.is_dir() {
                stack.push(entry);
            } else if sm.is_file() {
                total += sm.len();
            } else if sm.file_type().is_symlink() {
                if let Ok(m) = std::fs::metadata(&entry) {
                    if m.is_file() {
                        total += m.len();
                    }
                }
            }
        }
    }
    total
}

/// MIME dari ekstensi (cermin `MimeTypeMap.getMimeTypeFromExtension`;
/// tidak dikenal -> "application/octet-stream").
pub fn mime_type(file_name: &str) -> String {
    let ext = extension(file_name).to_lowercase();
    mime_for_ext(&ext).to_string()
}

fn mime_for_ext(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "avif" => "image/avif",
        "mp4" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "flv" => "video/x-flv",
        "wmv" => "video/x-ms-wmv",
        "3gp" => "video/3gpp",
        "3g2" => "video/3gpp2",
        "m4v" => "video/x-m4v",
        "mp3" => "audio/mpeg",
        "wav" => "audio/x-wav",
        "ogg" | "oga" => "audio/ogg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "opus" => "audio/opus",
        "mid" | "midi" => "audio/midi",
        "amr" => "audio/amr",
        "awb" => "audio/amr-wb",
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "txt" => "text/plain",
        // "md" TIDAK ada di AOSP MimeTypeMap -> octet-stream (bukan text/markdown).
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "text/xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "rtf" => "application/rtf",
        "epub" => "application/epub+zip",
        "zip" => "application/zip",
        "rar" => "application/vnd.rar",
        "7z" => "application/x-7z-compressed",
        "tar" => "application/x-tar",
        "gz" => "application/gzip",
        "bz2" => "application/x-bzip2",
        "xz" => "application/x-xz",
        "apk" => "application/vnd.android.package-archive",
        "srt" => "application/x-subrip",
        "vtt" => "text/vtt",
        _ => "application/octet-stream",
    }
}

pub fn count(root: &Path, key: &str) -> usize {
    list_files(root, key).len()
}

pub fn total_bytes(root: &Path, key: &str) -> u64 {
    list_files(root, key).iter().map(|f| f.size).sum()
}

/// Pindah file ke folder tujuan (nama bentrok -> tambah (1), (2)).
pub fn move_file(root: &Path, file: &Path, dest_key: &str) -> Option<PathBuf> {
    if !is_under_root(root, file) {
        return None;
    }
    let dest_dir = folder_dir(root, dest_key);
    if std::fs::create_dir_all(&dest_dir).is_err() {
        return None;
    }
    let name = file_name(file);
    let dest = next_unique_name(&dest_dir, &name);
    match std::fs::rename(file, &dest) {
        Ok(()) => Some(dest),
        Err(_) => None,
    }
}

/// Hapus file atau folder beserta isinya.
pub fn delete_file(root: &Path, file: &Path) -> bool {
    if !is_under_root(root, file) {
        return false;
    }
    if file.is_dir() {
        std::fs::remove_dir_all(file).is_ok()
    } else {
        std::fs::remove_file(file).is_ok()
    }
}

/// "1,5 KB" / "2.0 MB" — pemisah desimal dari locale perangkat (Kotlin
/// `String.format` memakai locale default; id_ID -> ',').
pub fn format_size(bytes: i64, decimal_sep: char) -> String {
    if bytes < 1024 {
        return format!("{} B", bytes);
    }
    if bytes < 1024 * 1024 {
        return format!(
            "{} KB",
            java_format_fixed(bytes as f64 / 1024.0, 1, decimal_sep)
        );
    }
    if bytes < 1024 * 1024 * 1024 {
        return format!(
            "{} MB",
            java_format_fixed(bytes as f64 / (1024.0 * 1024.0), 1, decimal_sep)
        );
    }
    format!(
        "{} GB",
        java_format_fixed(bytes as f64 / (1024.0 * 1024.0 * 1024.0), 2, decimal_sep)
    )
}

const BULAN_ID: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
];

/// "dd MMM HH:mm" SimpleDateFormat locale id_ID. `tz_offset_min` =
/// offset zona waktu perangkat pada saat itu (menit, dari
/// `TimeZone.getDefault().getOffset(millis)`).
pub fn format_date(millis: i64, tz_offset_min: i64) -> String {
    let local_ms = millis + tz_offset_min * 60_000;
    let days = local_ms.div_euclid(86_400_000);
    let secs_of_day = local_ms.rem_euclid(86_400_000) / 1000;
    let (year, month, day) = civil_from_days(days);
    let _ = year;
    let hh = secs_of_day / 3600;
    let mm = (secs_of_day % 3600) / 60;
    format!(
        "{:02} {} {:02}:{:02}",
        day,
        BULAN_ID[(month - 1) as usize],
        hh,
        mm
    )
}

/// Algoritma civil-from-days (Howard Hinnant): hari sejak epoch ->
/// (tahun, bulan 1-12, tanggal).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Kategori ikon vektor per tipe file (Kotlin memetakan ke R.drawable).
pub fn icon_category(file_name: &str) -> &'static str {
    match extension(file_name).to_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" => "image",
        "mp4" | "mov" | "webm" => "video",
        "mp3" | "wav" | "ogg" | "m4a" => "audio",
        "zip" | "rar" | "7z" => "archive",
        "md" | "txt" | "srt" | "json" | "csv" | "html" | "htm" => "code",
        _ => "file",
    }
}

/// Bisa dilihat di dalam app (gambar, teks, video).
pub fn is_previewable(file_name: &str) -> bool {
    matches!(
        extension(file_name).to_lowercase().as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "gif"
            | "md"
            | "txt"
            | "srt"
            | "json"
            | "csv"
            | "html"
            | "htm"
            | "mp4"
            | "mov"
            | "webm"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root() -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("senzspace-fs-test-{}-{}", std::process::id(), n));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("SenzSpace")
    }

    fn cleanup(root: &Path) {
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    fn nama_tanpa_ekstensi_dan_ekstensi() {
        assert_eq!(name_without_extension("file"), "file");
        assert_eq!(name_without_extension("file.txt"), "file");
        assert_eq!(name_without_extension("a.tar.gz"), "a.tar");
        assert_eq!(name_without_extension(".gitignore"), "");
        assert_eq!(name_without_extension("a."), "a");
        assert_eq!(extension("file"), "");
        assert_eq!(extension("file.txt"), "txt");
        assert_eq!(extension(".gitignore"), "gitignore");
        assert_eq!(extension("a."), "");
    }

    #[test]
    fn folders_tiga_puluh_enam_kunci_benar() {
        let f = folders();
        assert_eq!(f.len(), 36);
        assert_eq!(f[0].key, "space1");
        assert_eq!(f[6].key, "aistudio");
        assert_eq!(f[29].key, "space30");
        assert_eq!(f[35].key, "_live");
        assert_eq!(folder_by_key("space9").unwrap().name, "Space 9");
        assert_eq!(folder_by_key("space30").unwrap().name, "Space 30");
        assert!(folder_by_key("tidak-ada").is_none());
    }

    #[test]
    fn visible_folders_hanya_terdaftar_dan_bersama() {
        // Registry kosong: hanya 6 folder bersama.
        let v = visible_folders(&[]);
        assert_eq!(v.len(), 6);
        assert!(v.iter().all(|f| is_shared_key(&f.key)));
        // Terdaftar space1 + aistudio + space30: tampil, urutan katalog.
        let reg = vec![
            "space30".to_string(),
            "space1".to_string(),
            "aistudio".to_string(),
        ];
        let v = visible_folders(&reg);
        let keys: Vec<&str> = v.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "space1", "aistudio", "space30", "_inbox", "_arsip",
                "_log-crash", "_log-blob", "_log-api", "_live"
            ]
        );
        // Space tak terdaftar tidak tampil.
        assert!(!keys.contains(&"space9"));
        assert!(!keys.contains(&"space11"));
    }

    #[test]
    fn ensure_visible_tidak_membuat_folder_tak_terdaftar() {
        let root = temp_root();
        // Sisa folder Space dihapus + isinya: tidak disentuh.
        std::fs::create_dir_all(root.join("space9")).unwrap();
        std::fs::write(root.join("space9").join("lama.txt"), b"x").unwrap();
        ensure_visible(&root, &["space1".to_string()]);
        assert!(root.join("space1").is_dir());
        assert!(root.join("_inbox").is_dir());
        assert!(root.join("_live").is_dir());
        // Tak terdaftar + belum ada: tidak dibuatkan.
        assert!(!root.join("space11").exists());
        assert!(!root.join("space30").exists());
        // Sisa lama utuh.
        assert!(root.join("space9").join("lama.txt").exists());
        cleanup(&root);
    }

    #[test]
    fn resolve_under_root_menolak_traversal() {
        let root = temp_root();
        std::fs::create_dir_all(&root).unwrap();
        assert!(resolve_under_root(&root, &["space1"]).is_some());
        assert!(resolve_under_root(&root, &["..", "etc"]).is_none());
        assert!(resolve_under_root(&root, &["space1", "..", "..", "etc"]).is_none());
        assert!(resolve_under_root(&root, &["space1", "sub", "..", "ok.txt"]).is_some());
        assert_eq!(
            folder_dir(&root, "../x").file_name().unwrap(),
            "invalid-key"
        );
        cleanup(&root);
    }

    #[test]
    fn java_canonical_symlink_dan_titik_dua() {
        let root = temp_root();
        std::fs::create_dir_all(root.join("real")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
        // link/../x -> induk TARGET link (real), bukan link itu sendiri.
        let got = java_canonical(&root.join("link").join("..").join("x.txt"));
        assert_eq!(got, root.join("x.txt"));
        // /sdcard-style: symlink di tengah diselesaikan.
        let got2 = java_canonical(&root.join("link").join("dalam.txt"));
        assert_eq!(got2, root.join("real").join("dalam.txt"));
        cleanup(&root);
    }

    #[test]
    fn is_safe_dan_sanitize() {
        assert!(is_safe_file_name("video.mp4"));
        assert!(is_safe_file_name("a b (1).txt"));
        assert!(!is_safe_file_name(""));
        assert!(!is_safe_file_name("   "));
        assert!(!is_safe_file_name(".."));
        assert!(!is_safe_file_name("a..b"));
        assert!(!is_safe_file_name("a/b"));
        assert!(!is_safe_file_name("a\\b"));
        assert!(!is_safe_file_name("a\"b"));
        assert!(!is_safe_file_name("/abs"));
        assert!(!is_safe_file_name("a\nb"));
        assert_eq!(sanitize_file_name("a/b\\c\"d"), "a_b_c_d");
        assert_eq!(sanitize_file_name("a...b"), "a__.b");
        assert_eq!(sanitize_file_name("..."), "__.");
        assert_eq!(sanitize_file_name(".."), "__");
        assert_eq!(sanitize_file_name("  "), "file");
        assert_eq!(sanitize_file_name("a\r\nb"), "a__b");
    }

    #[test]
    fn unique_file_bentrok_nomor_urut() {
        let root = temp_root();
        let dir = root.join("_inbox");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        assert_eq!(
            unique_file(&dir, "a.txt").unwrap().file_name().unwrap(),
            "a (1).txt"
        );
        std::fs::write(dir.join("a (1).txt"), b"x").unwrap();
        assert_eq!(
            unique_file(&dir, "a.txt").unwrap().file_name().unwrap(),
            "a (2).txt"
        );
        assert_eq!(
            unique_file(&dir, "baru.mp4").unwrap().file_name().unwrap(),
            "baru.mp4"
        );
        assert!(unique_file(&dir, "../jahat").is_err());
        assert_eq!(
            unique_file(&dir, ".gitignore")
                .unwrap()
                .file_name()
                .unwrap(),
            ".gitignore"
        );
        std::fs::write(dir.join(".gitignore"), b"x").unwrap();
        assert_eq!(
            unique_file(&dir, ".gitignore")
                .unwrap()
                .file_name()
                .unwrap(),
            " (1).gitignore"
        );
        cleanup(&root);
    }

    #[test]
    fn copy_move_rename_delete_newfolder() {
        let root = temp_root();
        ensure_visible(&root, &[]);
        let src = root.join("_inbox").join("asal.txt");
        std::fs::write(&src, b"isi").unwrap();
        // copy
        let c = copy_file(&root, &src, "_arsip").unwrap();
        assert!(c.exists());
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "isi");
        // copy lagi -> nama (1)
        let c2 = copy_file(&root, &src, "_arsip").unwrap();
        assert_eq!(c2.file_name().unwrap(), "asal (1).txt");
        // rename
        let r = rename_file(&root, &c2, "baru.txt").unwrap();
        assert!(r.exists() && !c2.exists());
        // move
        let m = move_file(&root, &r, "_inbox").unwrap();
        assert!(m.exists());
        assert_eq!(m.file_name().unwrap(), "baru.txt");
        // newFolder + delete
        let nf = new_folder(&root, &root.join("_arsip"), "Ep 1").unwrap();
        assert!(nf.is_dir());
        assert!(new_folder(&root, &root.join("_arsip"), "Ep 1").is_none());
        assert!(new_folder(&root, &root.join("_arsip"), "a/b").is_none());
        assert!(delete_file(&root, &nf));
        assert!(!nf.exists());
        // di luar root ditolak
        assert!(copy_file(&root, Path::new("/etc/hostname"), "_arsip").is_none());
        assert!(!delete_file(&root, Path::new("/etc/hostname")));
        cleanup(&root);
    }

    #[test]
    fn list_files_dan_entries_urutan() {
        let root = temp_root();
        ensure_visible(&root, &["space1".to_string()]);
        let dir = root.join("space1");
        std::fs::write(dir.join("b.txt"), b"1").unwrap();
        std::fs::write(dir.join("a.txt"), b"2").unwrap();
        std::fs::create_dir(dir.join("Sub")).unwrap();
        std::fs::create_dir(dir.join("abc")).unwrap();
        let entries = list_entries(&dir);
        // folder dulu A-Z (case-insensitive), lalu file terbaru dulu
        assert_eq!(entries[0].name, "abc");
        assert_eq!(entries[1].name, "Sub");
        assert!(entries[0].dir && entries[1].dir);
        assert_eq!(list_files(&root, "space1").len(), 2);
        assert_eq!(count(&root, "space1"), 2);
        assert_eq!(total_bytes(&root, "space1"), 2);
        assert_eq!(total_bytes_recursive(&dir), 2);
        cleanup(&root);
    }

    #[test]
    fn mime_format_size_format_date() {
        assert_eq!(mime_type("a.mp4"), "video/mp4");
        assert_eq!(mime_type("A.JPG"), "image/jpeg");
        assert_eq!(mime_type("x.unknown"), "application/octet-stream");
        // AOSP MimeTypeMap tidak kenal "md" -> octet-stream.
        assert_eq!(mime_type("a.md"), "application/octet-stream");
        assert_eq!(mime_type("doc.pdf"), "application/pdf");
        assert_eq!(format_size(500, '.'), "500 B");
        assert_eq!(format_size(1536, '.'), "1.5 KB");
        assert_eq!(format_size(1536, ','), "1,5 KB");
        assert_eq!(format_size(2304, '.'), "2.3 KB");
        assert_eq!(format_size(5 * 1024 * 1024, '.'), "5.0 MB");
        // 1 Des 2026 08:00 WIB = 1796086800000 ms UTC; offset +420 mnt.
        assert_eq!(format_date(1796086800000, 420), "01 Des 08:00");
        // 15 Sep 2026 00:00 WIB = 1789405200000 ms UTC.
        assert_eq!(format_date(1789405200000, 420), "15 Sep 00:00");
        // Offset 0 -> jam UTC.
        assert_eq!(format_date(1796086800000, 0), "01 Des 01:00");
        assert_eq!(icon_category("a.jpg"), "image");
        assert_eq!(icon_category("a.zip"), "archive");
        assert_eq!(icon_category("a.xyz"), "file");
        assert!(is_previewable("a.mp4"));
        assert!(!is_previewable("a.zip"));
    }

    #[test]
    fn format_size_format_date_mime_batas() {
        // Batas unit: 1023 B, 1024 = 1.0 KB, 1 MB - 1 tetap KB
        // (1023.999 -> "1024.0" sesudah pembulatan 1 desimal), 1 MB, 1 GB.
        assert_eq!(format_size(0, '.'), "0 B");
        assert_eq!(format_size(1023, '.'), "1023 B");
        assert_eq!(format_size(1024, '.'), "1.0 KB");
        assert_eq!(format_size(1024 * 1024 - 1, '.'), "1024.0 KB");
        assert_eq!(format_size(1024 * 1024, '.'), "1.0 MB");
        assert_eq!(format_size(1024 * 1024 * 1024, '.'), "1.00 GB");
        assert_eq!(format_size(1536 * 1024 * 1024, '.'), "1.50 GB");
        // Negatif: cabang "< 1024" tanpa penjaga khusus.
        assert_eq!(format_size(-5, '.'), "-5 B");
        // Tanggal: epoch, sebelum epoch, kabisat, ganti tahun, offset negatif.
        assert_eq!(format_date(0, 0), "01 Jan 00:00");
        assert_eq!(format_date(-1, 0), "31 Des 23:59");
        assert_eq!(format_date(1709208000000, 0), "29 Feb 12:00");
        assert_eq!(format_date(1709208000000, 420), "29 Feb 19:00");
        assert_eq!(format_date(1798759800000, 60), "01 Jan 00:30");
        assert_eq!(format_date(1796085000000, -60), "30 Nov 23:30");
        // Mime: tanpa ekstensi, titik di akhir, dotfile, huruf besar.
        assert_eq!(mime_type("README"), "application/octet-stream");
        assert_eq!(mime_type("a."), "application/octet-stream");
        assert_eq!(mime_type(".mp4"), "video/mp4");
        assert_eq!(mime_type("A.MP4"), "video/mp4");
        assert_eq!(mime_type("a.TAR.GZ"), "application/gzip");
        // Ekstensi/nama: multi-titik, titik di akhir.
        assert_eq!(extension("a.b.c"), "c");
        assert_eq!(name_without_extension("a.b.c"), "a.b");
        assert_eq!(extension("a."), "");
        assert_eq!(name_without_extension("a."), "a");
        // Ikon + preview: huruf besar, srt/html, m4a.
        assert_eq!(icon_category("A.PNG"), "image");
        assert_eq!(icon_category("a.MP3"), "audio");
        assert_eq!(icon_category("a.srt"), "code");
        assert_eq!(icon_category("a.html"), "code");
        assert_eq!(icon_category("a.7z"), "archive");
        assert!(is_previewable("a.md"));
        assert!(is_previewable("a.srt"));
        assert!(is_previewable("A.JPG"));
        assert!(!is_previewable("a.pdf"));
        assert!(!is_previewable("a.mp3"));
        // is_safe: "." saja ditolak; "..a" ditolak (".." di mana saja);
        // NUL ditolak; NBSP saja LOLOS (bukan blank Java).
        assert!(!is_safe_file_name("."));
        assert!(!is_safe_file_name("..a"));
        assert!(!is_safe_file_name("a\u{0000}b"));
        assert!(is_safe_file_name("\u{00a0}"));
        // sanitize: "." -> "file"; spasi ujung dipangkas; 4 titik
        // -> 2 pasang "__" (replace tidak tumpang-tindih).
        assert_eq!(sanitize_file_name("."), "file");
        assert_eq!(sanitize_file_name("  a.mp4  "), "a.mp4");
        assert_eq!(sanitize_file_name("a....b"), "a____b");
    }
}
