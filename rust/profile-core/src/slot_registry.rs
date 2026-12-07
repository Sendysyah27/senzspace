//! Slot registry Android (SenzSpace) — cermin persis SpaceRegistry.kt.
//!
//! Penyimpanan JSON di SharedPreferences "senzspace_registry", kunci
//! "spaces_json":
//! `[{"slot":1,"name":"Claude 1","color":"#5B5BD6","url":"https://claude.ai","preset":true}, ...]`
//!
//! Aturan (sumber kebenaran di sini, bukan di Kotlin):
//! - maks 10 Space (D1); tambah = slot kosong pertama 1..=10.
//! - seed 9 entri (Claude 1-6 + AI Studio + YT Studio slot 9-10,
//!   v0.1.58). Slot 8 (Transkrip) HANYA ada di install lama — seed
//!   TIDAK menciptakannya, sama seperti Kotlin.
//! - migrasi satu-kali (idempotent): tambah entri YT Studio HANYA bila
//!   slot 9/10 kosong; JANGAN PERNAH menimpa entri yang sudah ada.
//! - hapus membebaskan slotnya; rename diam bila slot tidak ada.
//!
//! Perilaku gagal-parse: seperti Kotlin — JSON rusak -> kembali ke seed
//! TANPA menyimpan (pemanggil yang memutuskan menyimpan atau tidak
//! lewat flag `changed` dari [`load_effective`]).
//!
//! Catatan byte: serde_json TIDAK meng-escape `/` seperti org.json
//! (`https:\/\/claude.ai` vs `https://claude.ai`); nilai hasil parse
//! identik, tidak ada kode yang membandingkan byte mentah JSON.

use serde::{Deserialize, Serialize};

/// Batas maksimal Space (D1) — sama dengan `SpaceRegistry.MAX_SPACES`.
pub const MAX_SPACES: usize = 10;

/// Satu entri Space. Urutan field = urutan kunci JSON org.json
/// (slot, name, color, url, preset).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotEntry {
    pub slot: i32,
    pub name: String,
    pub color: String,
    pub url: String,
    #[serde(default)]
    pub preset: bool,
}

impl SlotEntry {
    pub fn new(slot: i32, name: &str, color: &str, url: &str, preset: bool) -> Self {
        Self {
            slot,
            name: name.to_string(),
            color: color.to_string(),
            url: url.to_string(),
            preset,
        }
    }
}

/// Palet warna (sama dengan `SpaceRegistry.PALETTE`).
pub const PALETTE: [&str; 10] = [
    "#5B5BD6", "#0EA5A5", "#E07A5F", "#E5B567", "#7BC47F", "#D66BA5", "#38BDF8", "#A78BFA",
    "#22D3EE", "#FB7185",
];

/// Suffix proses/direktori data WebView per slot: slot 7 = "aistudio",
/// sisanya "space<N>" (sama dengan `SpaceRegistry.suffixForSlot`).
pub fn suffix_for_slot(slot: i32) -> String {
    if slot == 7 {
        "aistudio".to_string()
    } else {
        format!("space{}", slot)
    }
}

/// Entri YT Studio slot 9-10 (v0.1.58). Warna = 2 warna PALETTE pertama
/// yang belum terpakai (slot 1-7 pakai 7 warna pertama; slot 8 Transkrip
/// menduplikasi #E5B567 milik slot 4).
pub fn yt_studio_entries() -> Vec<SlotEntry> {
    vec![
        SlotEntry::new(
            9,
            "YT Studio",
            "#A78BFA",
            "https://studio.youtube.com",
            true,
        ),
        SlotEntry::new(
            10,
            "YT Studio 2",
            "#22D3EE",
            "https://studio.youtube.com",
            true,
        ),
    ]
}

/// Seed registry: Claude 1-6 + AI Studio + YT Studio 9-10 (9 entri).
pub fn seed_entries() -> Vec<SlotEntry> {
    let mut v = vec![
        SlotEntry::new(1, "Claude 1", "#5B5BD6", "https://claude.ai", true),
        SlotEntry::new(2, "Claude 2", "#0EA5A5", "https://claude.ai", true),
        SlotEntry::new(3, "Claude 3", "#E07A5F", "https://claude.ai", true),
        SlotEntry::new(4, "Claude 4", "#E5B567", "https://claude.ai", true),
        SlotEntry::new(5, "Claude 5", "#7BC47F", "https://claude.ai", true),
        SlotEntry::new(6, "Claude 6", "#D66BA5", "https://claude.ai", true),
        SlotEntry::new(
            7,
            "AI Studio",
            "#38BDF8",
            "https://aistudio.google.com",
            true,
        ),
    ];
    v.extend(yt_studio_entries());
    v
}

