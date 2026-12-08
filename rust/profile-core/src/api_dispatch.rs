//! Dispatch ApiServer — FASE 7.
//!
//! Cermin persis `ApiServer.kt`:
//! - [`route_id`]: tabel (method, path) -> id rute dari `route()`.
//!   Kotlin `when` mencocokkan `method == "GET" && path == "/ping"`
//!   dst. — pencocokan di sini persis sama (case-sensitive, tanpa
//!   normalisasi); pasangan yang tidak ada di tabel -> `"unknown"`
//!   (Kotlin cabang `else` -> 404 "rute tidak dikenal").
//! - Kepala HTTP `/download` + sanitasi nama file unduhan (fallback
//!   Kotlin di cabang `/download` — `URLEncoder` + pemetaan ASCII).
//!   Streaming byte + socket I/O tetap Kotlin.
//!
//! POST /upload TIDAK ada di tabel ini: ditangani `handleUpload()`
//! (streaming), bukan `route()`.

/// Id rute untuk pasangan (method, path); `"unknown"` bila tidak dikenal.
pub fn route_id(method: &str, path: &str) -> &'static str {
    match (method, path) {
        ("GET", "/ping") => "ping",
        ("GET", "/status") => "status",
        ("GET", "/guard") => "guard_get",
        ("POST", "/guard") => "guard_post",
        ("GET", "/spaces") => "spaces",
        ("POST", "/open") => "open",
        ("POST", "/stage") => "stage",
        ("POST", "/delete") => "delete",
        ("POST", "/prompt") => "prompt",
        ("GET", "/prompt-status") => "prompt_status",
        ("POST", "/tts") => "tts",
        ("GET", "/tts-status") => "tts_status",
        ("POST", "/tts-record") => "tts_record",
        ("GET", "/tts-record-status") => "tts_record_status",
        ("POST", "/studio") => "studio",
        ("GET", "/studio-status") => "studio_status",
        ("GET", "/page") => "page",
        ("POST", "/navigate") => "navigate",
        ("POST", "/freeze") => "freeze",
        ("GET", "/files") => "files",
        ("GET", "/download") => "download",
        ("GET", "/thumb") => "thumb",
        _ => "unknown",
    }
}

/// Kepala HTTP balasan `/download` (200 OK, verbatim Kotlin).
pub fn download_head(mime: &str, disposition: &str, size: i64) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Disposition: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        mime, disposition, size
    )
}

/// `Content-Disposition` unduhan: `filename=` ASCII + `filename*=` RFC 5987.
pub fn download_disposition(ascii_name: &str, encoded_name: &str) -> String {
    format!(
        "attachment; filename=\"{}\"; filename*=UTF-8''{}",
        ascii_name, encoded_name
    )
}

