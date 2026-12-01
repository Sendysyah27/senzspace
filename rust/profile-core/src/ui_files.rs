//! Logika daftar file + pratinjau + tambah Space (fase 6 rewrite Rust).
//!
//! Cermin persis `FileManagerActivity.kt` (urut/saring/cari, menu,
//! seleksi, clipboard, pindah/hapus/ekspor/bagikan, folder sensitif),
//! `FileViewerActivity.kt` (jenis pratinjau, sampling gambar, batas
//! teks), dan `AddSpaceActivity.kt` (validasi nama + URL). Murni —
//! tanpa sentuh file/Android: Kotlin membaca direktori dan melempar
//! metadata entri sebagai string packed; modul ini menghitung urutan,
//! keputusan, dan teks. Penyimpanan + Intent tetap di Kotlin.
//!
//! Aturan yang dipertahankan persis:
//! - Folder dulu (A–Z), lalu file sesuai sortMode; sort stabil.
//! - Folder sensitif (audit v0.1.85 CODE-13): top-level `_log-*`
//!   dan `_live` tidak bisa dibagikan/diekspor.
//! - Batas pilih file: 100 MB; batas teks pratinjau: 512 KB.
//! - Nama file duplikat ditangani FileStore (sudah Rust, fase 2) —
//!   bukan di sini.

use crate::file_store::format_size;
use crate::jsonx::kotlin_trim;

/// Batas pilih file (100 MB, `PICK_MAX_BYTES`).
pub const PICK_MAX_BYTES: i64 = 100 * 1024 * 1024;

/// Batas teks pratinjau (512 KB, `MAX_TEXT_BYTES`).
pub const MAX_TEXT_BYTES: i64 = 512 * 1024;

/// Sisi terpanjang gambar pratinjau (`MAX_IMAGE_SIDE`).
pub const MAX_IMAGE_SIDE: i64 = 2048;

/// Label tombol urut (`sortLabel`).
pub fn sort_label(sort_mode: &str) -> &'static str {
    match sort_mode {
        "name" => "Nama A–Z",
        "date_asc" => "Terlama",
        "size_desc" => "Terbesar",
        "type" => "Tipe file",
        _ => "Terbaru",
    }
}

/// Item menu urut (`showSortMenu`): `"kunci|label"` per baris.
pub fn sort_menu() -> &'static str {
    "date_desc|Terbaru\ndate_asc|Terlama\nname|Nama A–Z\nsize_desc|Terbesar\ntype|Tipe file"
}

/// Item menu per entri (`showEntryMenu`), satu label per baris,
/// urutan persis Kotlin: file dulu (Lihat/Buka/Bagikan), lalu
/// Pindah…/Potong/Salin, lalu Ekstrak/Buat ZIP, Ganti nama, Detail,
/// Ekspor (file saja), Hapus.
pub fn entry_menu(is_folder: bool, ext_lower: &str) -> String {
    let mut items: Vec<&str> = Vec::new();
    if !is_folder {
        items.push("Lihat");
        items.push("Buka");
        items.push("Bagikan");
    }
    items.push("Pindah…");
    items.push("Potong");
    items.push("Salin");
    if ext_lower == "zip" {
        items.push("Ekstrak di sini");
    } else {
        items.push("Buat ZIP");
    }
    items.push("Ganti nama");
    items.push("Detail");
    if !is_folder {
        items.push("Ekspor");
    }
    items.push("Hapus");
    items.join("\n")
}

