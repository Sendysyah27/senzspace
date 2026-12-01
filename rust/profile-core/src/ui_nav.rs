//! Keputusan UI Beranda + BrowserActivity (fase 6 rewrite Rust).
//!
//! Cermin persis `MainActivity.kt` (tile live, subtitle, chip status,
//! JSON status) dan `BrowserActivity.kt` (interval live, gerbang
//! tangkap thumbnail, gerbang clear, kolam pindah Space, gerbang
//! unduh). Murni — tanpa sentuh Android: pembacaan file/prefs dan
//! penggambaran View tetap di Kotlin; modul ini hanya menghitung
//! keputusan dari angka/string yang dilempar Kotlin.
//!
//! Aturan yang dipertahankan persis:
//! - Status chip: Limit mengalahkan Beku/Aktif (teks + kode).
//! - Tile live: proses mati = tidak ada detak 30 dtk; gambar basi =
//!   DOM baru (<60 dtk) tapi piksel diam >2 mnt; segar = umur
//!   thumbnail 0..60 dtk + tidak beku + proses hidup + tidak basi.
//! - Subtitle jujur v0.1.35: "N Space • ..." dari hitungan live/login.
//! - Interval live: coerce 1000..10000 ms, default 2000 ms.
//! - Gerbang unduh blob (v0.1.85): nama tidak aman -> tolak dulu,
//!   lalu maks 50 file/sesi, lalu maks 100 MB per file.

use crate::file_store::is_safe_file_name;
use crate::jsonx::kotlin_trim;

/// Batas umur thumbnail agar tile dianggap segar (LIVE_FRESH_SEC).
pub const LIVE_FRESH_SEC: i64 = 60;

/// Detak proses dianggap mati bila lebih tua dari ini (ms).
pub const PROCESS_DEAD_MS: i64 = 30_000;

/// DOM dianggap baru bila berubah dalam ini (ms).
pub const DOM_FRESH_MS: i64 = 60_000;

/// Piksel dianggap basi bila diam lebih dari ini (ms).
pub const PIXEL_STALE_MS: i64 = 120_000;

/// Throttle tulis status live (ms).
pub const LIVE_STATUS_THROTTLE_MS: i64 = 5_000;

/// Throttle tulis JSON status Beranda (ms).
pub const STATUS_JSON_THROTTLE_MS: i64 = 10_000;

/// Maksimal file unduhan blob per sesi (v0.1.85 CODE-16).
pub const MAX_BLOB_FILES_PER_SESSION: i64 = 50;

/// Maksimal byte per file unduhan (v0.1.85 CODE-16).
pub const MAX_DOWNLOAD_BYTES: i64 = 100 * 1024 * 1024;

/// Teks + kode status chip Space.
///
/// Precedence (sama seperti `SpacePickerDialog.statusOf` dan chip
/// Beranda): Limit > Beku > Aktif > Belum login. `limit`: `None` bila
/// tidak ada limit, `Some("LIMIT")` atau `Some("jam reset")`.
/// Kode: "limit" | "frozen" | "active" | "logged_out" — pemanggil
/// Kotlin memetakan kode ke warna per tempat pemakaian (warna chip
/// Beranda dan chip dialog tidak sama).
pub fn space_status_text(
    limit: Option<&str>,
    frozen: bool,
    logged_in: bool,
) -> (&'static str, &'static str) {
    if limit.is_some() {
        // Teks lengkap ("Limit • <jam>") ada di `space_status_text_owned`;
        // di sini cukup kode + teks pendek.
        return ("Limit", "limit");
    }
    if frozen {
        return ("Beku", "frozen");
    }
    if logged_in {
        return ("Aktif", "active");
    }
    ("Belum login", "logged_out")
}

/// Teks status chip lengkap (dengan jam reset bila ada).
/// Balik `"teks\nkode"`.
pub fn space_status_text_owned(limit: Option<&str>, frozen: bool, logged_in: bool) -> String {
    match limit {
        Some("LIMIT") => "Limit\nlimit".to_string(),
        Some(l) => format!("Limit • {}\nlimit", l),
        None => {
            let (t, c) = space_status_text(None, frozen, logged_in);
            format!("{}\n{}", t, c)
        }
    }
}