/// Nama file ASCII untuk `filename=` — cermin Kotlin:
/// karakter 32..126 dipertahankan kecuali `"`; sisanya jadi `_`.
/// (Kotlin memakai `c.code` UTF-16; karakter non-ASCII selalu di luar
/// 32..126, jadi hasilnya sama untuk semua input.)
pub fn download_filename_ascii(safe_name: &str) -> String {
    safe_name
        .chars()
        .map(|c| {
            let code = c as u32;
            if (32..=126).contains(&code) && c != '"' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Nama file persen-encode UTF-8 untuk `filename*=` — cermin
/// `URLEncoder.encode(safeName, "UTF-8").replace("+", "%20")`:
/// alfanumerik + `.` `-` `*` `_` dipertahankan, spasi -> `%20`,
/// sisanya `%XX` (hex huruf besar, per byte UTF-8).
pub fn download_filename_encoded(safe_name: &str) -> String {
    const UNRESERVED: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.-*_";
    let mut out = String::with_capacity(safe_name.len());
    for &b in safe_name.as_bytes() {
        if UNRESERVED.contains(&b) {
            out.push(b as char);
        } else if b == b' ' {
            out.push_str("%20");
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}


/// JSON fallback respons shed — cermin `shedFallbackJson` Kotlin
/// (dipakai bila respons packed Rust null / gagal kirim).
/// Urutan kunci persis org.json: action, slot, sent, landed, reason.
/// `landed` boolean kecuali varian else -> string "unknown".
pub fn shed_fallback_json(state: &str, slot: i64) -> String {
    // landed: boolean tanpa kutip, kecuali varian else -> string "unknown".
    let (sent, landed, reason): (bool, &str, &str) = match state {
        "foreground" => (false, "false", "foreground-refused"),
        "dead" => (false, "false", "dead-activity"),
        "already-shed" => (false, "true", "confirmed"),
        _ => (true, "\"unknown\"", "sent-awaiting-confirmation"),
    };
    format!(
        "{{\"action\":\"shed\",\"slot\":{},\"sent\":{},\"landed\":{},\"reason\":{}}}",
        slot,
        sent,
        landed,
        serde_json::to_string(reason).unwrap()
    )
}

/// JSON fallback respons queued — cermin `sendQueuedOrNotify` Kotlin
/// (bila respons packed Rust null). `extra_inner` = isi objek JSON
/// tambahan (tanpa kurung kurawal luar) atau "" bila tidak ada.
/// Urutan kunci persis Kotlin: kunci-utama, slot, extra..., visible,
/// via?, status, note?.
/// v0.1.88: `background` -> visible:false + note background
/// (`api_routes::BG_NOTE`), TANPA needs_tap; `visible_note` diabaikan.
pub fn queued_fallback_json(
    name: &str,
    slot: i64,
    visible: bool,
    overlay: bool,
    key_recording: bool,
    visible_note: &str,
    extra_inner: &str,
    background: bool,
) -> String {
    let mut s = String::from("{");
    if key_recording {
        s.push_str("\"recording\":true");
    } else {
        s.push_str(&format!(
            "\"queued\":{}",
            serde_json::to_string(name).unwrap()
        ));
    }
    s.push_str(&format!(",\"slot\":{}", slot));
    if !extra_inner.is_empty() {
        s.push(',');
        s.push_str(extra_inner);
    }
    if background {
        s.push_str(",\"visible\":false");
        s.push_str(",\"status\":\"queued\"");
        s.push_str(&format!(
            ",\"note\":{}",
            serde_json::to_string(crate::api_routes::BG_NOTE).unwrap()
        ));
        s.push('}');
        return s;
    }
    // Persis Kotlin: cabang visible||overlay menulis visible TRUE
    // hardcode (juga saat overlay-only), cabang tersembunyi FALSE.
    if visible || overlay {
        s.push_str(",\"visible\":true");
    } else {
        s.push_str(",\"visible\":false");
    }
    if overlay && !visible {
        s.push_str(",\"via\":\"overlay\"");
    }
    if visible || overlay {
        s.push_str(",\"status\":\"queued\"");
        if !visible_note.is_empty() {
            s.push_str(&format!(
                ",\"note\":{}",
                serde_json::to_string(visible_note).unwrap()
            ));
        }
    } else {
        s.push_str(",\"needs_tap\":true");
        s.push_str(",\"status\":\"queued\"");
        s.push_str(",\"note\":\"Tugas sedang berjalan di background — hasilnya dilaporkan setelah selesai (ketuk notifikasi kalau mau lihat)\"");
    }
    s.push('}');
    s
}

/// JSON fallback respons buka/navigasi — cermin `sendLaunchOrNotify`
/// Kotlin (bila respons packed Rust null). `url` kosong = tidak ada.
/// Urutan kunci persis Kotlin: kunci-utama, slot, url?, visible,
/// via? / needs_tap + note.
/// v0.1.88: `background` -> visible:false + note background
/// (`BG_NOTE_OPEN` bila key "opened", `BG_NOTE` bila "navigated"),
/// TANPA needs_tap.
pub fn launch_fallback_json(
    name: &str,
    slot: i64,
    visible: bool,
    overlay: bool,
    key: &str,
    url: &str,
    hidden_note: &str,
    background: bool,
) -> String {
    let mut s = String::from("{");
    s.push_str(&format!(
        "{}:{}",
        serde_json::to_string(key).unwrap(),
        serde_json::to_string(name).unwrap()
    ));
    s.push_str(&format!(",\"slot\":{}", slot));
    if !url.is_empty() {
        s.push_str(&format!(
            ",\"url\":{}",
            serde_json::to_string(url).unwrap()
        ));
    }
    if background {
        s.push_str(",\"visible\":false");
        let note = if key == "opened" {
            crate::api_routes::BG_NOTE_OPEN
        } else {
            crate::api_routes::BG_NOTE
        };
        s.push_str(&format!(
            ",\"note\":{}",
            serde_json::to_string(note).unwrap()
        ));
        s.push('}');
        return s;
    }
    // Persis Kotlin: cabang visible||overlay menulis visible TRUE
    // hardcode (juga saat overlay-only), cabang tersembunyi FALSE.
    if visible || overlay {
        s.push_str(",\"visible\":true");
    } else {
        s.push_str(",\"visible\":false");
    }
    if visible || overlay {
        if overlay && !visible {
            s.push_str(",\"via\":\"overlay\"");
        }
    } else {
        s.push_str(",\"needs_tap\":true");
        s.push_str(&format!(
            ",\"note\":{}",
            serde_json::to_string(hidden_note).unwrap()
        ));
    }
    s.push('}');
    s
}

/// Field umur snapshot `/page` — cermin lambda `enrich` di `route()`
/// Kotlin: `"ageSec|stale"` (`stale` = 1 bila umur > 120 dtk).
pub fn page_age_fields(updated_ms: i64, now_ms: i64) -> String {
    let age_sec = ((now_ms - updated_ms) / 1000).max(0);
    format!("{}|{}", age_sec, if age_sec > 120 { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_table_covers_all_routes() {
        let cases: &[(&str, &str, &str)] = &[
            ("GET", "/ping", "ping"),
            ("GET", "/status", "status"),
            ("GET", "/guard", "guard_get"),
            ("POST", "/guard", "guard_post"),
            ("GET", "/spaces", "spaces"),
            ("POST", "/open", "open"),
            ("POST", "/stage", "stage"),
            ("POST", "/delete", "delete"),
            ("POST", "/prompt", "prompt"),
            ("GET", "/prompt-status", "prompt_status"),
            ("POST", "/tts", "tts"),
            ("GET", "/tts-status", "tts_status"),
            ("POST", "/tts-record", "tts_record"),
            ("GET", "/tts-record-status", "tts_record_status"),
            ("POST", "/studio", "studio"),
            ("GET", "/studio-status", "studio_status"),
            ("GET", "/page", "page"),
            ("POST", "/navigate", "navigate"),
            ("POST", "/freeze", "freeze"),
            ("GET", "/files", "files"),
            ("GET", "/download", "download"),
            ("GET", "/thumb", "thumb"),
        ];
        assert_eq!(cases.len(), 22);
        for (method, path, want) in cases {
            assert_eq!(route_id(method, path), *want, "{} {}", method, path);
        }
    }

    #[test]
    fn route_unknown_cases() {
        // Method salah -> unknown (Kotlin: else -> 404).
        assert_eq!(route_id("POST", "/ping"), "unknown");
        assert_eq!(route_id("GET", "/open"), "unknown");
        // Path tidak dikenal.
        assert_eq!(route_id("GET", "/upload"), "unknown");
        assert_eq!(route_id("GET", "/"), "unknown");
        assert_eq!(route_id("", ""), "unknown");
        // Case-sensitive seperti Kotlin (==).
        assert_eq!(route_id("get", "/ping"), "unknown");
        assert_eq!(route_id("GET", "/PING"), "unknown");
        // Query tidak termasuk path (Kotlin memisah '?' dulu).
        assert_eq!(route_id("GET", "/page?slot=1"), "unknown");
    }

    #[test]
    fn download_head_exact() {
        assert_eq!(
            download_head("video/mp4", "attachment; filename=\"a.mp4\"; filename*=UTF-8''a.mp4", 1234),
            "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Disposition: attachment; filename=\"a.mp4\"; filename*=UTF-8''a.mp4\r\nContent-Length: 1234\r\nConnection: close\r\n\r\n"
        );
        assert_eq!(
            download_disposition("a b.mp4", "a%20b.mp4"),
            "attachment; filename=\"a b.mp4\"; filename*=UTF-8''a%20b.mp4"
        );
    }

    #[test]
    fn download_filename_ascii_rules() {
        assert_eq!(download_filename_ascii("video 2026.mp4"), "video 2026.mp4");
        // Tanda kutip -> _, spasi (32) dipertahankan.
        assert_eq!(download_filename_ascii("a\"b c.mp4"), "a_b c.mp4");
        // Non-ASCII -> _ per karakter.
        assert_eq!(download_filename_ascii("café-ño.mp4"), "caf_-_o.mp4");
        // Karakter kontrol -> _.
        assert_eq!(download_filename_ascii("a\tb\nc"), "a_b_c");
        assert_eq!(download_filename_ascii(""), "");
    }

    #[test]
    fn download_filename_encoded_rules() {
        assert_eq!(download_filename_encoded("video 2026.mp4"), "video%202026.mp4");
        // Alfanumerik + . - * _ dipertahankan.
        assert_eq!(download_filename_encoded("a-b_c*d.mp4"), "a-b_c*d.mp4");
        // UTF-8 per byte, hex huruf besar.
        assert_eq!(download_filename_encoded("café.mp4"), "caf%C3%A9.mp4");
        // '+' di-encode (bukan spasi).
        assert_eq!(download_filename_encoded("a+b.mp4"), "a%2Bb.mp4");
        // '"' dan '?' di-encode.
        assert_eq!(download_filename_encoded("a\"b?.mp4"), "a%22b%3F.mp4");
        assert_eq!(download_filename_encoded(""), "");
    }

    #[test]
    fn route_method_mismatch_all() {
        // Setiap rute dengan method lawannya -> unknown (Kotlin else 404).
        let wrong: &[(&str, &str)] = &[
            ("POST", "/status"),
            ("GET", "/prompt"),
            ("POST", "/page"),
            ("GET", "/navigate"),
            ("POST", "/files"),
            ("POST", "/download"),
            ("POST", "/thumb"),
            ("GET", "/stage"),
            ("GET", "/delete"),
            ("POST", "/prompt-status"),
            ("GET", "/tts"),
            ("POST", "/tts-status"),
            ("GET", "/tts-record"),
            ("POST", "/tts-record-status"),
            ("GET", "/studio"),
            ("POST", "/studio-status"),
            ("GET", "/freeze"),
            ("POST", "/spaces"),
            ("PUT", "/ping"),
            ("DELETE", "/ping"),
            ("HEAD", "/ping"),
        ];
        for (method, path) in wrong {
            assert_eq!(route_id(method, path), "unknown", "{} {}", method, path);
        }
    }

    #[test]
    fn route_path_edges() {
        // Garis miring akhir / ganda / spasi -> unknown (cocok persis).
        assert_eq!(route_id("GET", "/ping/"), "unknown");
        assert_eq!(route_id("GET", "//ping"), "unknown");
        assert_eq!(route_id("GET", "/ping "), "unknown");
        assert_eq!(route_id("GET", "/prompt-status/"), "unknown");
        assert_eq!(route_id("GET", "/thumb/"), "unknown");
        // POST /upload TIDAK di tabel (streaming handleUpload).
        assert_eq!(route_id("POST", "/upload"), "unknown");
        // Awalan path bukan rute (bukan prefix match).
        assert_eq!(route_id("GET", "/pingpong"), "unknown");
        assert_eq!(route_id("GET", "/statu"), "unknown");
    }

    #[test]
    fn download_filename_ascii_edges() {
        // '~' (126) dipertahankan; DEL (127) -> _; backslash dipertahankan.
        assert_eq!(download_filename_ascii("a~b\\c"), "a~b\\c");
        assert_eq!(download_filename_ascii("a\u{007f}b"), "a_b");
        // Emoji = 1 char -> 1 underscore.
        assert_eq!(download_filename_ascii("a\u{1F600}b"), "a_b");
        // Hanya kutip -> semua _.
        assert_eq!(download_filename_ascii("\"\"\""), "___");
        // Batas bawah: spasi (32) dipertahankan, 31 -> _.
        assert_eq!(download_filename_ascii("a b"), "a b");
        assert_eq!(download_filename_ascii("a\u{001f}b"), "a_b");
    }

    #[test]
    fn download_filename_encoded_edges() {
        // '~' TIDAK di daftar unreserved -> %7E (beda dari ASCII).
        assert_eq!(download_filename_encoded("a~b"), "a%7Eb");
        // Pemisah path + query -> encode.
        assert_eq!(download_filename_encoded("a/b:c?d#e"), "a%2Fb%3Ac%3Fd%23e");
        // '%' sendiri -> %25 (tidak ganda-encode hasil lain).
        assert_eq!(download_filename_encoded("100%.mp4"), "100%25.mp4");
        // Emoji = 4 byte UTF-8.
        assert_eq!(download_filename_encoded("\u{1F600}.mp4"), "%F0%9F%98%80.mp4");
        // Tab/newline -> %09/%0A.
        assert_eq!(download_filename_encoded("a\tb\nc"), "a%09b%0Ac");
    }

    #[test]
    fn download_head_boundaries() {
        // Ukuran 0 dan maksimum i64 lolos apa adanya (tidak divalidasi).
        assert!(download_head("text/plain", "attachment; filename=\"x\"", 0).contains("Content-Length: 0"));
        assert!(download_head("text/plain", "attachment; filename=\"x\"", i64::MAX)
            .contains("Content-Length: 9223372036854775807"));
        // Mime/disposisi kosong tetap dirangkai verbatim.
        assert!(download_head("", "", 5).starts_with("HTTP/1.1 200 OK\r\nContent-Type: \r\n"));
    }

    #[test]
    fn download_disposition_roundtrip() {
        // Nama non-ASCII: filename= versi _ + filename*= versi encode.
        let ascii = download_filename_ascii("café vo.mp4");
        let encoded = download_filename_encoded("café vo.mp4");
        assert_eq!(ascii, "caf_ vo.mp4");
        assert_eq!(encoded, "caf%C3%A9%20vo.mp4");
        assert_eq!(
            download_disposition(&ascii, &encoded),
            "attachment; filename=\"caf_ vo.mp4\"; filename*=UTF-8''caf%C3%A9%20vo.mp4"
        );
    }

    #[test]
    fn shed_fallback_json_varian() {
        assert_eq!(
            shed_fallback_json("foreground", 3),
            r#"{"action":"shed","slot":3,"sent":false,"landed":false,"reason":"foreground-refused"}"#
        );
        assert_eq!(
            shed_fallback_json("dead", 1),
            r#"{"action":"shed","slot":1,"sent":false,"landed":false,"reason":"dead-activity"}"#
        );
        assert_eq!(
            shed_fallback_json("already-shed", 2),
            r#"{"action":"shed","slot":2,"sent":false,"landed":true,"reason":"confirmed"}"#
        );
        assert_eq!(
            shed_fallback_json("lain", 4),
            r#"{"action":"shed","slot":4,"sent":true,"landed":"unknown","reason":"sent-awaiting-confirmation"}"#
        );
    }

    #[test]
    fn queued_fallback_json_varian() {
        // Terlihat + extra + note.
        assert_eq!(
            queued_fallback_json("tugas-x", 2, true, false, false, "catatan", r#""files":["a"]"#, false),
            r#"{"queued":"tugas-x","slot":2,"files":["a"],"visible":true,"status":"queued","note":"catatan"}"#
        );
        // Kunci recording, overlay menyala tapi tidak terlihat:
        // Kotlin menulis visible TRUE hardcode di cabang ini.
        assert_eq!(
            queued_fallback_json("tugas-y", 5, false, true, true, "", "", false),
            r#"{"recording":true,"slot":5,"visible":true,"via":"overlay","status":"queued"}"#
        );
        // Tersembunyi: needs_tap + note tetap.
        let j = queued_fallback_json("tugas-z", 1, false, false, false, "", "", false);
        assert!(j.starts_with(r#"{"queued":"tugas-z","slot":1,"visible":false,"needs_tap":true,"status":"queued","note":"Tugas sedang berjalan di background"#));
        // Background (v0.1.88): visible:false + note background, tanpa needs_tap.
        assert_eq!(
            queued_fallback_json("tugas-b", 2, false, false, false, "", r#""files":["a"]"#, true),
            r#"{"queued":"tugas-b","slot":2,"files":["a"],"visible":false,"status":"queued","note":"Tugas berjalan di background — layar tidak diambil"}"#
        );
    }

    #[test]
    fn launch_fallback_json_varian() {
        assert_eq!(
            launch_fallback_json("S1", 1, true, false, "opened", "https://x", "", false),
            r#"{"opened":"S1","slot":1,"url":"https://x","visible":true}"#
        );
        assert_eq!(
            launch_fallback_json("S2", 2, false, true, "navigated", "", "", false),
            r#"{"navigated":"S2","slot":2,"visible":true,"via":"overlay"}"#
        );
        let j = launch_fallback_json("S3", 3, false, false, "opened", "", "ketuk notifikasi", false);
        assert_eq!(
            j,
            r#"{"opened":"S3","slot":3,"visible":false,"needs_tap":true,"note":"ketuk notifikasi"}"#
        );
        // Background (v0.1.88): note beda untuk opened vs navigated.
        assert_eq!(
            launch_fallback_json("S4", 4, false, false, "opened", "", "", true),
            r#"{"opened":"S4","slot":4,"visible":false,"note":"Space sudah hangat — tetap di background, layar tidak diambil"}"#
        );
        assert_eq!(
            launch_fallback_json("S5", 5, false, false, "navigated", "https://x", "", true),
            r#"{"navigated":"S5","slot":5,"url":"https://x","visible":false,"note":"Tugas berjalan di background — layar tidak diambil"}"#
        );
    }

    #[test]
    fn page_age_fields_batas() {
        assert_eq!(page_age_fields(1_000, 130_000), "129|1");
        assert_eq!(page_age_fields(1_000, 50_000), "49|0");
        assert_eq!(page_age_fields(5_000, 1_000), "0|0");
    }
}
