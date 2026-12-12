//! Slot registry Android (SenzSpace) — cermin persis SpaceRegistry.kt.
//!
//! Penyimpanan JSON di SharedPreferences "senzspace_registry", kunci
//! "spaces_json":
//! `[{"slot":1,"name":"Claude 1","color":"#5B5BD6","url":"https://claude.ai","preset":true}, ...]`
//!
//! Aturan (sumber kebenaran di sini, bukan di Kotlin):
//! - maks 30 Space (D1); tambah = slot kosong pertama 1..=30.
//! - seed 9 entri (Claude 1-6 + AI Studio + YT Studio slot 9-10,
//!   v0.1.58) HANYA untuk install baru (belum ada simpanan). Slot 8
//!   (Transkrip) HANYA ada di install lama — seed TIDAK
//!   menciptakannya, sama seperti Kotlin.
//! - TIDAK ada migrasi/re-seed saat load: Space yang dihapus pengguna
//!   (termasuk preset slot 9/10) tidak pernah dihidupkan lagi.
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
pub const MAX_SPACES: usize = 30;

/// Nama ikon Space yang dikenal (paket ikon bawaan). String kosong =
/// tanpa ikon (titik warna + inisial). Nama di luar daftar dinormalkan
/// menjadi kosong supaya registry lama/asing tidak menunjuk aset hilang.
pub const SPACE_ICONS: [&str; 12] = [
    "kucing", "robot", "roket", "panda", "hantu", "planet", "kopi",
    "jamur", "rubah", "burung-hantu", "paus", "bintang",
];

/// Normalkan nama ikon ke daftar dikenal; selain itu kosong.
pub fn normalize_icon(icon: &str) -> String {
    if SPACE_ICONS.contains(&icon) {
        icon.to_string()
    } else {
        String::new()
    }
}

/// Satu entri Space. Urutan field = urutan kunci JSON org.json
/// (slot, name, color, url, preset, icon). `icon` opsional: JSON lama
/// tanpa field ini tetap parse dengan default kosong, dan nilai kosong
/// tidak ditulis supaya bentuk JSON lama tidak berubah.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotEntry {
    pub slot: i32,
    pub name: String,
    pub color: String,
    pub url: String,
    #[serde(default)]
    pub preset: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