/// Teks umur thumbnail ("baru saja" / "N dtk lalu" / "N mnt lalu").
/// Persis `MainActivity.ageText` (pembagian bulat ke bawah).
pub fn age_text(age_sec: i64) -> String {
    if age_sec < 5 {
        "baru saja".to_string()
    } else if age_sec < 60 {
        format!("{} dtk lalu", age_sec)
    } else {
        format!("{} mnt lalu", age_sec / 60)
    }
}

/// Keputusan satu tile live Beranda.
///
/// Masukan: `limit` (`None` = tidak ada), `frozen`, `logged_in`,
/// `live` = `Some((detak_proses_ms, dom_ms, piksel_ms))` dari file
/// `_live/<suffix>-status.txt` atau `None` bila file tidak ada,
/// `now_ms`, `thumb_mod_ms` (0 bila thumbnail tidak ada), `site`
/// (URL tanpa skema), `file_count`.
///
/// Balik `"fresh(0|1)|process_alive(0|1)|pixel_stale(0|1)|status_teks\nsub_teks"`
/// — persis logika `MainActivity.refreshLiveTiles` (termasuk urutan
/// rantai `when` sub-teks).
// Delapan argumen disengaja: cermin 1:1 input `refreshLiveTiles`
// (satu nilai per bacaan file/prefs di Kotlin) — membungkusnya ke
// struct akan menyembunyikan pemetaan itu.
#[allow(clippy::too_many_arguments)]
pub fn tile_decision(
    limit: Option<&str>,
    frozen: bool,
    logged_in: bool,
    live: Option<(i64, i64, i64)>,
    now_ms: i64,
    thumb_mod_ms: i64,
    site: &str,
    file_count: i64,
) -> String {
    let (status_text, _) = space_status_text(limit, frozen, logged_in);
    // `space_status_text` mengembalikan "Limit" tanpa jam; pakai
    // versi owned untuk teks lengkap.
    let status_text = match limit {
        Some("LIMIT") => "Limit".to_string(),
        Some(l) => format!("Limit • {}", l),
        None => status_text.to_string(),
    };
    let process_alive = match live {
        None => true,
        Some((alive, _, _)) => now_ms - alive < PROCESS_DEAD_MS,
    };
    let pixel_stale = match live {
        Some((_, dom, pixels)) => {
            dom > 0 && pixels > 0 && now_ms - dom < DOM_FRESH_MS && now_ms - pixels > PIXEL_STALE_MS
        }
        None => false,
    };
    let age_sec = if thumb_mod_ms > 0 {
        (now_ms - thumb_mod_ms) / 1000
    } else {
        -1
    };
    let fresh = (0..LIVE_FRESH_SEC).contains(&age_sec) && !frozen && process_alive && !pixel_stale;
    let sub_text = if frozen {
        format!("{} • live dibekukan", site)
    } else if let Some(l) = limit {
        let reset = if l == "LIMIT" { "segera" } else { l };
        format!("{} • limit, reset {}", site, reset)
    } else if !process_alive {
        format!("{} • Space tidak berjalan, tap untuk membuka", site)
    } else if pixel_stale {
        format!("{} • gambar tidak update, tap untuk membuka", site)
    } else if thumb_mod_ms > 0 {
        format!("{} • live {}", site, age_text(age_sec))
    } else {
        format!("{} • {} file baru", site, file_count)
    };
    format!(
        "{}|{}|{}|{}\n{}",
        if fresh { 1 } else { 0 },
        if process_alive { 1 } else { 0 },
        if pixel_stale { 1 } else { 0 },
        status_text,
        sub_text
    )
}

/// Subtitle jujur Beranda (v0.1.35): `"{total} Space • ..."`.
pub fn dashboard_subtitle(total: i64, live_count: i64, logged_in_count: i64) -> String {
    let tail = if logged_in_count == 0 {
        "belum ada yang live".to_string()
    } else if live_count >= logged_in_count {
        "Semua live".to_string()
    } else {
        format!("{} dari {} live", live_count, logged_in_count)
    };
    format!("{} Space • {}", total, tail)
}

