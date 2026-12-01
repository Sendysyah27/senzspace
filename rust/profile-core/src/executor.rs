//! Eksekutor prompt/TTS/Studio + jembatan blob (fase 4 rewrite Rust).
//!
//! Cermin persis `BrowserActivity.kt` — prompt API (v0.1.40–0.1.80),
//! TTS API (v0.1.39–0.1.84), Studio API (v0.1.60–0.1.66), jembatan
//! unduh blob (v0.1.17–0.1.86 §6–§7) dan snapshot halaman (v0.1.52).
//! Kotlin tetap yang mengeksekusi (WebView, Handler, file, status);
//! Rust di sini hanya memutuskan + membangun string + mengurai hasil.
//!
//! Aturan port (sama seperti fase 1–3):
//! - TIDAK ADA perubahan perilaku: angka, batas, teks, dan gerbang
//!   disalin verbatim dari Kotlin, termasuk keanehan yang diketahui
//!   (mis. gate rekam: durasi NaN lolos lantai 0,5 dtk di sisi Kotlin
//!   karena `NaN < 0.5` false — dipertahankan apa adanya; perbaikan
//!   adalah urusan versi berikut, bukan fase 4).
//! - `String.length` Kotlin = UTF-16; parser di sini bekerja pada
//!   pemisah ASCII (`|`, `§`, `~`, `^`) sehingga hasilnya identik.
//! - `%.1f` Java (half-up) vs `{:.1}` Rust (half-even) hanya berbeda
//!   di batas tepat `x.x5` — di luar itu identik; detail gate memakai
//!   nilai yang sama.
//! - `org.json.JSONObject.quote` direplikasi persis di [`json_quote`]
//!   (termasuk `/` -> `\/` dan hex lowercase) supaya template JS yang
//!   dibangun Rust byte-identik dengan yang dibangun Kotlin.

use serde_json::json;

/// Replikasi `org.json.JSONObject.quote` — string dikutip ganda dengan
/// escape `"`, `\`, `/`, `\b \f \n \r \t`, dan kontrol lain < 0x20
/// sebagai `\u00xx` (hex lowercase). Karakter lain (termasuk non-ASCII
/// dan pasangan surrogate) diteruskan apa adanya, seperti org.json.
pub fn json_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' | '\\' | '/' => {
                out.push('\\');
                out.push(c);
            }
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Replikasi `org.json.JSONArray(list).toString()` untuk daftar string:
/// `["a","b"]` (tiap elemen lewat [`json_quote`]).
pub fn json_string_array(items: &[&str]) -> String {
    let mut out = String::from("[");
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_quote(it));
    }
    out.push(']');
    out
}

// ================= Gate rekam TTS (v0.1.84 + v0.1.86 §7) =================

/// Hasil [`record_gate`]: verdict efektif + detail berbahasa Indonesia.
pub struct RecordGate {
    pub effective_verdict: String,
    pub detail: String,
}

/// Lapis kedua Kotlin di `onBlobRecordDone` (v0.1.86 §7): verdict "ok"
/// dari JS dengan durasi < 0,5 dtk DIPAKSA jadi "short" (bukti live
/// v0.1.84: durasi hantu 0,04 dtk lolos `>0` di JS). Detail selalu
/// mencantumkan detik tertangkap vs durasi audio. NaN TIDAK < 0,5
/// (false di Kotlin maupun Rust) sehingga verdict "ok" + durasi NaN
/// tetap "ok" — perilaku Kotlin dipertahankan verbatim.
pub fn record_gate(
    captured_sec: f64,
    duration_sec: f64,
    chunks: i64,
    bytes: i64,
    verdict: &str,
) -> RecordGate {
    let effective = if verdict == "ok" && duration_sec < 0.5 {
        "short"
    } else {
        verdict
    };
    let cap = format!("{:.1}", captured_sec);
    let dur = format!("{:.1}", duration_sec);
    let detail = match effective {
        "ok" => format!(
            "tertangkap {} dtk dari {} dtk ({} chunk, {} byte)",
            cap, dur, chunks, bytes
        ),
        "empty" => "rekaman kosong (0 byte)".to_string(),
        _ => format!(
            "rekaman tidak lengkap: tertangkap {} dtk dari {} dtk (currentTime terakhir {} dtk, {} chunk)",
            cap, dur, cap, chunks
        ),
    };
    RecordGate {
        effective_verdict: effective.to_string(),
        detail,
    }
}

/// Gate `ok` di `onstop` JS `directRecordJs` (v0.1.84, diperketat
/// v0.1.86 §7): `bytes>0 DAN durasi >= 0,5 dtk DAN (ended ATAU
/// currentTime >= durasi-1 ATAU wall >= durasi)`. Syarat durasi >= 0,5
/// menutup lubang v0.1.84 — saat durasi 0, kondisi lama lolos vakum
/// (`currentTime 0.0 >= durasi-1 = -1`, `wall >= 0`).
pub fn record_gate_ok(
    captured_sec: f64,
    duration_sec: f64,
    bytes: i64,
    ended: bool,
    wall_sec: f64,
) -> bool {
    bytes > 0
        && duration_sec >= 0.5
        && (ended || captured_sec >= duration_sec - 1.0 || wall_sec >= duration_sec)
}

/// Pesan gagal `onBlobRecordFail` (v0.1.84) dari kode alasan JS.
pub fn record_fail_message(reason: &str) -> String {
    match reason {
        "metadata-timeout" => "metadata audio tidak ke-load (10 dtk)".to_string(),
        "play-denied" => "play audio ditolak halaman".to_string(),
        "not-playing" => "audio tidak kunjung main (play tidak jalan)".to_string(),
        "no-stream" => "captureStream tidak tersedia".to_string(),
        "no-recorder" => "MediaRecorder tidak bisa dibuat".to_string(),
        "rec-start-fail" => "rec.start gagal".to_string(),
        "recorder-error" => "MediaRecorder error saat rekam".to_string(),
        "spa-detached" => "elemen audio SPA diganti saat rekam".to_string(),
        other => format!("rekam langsung gagal ({})", other),
    }
}

/// Tenggat tunggu file di `onBlobFallbackStart` (v0.1.81 B4):
/// `min(300000, (durasi + 30) * 1000)` ms. Durasi dari JS
/// (`durationSec.toIntOrNull() ?: 60`).
pub fn parse_fallback_duration(s: &str) -> i64 {
    s.parse::<i64>().unwrap_or(60)
}

pub fn fallback_wait_ms(duration_sec: i64) -> i64 {
    ((duration_sec + 30) * 1000).min(300_000)
}

/// Anggaran watchdog anti-stall TTS (v0.1.81 A3): 10 menit bila editor
/// dialog ketemu, 3 menit bila belum.
pub fn tts_watchdog_budget_ms(editor_found: bool) -> i64 {
    if editor_found {
        10 * 60 * 1000
    } else {
        3 * 60 * 1000
    }
}

// ================= Unduh blob: sniff ekstensi (v0.1.17–0.1.85) =================