impl SlotEntry {
    pub fn new(slot: i32, name: &str, color: &str, url: &str, preset: bool) -> Self {
        Self {
            slot,
            name: name.to_string(),
            color: color.to_string(),
            url: url.to_string(),
            preset,
            icon: String::new(),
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
/// - parse OK -> urut per slot apa adanya, `changed = false`. TIDAK
///   ada re-seed/migrasi: slot kosong (mis. preset yang dihapus
///   pengguna) tetap kosong.
pub fn load_effective(raw: Option<&str>) -> (String, bool) {
    let Some(raw) = raw else {
        return (seed_json(), true);
    };
    let mut entries = match parse_entries(raw) {
        Ok(e) => e,
        Err(_) => return (seed_json(), false),
    };
    sort_entries(&mut entries);
    (serialize_entries(&entries), false)
}

/// Tambah Space di slot kosong pertama. `None` bila sudah 30 Space
/// (atau tidak ada slot kosong — mis. duplikat slot di simpanan).
/// Kembalikan `(slot_yang_dipakai, json_baru)`.
/// JSON rusak -> diperlakukan sebagai seed (seperti `load()` Kotlin
/// yang mengembalikan seed saat parse gagal).
pub fn add_entry(json: &str, name: &str, color: &str, url: &str) -> Option<(i32, String)> {
    add_entry_with_icon(json, name, color, url, "")
}

/// Tambah Space dengan ikon kustomisasi (nama dikenal atau kosong).
pub fn add_entry_with_icon(
    json: &str,
    name: &str,
    color: &str,
    url: &str,
    icon: &str,
) -> Option<(i32, String)> {
    let mut entries = parse_entries(json).unwrap_or_else(|_| seed_entries());
    if entries.len() >= MAX_SPACES {
        return None;
    }
    let used: std::collections::HashSet<i32> = entries.iter().map(|e| e.slot).collect();
    let slot = (1..=MAX_SPACES as i32).find(|s| !used.contains(s))?;
    let mut entry = SlotEntry::new(slot, name, color, url, false);
    entry.icon = normalize_icon(icon);
    entries.push(entry);
    sort_entries(&mut entries);
    Some((slot, serialize_entries(&entries)))
}

/// Ganti/hapus ikon Space di slot. Kembalikan `(json, changed)` —
/// `changed = false` bila slot tidak ada. Ikon tidak dikenal menjadi
/// kosong (titik warna + inisial).
pub fn set_icon_entry(json: &str, slot: i32, icon: &str) -> (String, bool) {
    let mut entries = parse_entries(json).unwrap_or_else(|_| seed_entries());
    match entries.iter_mut().find(|e| e.slot == slot) {
        Some(e) => {
            e.icon = normalize_icon(icon);
            sort_entries(&mut entries);
            (serialize_entries(&entries), true)
        }
        None => (serialize_entries(&entries), false),
    }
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
/// `SpaceRegistry.activityForSlot` Kotlin. Slot 7 = AiStudioActivity,
/// slot 1..=30 lainnya = Space<N>Activity; nilai di luar itu jatuh
/// ke Space10Activity (fallback lama, persis Kotlin).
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
        10 => "Space10Activity",
        11 => "Space11Activity",
        12 => "Space12Activity",
        13 => "Space13Activity",
        14 => "Space14Activity",
        15 => "Space15Activity",
        16 => "Space16Activity",
        17 => "Space17Activity",
        18 => "Space18Activity",
        19 => "Space19Activity",
        20 => "Space20Activity",
        21 => "Space21Activity",
        22 => "Space22Activity",
        23 => "Space23Activity",
        24 => "Space24Activity",
        25 => "Space25Activity",
        26 => "Space26Activity",
        27 => "Space27Activity",
        28 => "Space28Activity",
        29 => "Space29Activity",
        30 => "Space30Activity",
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
    fn load_tidak_reseed_slot_9_10_yang_kosong() {
        // Registry tanpa slot 9/10 (preset sudah dihapus pengguna):
        // load TIDAK menambah apa pun, changed=false.
        let lama = r##"[{"slot":1,"name":"Claude 1","color":"#5B5BD6","url":"https://claude.ai","preset":true},{"slot":2,"name":"Claude 2","color":"#0EA5A5","url":"https://claude.ai","preset":true},{"slot":3,"name":"Claude 3","color":"#E07A5F","url":"https://claude.ai","preset":true},{"slot":4,"name":"Claude 4","color":"#E5B567","url":"https://claude.ai","preset":true},{"slot":5,"name":"Claude 5","color":"#7BC47F","url":"https://claude.ai","preset":true},{"slot":6,"name":"Claude 6","color":"#D66BA5","url":"https://claude.ai","preset":true},{"slot":7,"name":"AI Studio","color":"#38BDF8","url":"https://aistudio.google.com","preset":true},{"slot":8,"name":"Transkrip","color":"#E5B567","url":"https://turboscribe.ai","preset":true}]"##;
        let (json, changed) = load_effective(Some(lama));
        assert!(!changed, "load tidak boleh re-seed preset yang dihapus");
        let entries = parse_entries(&json).unwrap();
        assert_eq!(entries.len(), 8);
        assert!(entries.iter().all(|e| e.slot != 9 && e.slot != 10));
        // Slot 8 Transkrip TIDAK disentuh (nama + warna duplikat utuh).
        let s8 = entries.iter().find(|e| e.slot == 8).unwrap();
        assert_eq!(s8.name, "Transkrip");
        assert_eq!(s8.color, "#E5B567");
        assert_eq!(s8.url, "https://turboscribe.ai");
        // Load kedua juga diam.
        let (json2, changed2) = load_effective(Some(&json));
        assert!(!changed2);
        assert_eq!(json2, json);
    }

    #[test]
    fn load_tidak_menimpa_slot_9_yang_sudah_diubah_user() {
        let custom = r##"[{"slot":9,"name":"Studio Gue","color":"#111111","url":"https://example.com","preset":false},{"slot":10,"name":"YT Studio 2","color":"#22D3EE","url":"https://studio.youtube.com","preset":true}]"##;
        let (json, changed) = load_effective(Some(custom));
        assert!(!changed);
        let entries = parse_entries(&json).unwrap();
        let s9 = entries.iter().find(|e| e.slot == 9).unwrap();
        assert_eq!(s9.name, "Studio Gue");
        assert_eq!(s9.color, "#111111");
    }

    #[test]
    fn hapus_preset_9_10_permanen_tidak_hidup_lagi_saat_load() {
        // Hapus kedua preset YT Studio dari seed, lalu load: tetap hilang.
        let json = remove_entry(&seed_json(), 9);
        let json = remove_entry(&json, 10);
        assert_eq!(parse_entries(&json).unwrap().len(), 7);
        let (loaded, changed) = load_effective(Some(&json));
        assert!(!changed);
        let entries = parse_entries(&loaded).unwrap();
        assert_eq!(entries.len(), 7);
        assert!(entries.iter().all(|e| e.slot != 9 && e.slot != 10));
    }

    #[test]
    fn load_registry_kosong_tetap_kosong_tidak_reseed() {
        // Pengguna menghapus SEMUA Space: simpanan "[]" bukan install
        // baru — load tidak boleh mengembalikan seed.
        let (json, changed) = load_effective(Some("[]"));
        assert!(!changed);
        assert_eq!(parse_entries(&json).unwrap().len(), 0);
        // Tambah dari kosong mulai lagi dari slot 1.
        let (slot, _) = add_entry(&json, "Baru", "#5B5BD6", "https://claude.ai").unwrap();
        assert_eq!(slot, 1);
    }

    #[test]
    fn tambah_isi_slot_kosong_pertama_sampai_30_lalu_tolak_ke_31() {
        // Seed 9 entri -> slot kosong pertama = 8.
        let (slot, mut json) = add_entry(&seed_json(), "Baru", "#FB7185", "https://example.com")
            .expect("slot 8 kosong");
        assert_eq!(slot, 8);
        let entries = parse_entries(&json).unwrap();
        assert_eq!(entries.len(), 10);
        let baru = entries.iter().find(|e| e.slot == 8).unwrap();
        assert_eq!(baru.name, "Baru");
        assert!(!baru.preset);
        // Isi terus sampai 30 Space: slot 11..=30 terpakai berurutan.
        for expect_slot in 11..=30 {
            let (slot, next) =
                add_entry(&json, "Lagi", "#FB7185", "https://example.com")
                    .expect("masih di bawah cap 30");
            assert_eq!(slot, expect_slot);
            json = next;
        }
        assert_eq!(parse_entries(&json).unwrap().len(), 30);
        // Space ke-31 ditolak.
        assert!(add_entry(&json, "Lebih", "#FB7185", "https://example.com").is_none());
    }

    #[test]
    fn tambah_ditolak_bila_duplikat_slot_memenuhi_kuota() {
        // 30 entri tapi satu slot kosong (duplikat slot 1) -> size>=30
        // tetap tolak, sama seperti Kotlin (cek list.size dulu).
        let mut entries: Vec<SlotEntry> = (1..=30)
            .filter(|s| *s != 3)
            .map(|s| SlotEntry::new(s, "X", "#111111", "https://a.com", false))
            .collect();
        entries.push(SlotEntry::new(1, "Dup", "#111111", "https://a.com", false));
        assert_eq!(entries.len(), 30);
        let dup = serialize_entries(&entries);
        assert!(add_entry(&dup, "K", "#111111", "https://a.com").is_none());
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
        assert_eq!(suffix_for_slot(11), "space11");
        assert_eq!(suffix_for_slot(30), "space30");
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
        assert_eq!(activity_simple_name(11), "Space11Activity");
        assert_eq!(activity_simple_name(30), "Space30Activity");
        assert_eq!(activity_simple_name(0), "Space10Activity");
        assert_eq!(activity_simple_name(31), "Space10Activity");
    }

    #[test]
    fn ikon_opsional_json_lama_dan_normalisasi() {
        let lama = r##"[{"slot":1,"name":"A","color":"#111111","url":"https://a.com","preset":true}]"##;
        let entries = parse_entries(lama).unwrap();
        assert_eq!(entries[0].icon, "");
        assert_eq!(serialize_entries(&entries), lama);

        let (slot, json) =
            add_entry_with_icon("[]", "Baru", "#111111", "https://a.com", "kucing").unwrap();
        assert_eq!(slot, 1);
        assert_eq!(parse_entries(&json).unwrap()[0].icon, "kucing");
        assert!(json.contains(r##""icon":"kucing""##));

        let (_, json) =
            add_entry_with_icon("[]", "Baru", "#111111", "https://a.com", "asing").unwrap();
        assert_eq!(parse_entries(&json).unwrap()[0].icon, "");
        assert!(!json.contains("icon"));
    }

    #[test]
    fn ganti_dan_hapus_ikon_space() {
        let (json, changed) = set_icon_entry(&seed_json(), 2, "burung-hantu");
        assert!(changed);
        assert_eq!(
            parse_entries(&json).unwrap().iter().find(|e| e.slot == 2).unwrap().icon,
            "burung-hantu"
        );
        let (json, changed) = set_icon_entry(&json, 2, "");
        assert!(changed);
        assert_eq!(
            parse_entries(&json).unwrap().iter().find(|e| e.slot == 2).unwrap().icon,
            ""
        );
        let (_, changed) = set_icon_entry(&seed_json(), 42, "panda");
        assert!(!changed);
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