/// Ekstensi nama file (sesudah titik terakhir, "" bila tidak ada).
fn extension_of(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i + 1 < name.len() => name[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

struct Entry {
    idx: usize,
    name: String,
    is_dir: bool,
    size: i64,
    mtime: i64,
}

/// Urutan entri yang terlihat (`visibleEntries`).
///
/// Masukan: baris `"nama|is_dir(0|1)|size|mtime"`, `show_hidden`,
/// `query` (kosong = tanpa saring), `sort_mode`. Balik indeks asli
/// (posisi baris, mulai 0) dipisah koma, dalam urutan tampil:
/// folder dulu (nama kecil A–Z), lalu file sesuai sortMode
/// (name/date_asc/size_desc/type/else=date_desc). Sort stabil
/// seperti Kotlin `sortedBy`.
pub fn visible_order(
    entries_packed: &str,
    show_hidden: bool,
    query: &str,
    sort_mode: &str,
) -> String {
    let q = query.to_lowercase();
    let mut entries: Vec<Entry> = Vec::new();
    for (idx, line) in entries_packed.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let p: Vec<&str> = line.split('|').collect();
        if p.len() != 4 {
            continue;
        }
        let name = p[0].to_string();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        if !q.is_empty() && !name.to_lowercase().contains(&q) {
            continue;
        }
        entries.push(Entry {
            idx,
            name,
            is_dir: p[1] == "1",
            size: p[2].parse().unwrap_or(0),
            mtime: p[3].parse().unwrap_or(0),
        });
    }
    let mut folders: Vec<&Entry> = entries.iter().filter(|e| e.is_dir).collect();
    folders.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    let mut files: Vec<&Entry> = entries.iter().filter(|e| !e.is_dir).collect();
    match sort_mode {
        "name" => files.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        "date_asc" => files.sort_by_key(|e| e.mtime),
        "size_desc" => files.sort_by(|a, b| b.size.cmp(&a.size)),
        "type" => files.sort_by(|a, b| {
            let ka = format!("{}{}", extension_of(&a.name), a.name.to_lowercase());
            let kb = format!("{}{}", extension_of(&b.name), b.name.to_lowercase());
            ka.cmp(&kb)
        }),
        _ => files.sort_by(|a, b| b.mtime.cmp(&a.mtime)),
    }
    folders
        .iter()
        .chain(files.iter())
        .map(|e| e.idx.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// Teks breadcrumb (`render`): kosong = "Semua folder",
/// kalau tidak "File Manager › a › b".
pub fn breadcrumb(names_packed: &str) -> String {
    let names: Vec<&str> = names_packed.lines().filter(|l| !l.is_empty()).collect();
    if names.is_empty() {
        "Semua folder".to_string()
    } else {
        format!("File Manager › {}", names.join(" › "))
    }
}

/// Tombol Tempel tampil bila clipboard berisi item dan sedang di
/// dalam folder (`updatePasteBtn`).
pub fn paste_visible(clipboard_count: i64, in_folder: bool) -> bool {
    clipboard_count > 0 && in_folder
}

/// Baris aksi seleksi (`updateActionBar`): `"tampil(0|1)|teks"`.
pub fn action_bar(selected_count: i64) -> String {
    if selected_count > 0 {
        format!("1|{} dipilih", selected_count)
    } else {
        "0|".to_string()
    }
}

/// Aksi tombol kembali (`onBackPressed`): "clear" (batalkan seleksi)
/// bila ada yang dipilih, "up" (naik folder) bila di dalam folder,
/// "back" bila tidak.
pub fn back_action(selected_count: i64, depth: i64) -> &'static str {
    if selected_count > 0 {
        "clear"
    } else if depth > 0 {
        "up"
    } else {
        "back"
    }
}

/// Balik pilihan (`invertSelection`): entri tampil yang tadinya tidak
/// terpilih. Masukan nama dipisah baris; balik nama hasil dipisah
/// baris (urutan tampil dipertahankan).
pub fn invert_selection(visible_packed: &str, selected_packed: &str) -> String {
    let selected: Vec<&str> = selected_packed.lines().collect();
    visible_packed
        .lines()
        .filter(|n| !n.is_empty() && !selected.contains(n))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Folder sensitif (v0.1.85 CODE-13): komponen top-level di bawah
/// root adalah `_log-*` atau `_live`. `root` + `file` sudah kanonis
/// (dihitung Kotlin dari `canonicalFile`).
pub fn sensitive_top(root: &str, file: &str) -> bool {
    let prefix = format!("{}/", root.trim_end_matches('/'));
    let rest = match file.strip_prefix(&prefix) {
        Some(r) => r,
        None => return false,
    };
    let top = rest.split('/').next().unwrap_or("");
    top.starts_with("_log-") || top == "_live"
}

/// Keputusan bagikan (`shareFiles`). Baris item:
/// `"is_file(0|1)|sensitif(0|1)"`. Balik:
/// - "err_folder" = tidak ada file (folder tidak bisa dibagikan),
/// - "err_log" = ada file log (tidak bisa dibagikan),
/// - "ok_single" / "ok_multi" = lanjut kirim.
pub fn share_check(items_packed: &str) -> &'static str {
    let mut count = 0i64;
    for line in items_packed.lines() {
        if line.is_empty() {
            continue;
        }
        let p: Vec<&str> = line.split('|').collect();
        if p.len() != 2 || p[0] != "1" {
            continue;
        }
        if p[1] == "1" {
            return "err_log";
        }
        count += 1;
    }
    if count == 0 {
        "err_folder"
    } else if count == 1 {
        "ok_single"
    } else {
        "ok_multi"
    }
}

/// Ada file sensitif di antara file-file? (gerbang ekspor).
pub fn export_has_sensitive(items_packed: &str) -> bool {
    for line in items_packed.lines() {
        if line.is_empty() {
            continue;
        }
        let p: Vec<&str> = line.split('|').collect();
        if p.len() == 2 && p[0] == "1" && p[1] == "1" {
            return true;
        }
    }
    false
}

/// Gerbang ukuran pilih file (`pickFile`): tolak bila > 100 MB.
pub fn pick_size_ok(size: i64) -> bool {
    size <= PICK_MAX_BYTES
}

/// Toast clipboard: "N item disalin/dipotong — buka folder tujuan,
/// lalu Tempel".
pub fn clipboard_toast(count: i64, cut: bool) -> String {
    let verb = if cut { "dipotong" } else { "disalin" };
    format!("{} item {} — buka folder tujuan, lalu Tempel", count, verb)
}

/// Judul dialog hapus / pindah.
pub fn delete_title(count: i64) -> String {
    format!("Hapus {} item?", count)
}

pub fn move_title(count: i64) -> String {
    format!("Pindah {} item ke…", count)
}

/// Judul dialog folder baru.
pub fn new_folder_title(dir_name: &str) -> String {
    format!("Buat folder di \"{}\"", dir_name)
}

/// Jenis pratinjau (`FileViewerActivity`): "image" | "text" |
/// "video" | "unsupported".
pub fn viewer_kind(ext_lower: &str) -> &'static str {
    match ext_lower {
        "jpg" | "jpeg" | "png" | "webp" | "gif" => "image",
        "md" | "txt" | "srt" | "json" | "csv" | "html" | "htm" => "text",
        "mp4" | "mov" | "webm" => "video",
        _ => "unsupported",
    }
}

/// Faktor sampling gambar (`imageView`): gandakan selama sisi
/// terpanjang / sample masih > 2048.
pub fn image_sample(max_side: i64) -> i64 {
    let mut sample = 1i64;
    while max_side / sample > MAX_IMAGE_SIDE {
        sample *= 2;
    }
    sample
}

/// Teks terlalu besar untuk pratinjau? (batas 512 KB).
pub fn text_too_big(len: i64) -> bool {
    len > MAX_TEXT_BYTES
}

/// Pesan "file terlalu besar" (`textView`). `size_text` sudah
/// diformat Kotlin (`FileStore.formatSize`).
pub fn text_big_message(size_text: &str) -> String {
    format!(
        "File terlalu besar untuk dilihat di sini ({}).\nPakai tombol Buka di atas untuk membuka dengan app lain.",
        size_text
    )
}

/// Isi dialog Detail (`showDetailsDialog`). `size_text` /
/// `total_text` / `date_text` sudah diformat Kotlin; `rel` adalah
/// path relatif terhadap root SenzSpace.
// Sembilan argumen disengaja: cermin 1:1 potongan `details.append`.
#[allow(clippy::too_many_arguments)]
pub fn details_text(
    name: &str,
    is_dir: bool,
    mime: &str,
    size_text: &str,
    total_text: &str,
    files: i64,
    folders: i64,
    date_text: &str,
    rel: &str,
) -> String {
    let mut out = String::new();
    out.push_str(&format!("Nama: {}\n", name));
    out.push_str(&format!(
        "Jenis: {}\n",
        if is_dir { "Folder" } else { mime }
    ));
    if is_dir {
        out.push_str(&format!("Ukuran total: {}\n", total_text));
        out.push_str(&format!("Isi: {} file • {} folder\n", files, folders));
    } else {
        out.push_str(&format!("Ukuran: {}\n", size_text));
    }
    out.push_str(&format!("Diubah: {}\n", date_text));
    out.push_str(&format!("Lokasi: SenzSpace/{}", rel));
    out
}

/// Validasi tombol "Buat Space & Login" (`AddSpaceActivity`).
/// Balik "ok|url" atau "err|pesan toast". Aturan: nama kosong dulu,
/// lalu URL custom dinormalisasi (tambah "https://" bila tanpa skema)
/// dan ditolak bila akhirnya cuma "https://".
pub fn add_space_validate(name: &str, selected_site: &str, custom_url: &str) -> String {
    if kotlin_trim(name).is_empty() {
        return "err|Isi nama Space dulu".to_string();
    }
    if selected_site.is_empty() {
        let mut url = kotlin_trim(custom_url).to_string();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            url = format!("https://{}", url);
        }
        if url == "https://" {
            return "err|Isi alamat situs dulu".to_string();
        }
        return format!("ok|{}", url);
    }
    format!("ok|{}", selected_site)
}