/// Maksimum ukuran satu file unduhan (v0.1.85 CODE-16): 100 MB.
pub const MAX_BLOB_BYTES: i64 = 100 * 1024 * 1024;
/// Maksimum file unduhan per sesi (v0.1.85 CODE-16): 50.
pub const MAX_BLOB_FILES: i64 = 50;

/// `looksLikeText`: >= 95% byte pertama (maks 512) printable
/// (TAB/LF/CR, 32..126, atau >= 128). Byte kosong -> false.
pub fn looks_like_text(b: &[u8]) -> bool {
    if b.is_empty() {
        return false;
    }
    let n = b.len().min(512);
    let mut printable = 0usize;
    for i in 0..n {
        let v = b[i];
        if v == 9 || v == 10 || v == 13 || (32..=126).contains(&v) || v >= 128 {
            printable += 1;
        }
    }
    printable * 100 / n >= 95
}

/// `sniffExtension`: magic bytes -> ekstensi (urutan persis Kotlin).
pub fn sniff_extension(b: &[u8]) -> Option<&'static str> {
    fn eq(b: &[u8], off: usize, vs: &[u8]) -> bool {
        b.len() > off + vs.len() - 1 && vs.iter().enumerate().all(|(i, v)| b[off + i] == *v)
    }
    if eq(b, 0, &[0x52, 0x49, 0x46, 0x46]) && eq(b, 8, &[0x57, 0x41, 0x56, 0x45]) {
        return Some("wav");
    }
    if eq(b, 0, &[0x49, 0x44, 0x33]) || eq(b, 0, &[0xFF, 0xFB]) {
        return Some("mp3");
    }
    if eq(b, 0, &[0x25, 0x50, 0x44, 0x46]) {
        return Some("pdf");
    }
    if eq(b, 0, &[0x50, 0x4B, 0x03, 0x04]) {
        return Some("zip");
    }
    if eq(b, 0, &[0x89, 0x50, 0x4E, 0x47]) {
        return Some("png");
    }
    if eq(b, 0, &[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if eq(b, 4, &[0x66, 0x74, 0x79, 0x70]) {
        return Some("mp4");
    }
    None
}

/// `fixExtension`: ganti ekstensi hanya bila ekstensi lama kosong /
/// "bin" / "txt" dan hasil sniff (atau teks -> "txt") berbeda.
pub fn fix_extension(name: &str, bytes: &[u8]) -> String {
    let sniffed = match sniff_extension(bytes) {
        Some(e) => e.to_string(),
        None => {
            if looks_like_text(bytes) {
                "txt".to_string()
            } else {
                return name.to_string();
            }
        }
    };
    let dot = name.rfind('.');
    let ext = match dot {
        Some(d) => name[d + 1..].to_lowercase(),
        None => String::new(),
    };
    if ext == sniffed {
        return name.to_string();
    }
    if ext.is_empty() || ext == "bin" || ext == "txt" {
        let base = match dot {
            Some(d) => &name[..d],
            None => name,
        };
        return format!("{}.{}", base, sniffed);
    }
    name.to_string()
}

// ================= Jadwal Studio (runStudioFillSchedule) =================

/// Urai jadwal `"YYYY-MM-DD HH:MM"` (format dicek ApiServer
/// `nativeApiValidSchedule`). Err membawa pesan gagal verbatim Kotlin.
pub fn parse_schedule(schedule: &str) -> Result<(String, String), String> {
    let parts: Vec<&str> = schedule.split(' ').collect();
    if parts.len() != 2 {
        return Err(format!("format jadwal tidak valid: {}", schedule));
    }
    let dp: Vec<&str> = parts[0].split('-').collect();
    if dp.len() != 3 {
        return Err(format!("format tanggal tidak valid: {}", parts[0]));
    }
    Ok((parts[0].to_string(), parts[1].to_string()))
}

/// Teks tanggal dari `"YYYY-MM-DD"`: ID -> `DD/MM/YYYY`,
/// selain itu -> `MM/DD/YYYY` (mengikuti bahasa UI akun Studio).
pub fn schedule_date_text(date_part: &str, ui_lang: &str) -> String {
    let dp: Vec<&str> = date_part.split('-').collect();
    if dp.len() != 3 {
        return date_part.to_string();
    }
    if ui_lang == "id" {
        format!("{}/{}/{}", dp[2], dp[1], dp[0])
    } else {
        format!("{}/{}/{}", dp[1], dp[2], dp[0])
    }
}

/// Singkatan bulan EN/ID untuk verifikasi baca-balik tanggal.
pub fn month_abbrs(month: i64) -> &'static [&'static str] {
    match month {
        1 => &["jan"],
        2 => &["feb"],
        3 => &["mar"],
        4 => &["apr"],
        5 => &["may", "mei"],
        6 => &["jun"],
        7 => &["jul"],
        8 => &["aug", "agu"],
        9 => &["sep"],
        10 => &["oct", "okt"],
        11 => &["nov"],
        12 => &["dec", "des"],
        _ => &[],
    }
}

/// Apakah jarum kata (`\bN\b` ala `Regex("\\b$day\\b")`) muncul di teks.
fn contains_word(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let lower = haystack.to_lowercase();
    let mut start = 0usize;
    while let Some(pos) = lower[start..].find(needle) {
        let s = start + pos;
        let e = s + needle.len();
        let before_ok = s == 0 || !is_word_char(lower.as_bytes()[s - 1]);
        let after_ok = e >= lower.len() || !is_word_char(lower.as_bytes()[e]);
        if before_ok && after_ok {
            return true;
        }
        start = s + 1;
    }
    false
}

fn is_word_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Verifikasi baca-balik tanggal tayang: nilai berisi teks tanggal
/// persis, ATAU (nomor hari + nomor/singkatan bulan cocok).
pub fn schedule_date_ok(date_val: &str, day: i64, month: i64, date_text: &str) -> bool {
    if date_val.contains(date_text) {
        return true;
    }
    let low = date_val.to_lowercase();
    let day_ok = day > 0 && contains_word(&low, &day.to_string());
    let month_ok = month > 0
        && (contains_word(&low, &month.to_string())
            || month_abbrs(month).iter().any(|a| low.contains(a)));
    day_ok && month_ok
}

/// Jam 24-jam `"HH:MM"` -> 12-jam `"h:MM AM/PM"` (percobaan kedua
/// untuk UI EN). None bila jam tidak bisa diurai / terlalu pendek.
pub fn schedule_time_12h(time_part: &str) -> Option<String> {
    if time_part.len() < 5 {
        return None;
    }
    let h: i64 = time_part[0..2].parse().ok()?;
    let m = &time_part[3..5];
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let ampm = if h < 12 { "AM" } else { "PM" };
    Some(format!("{}:{} {}", h12, m, ampm))
}

/// Ambil channel id dari URL dasbor Studio (`/channel/UC...`).
pub fn extract_studio_channel_id(url: &str) -> Option<String> {
    let marker = "/channel/UC";
    let pos = url.find(marker)?;
    let rest = &url[pos + marker.len()..];
    let id: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if id.is_empty() {
        None
    } else {
        Some(format!("UC{}", id))
    }
}

// ================= Snapshot halaman (pageSnapshotJs) =================