/// Seed sebagai JSON.
pub fn seed_json() -> String {
    serialize_entries(&seed_entries())
}

/// Parse JSON registry. `preset` hilang -> false (seperti
/// `optBoolean("preset", false)` di Kotlin); field lain hilang / tipe
/// salah -> Err (seperti `getInt`/`getString` di Kotlin).
pub fn parse_entries(json: &str) -> Result<Vec<SlotEntry>, serde_json::Error> {
    serde_json::from_str(json)
}

/// Serialisasi daftar entri ke JSON (compact, urutan kunci tetap).
pub fn serialize_entries(entries: &[SlotEntry]) -> String {
    serde_json::to_string(entries).unwrap_or_else(|_| "[]".to_string())
}

/// Sortir stabil per slot (seperti `sortBy { it.slot }` di Kotlin).
fn sort_entries(entries: &mut [SlotEntry]) {
    entries.sort_by_key(|e| e.slot);
}

/// Muat registry efektif dari JSON mentah yang tersimpan (`None` = belum
/// ada simpanan). Kembalikan `(json_efektif, changed)`:
/// - `None` -> seed, `changed = true` (pemanggil menyimpan).
/// - parse gagal -> seed, `changed = false` (pemanggil TIDAK menyimpan,
///   sama seperti Kotlin: seed dikembalikan tanpa save).
/// - parse OK -> urut per slot + migrasi slot 9/10 yang kosong;
///   `changed = true` hanya bila ada entri yang ditambahkan.
pub fn load_effective(raw: Option<&str>) -> (String, bool) {
    let Some(raw) = raw else {
        return (seed_json(), true);
    };
    let mut entries = match parse_entries(raw) {
        Ok(e) => e,
        Err(_) => return (seed_json(), false),
    };
    sort_entries(&mut entries);
    let used: std::collections::HashSet<i32> = entries.iter().map(|e| e.slot).collect();
    let missing: Vec<SlotEntry> = yt_studio_entries()
        .into_iter()
        .filter(|e| !used.contains(&e.slot))
        .collect();
    if missing.is_empty() {
        return (serialize_entries(&entries), false);
    }
    entries.extend(missing);
    sort_entries(&mut entries);
    (serialize_entries(&entries), true)
}

/// Tambah Space di slot kosong pertama. `None` bila sudah 10 Space
/// (atau tidak ada slot kosong — mis. duplikat slot di simpanan).
/// Kembalikan `(slot_yang_dipakai, json_baru)`.
/// JSON rusak -> diperlakukan sebagai seed (seperti `load()` Kotlin
/// yang mengembalikan seed saat parse gagal).
pub fn add_entry(json: &str, name: &str, color: &str, url: &str) -> Option<(i32, String)> {
    let mut entries = parse_entries(json).unwrap_or_else(|_| seed_entries());
    if entries.len() >= MAX_SPACES {
        return None;
    }
    let used: std::collections::HashSet<i32> = entries.iter().map(|e| e.slot).collect();
    let slot = (1..=MAX_SPACES as i32).find(|s| !used.contains(s))?;
    entries.push(SlotEntry::new(slot, name, color, url, false));
    sort_entries(&mut entries);
    Some((slot, serialize_entries(&entries)))
}

/// Rename Space di slot. Kembalikan `(json, changed)` — `changed = false`
/// bila slot tidak ada (pemanggil tidak menyimpan, seperti Kotlin).
pub fn rename_entry(json: &str, slot: i32, new_name: &str) -> (String, bool) {
    let mut entries = parse_entries(json).unwrap_or_else(|_| seed_entries());
    match entries.iter_mut().find(|e| e.slot == slot) {
        Some(e) => {
            e.name = new_name.to_string();
            sort_entries(&mut entries);
            (serialize_entries(&entries), true)
        }
        None => (serialize_entries(&entries), false),
    }
}

/// Hapus Space di slot (semua entri dengan slot itu). Selalu kembalikan
/// JSON baru — pemanggil selalu menyimpan (seperti Kotlin).
pub fn remove_entry(json: &str, slot: i32) -> String {
    let mut entries = parse_entries(json).unwrap_or_else(|_| seed_entries());
    entries.retain(|e| e.slot != slot);
    serialize_entries(&entries)
}