/// Format ukuran via `file_store` (dipakai ulang di tes + pesan).
pub fn fmt_size(bytes: i64) -> String {
    format_size(bytes, ',')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_label_dan_menu() {
        assert_eq!(sort_label("name"), "Nama A–Z");
        assert_eq!(sort_label("date_asc"), "Terlama");
        assert_eq!(sort_label("size_desc"), "Terbesar");
        assert_eq!(sort_label("type"), "Tipe file");
        assert_eq!(sort_label("date_desc"), "Terbaru");
        assert_eq!(sort_label("aneh"), "Terbaru");
        assert!(sort_menu().contains("date_desc|Terbaru"));
        let m = entry_menu(false, "zip");
        assert_eq!(
            m,
            "Lihat\nBuka\nBagikan\nPindah…\nPotong\nSalin\nEkstrak di sini\nGanti nama\nDetail\nEkspor\nHapus"
        );
        let m = entry_menu(false, "mp4");
        assert!(m.contains("Buat ZIP"));
        assert!(m.contains("Ekspor"));
        let m = entry_menu(true, "");
        assert!(!m.contains("Lihat"));
        assert!(!m.contains("Ekspor"));
        assert!(m.contains("Buat ZIP"));
    }

    #[test]
    fn visible_order_folder_dulu_dan_mode() {
        // Baris: 0=dir b, 1=file z.txt lama, 2=file a.txt baru, 3=.hidden
        let packed = "b|1|0|100\nz.txt|0|10|100\na.txt|0|20|200\n.hidden|0|1|300";
        assert_eq!(visible_order(packed, false, "", "date_desc"), "0,2,1");
        assert_eq!(visible_order(packed, true, "", "date_desc"), "0,3,2,1");
        assert_eq!(visible_order(packed, false, "", "name"), "0,2,1");
        assert_eq!(visible_order(packed, false, "", "date_asc"), "0,1,2");
        assert_eq!(visible_order(packed, false, "", "size_desc"), "0,2,1");
        // Cari "a" (case-insensitive): folder b tidak cocok, a.txt cocok.
        assert_eq!(visible_order(packed, false, "A", "date_desc"), "2");
        // Mode type: urut ekstensi + nama (mp4 < txt; b.mp4 < c.mp4).
        let packed2 = "b.mp4|0|1|1\na.txt|0|1|1\nc.mp4|0|1|1";
        assert_eq!(visible_order(packed2, false, "", "type"), "0,2,1");
    }

    #[test]
    fn breadcrumb_paste_actionbar_back() {
        assert_eq!(breadcrumb(""), "Semua folder");
        assert_eq!(breadcrumb("space1\nsub"), "File Manager › space1 › sub");
        assert!(paste_visible(2, true));
        assert!(!paste_visible(0, true));
        assert!(!paste_visible(2, false));
        assert_eq!(action_bar(0), "0|");
        assert_eq!(action_bar(3), "1|3 dipilih");
        assert_eq!(back_action(2, 1), "clear");
        assert_eq!(back_action(0, 1), "up");
        assert_eq!(back_action(0, 0), "back");
        assert_eq!(invert_selection("a\nb\nc", "a\nc"), "b");
    }

    #[test]
    fn sensitive_top_dan_share_export() {
        let root = "/sdcard/Android/data/id.senzspace.debug/files/SenzSpace";
        assert!(sensitive_top(root, &format!("{}/_log-api/x.txt", root)));
        assert!(sensitive_top(
            root,
            &format!("{}/_live/space1-thumb.jpg", root)
        ));
        assert!(sensitive_top(
            root,
            &format!("{}/_log-crash/sub/x.txt", root)
        ));
        assert!(!sensitive_top(root, &format!("{}/space1/a.mp3", root)));
        assert!(!sensitive_top(root, "/sdcard/Download/x.txt"));
        assert!(!sensitive_top(root, root));
        assert_eq!(share_check(""), "err_folder");
        assert_eq!(share_check("0|0"), "err_folder");
        assert_eq!(share_check("1|0"), "ok_single");
        assert_eq!(share_check("1|0\n1|0"), "ok_multi");
        assert_eq!(share_check("1|1"), "err_log");
        assert_eq!(share_check("1|0\n0|0"), "ok_single");
        assert!(!export_has_sensitive("1|0\n1|0"));
        assert!(export_has_sensitive("1|0\n1|1"));
        assert!(pick_size_ok(100 * 1024 * 1024));
        assert!(!pick_size_ok(100 * 1024 * 1024 + 1));
    }

    #[test]
    fn toast_dan_judul() {
        assert_eq!(
            clipboard_toast(2, false),
            "2 item disalin — buka folder tujuan, lalu Tempel"
        );
        assert_eq!(
            clipboard_toast(1, true),
            "1 item dipotong — buka folder tujuan, lalu Tempel"
        );
        assert_eq!(delete_title(3), "Hapus 3 item?");
        assert_eq!(move_title(2), "Pindah 2 item ke…");
        assert_eq!(
            new_folder_title("Episode 37"),
            "Buat folder di \"Episode 37\""
        );
    }

    #[test]
    fn viewer_kind_sample_teks() {
        assert_eq!(viewer_kind("jpg"), "image");
        assert_eq!(viewer_kind("webp"), "image");
        assert_eq!(viewer_kind("md"), "text");
        assert_eq!(viewer_kind("json"), "text");
        assert_eq!(viewer_kind("mp4"), "video");
        assert_eq!(viewer_kind("pdf"), "unsupported");
        assert_eq!(viewer_kind(""), "unsupported");
        assert_eq!(image_sample(1000), 1);
        assert_eq!(image_sample(2048), 1);
        assert_eq!(image_sample(2049), 2);
        assert_eq!(image_sample(9000), 8);
        assert!(text_too_big(512 * 1024 + 1));
        assert!(!text_too_big(512 * 1024));
        assert!(text_big_message("1,0 MB").contains("1,0 MB"));
    }

    #[test]
    fn details_text_file_dan_folder() {
        let d = details_text(
            "a.mp3",
            false,
            "audio/mpeg",
            "3,2 MB",
            "",
            0,
            0,
            "1 Des 2026",
            "space1/a.mp3",
        );
        assert_eq!(
            d,
            "Nama: a.mp3\nJenis: audio/mpeg\nUkuran: 3,2 MB\nDiubah: 1 Des 2026\nLokasi: SenzSpace/space1/a.mp3"
        );
        let d = details_text(
            "space1",
            true,
            "",
            "",
            "12,0 MB",
            5,
            2,
            "1 Des 2026",
            "space1",
        );
        assert_eq!(
            d,
            "Nama: space1\nJenis: Folder\nUkuran total: 12,0 MB\nIsi: 5 file • 2 folder\nDiubah: 1 Des 2026\nLokasi: SenzSpace/space1"
        );
    }

    #[test]
    fn add_space_validate_cases() {
        assert_eq!(
            add_space_validate("", "https://claude.ai", ""),
            "err|Isi nama Space dulu"
        );
        assert_eq!(
            add_space_validate("  ", "https://claude.ai", ""),
            "err|Isi nama Space dulu"
        );
        assert_eq!(
            add_space_validate("Claude 7", "https://claude.ai", ""),
            "ok|https://claude.ai"
        );
        assert_eq!(
            add_space_validate("X", "", "example.com"),
            "ok|https://example.com"
        );
        assert_eq!(add_space_validate("X", "", "https://a.b"), "ok|https://a.b");
        assert_eq!(
            add_space_validate("X", "", "  "),
            "err|Isi alamat situs dulu"
        );
        assert_eq!(add_space_validate("X", "", ""), "err|Isi alamat situs dulu");
    }

    #[test]
    fn fmt_size_pemisah_koma_indonesia() {
        // fmt_size = format_size dengan pemisah desimal ',' (locale id_ID).
        assert_eq!(fmt_size(500), "500 B");
        assert_eq!(fmt_size(1536), "1,5 KB");
        assert_eq!(fmt_size(5 * 1024 * 1024), "5,0 MB");
        assert_eq!(fmt_size(1024 * 1024 * 1024), "1,00 GB");
        assert_eq!(fmt_size(1024), "1,0 KB");
    }
}