/// Satu hasil snapshot halaman (`pageSnapshotJs`): 11 field dipisah `§`.
pub struct PageSnapshot {
    pub url: String,
    pub title: String,
    pub generating: bool,
    pub limit: bool,
    pub limit_reset: String,
    pub text: String,
    pub tail: String,
    pub chats: Vec<(String, String)>,
    pub chat_links_seen: i64,
    pub sb_clicked: String,
    pub ui_lang: String,
}

/// Urai hasil JS snapshot (sudah tanpa kutip pembungkus). None bila
/// field < 11 — Kotlin mengabaikan diam-diam (`return@evaluateJavascript`).
pub fn parse_page_snapshot(raw: &str) -> Option<PageSnapshot> {
    // removeSurrounding("\"") Kotlin: lepas awalan DAN akhiran hanya
    // bila keduanya ada.
    let s = if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        &raw[1..raw.len() - 1]
    } else {
        raw
    };
    let p: Vec<&str> = s.split('§').collect();
    if p.len() < 11 {
        return None;
    }
    let mut chats = Vec::new();
    if !p[7].is_empty() {
        for pair in p[7].split('~') {
            let mut kv = pair.splitn(2, '^');
            if let (Some(t), Some(u)) = (kv.next(), kv.next()) {
                if !u.is_empty() {
                    chats.push((t.to_string(), u.to_string()));
                }
            }
        }
    }
    Some(PageSnapshot {
        url: p[0].to_string(),
        title: p[1].to_string(),
        generating: p[2] == "1",
        limit: p[3] == "1",
        limit_reset: p[4].to_string(),
        text: p[5].to_string(),
        tail: p[6].to_string(),
        chats,
        chat_links_seen: p[8].parse::<i64>().unwrap_or(0),
        sb_clicked: p[9].to_string(),
        ui_lang: p[10].to_string(),
    })
}

/// JSON yang ditulis ke `api-page-<suffix>.json` (tanpa `name` dan
/// `updated` — keduanya ditambah Kotlin, seperti sebelumnya).
pub fn page_snapshot_json(snap: &PageSnapshot) -> String {
    let chats: Vec<serde_json::Value> = snap
        .chats
        .iter()
        .map(|(t, u)| json!({"title": t, "url": u}))
        .collect();
    json!({
        "url": snap.url,
        "title": snap.title,
        "generating": snap.generating,
        "limit": snap.limit,
        "limitReset": snap.limit_reset,
        "text": snap.text,
        "tail": snap.tail,
        "chats": chats,
        "chatLinksSeen": snap.chat_links_seen,
        "sbClicked": snap.sb_clicked,
        "uiLang": snap.ui_lang
    })
    .to_string()
}

// ================= Parser hasil Studio =================

/// Satu baris dasbor Studio (`studioDashboardJs`): 5 field dipisah `§`.
pub struct DashboardData {
    pub channel: String,
    pub subscribers: String,
    pub views28d: String,
    pub watch_hours28d: String,
    pub top: Vec<(String, String)>,
    pub all_empty: bool,
}

/// Urai hasil JS dasbor. None bila field < 5 (Kotlin: retry / kosong).
pub fn parse_studio_dashboard(raw: &str) -> Option<DashboardData> {
    let p: Vec<&str> = raw.split('§').collect();
    if p.len() < 5 {
        return None;
    }
    let mut top = Vec::new();
    if !p[4].is_empty() {
        for row in p[4].split('~') {
            let kv: Vec<&str> = row.split('^').collect();
            if kv.len() == 2 {
                top.push((kv[0].to_string(), kv[1].to_string()));
            }
        }
    }
    let all_empty =
        p[0].is_empty() && p[1].is_empty() && p[2].is_empty() && p[3].is_empty() && top.is_empty();
    Some(DashboardData {
        channel: p[0].to_string(),
        subscribers: p[1].to_string(),
        views28d: p[2].to_string(),
        watch_hours28d: p[3].to_string(),
        top,
        all_empty,
    })
}

/// JSON `data` untuk status dasbor (kunci sama seperti Kotlin).
pub fn studio_dashboard_json(d: &DashboardData) -> String {
    let top: Vec<serde_json::Value> = d
        .top
        .iter()
        .map(|(t, v)| json!({"title": t, "views": v}))
        .collect();
    json!({
        "channel": d.channel,
        "subscribers": d.subscribers,
        "views28d": d.views28d,
        "watchHours28d": d.watch_hours28d,
        "topVideos": top,
        "allEmpty": d.all_empty
    })
    .to_string()
}

/// Satu baris daftar Content (`studioVideosJs`): 5 field dipisah `^`.
pub struct StudioVideo {
    pub title: String,
    pub url: String,
    pub visibility: String,
    pub date: String,
    pub views: String,
}

/// Urai hasil JS daftar Content (kosong -> vec kosong, seperti Kotlin).
pub fn parse_studio_videos(raw: &str) -> Vec<StudioVideo> {
    let mut out = Vec::new();
    if raw.is_empty() {
        return out;
    }
    for row in raw.split('~') {
        let p: Vec<&str> = row.split('^').collect();
        if p.len() >= 5 {
            out.push(StudioVideo {
                title: p[0].to_string(),
                url: p[1].to_string(),
                visibility: p[2].to_string(),
                date: p[3].to_string(),
                views: p[4].to_string(),
            });
        }
    }
    out
}

/// JSON `{"videos":[...]}` untuk status daftar Content.
pub fn studio_videos_json(videos: &[StudioVideo]) -> String {
    let arr: Vec<serde_json::Value> = videos
        .iter()
        .map(|v| {
            json!({
                "title": v.title,
                "url": v.url,
                "visibility": v.visibility,
                "date": v.date,
                "views": v.views
            })
        })
        .collect();
    json!({ "videos": arr }).to_string()
}

/// Cari video id dari baris verifikasi upload (`judul^id`, pisah `~`):
/// cocok judul persis tanpa peduli huruf (Kotlin `equals(..., true)`).
pub fn find_video_id(rows_text: &str, title: &str) -> Option<String> {
    if rows_text.is_empty() {
        return None;
    }
    let want = title.to_lowercase();
    for row in rows_text.split('~') {
        let p: Vec<&str> = row.split('^').collect();
        if p.len() == 2 && p[0].to_lowercase() == want {
            return Some(p[1].to_string());
        }
    }
    None
}

// ================= Klasifikasi hasil JS eksekutor =================

/// Hasil `runPromptFill`: kode + detail (bagian sesudah `|` ke-2).
/// `"filled"` = lanjut verifikasi; lainnya = pesan `failPrompt`.
pub fn classify_prompt_fill(raw: &str) -> (String, String) {
    let parts: Vec<&str> = raw.split('|').collect();
    let code = parts.get(1).copied().unwrap_or("");
    match code {
        "other" | "clearfail" => (
            code.to_string(),
            parts.get(2..).map(|p| p.join("|")).unwrap_or_default(),
        ),
        "nocomposer" => ("nocomposer".to_string(), String::new()),
        _ => ("filled".to_string(), String::new()),
    }
}