/// Escape JSON minimal persis `MainActivity.jsonEscape`:
/// `\` -> `\\`, `"` -> `\"`, LF -> `\n`, CR -> `\r` (urutan ini).
pub fn json_escape_minimal(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

/// Coerce interval live (ms) ke 1000..10000 (default pemanggil 2000).
/// Persis `liveIntervalMs()` di MainActivity + BrowserActivity.
pub fn coerce_live_interval(raw_ms: i64) -> i64 {
    raw_ms.clamp(1000, 10_000)
}

/// Boleh tulis status live? Throttle 1 tulis / 5 dtk.
pub fn live_status_may_write(now_ms: i64, last_write_ms: i64) -> bool {
    now_ms - last_write_ms >= LIVE_STATUS_THROTTLE_MS
}

/// Boleh tulis JSON status Beranda? Throttle 10 dtk + berubah.
/// `last_json`: `None` bila belum pernah tulis.
pub fn status_json_may_write(
    now_ms: i64,
    last_write_ms: i64,
    last_json: Option<&str>,
    new_json: &str,
) -> bool {
    if now_ms - last_write_ms < STATUS_JSON_THROTTLE_MS && last_json.is_some() {
        return false;
    }
    match last_json {
        Some(old) => old != new_json,
        None => true,
    }
}

/// Bangun JSON status Beranda persis `MainActivity.writeStatusJson`.
///
/// Baris Space: `"slot|nama|suffix|loggedIn(0|1)|limit|thumbMod|files|frozen(0|1)"`
/// (`limit` kosong = null). Balik string JSON utuh.
pub fn build_status_json(spaces_packed: &str, now_ms: i64) -> String {
    let mut out = String::new();
    out.push_str("{\"updated\":");
    out.push_str(&now_ms.to_string());
    out.push_str(",\"spaces\":[");
    let mut first = true;
    for line in spaces_packed.lines() {
        if line.is_empty() {
            continue;
        }
        let p: Vec<&str> = line.split('|').collect();
        if p.len() != 8 {
            continue;
        }
        let slot: i64 = p[0].parse().unwrap_or(0);
        let logged_in = p[3] == "1";
        let thumb_mod: i64 = p[5].parse().unwrap_or(0);
        let files: i64 = p[6].parse().unwrap_or(0);
        let frozen = p[7] == "1";
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str("{\"slot\":");
        out.push_str(&slot.to_string());
        out.push_str(",\"name\":\"");
        out.push_str(&json_escape_minimal(p[1]));
        out.push_str("\",\"suffix\":\"");
        out.push_str(&json_escape_minimal(p[2]));
        out.push_str("\",\"loggedIn\":");
        out.push_str(if logged_in { "true" } else { "false" });
        out.push_str(",\"limit\":");
        if p[4].is_empty() {
            out.push_str("null");
        } else {
            out.push('"');
            out.push_str(&json_escape_minimal(p[4]));
            out.push('"');
        }
        out.push_str(",\"liveThumbMod\":");
        out.push_str(&thumb_mod.to_string());
        out.push_str(",\"files\":");
        out.push_str(&files.to_string());
        out.push_str(",\"liveFrozen\":");
        out.push_str(if frozen { "true" } else { "false" });
        out.push('}');
    }
    out.push_str("]}");
    out
}

/// Gerbang tangkap thumbnail live (`BrowserActivity.captureLiveThumbnail`).
/// Balik true bila boleh tangkap: tidak beku, interval adaptif
/// (streaming = generating ATAU DOM <15 dtk -> 5 dtk, tenang -> 1 dtk)
/// terlewati, dan ukuran WebView valid.
// Delapan argumen disengaja: cermin 1:1 kondisi `captureLiveThumbnail`.
#[allow(clippy::too_many_arguments)]
pub fn thumb_capture_gate(
    frozen: bool,
    generating: bool,
    now_ms: i64,
    last_dom_ms: i64,
    last_capture_ms: i64,
    width: i64,
    height: i64,
    content_height: i64,
) -> bool {
    if frozen {
        return false;
    }
    let streaming = generating || (now_ms - last_dom_ms < 15_000);
    let min_interval_ms = if streaming { 5_000 } else { 1_000 };
    if now_ms - last_capture_ms < min_interval_ms {
        return false;
    }
    width > 0 && height > 0 && content_height > 0
}

/// Pengaman clear lintas-Space (v0.1.31): clear HANYA jalan bila
/// suffix yang diminta sama dengan suffix proses ini. `expected`:
/// `None` bila pengirim tidak membawa suffix (jalan seperti biasa).
pub fn clear_suffix_guard(expected: Option<&str>, actual: &str) -> bool {
    match expected {
        None => true,
        Some(e) => e == actual,
    }
}

/// Kolam pindah Space (`BrowserActivity.showSwitchSpacePicker`).
///
/// Baris Space: `"slot|logged_in(0|1)"`. Balik:
/// - `"only_one"` bila total Space < 2 (toast "Hanya 1 Space"),
/// - `"none"` bila tidak ada Space lain (toast "Tidak ada Space aktif lain"),
/// - `"ok|slot,slot,..."` daftar slot kandidat (kolam = yang login
///   bila >= 2, kalau tidak semua Space; dikurangi Space sendiri).
pub fn switch_pool(spaces_packed: &str, self_slot: i64) -> String {
    let mut spaces: Vec<(i64, bool)> = Vec::new();
    for line in spaces_packed.lines() {
        if line.is_empty() {
            continue;
        }
        let p: Vec<&str> = line.split('|').collect();
        if p.len() != 2 {
            continue;
        }
        let slot: i64 = p[0].parse().unwrap_or(0);
        spaces.push((slot, p[1] == "1"));
    }
    if spaces.len() < 2 {
        return "only_one".to_string();
    }
    let active: Vec<(i64, bool)> = spaces.iter().cloned().filter(|(_, l)| *l).collect();
    let pool: Vec<(i64, bool)> = if active.len() >= 2 {
        active
    } else {
        spaces.clone()
    };
    let others: Vec<i64> = pool
        .iter()
        .map(|(s, _)| *s)
        .filter(|s| *s != self_slot)
        .collect();
    if others.is_empty() {
        return "none".to_string();
    }
    let list = others
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
        .join(",");
    format!("ok|{}", list)
}

/// Gerbang unduh blob (`BlobDownloadBridge.onBlobData`, v0.1.85).
/// Urutan tolak: nama tidak aman dulu, lalu maks 50 file/sesi.
/// Balik "ok" | "invalid_name" | "too_many".
pub fn download_blob_gate(file_name: &str, count: i64) -> &'static str {
    if !file_name.is_empty() && !is_safe_file_name(file_name) {
        return "invalid_name";
    }
    if count >= MAX_BLOB_FILES_PER_SESSION {
        return "too_many";
    }
    "ok"
}