/// Cari entri berdasarkan suffix proses ("space<N>" / "aistudio").
pub fn find_by_suffix(json: &str, suffix: &str) -> Option<SlotEntry> {
    let entries = parse_entries(json).unwrap_or_else(|_| seed_entries());
    entries
        .into_iter()
        .find(|e| suffix_for_slot(e.slot) == suffix)
}


/// Nama kelas Activity sederhana untuk slot — cermin
/// `SpaceRegistry.activityForSlot` Kotlin (tanpa `else` yang jatuh
/// ke Space10Activity untuk nilai di luar 1..=9, persis Kotlin).
pub fn activity_simple_name(slot: i64) -> &'static str {
    match slot {
        1 => "Space1Activity",
        2 => "Space2Activity",
        3 => "Space3Activity",
        4 => "Space4Activity",
        5 => "Space5Activity",
        6 => "Space6Activity",
        7 => "AiStudioActivity",
        8 => "Space8Activity",
        9 => "Space9Activity",
        _ => "Space10Activity",
    }
}

/// Bersihkan file milik slot — cermin `cleanupSlotFiles` Kotlin
/// (best-effort): direktori data WebView `app_webview_<suffix>` +
/// file `space_<suffix>.txt`. Marker limit dihapus pemanggil lewat
/// `SpaceStatus.clearLimit` (tetap Kotlin, seperti aslinya).
/// Kembalikan jumlah yang berhasil dihapus (0..=2).
pub fn cleanup_slot_files(data_dir: &std::path::Path, files_dir: &std::path::Path, suffix: &str) -> i64 {
    let mut n: i64 = 0;
    let webview = data_dir.join(format!("app_webview_{}", suffix));
    if webview.exists() && std::fs::remove_dir_all(&webview).is_ok() {
        n += 1;
    }
    let marker = files_dir.join(format!("space_{}.txt", suffix));
    if marker.exists() && std::fs::remove_file(&marker).is_ok() {
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_json_kotlin_style() -> String {
        // Byte persis yang ditulis org.json untuk seed (kecuali escape `/`):
        // dipakai untuk memastikan urutan field + nilai sama.
        seed_json()
    }

    #[test]
    fn seed_sembilan_entri_slot_1_7_9_10() {
        let entries = seed_entries();
        assert_eq!(entries.len(), 9);
        assert_eq!(
            entries.iter().map(|e| e.slot).collect::<Vec<_>>(),
            vec![1, 2, 3, 4, 5, 6, 7, 9, 10]
        );
        assert_eq!(entries[0].name, "Claude 1");
        assert_eq!(entries[0].color, "#5B5BD6");
        assert_eq!(entries[6].name, "AI Studio");
        assert_eq!(entries[6].url, "https://aistudio.google.com");
        assert_eq!(entries[7].name, "YT Studio");
        assert_eq!(entries[7].color, "#A78BFA");
        assert_eq!(entries[8].name, "YT Studio 2");
        assert_eq!(entries[8].color, "#22D3EE");
        assert!(entries.iter().all(|e| e.preset));
    }

    #[test]
    fn seed_json_urutan_field_sama_dengan_kotlin() {
        let json = seed_json_kotlin_style();
        assert!(json.starts_with(
            r##"[{"slot":1,"name":"Claude 1","color":"#5B5BD6","url":"https://claude.ai","preset":true},"##
        ));
        assert!(json.contains(r##"{"slot":7,"name":"AI Studio","color":"#38BDF8","url":"https://aistudio.google.com","preset":true}"##));
        assert!(json.contains(r##"{"slot":10,"name":"YT Studio 2","color":"#22D3EE","url":"https://studio.youtube.com","preset":true}]"##));
    }

    #[test]
    fn load_tanpa_simpanan_kembalikan_seed_dan_changed() {
        let (json, changed) = load_effective(None);
        assert!(changed);
        assert_eq!(parse_entries(&json).unwrap().len(), 9);
    }

    #[test]
    fn load_json_rusak_kembalikan_seed_tanpa_changed() {
        let (json, changed) = load_effective(Some("bukan json {{["));
        assert!(!changed, "parse gagal: Kotlin tidak menyimpan seed");
        assert_eq!(parse_entries(&json).unwrap().len(), 9);
    }

    #[test]
    fn migrasi_slot_9_10_tambah_yang_kosong_saja() {
        // Registry lama: 8 entri (1-7 + slot 8 Transkrip, warna duplikat).
        let lama = r##"[{"slot":1,"name":"Claude 1","color":"#5B5BD6","url":"https://claude.ai","preset":true},{"slot":2,"name":"Claude 2","color":"#0EA5A5","url":"https://claude.ai","preset":true},{"slot":3,"name":"Claude 3","color":"#E07A5F","url":"https://claude.ai","preset":true},{"slot":4,"name":"Claude 4","color":"#E5B567","url":"https://claude.ai","preset":true},{"slot":5,"name":"Claude 5","color":"#7BC47F","url":"https://claude.ai","preset":true},{"slot":6,"name":"Claude 6","color":"#D66BA5","url":"https://claude.ai","preset":true},{"slot":7,"name":"AI Studio","color":"#38BDF8","url":"https://aistudio.google.com","preset":true},{"slot":8,"name":"Transkrip","color":"#E5B567","url":"https://turboscribe.ai","preset":true}]"##;
        let (json, changed) = load_effective(Some(lama));
        assert!(changed);
        let entries = parse_entries(&json).unwrap();
        assert_eq!(entries.len(), 10);
        // Slot 8 Transkrip TIDAK disentuh (nama + warna duplikat utuh).
        let s8 = entries.iter().find(|e| e.slot == 8).unwrap();
        assert_eq!(s8.name, "Transkrip");
        assert_eq!(s8.color, "#E5B567");
        assert_eq!(s8.url, "https://turboscribe.ai");
        // Slot 9-10 ditambahkan.
        assert_eq!(
            entries.iter().find(|e| e.slot == 9).unwrap().name,
            "YT Studio"
        );
        assert_eq!(
            entries.iter().find(|e| e.slot == 10).unwrap().name,
            "YT Studio 2"
        );
        // Idempotent: load kedua tidak berubah lagi.
        let (json2, changed2) = load_effective(Some(&json));
        assert!(!changed2);
        assert_eq!(json2, json);
    }

    #[test]
    fn migrasi_tidak_menimpa_slot_9_yang_sudah_diubah_user() {
        let custom = r##"[{"slot":9,"name":"Studio Gue","color":"#111111","url":"https://example.com","preset":false},{"slot":10,"name":"YT Studio 2","color":"#22D3EE","url":"https://studio.youtube.com","preset":true}]"##;
        let (json, changed) = load_effective(Some(custom));
        // Slot 9 sudah ada -> tidak ditimpa; slot 10 sudah ada -> tidak ada yang ditambah.
        assert!(!changed);
        let entries = parse_entries(&json).unwrap();
        let s9 = entries.iter().find(|e| e.slot == 9).unwrap();
        assert_eq!(s9.name, "Studio Gue");
        assert_eq!(s9.color, "#111111");
    }

    #[test]
    fn migrasi_hanya_tambah_slot_yang_kosong() {
        // Hanya slot 9 ada (custom), slot 10 kosong -> tambah slot 10 saja.
        let custom = r##"[{"slot":9,"name":"Studio Gue","color":"#111111","url":"https://example.com","preset":false}]"##;
        let (json, changed) = load_effective(Some(custom));
        assert!(changed);
        let entries = parse_entries(&json).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].slot, 9);
        assert_eq!(entries[1].slot, 10);
        assert_eq!(entries[1].name, "YT Studio 2");
    }

    #[test]
    fn tambah_isi_slot_kosong_pertama_dan_tolak_ke_11() {
        // Seed 9 entri -> slot kosong pertama = 8.
        let (slot, json) = add_entry(&seed_json(), "Baru", "#FB7185", "https://example.com")
            .expect("slot 8 kosong");
        assert_eq!(slot, 8);
        let entries = parse_entries(&json).unwrap();
        assert_eq!(entries.len(), 10);
        let baru = entries.iter().find(|e| e.slot == 8).unwrap();
        assert_eq!(baru.name, "Baru");
        assert!(!baru.preset);
        // Sudah 10 -> tambah lagi ditolak.
        assert!(add_entry(&json, "Lagi", "#FB7185", "https://example.com").is_none());
    }

    #[test]
    fn tambah_ditolak_bila_duplikat_slot_memenuhi_kuota() {
        // 10 entri tapi slot 3 kosong (duplikat slot 1) -> size>=10 tetap tolak,
        // sama seperti Kotlin (cek list.size dulu).
        let dup = r##"[{"slot":1,"name":"A","color":"#111111","url":"https://a.com","preset":false},{"slot":1,"name":"B","color":"#111111","url":"https://a.com","preset":false},{"slot":2,"name":"C","color":"#111111","url":"https://a.com","preset":false},{"slot":4,"name":"D","color":"#111111","url":"https://a.com","preset":false},{"slot":5,"name":"E","color":"#111111","url":"https://a.com","preset":false},{"slot":6,"name":"F","color":"#111111","url":"https://a.com","preset":false},{"slot":7,"name":"G","color":"#111111","url":"https://a.com","preset":false},{"slot":8,"name":"H","color":"#111111","url":"https://a.com","preset":false},{"slot":9,"name":"I","color":"#111111","url":"https://a.com","preset":false},{"slot":10,"name":"J","color":"#111111","url":"https://a.com","preset":false}]"##;
        assert!(add_entry(dup, "K", "#111111", "https://a.com").is_none());
    }

    #[test]
    fn rename_ubah_nama_saja_dan_diam_bila_slot_tidak_ada() {
        let (json, changed) = rename_entry(&seed_json(), 3, "Claude Kerja");
        assert!(changed);
        let entries = parse_entries(&json).unwrap();
        assert_eq!(
            entries.iter().find(|e| e.slot == 3).unwrap().name,
            "Claude Kerja"
        );
        assert_eq!(
            entries.iter().find(|e| e.slot == 2).unwrap().name,
            "Claude 2"
        );
        let (_, changed2) = rename_entry(&seed_json(), 42, "Tidak Ada");
        assert!(!changed2, "slot tidak ada: Kotlin tidak menyimpan");
    }

    #[test]
    fn hapus_membebaskan_slot_untuk_tambah_berikutnya() {
        let json = remove_entry(&seed_json(), 5);
        let entries = parse_entries(&json).unwrap();
        assert_eq!(entries.len(), 8);
        assert!(entries.iter().all(|e| e.slot != 5));
        let (slot, _) = add_entry(&json, "Pengganti", "#FB7185", "https://example.com").unwrap();
        assert_eq!(slot, 5, "slot yang dibebaskan dipakai lagi");
    }

    #[test]
    fn hapus_slot_tidak_ada_tidak_mengubah_daftar() {
        let json = remove_entry(&seed_json(), 8);
        assert_eq!(parse_entries(&json).unwrap().len(), 9);
    }

    #[test]
    fn suffix_slot_7_aistudio_lainnya_space_n() {
        assert_eq!(suffix_for_slot(1), "space1");
        assert_eq!(suffix_for_slot(7), "aistudio");
        assert_eq!(suffix_for_slot(10), "space10");
    }

    #[test]
    fn cari_berdasarkan_suffix() {
        let json = seed_json();
        assert_eq!(find_by_suffix(&json, "aistudio").unwrap().slot, 7);
        assert_eq!(find_by_suffix(&json, "space9").unwrap().name, "YT Studio");
        assert!(find_by_suffix(&json, "space8").is_none());
        assert!(find_by_suffix(&json, "tidak-ada").is_none());
    }

    #[test]
    fn preset_hilang_default_false() {
        let json = r##"[{"slot":1,"name":"A","color":"#111111","url":"https://a.com"}]"##;
        let entries = parse_entries(json).unwrap();
        assert!(!entries[0].preset);
    }

    #[test]
    fn parse_field_hilang_gagal() {
        assert!(parse_entries(r##"[{"slot":1,"name":"A"}]"##).is_err());
    }

    #[test]
    fn activity_simple_name_tabel() {
        assert_eq!(activity_simple_name(1), "Space1Activity");
        assert_eq!(activity_simple_name(6), "Space6Activity");
        assert_eq!(activity_simple_name(7), "AiStudioActivity");
        assert_eq!(activity_simple_name(9), "Space9Activity");
        assert_eq!(activity_simple_name(10), "Space10Activity");
        assert_eq!(activity_simple_name(0), "Space10Activity");
        assert_eq!(activity_simple_name(11), "Space10Activity");
    }

    #[test]
    fn cleanup_slot_files_hapus_dua() {
        let base = std::env::temp_dir().join(format!(
            "senzspace-cleanup-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        let files = base.join("files");
        std::fs::create_dir_all(data.join("app_webview_space1")).unwrap();
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("space_space1.txt"), b"x").unwrap();
        assert_eq!(cleanup_slot_files(&data, &files, "space1"), 2);
        assert!(!data.join("app_webview_space1").exists());
        assert!(!files.join("space_space1.txt").exists());
        assert_eq!(cleanup_slot_files(&data, &files, "space1"), 0);
        let _ = std::fs::remove_dir_all(&base);
    }
}