/// Hasil `runPromptFillVerify`: kode + detail bukti (80 karakter pertama).
pub fn classify_prompt_fill_verify(raw: &str) -> (String, String) {
    let parts: Vec<&str> = raw.split('|').collect();
    let code = parts.get(1).copied().unwrap_or("");
    match code {
        "ok" | "nocomposer" | "nosend" | "senddisabled" => (code.to_string(), String::new()),
        "mismatch" => (
            "mismatch".to_string(),
            parts.get(2..).map(|p| p.join("|")).unwrap_or_default(),
        ),
        _ => ("other".to_string(), String::new()),
    }
}

/// Hasil `runPromptSend`: `"clicked"` (+ occ/turns baseline sidik jari
/// OPT-2), `"disabled"`, `"responding"`, atau `"notfound"`.
pub struct PromptSend {
    pub code: String,
    pub occ_before: i64,
    pub turns_before: i64,
}

pub fn classify_prompt_send(raw: &str) -> PromptSend {
    let parts: Vec<&str> = raw.split('|').collect();
    if parts.first().copied().unwrap_or("") == "1" {
        return PromptSend {
            code: "clicked".to_string(),
            occ_before: parts.get(1).and_then(|v| v.parse().ok()).unwrap_or(0),
            turns_before: parts.get(2).and_then(|v| v.parse().ok()).unwrap_or(0),
        };
    }
    if raw == "disabled" {
        return PromptSend {
            code: "disabled".to_string(),
            occ_before: 0,
            turns_before: 0,
        };
    }
    if raw == "responding" {
        return PromptSend {
            code: "responding".to_string(),
            occ_before: 0,
            turns_before: 0,
        };
    }
    PromptSend {
        code: "notfound".to_string(),
        occ_before: 0,
        turns_before: 0,
    }
}

/// Keputusan `runPromptVerifySend`: `"ok"` (kolom kosong + sidik jari
/// bertambah + Stop/terlihat), `"retry"`, `"fail_incomposer"`,
/// `"fail_unverified"`.
pub fn prompt_verify_send_decision(raw: &str, tries_left: i64) -> &'static str {
    let parts: Vec<&str> = raw.split('|').collect();
    if parts.first().copied().unwrap_or("") == "1" {
        return "ok";
    }
    if tries_left > 1 {
        return "retry";
    }
    if parts.get(1).copied().unwrap_or("") == "incomposer" {
        "fail_incomposer"
    } else {
        "fail_unverified"
    }
}

/// Keputusan `runPromptDiagnose`: `"found"` (composer ada),
/// `"retry"`, atau `"fail"`; label tombol form ikut dikembalikan.
pub fn prompt_diagnose_decision(raw: &str, tries_left: i64) -> (String, String) {
    let parts: Vec<&str> = raw.split('|').collect();
    let labels = parts.get(2).copied().unwrap_or("").to_string();
    if parts.first().copied().unwrap_or("") == "1" {
        ("found".to_string(), labels)
    } else if tries_left > 1 {
        ("retry".to_string(), labels)
    } else {
        ("fail".to_string(), labels)
    }
}

/// Keputusan `runTtsDiagnose` (10 field dipisah `|`): `"editor"`
/// (Speaker 1 + kolom -> isi Style), `"create"` (kartu Create new
/// dialog), `"retry"` (SPA lambat), `"model_flow"` (Playground lama,
/// hanya bila tombol Run settings terbukti ada), `"docs_home"`
/// (mental ke /docs / halaman bukan TTS -> pulang ke beranda), atau
/// `"wait_render"` (generate-speech tapi kartu belum ke-render).
pub struct TtsDiagnose {
    pub decision: String,
    pub ta_count: i64,
    pub model_text: String,
    pub ta_labels: String,
    pub url_path: String,
}

pub fn tts_diagnose_decision(raw: &str, tries_left: i64) -> TtsDiagnose {
    let parts: Vec<&str> = raw.split('|').collect();
    let get = |i: usize| parts.get(i).copied().unwrap_or("");
    let ta_count: i64 = get(0).parse().unwrap_or(0);
    let model_text = get(3).to_string();
    let speaker_flag = get(4);
    let create_flag = get(5);
    let ta_labels = get(6).to_string();
    let url_path = get(8).to_string();
    let has_run_settings = get(9) == "1";
    let decision = if speaker_flag == "1" && ta_count > 0 {
        "editor"
    } else if create_flag == "1" {
        "create"
    } else if tries_left > 1 {
        "retry"
    } else if has_run_settings {
        "model_flow"
    } else {
        let on_docs = url_path.contains("/docs");
        let on_tts_page = url_path == "/"
            || url_path == "/generate-speech"
            || url_path.starts_with("/generate-speech");
        if on_docs || !on_tts_page {
            "docs_home"
        } else {
            "wait_render"
        }
    };
    TtsDiagnose {
        decision: decision.to_string(),
        ta_count,
        model_text,
        ta_labels,
        url_path,
    }
}

/// Keputusan `runStudioUploadDiagnose` (`create|signedin|lang`):
/// `"ok"`, `"not_signed_in"`, `"retry"`, atau `"fail_no_create"`.
/// Bahasa UI selalu dikembalikan (Kotlin menyimpannya sebelum cek).
pub fn studio_upload_diagnose_decision(raw: &str, tries_left: i64) -> (String, String) {
    let parts: Vec<&str> = raw.split('|').collect();
    let lang = parts.get(2).copied().unwrap_or("en").to_string();
    let create = parts.first().copied().unwrap_or("") == "1";
    let signed_in = parts.get(1).copied().unwrap_or("") == "1";
    let decision = if !signed_in {
        "not_signed_in"
    } else if !create {
        if tries_left > 1 {
            "retry"
        } else {
            "fail_no_create"
        }
    } else {
        "ok"
    };
    (decision.to_string(), lang)
}

/// Keputusan `waitTtsDone` (`dl|ready`): `"ready"`, `"retry"`, `"fail"`.
pub fn wait_tts_done_decision(raw: &str, tries_left: i64) -> &'static str {
    let parts: Vec<&str> = raw.split('|').collect();
    if parts.first().copied().unwrap_or("") == "1" && parts.get(1).copied().unwrap_or("") == "1" {
        "ready"
    } else if tries_left <= 0 {
        "fail"
    } else {
        "retry"
    }
}

/// Keputusan `waitStudioNextEnabled` (`"1"` / `"disabled"` / lain):
/// `"click"`, `"retry"`, `"fail_disabled"`, `"fail_notfound"`.
pub fn studio_next_enabled_decision(raw: &str, tries_left: i64) -> &'static str {
    match raw {
        "1" => "click",
        "disabled" => {
            if tries_left <= 0 {
                "fail_disabled"
            } else {
                "retry"
            }
        }
        _ => "fail_notfound",
    }
}

/// Keputusan `waitStudioProcessing` (`done|pct`): `"done"`, `"retry"`,
/// `"fail"` + persen (string kosong bila tidak ada).
pub fn studio_processing_decision(raw: &str, tries_left: i64) -> (String, String) {
    let parts: Vec<&str> = raw.split('|').collect();
    let pct = parts.get(1).copied().unwrap_or("").to_string();
    if parts.first().copied().unwrap_or("") == "1" {
        ("done".to_string(), pct)
    } else if tries_left <= 0 {
        ("fail".to_string(), pct)
    } else {
        ("retry".to_string(), pct)
    }
}