/// Gerbang ukuran blob: tolak bila > 100 MB.
pub fn download_blob_size_ok(bytes_len: i64) -> bool {
    bytes_len <= MAX_DOWNLOAD_BYTES
}

/// Gerbang meta HTTP (`onMeta`, v0.1.85): nama dari
/// Content-Disposition ditolak bila traversal. Balik true = terima.
pub fn download_meta_gate(cd_name: &str) -> bool {
    cd_name.is_empty() || is_safe_file_name(cd_name)
}

/// Validasi nama (rename Space / rename file): tidak boleh kosong
/// sesudah trim (trim gaya Kotlin — lihat `jsonx::kotlin_trim`).
pub fn name_valid(name: &str) -> bool {
    !kotlin_trim(name).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_text_precedence() {
        assert_eq!(
            space_status_text_owned(Some("LIMIT"), true, true),
            "Limit\nlimit"
        );
        assert_eq!(
            space_status_text_owned(Some("04.30"), true, false),
            "Limit • 04.30\nlimit"
        );
        assert_eq!(space_status_text_owned(None, true, true), "Beku\nfrozen");
        assert_eq!(space_status_text_owned(None, false, true), "Aktif\nactive");
        assert_eq!(
            space_status_text_owned(None, false, false),
            "Belum login\nlogged_out"
        );
    }

    #[test]
    fn age_text_batas() {
        assert_eq!(age_text(0), "baru saja");
        assert_eq!(age_text(4), "baru saja");
        assert_eq!(age_text(5), "5 dtk lalu");
        assert_eq!(age_text(59), "59 dtk lalu");
        assert_eq!(age_text(60), "1 mnt lalu");
        assert_eq!(age_text(119), "1 mnt lalu");
        assert_eq!(age_text(120), "2 mnt lalu");
    }

    #[test]
    fn tile_decision_rantai_sub() {
        let base =
            |limit: Option<&str>, frozen: bool, logged_in: bool, live: Option<(i64, i64, i64)>| {
                tile_decision(
                    limit,
                    frozen,
                    logged_in,
                    live,
                    1_000_000,
                    990_000,
                    "claude.ai",
                    3,
                )
            };
        // Beku mengalahkan segalanya di sub-teks.
        let d = base(None, true, true, Some((999_000, 999_000, 999_000)));
        assert!(d.contains("live dibekukan"));
        assert!(d.starts_with("0|"));
        // Limit dengan jam reset.
        let d = base(
            Some("04.30"),
            false,
            true,
            Some((999_000, 999_000, 999_000)),
        );
        assert!(d.contains("limit, reset 04.30"));
        // Limit "LIMIT" -> "segera".
        let d = base(
            Some("LIMIT"),
            false,
            true,
            Some((999_000, 999_000, 999_000)),
        );
        assert!(d.contains("limit, reset segera"));
        // Proses mati: detak >30 dtk.
        let d = base(None, false, true, Some((900_000, 900_000, 900_000)));
        assert!(d.contains("Space tidak berjalan"));
        assert!(d.starts_with("0|0|"));
        // Gambar basi: DOM baru, piksel diam >2 mnt.
        let d = base(None, false, true, Some((999_000, 990_000, 800_000)));
        assert!(d.contains("gambar tidak update"));
        assert!(d.contains("|1|"));
        // Segar: thumbnail 10 dtk, proses hidup.
        let d = base(None, false, true, Some((999_000, 999_000, 999_000)));
        assert!(d.starts_with("1|1|0|Aktif"));
        assert!(d.contains("live 10 dtk lalu"));
        // Tanpa file live: proses dianggap hidup (perilaku lama).
        let d = base(None, false, true, None);
        assert!(d.starts_with("1|1|0|"));
        // Tanpa thumbnail: "N file baru".
        let d = tile_decision(None, false, false, None, 1_000_000, 0, "claude.ai", 7);
        assert!(d.contains("7 file baru"));
        assert!(d.starts_with("0|1|0|Belum login"));
    }

    #[test]
    fn dashboard_subtitle_varian() {
        assert_eq!(
            dashboard_subtitle(10, 0, 0),
            "10 Space • belum ada yang live"
        );
        assert_eq!(dashboard_subtitle(10, 7, 7), "10 Space • Semua live");
        assert_eq!(dashboard_subtitle(10, 8, 7), "10 Space • Semua live");
        assert_eq!(dashboard_subtitle(10, 3, 7), "10 Space • 3 dari 7 live");
    }

    #[test]
    fn json_escape_minimal_urutan() {
        assert_eq!(json_escape_minimal("a\"b\\c\nd\re"), "a\\\"b\\\\c\\nd\\re");
        assert_eq!(json_escape_minimal("polos"), "polos");
    }

    #[test]
    fn build_status_json_persis_kotlin() {
        let packed = "1|SENDY09|space1|1||1700000000000|3|0\n2|senzwh|space2|0|04.30|0|0|1";
        let json = build_status_json(packed, 1_700_000_000_000);
        assert_eq!(
            json,
            "{\"updated\":1700000000000,\"spaces\":[{\"slot\":1,\"name\":\"SENDY09\",\"suffix\":\"space1\",\"loggedIn\":true,\"limit\":null,\"liveThumbMod\":1700000000000,\"files\":3,\"liveFrozen\":false},{\"slot\":2,\"name\":\"senzwh\",\"suffix\":\"space2\",\"loggedIn\":false,\"limit\":\"04.30\",\"liveThumbMod\":0,\"files\":0,\"liveFrozen\":true}]}"
        );
    }

    #[test]
    fn coerce_interval_dan_throttle() {
        assert_eq!(coerce_live_interval(2000), 2000);
        assert_eq!(coerce_live_interval(500), 1000);
        assert_eq!(coerce_live_interval(99_999), 10_000);
        assert_eq!(coerce_live_interval(-7), 1000);
        assert!(live_status_may_write(10_000, 5_000));
        assert!(!live_status_may_write(9_999, 5_000));
        assert!(!status_json_may_write(15_000, 10_000, Some("x"), "y"));
        assert!(status_json_may_write(20_000, 10_000, Some("x"), "y"));
        assert!(status_json_may_write(5_000, 0, None, "x"));
    }

    #[test]
    fn thumb_gate_streaming_vs_tenang() {
        // Beku -> tolak.
        assert!(!thumb_capture_gate(
            true, false, 10_000, 9_000, 0, 100, 100, 500
        ));
        // Streaming (generating): interval 5 dtk.
        assert!(!thumb_capture_gate(
            false, true, 10_000, 9_000, 8_000, 100, 100, 500
        ));
        assert!(thumb_capture_gate(
            false, true, 13_000, 9_000, 8_000, 100, 100, 500
        ));
        // Tenang: interval 1 dtk; DOM <15 dtk juga dianggap streaming.
        assert!(!thumb_capture_gate(
            false, false, 10_000, 9_500, 9_500, 100, 100, 500
        ));
        assert!(thumb_capture_gate(
            false, false, 20_000, 0, 9_500, 100, 100, 500
        ));
        // Ukuran tidak valid -> tolak.
        assert!(!thumb_capture_gate(
            false, false, 11_000, 0, 9_500, 0, 100, 500
        ));
        assert!(!thumb_capture_gate(
            false, false, 11_000, 0, 9_500, 100, 100, 0
        ));
    }

    #[test]
    fn clear_guard_dan_switch_pool() {
        assert!(clear_suffix_guard(None, "space1"));
        assert!(clear_suffix_guard(Some("space1"), "space1"));
        assert!(!clear_suffix_guard(Some("space2"), "space1"));
        // Hanya 1 Space.
        assert_eq!(switch_pool("1|1", 1), "only_one");
        // Kolam = yang login bila >= 2.
        assert_eq!(switch_pool("1|1\n2|1\n3|0", 1), "ok|2");
        // Login < 2 -> kolam = semua Space.
        assert_eq!(switch_pool("1|1\n2|0\n3|0", 1), "ok|2,3");
        // Tidak ada Space lain.
        assert_eq!(switch_pool("1|1\n2|1", 2), "ok|1");
        assert_eq!(switch_pool("1|0\n2|0", 1), "ok|2");
    }

    #[test]
    fn download_gates_urutan() {
        assert_eq!(download_blob_gate("a.mp3", 0), "ok");
        assert_eq!(download_blob_gate("../x", 0), "invalid_name");
        assert_eq!(download_blob_gate("", 49), "ok");
        assert_eq!(download_blob_gate("", 50), "too_many");
        // Nama tidak aman mengalahkan hitungan.
        assert_eq!(download_blob_gate("../x", 50), "invalid_name");
        assert!(download_blob_size_ok(100 * 1024 * 1024));
        assert!(!download_blob_size_ok(100 * 1024 * 1024 + 1));
        assert!(download_meta_gate(""));
        assert!(download_meta_gate("lagu.mp3"));
        assert!(!download_meta_gate("/etc/passwd"));
    }

    #[test]
    fn name_valid_trim_kotlin() {
        assert!(name_valid("Claude 7"));
        assert!(!name_valid(""));
        assert!(!name_valid("   "));
        // NBSP (U+00A0) TIDAK dibuang Kotlin trim() (hanya <= U+0020) —
        // jadi di Kotlin nama ini tidak kosong. Rust menyamai Kotlin.
        assert!(name_valid("\u{00a0}"));
    }

    #[test]
    fn space_status_text_precedence_penuh() {
        // Precedence: Limit > Beku > Aktif > Belum login. Nilai jam
        // reset tidak memengaruhi teks pendek (hanya kode + "Limit").
        assert_eq!(space_status_text(Some("LIMIT"), false, false), ("Limit", "limit"));
        assert_eq!(space_status_text(Some("10:30 PM"), true, true), ("Limit", "limit"));
        assert_eq!(space_status_text(Some(""), false, false), ("Limit", "limit"));
        // Beku mengalahkan Aktif.
        assert_eq!(space_status_text(None, true, true), ("Beku", "frozen"));
        assert_eq!(space_status_text(None, true, false), ("Beku", "frozen"));
        // Aktif bila login + tidak beku + tidak limit.
        assert_eq!(space_status_text(None, false, true), ("Aktif", "active"));
        // Selain itu belum login.
        assert_eq!(space_status_text(None, false, false), ("Belum login", "logged_out"));
        // Konsisten dengan varian owned (teks lengkap + kode sama).
        assert_eq!(space_status_text_owned(Some("10:30 PM"), false, false), "Limit • 10:30 PM\nlimit");
        assert_eq!(space_status_text_owned(None, true, true), "Beku\nfrozen");
    }
}