/// Keputusan `runStudioWaitDialog` (`dialogOpen|fileSeen|hasInput|hasDlg`):
/// `"tap_select"` (dialog kebuka, chooser belum tersaji, belum pernah
/// ketuk Select files), `"wait"`, `"fill_title"` (chooser tersaji +
/// nama file terlihat / anggaran habis), `"fail_no_chooser"`,
/// `"fail_no_dialog"`.
pub fn studio_wait_dialog_decision(
    raw: &str,
    chooser_served: bool,
    select_clicked: bool,
    tries_left: i64,
) -> &'static str {
    let parts: Vec<&str> = raw.split('|').collect();
    let dialog_open = parts.first().copied().unwrap_or("") == "1";
    let file_seen = parts.get(1).copied().unwrap_or("") == "1";
    if dialog_open {
        if !chooser_served && !select_clicked {
            "tap_select"
        } else if !chooser_served {
            if tries_left <= 0 {
                "fail_no_chooser"
            } else {
                "wait"
            }
        } else if file_seen || tries_left <= 0 {
            "fill_title"
        } else {
            "wait"
        }
    } else if tries_left <= 0 {
        "fail_no_dialog"
    } else {
        "wait"
    }
}

// ================= Diagnosa blob (onBlobDiag) =================

/// Keadaan penghitung diagnostik `onBlobDiag` (v0.1.81 B3).
pub struct BlobDiagState {
    pub iframes: i64,
    pub core_reqs: i64,
    pub fetch_tried: bool,
    pub fetch_ok: bool,
}

/// Perbarui keadaan dari satu baris info (verbatim cabang Kotlin).
/// `info` diawali `dl url=` (reset + ambil `iframes=N`), `core: req `,
/// `core: fetch-try`, atau `core: fetch-ok`.
pub fn blob_diag_update(state: &BlobDiagState, info: &str) -> BlobDiagState {
    let mut next = BlobDiagState {
        iframes: state.iframes,
        core_reqs: state.core_reqs,
        fetch_tried: state.fetch_tried,
        fetch_ok: state.fetch_ok,
    };
    if let Some(rest) = info.strip_prefix("dl url=") {
        next.iframes = parse_iframes(rest);
        next.core_reqs = 0;
        next.fetch_tried = false;
        next.fetch_ok = false;
    } else if info.starts_with("core: req ") {
        next.core_reqs += 1;
    } else if info.starts_with("core: fetch-try") {
        next.fetch_tried = true;
    } else if info.starts_with("core: fetch-ok") {
        next.fetch_ok = true;
    }
    next
}

fn parse_iframes(s: &str) -> i64 {
    let marker = "iframes=";
    let Some(pos) = s.find(marker) else {
        return 0;
    };
    let rest = &s[pos + marker.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i64>().unwrap_or(0)
}

/// JSON keadaan diagnostik blob (untuk simpan Kotlin).
pub fn blob_diag_json(state: &BlobDiagState) -> String {
    json!({
        "iframes": state.iframes,
        "coreReqs": state.core_reqs,
        "fetchTried": state.fetch_tried,
        "fetchOk": state.fetch_ok
    })
    .to_string()
}

/// Baca JSON keadaan diagnostik blob (rusak -> semua nol/false).
pub fn blob_diag_parse(s: &str) -> BlobDiagState {
    let v: serde_json::Value = serde_json::from_str(s).unwrap_or(json!({}));
    BlobDiagState {
        iframes: v.get("iframes").and_then(|x| x.as_i64()).unwrap_or(0),
        core_reqs: v.get("coreReqs").and_then(|x| x.as_i64()).unwrap_or(0),
        fetch_tried: v
            .get("fetchTried")
            .and_then(|x| x.as_bool())
            .unwrap_or(false),
        fetch_ok: v.get("fetchOk").and_then(|x| x.as_bool()).unwrap_or(false),
    }
}

// ================= Ketik KeyEvent + nama file rekam =================

/// Petakan satu karakter ke `KeyEvent` (huruf, angka, spasi, koma,
/// titik, strip). -1 = tidak didukung, dilewati (verbatim Kotlin:
/// KEYCODE_A=29, KEYCODE_0=7, SPACE=62, COMMA=55, PERIOD=56, MINUS=69).
pub fn key_code_for(ch: char) -> i32 {
    match ch {
        'a'..='z' => 29 + (ch as i32 - 'a' as i32),
        'A'..='Z' => 29 + (ch as i32 - 'A' as i32),
        '0'..='9' => 7 + (ch as i32 - '0' as i32),
        ' ' => 62,
        ',' => 55,
        '.' => 56,
        '-' => 69,
        _ => -1,
    }
}

/// Algoritma civil-from-days (Howard Hinnant), sama seperti
/// `file_store::format_date`: hari sejak epoch -> (tahun, bulan, tanggal).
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

const BULAN_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Nama standar jalur unduh TTS / rekam langsung (v0.1.83):
/// `"Generated Audio <MMMM d, yyyy - h:mma>"` locale US
/// (mis. `Generated Audio November 24, 2026 - 6:31PM`).
/// `tz_offset_min` = offset zona waktu perangkat (menit), seperti
/// `SimpleDateFormat` Kotlin yang memakai zona default perangkat.
pub fn tts_direct_record_file_name(millis: i64, tz_offset_min: i64) -> String {
    let local_ms = millis + tz_offset_min * 60_000;
    let days = local_ms.div_euclid(86_400_000);
    let secs_of_day = local_ms.rem_euclid(86_400_000) / 1000;
    let (year, month, day) = civil_from_days(days);
    let hh24 = secs_of_day / 3600;
    let mm = (secs_of_day % 3600) / 60;
    let h12 = if hh24 % 12 == 0 { 12 } else { hh24 % 12 };
    let ampm = if hh24 < 12 { "AM" } else { "PM" };
    format!(
        "Generated Audio {} {}, {} - {}:{:02}{}",
        BULAN_EN[(month - 1) as usize],
        day,
        year,
        h12,
        mm,
        ampm
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_quote_meniru_org_json() {
        assert_eq!(json_quote(""), "\"\"");
        assert_eq!(json_quote("abc"), "\"abc\"");
        assert_eq!(json_quote("a\"b"), "\"a\\\"b\"");
        assert_eq!(json_quote("a\\b"), "\"a\\\\b\"");
        assert_eq!(json_quote("a/b"), "\"a\\/b\"");
        assert_eq!(json_quote("a\nb"), "\"a\\nb\"");
        assert_eq!(json_quote("a\rb"), "\"a\\rb\"");
        assert_eq!(json_quote("a\tb"), "\"a\\tb\"");
        assert_eq!(json_quote("a\u{0008}b"), "\"a\\bb\"");
        assert_eq!(json_quote("a\u{000C}b"), "\"a\\fb\"");
        assert_eq!(json_quote("a\u{0001}b"), "\"a\\u0001b\"");
        assert_eq!(json_quote("a\u{001F}b"), "\"a\\u001fb\"");
        assert_eq!(json_quote("café ☕"), "\"café ☕\"");
    }

    #[test]
    fn json_string_array_format() {
        assert_eq!(json_string_array(&[]), "[]");
        assert_eq!(
            json_string_array(&["next", "berikutnya"]),
            "[\"next\",\"berikutnya\"]"
        );
        assert_eq!(
            json_string_array(&["no, it's not made for kids"]),
            "[\"no, it's not made for kids\"]"
        );
    }

    #[test]
    fn record_gate_lantai_setengah_detik() {
        // Bukti live v0.1.84: durasi hantu 0,04 dtk + verdict "ok" -> "short".
        let g = record_gate(0.0, 0.04, 3, 100, "ok");
        assert_eq!(g.effective_verdict, "short");
        assert!(g.detail.contains("0.0 dtk dari 0.0 dtk"));
        // Durasi 0,0 persis -> "short" (lubang v0.1.84 yang ditutup §7).
        let g = record_gate(0.0, 0.0, 0, 0, "ok");
        assert_eq!(g.effective_verdict, "short");
        // Batas inklusif 0,5 dtk tetap "ok" (fixture harness Test F).
        let g = record_gate(0.5, 0.5, 2, 5000, "ok");
        assert_eq!(g.effective_verdict, "ok");
        assert_eq!(
            g.detail,
            "tertangkap 0.5 dtk dari 0.5 dtk (2 chunk, 5000 byte)"
        );
        // NaN < 0,5 false -> "ok" dipertahankan (perilaku Kotlin verbatim).
        let g = record_gate(0.0, f64::NAN, 1, 10, "ok");
        assert_eq!(g.effective_verdict, "ok");
        // Verdict "empty" + detail kosong.
        let g = record_gate(0.0, 5.0, 0, 0, "empty");
        assert_eq!(g.detail, "rekaman kosong (0 byte)");
        // Verdict "short" dari JS -> detail tidak lengkap.
        let g = record_gate(10.3, 68.0, 10, 123456, "short");
        assert_eq!(
            g.detail,
            "rekaman tidak lengkap: tertangkap 10.3 dtk dari 68.0 dtk (currentTime terakhir 10.3 dtk, 10 chunk)"
        );
    }

    #[test]
    fn record_gate_ok_js() {
        // ok: bytes>0, dur>=0.5, ended.
        assert!(record_gate_ok(68.0, 68.0, 1000, true, 70.0));
        // ok: currentTime >= dur-1.
        assert!(record_gate_ok(67.5, 68.0, 1000, false, 10.0));
        // ok: wall >= dur.
        assert!(record_gate_ok(0.0, 68.0, 1000, false, 68.0));
        // gagal: durasi 0 (lubang vakum v0.1.84).
        assert!(!record_gate_ok(0.0, 0.0, 1000, false, 0.0));
        // gagal: 0 byte.
        assert!(!record_gate_ok(68.0, 68.0, 0, true, 70.0));
        // gagal: durasi hantu 0,04.
        assert!(!record_gate_ok(0.04, 0.04, 100, true, 1.0));
        // gagal: pendek (ct 10,3 dari 68).
        assert!(!record_gate_ok(10.3, 68.0, 100, false, 11.0));
    }

    #[test]
    fn record_fail_message_semua_alasan() {
        assert_eq!(
            record_fail_message("metadata-timeout"),
            "metadata audio tidak ke-load (10 dtk)"
        );
        assert_eq!(
            record_fail_message("play-denied"),
            "play audio ditolak halaman"
        );
        assert_eq!(
            record_fail_message("not-playing"),
            "audio tidak kunjung main (play tidak jalan)"
        );
        assert_eq!(
            record_fail_message("no-stream"),
            "captureStream tidak tersedia"
        );
        assert_eq!(
            record_fail_message("no-recorder"),
            "MediaRecorder tidak bisa dibuat"
        );
        assert_eq!(record_fail_message("rec-start-fail"), "rec.start gagal");
        assert_eq!(
            record_fail_message("recorder-error"),
            "MediaRecorder error saat rekam"
        );
        assert_eq!(
            record_fail_message("spa-detached"),
            "elemen audio SPA diganti saat rekam"
        );
        assert_eq!(record_fail_message("aneh"), "rekam langsung gagal (aneh)");
    }

    #[test]
    fn fallback_wait_ms_batas() {
        assert_eq!(fallback_wait_ms(72), 102_000);
        assert_eq!(fallback_wait_ms(60), 90_000);
        assert_eq!(fallback_wait_ms(400), 300_000);
        assert_eq!(parse_fallback_duration("72"), 72);
        assert_eq!(parse_fallback_duration("xx"), 60);
    }

    #[test]
    fn fallback_duration_parse_batas() {
        // Batas cap: 270 dtk tepat 300.000 (tidak di-cap), 271 di-cap.
        assert_eq!(fallback_wait_ms(270), 300_000);
        assert_eq!(fallback_wait_ms(271), 300_000);
        // Durasi negatif: aritmetika murni, tanpa penjaga lantai
        // (durasi datang dari JS yang sudah divalidasi Kotlin).
        assert_eq!(fallback_wait_ms(-30), 0);
        assert_eq!(fallback_wait_ms(-31), -1000);
        assert_eq!(fallback_wait_ms(0), 30_000);
        // Parse: kosong/spasi/desimal/overflow -> default 60.
        assert_eq!(parse_fallback_duration(""), 60);
        assert_eq!(parse_fallback_duration(" 72"), 60);
        assert_eq!(parse_fallback_duration("72.5"), 60);
        assert_eq!(parse_fallback_duration("99999999999999999999"), 60);
        // Negatif lolos parse (bukan urusan parser).
        assert_eq!(parse_fallback_duration("-5"), -5);
        assert_eq!(parse_fallback_duration("+72"), 72);
    }

    #[test]
    fn watchdog_budget() {
        assert_eq!(tts_watchdog_budget_ms(true), 600_000);
        assert_eq!(tts_watchdog_budget_ms(false), 180_000);
    }

    #[test]
    fn sniff_dan_fix_extension() {
        assert_eq!(sniff_extension(b"RIFF....WAVE"), Some("wav"));
        assert_eq!(sniff_extension(b"ID3...."), Some("mp3"));
        assert_eq!(sniff_extension(b"\xFF\xFB...."), Some("mp3"));
        assert_eq!(sniff_extension(b"%PDF-1.7"), Some("pdf"));
        assert_eq!(sniff_extension(b"PK\x03\x04"), Some("zip"));
        assert_eq!(sniff_extension(b"\x89PNG"), Some("png"));
        assert_eq!(sniff_extension(b"\xFF\xD8\xFF"), Some("jpg"));
        assert_eq!(sniff_extension(b"....ftyp"), Some("mp4"));
        assert_eq!(sniff_extension(b"hello"), None);
        assert!(looks_like_text(b"hello world\n"));
        assert!(!looks_like_text(b""));
        assert!(!looks_like_text(&[0, 1, 2, 3, 4, 5]));
        // Nama tebakan .bin diganti hasil sniff.
        assert_eq!(fix_extension("abc123.bin", b"RIFF....WAVE"), "abc123.wav");
        // Ekstensi sudah benar -> nama utuh.
        assert_eq!(fix_extension("lagu.mp3", b"ID3...."), "lagu.mp3");
        // Ekstensi lain (bukan bin/txt/kosong) dipertahankan.
        assert_eq!(fix_extension("file.md", b"RIFF....WAVE"), "file.md");
        // Teks -> .txt bila tanpa ekstensi.
        assert_eq!(fix_extension("catatan", b"hello world"), "catatan.txt");
        // Biner tak dikenal tanpa ekstensi -> nama utuh.
        assert_eq!(fix_extension("data", &[0, 1, 2, 3]), "data");
        // .txt diganti hasil sniff.
        assert_eq!(fix_extension("audio.txt", b"RIFF....WAVE"), "audio.wav");
    }

    #[test]
    fn jadwal_studio() {
        assert_eq!(
            parse_schedule("2026-12-01 09:00"),
            Ok(("2026-12-01".to_string(), "09:00".to_string()))
        );
        assert_eq!(
            parse_schedule("2026-12-01"),
            Err("format jadwal tidak valid: 2026-12-01".to_string())
        );
        assert_eq!(
            parse_schedule("2026-12 09:00"),
            Err("format tanggal tidak valid: 2026-12".to_string())
        );
        assert_eq!(schedule_date_text("2026-12-01", "id"), "01/12/2026");
        assert_eq!(schedule_date_text("2026-12-01", "en"), "12/01/2026");
        assert_eq!(schedule_time_12h("09:00"), Some("9:00 AM".to_string()));
        assert_eq!(schedule_time_12h("14:30"), Some("2:30 PM".to_string()));
        assert_eq!(schedule_time_12h("00:15"), Some("12:15 AM".to_string()));
        assert_eq!(schedule_time_12h("12:00"), Some("12:00 PM".to_string()));
        assert_eq!(schedule_time_12h("9:00"), None);
        // Verifikasi baca-balik: teks persis, atau hari+bulan.
        assert!(schedule_date_ok("12/01/2026", 1, 12, "12/01/2026"));
        assert!(schedule_date_ok("Dec 1, 2026", 1, 12, "12/01/2026"));
        assert!(schedule_date_ok("1 Des 2026", 1, 12, "12/01/2026"));
        assert!(!schedule_date_ok("Dec 2, 2026", 1, 12, "12/01/2026"));
        assert_eq!(
            extract_studio_channel_id(
                "https://studio.youtube.com/channel/UC7rrm3SXErKOFaafDUwPddw/videos"
            ),
            Some("UC7rrm3SXErKOFaafDUwPddw".to_string())
        );
        assert_eq!(
            extract_studio_channel_id("https://studio.youtube.com/"),
            None
        );
    }

    #[test]
    fn snapshot_parse() {
        let raw = "\"https://claude.ai/chat/abc§Judul§1§0§§teks awal§teks akhir§Chat Satu^https://claude.ai/chat/abc§3§§id\"";
        let s = parse_page_snapshot(raw).unwrap();
        assert_eq!(s.url, "https://claude.ai/chat/abc");
        assert_eq!(s.title, "Judul");
        assert!(s.generating);
        assert!(!s.limit);
        assert_eq!(s.limit_reset, "");
        assert_eq!(s.text, "teks awal");
        assert_eq!(s.tail, "teks akhir");
        assert_eq!(s.chats.len(), 1);
        assert_eq!(s.chats[0].0, "Chat Satu");
        assert_eq!(s.chat_links_seen, 3);
        assert_eq!(s.ui_lang, "id");
        let j = page_snapshot_json(&s);
        assert!(j.contains("\"generating\":true"));
        assert!(j.contains("\"chatLinksSeen\":3"));
        // Kurang dari 11 field -> None (diabaikan diam-diam).
        assert!(parse_page_snapshot("\"a§b§c\"").is_none());
        // Tanpa kutip pembungkus tetap diurai.
        let raw2 = "u§t§0§0§§h§tl§§0§§en";
        assert!(parse_page_snapshot(raw2).is_some());
    }

    #[test]
    fn dashboard_dan_videos_parse() {
        let raw = "DInfokan§68§66.6K§324.2§Video A^1.2K~Video B^900";
        let d = parse_studio_dashboard(raw).unwrap();
        assert_eq!(d.channel, "DInfokan");
        assert_eq!(d.subscribers, "68");
        assert_eq!(d.views28d, "66.6K");
        assert_eq!(d.watch_hours28d, "324.2");
        assert_eq!(d.top.len(), 2);
        assert!(!d.all_empty);
        let j = studio_dashboard_json(&d);
        assert!(j.contains("\"channel\":\"DInfokan\""));
        assert!(j.contains("\"allEmpty\":false"));
        assert!(parse_studio_dashboard("a§b§c").is_none());
        let d2 = parse_studio_dashboard("§§§§").unwrap();
        assert!(d2.all_empty);

        let rows = "Judul A^https://www.youtube.com/video/AAA111BBB22/edit^public^Nov 22, 2026^1.2K~Judul B^https://www.youtube.com/video/CCC333DDD44/edit^scheduled^Nov 23, 2026^900";
        let vs = parse_studio_videos(rows);
        assert_eq!(vs.len(), 2);
        assert_eq!(vs[0].visibility, "public");
        assert_eq!(vs[1].date, "Nov 23, 2026");
        assert!(parse_studio_videos("").is_empty());
        let j2 = studio_videos_json(&vs);
        assert!(j2.contains("\"videos\":["));
        assert_eq!(
            find_video_id("Judul A^AAA111BBB22~Judul B^CCC333DDD44", "judul a"),
            Some("AAA111BBB22".to_string())
        );
        assert_eq!(find_video_id("Judul A^AAA111BBB22", "Lain"), None);
    }

    #[test]
    fn klasifikasi_prompt() {
        assert_eq!(
            classify_prompt_fill("1|filled"),
            ("filled".to_string(), "".to_string())
        );
        assert_eq!(
            classify_prompt_fill("0|other|teks lama di kolom"),
            ("other".to_string(), "teks lama di kolom".to_string())
        );
        assert_eq!(
            classify_prompt_fill("0|nocomposer"),
            ("nocomposer".to_string(), "".to_string())
        );
        assert_eq!(
            classify_prompt_fill("0|clearfail|sisa|teks"),
            ("clearfail".to_string(), "sisa|teks".to_string())
        );
        assert_eq!(
            classify_prompt_fill_verify("1|ok"),
            ("ok".to_string(), "".to_string())
        );
        assert_eq!(
            classify_prompt_fill_verify("0|mismatch|isi kolom"),
            ("mismatch".to_string(), "isi kolom".to_string())
        );
        assert_eq!(
            classify_prompt_fill_verify("0|senddisabled"),
            ("senddisabled".to_string(), "".to_string())
        );
        let s = classify_prompt_send("1|2|5");
        assert_eq!(s.code, "clicked");
        assert_eq!(s.occ_before, 2);
        assert_eq!(s.turns_before, 5);
        assert_eq!(classify_prompt_send("disabled").code, "disabled");
        assert_eq!(classify_prompt_send("responding").code, "responding");
        assert_eq!(classify_prompt_send("0").code, "notfound");
        assert_eq!(prompt_verify_send_decision("1|ok", 5), "ok");
        assert_eq!(prompt_verify_send_decision("0|unverified", 5), "retry");
        assert_eq!(
            prompt_verify_send_decision("0|incomposer", 1),
            "fail_incomposer"
        );
        assert_eq!(
            prompt_verify_send_decision("0|unverified", 1),
            "fail_unverified"
        );
        assert_eq!(prompt_diagnose_decision("1|1|Send message", 5).0, "found");
        assert_eq!(prompt_diagnose_decision("0|0|", 5).0, "retry");
        assert_eq!(prompt_diagnose_decision("0|0|", 1).0, "fail");
    }

    #[test]
    fn klasifikasi_tts_dan_studio() {
        // editor: Speaker 1 + kolom.
        let d = tts_diagnose_decision(
            "2|0|0|Gemini 3.8 Flash Lite TTS|1|0|Style,Script|btn|/generate-speech|0",
            5,
        );
        assert_eq!(d.decision, "editor");
        assert_eq!(d.model_text, "Gemini 3.8 Flash Lite TTS");
        // create: kartu Create new dialog.
        let d = tts_diagnose_decision("0|0|0||0|1|||/generate-speech|0", 5);
        assert_eq!(d.decision, "create");
        // retry: 5 percobaan belum habis.
        let d = tts_diagnose_decision("0|0|0||0|0|||/generate-speech|0", 5);
        assert_eq!(d.decision, "retry");
        // model_flow: Playground lama (hrs=1) sesudah retry habis.
        let d = tts_diagnose_decision("0|0|0||0|0|||/|1", 1);
        assert_eq!(d.decision, "model_flow");
        // docs_home: mental ke /docs.
        let d = tts_diagnose_decision("0|0|0||0|0|||/docs|0", 1);
        assert_eq!(d.decision, "docs_home");
        // wait_render: generate-speech tapi kartu belum ke-render.
        let d = tts_diagnose_decision("0|0|0||0|0|||/generate-speech|0", 1);
        assert_eq!(d.decision, "wait_render");

        assert_eq!(
            studio_upload_diagnose_decision("1|1|id", 5),
            ("ok".to_string(), "id".to_string())
        );
        assert_eq!(
            studio_upload_diagnose_decision("1|0|en", 5).0,
            "not_signed_in"
        );
        assert_eq!(studio_upload_diagnose_decision("0|1|en", 5).0, "retry");
        assert_eq!(
            studio_upload_diagnose_decision("0|1|en", 1).0,
            "fail_no_create"
        );
        assert_eq!(wait_tts_done_decision("1|1", 60), "ready");
        assert_eq!(wait_tts_done_decision("1|0", 60), "retry");
        assert_eq!(wait_tts_done_decision("0|0", 0), "fail");
        assert_eq!(studio_next_enabled_decision("1", 15), "click");
        assert_eq!(studio_next_enabled_decision("disabled", 15), "retry");
        assert_eq!(studio_next_enabled_decision("disabled", 0), "fail_disabled");
        assert_eq!(studio_next_enabled_decision("0", 15), "fail_notfound");
        assert_eq!(studio_processing_decision("1|87", 180).0, "done");
        assert_eq!(studio_processing_decision("0|45", 180).0, "retry");
        assert_eq!(studio_processing_decision("0|", 0).0, "fail");
        assert_eq!(
            studio_wait_dialog_decision("1|0|1|1", false, false, 30),
            "tap_select"
        );
        assert_eq!(
            studio_wait_dialog_decision("1|0|1|1", false, true, 30),
            "wait"
        );
        assert_eq!(
            studio_wait_dialog_decision("1|0|1|1", false, true, 0),
            "fail_no_chooser"
        );
        assert_eq!(
            studio_wait_dialog_decision("1|1|1|1", true, true, 30),
            "fill_title"
        );
        assert_eq!(
            studio_wait_dialog_decision("1|0|1|1", true, true, 0),
            "fill_title"
        );
        assert_eq!(
            studio_wait_dialog_decision("0|0|1|0", true, true, 30),
            "wait"
        );
        assert_eq!(
            studio_wait_dialog_decision("0|0|1|0", true, true, 0),
            "fail_no_dialog"
        );
    }

    #[test]
    fn blob_diag_update_flow() {
        let s0 = BlobDiagState {
            iframes: 0,
            core_reqs: 0,
            fetch_tried: false,
            fetch_ok: false,
        };
        let s1 = blob_diag_update(&s0, "dl url=blob:https://x,iframes=4,hit=true");
        assert_eq!(s1.iframes, 4);
        let s2 = blob_diag_update(&s1, "core: req abc123");
        assert_eq!(s2.core_reqs, 1);
        let s3 = blob_diag_update(&s2, "core: fetch-try abc123");
        assert!(s3.fetch_tried);
        let s4 = blob_diag_update(&s3, "core: fetch-ok abc123");
        assert!(s4.fetch_ok);
        let s5 = blob_diag_update(&s4, "dl url=blob:https://y,iframes=2,hit=false");
        assert_eq!(s5.iframes, 2);
        assert_eq!(s5.core_reqs, 0);
        assert!(!s5.fetch_tried);
        let j = blob_diag_json(&s5);
        assert!(j.contains("\"iframes\":2"));
        let back = blob_diag_parse(&j);
        assert_eq!(back.iframes, 2);
        assert_eq!(blob_diag_parse("rusak").iframes, 0);
    }

    #[test]
    fn key_code_for_semua() {
        assert_eq!(key_code_for('a'), 29);
        assert_eq!(key_code_for('z'), 54);
        assert_eq!(key_code_for('A'), 29);
        assert_eq!(key_code_for('Z'), 54);
        assert_eq!(key_code_for('0'), 7);
        assert_eq!(key_code_for('9'), 16);
        assert_eq!(key_code_for(' '), 62);
        assert_eq!(key_code_for(','), 55);
        assert_eq!(key_code_for('.'), 56);
        assert_eq!(key_code_for('-'), 69);
        assert_eq!(key_code_for('!'), -1);
        assert_eq!(key_code_for('é'), -1);
    }

    #[test]
    fn nama_file_rekam_langsung() {
        // 24 Nov 2026 11:31 UTC = 18:31 WIB (offset +420 mnt).
        assert_eq!(
            tts_direct_record_file_name(1795519860000, 420),
            "Generated Audio November 24, 2026 - 6:31PM"
        );
        assert_eq!(
            tts_direct_record_file_name(1795519860000, 0),
            "Generated Audio November 24, 2026 - 11:31AM"
        );
        // 23 Nov 2026 14:00 UTC = 21:00 WIB.
        assert_eq!(
            tts_direct_record_file_name(1795442400000, 420),
            "Generated Audio November 23, 2026 - 9:00PM"
        );
    }
}
