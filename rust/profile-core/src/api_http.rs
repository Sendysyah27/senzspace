//! Logika transport HTTP ApiServer — cermin persis `ApiServer.kt`.
//!
//! Yang di-port ke sini: tabel rute, batas body, parse query, cek token
//! (skema TIDAK berubah — perbandingan byte konstan seperti Kotlin),
//! rate limit auth, envelope error, dan konstruksi head respons.
//! Listener socket + baca/tulis byte + deadline tetap di Kotlin
//! (ApiServer.kt) — keputusan desain fase 2: listener tipis Kotlin,
//! Rust hanya logika murni.
//!
//! Semantik Kotlin yang direplikasi (diverifikasi dari sumber, bukan
//! dari ingatan):
//! - Auth Bearer dicek di `handle()` untuk SEMUA rute, TERMASUK /ping
//!   (tidak ada pengecualian path) — sebelum body dibaca.
//! - Method salah -> BUKAN 405: `route()` tidak punya cabang itu,
//!   jadi jatuh ke `else` -> 404 "rute tidak dikenal". TIDAK ADA 405
//!   di server ini.
//! - Peta reason `send()`: 200/400/401/404/413/429/500/503 bernama,
//!   kode lain -> "OK" (jadi 202 berbunyi "OK", bukan "Accepted").
//! - SEMUA error = application/json (`errJson` / `sendJson`).
//! - `readLine`: buang SEMUA byte '\r', batas baris 8192 byte,
//!   batas header 100 baris -> 400 "too many headers".
//! - Request line: `split(" ")` (kosong dipertahankan), < 2 bagian
//!   -> 400 "bad request"; method = `uppercase()`.
//! - Chunked -> 400 "transfer-encoding chunked tidak didukung"
//!   (sesudah auth, sebelum body).
//! - `parseQuery`: pasangan kosong DILEWATI; '%' rusak -> throw ->
//!   `handle()` catch -> 500 "internal error" (BUKAN "").
//! - content-length: `toIntOrNull() ?: 0`; negatif -> 400
//!   "bad content-length"; > batas rute -> 413 "body terlalu besar".
//! - Batas body: POST /upload 100 MB, POST lain 1 MB, selain itu 0
//!   (GET ber-Content-Length > 0 -> 413).
//! - Rate limit auth: 10 gagal dalam 60 dtk -> 429 untuk 60 dtk;
//!   auth BENAR tidak pernah kena limit DAN tidak mereset hitungan
//!   gagal (Kotlin tidak membersihkan `failedAuthTimes` saat sukses).
//! - `errJson` selalu `{"error":"..."}` tanpa ganti baris.
//! - `checkAuth` memakai `MessageDigest.isEqual` (waktu konstan,
//!   tanpa short-circuit) — di sini perbandingan byte konstan sama.

use crate::jsonx::url_decode;

/// Batas body (byte) per rute POST.
pub const MAX_UPLOAD_BYTES: i64 = 100 * 1024 * 1024;
pub const MAX_JSON_BODY_BYTES: i64 = 1024 * 1024;
pub const MAX_IN_FLIGHT: i64 = 12;
pub const MAX_HEADERS: i64 = 100;
pub const MAX_HEADER_LINE: usize = 8192;
pub const AUTH_FAIL_LIMIT: i64 = 10;
pub const AUTH_WINDOW_MS: i64 = 60_000;
pub const AUTH_BLOCK_MS: i64 = 60_000;
pub const HEADER_DEADLINE_MS: i64 = 30_000;
pub const BODY_DEADLINE_UPLOAD_MS: i64 = 600_000;
pub const BODY_DEADLINE_OTHER_MS: i64 = 60_000;
pub const READ_IDLE_MS: i64 = 10_000;

/// Method HTTP yang dikenali ApiServer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Other,
}

impl Method {
    pub fn parse(s: &str) -> Method {
        match s {
            "GET" => Method::Get,
            "POST" => Method::Post,
            _ => Method::Other,
        }
    }
}

/// Satu rute yang dikenali (method + path tanpa query).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Ping,
    Status,
    GuardGet,
    GuardPost,
    Spaces,
    Page,
    PromptStatus,
    TtsStatus,
    TtsRecordStatus,
    StudioStatus,
    Files,
    Download,
    Thumb,
    Open,
    Upload,
    Stage,
    Delete,
    Prompt,
    Tts,
    TtsRecord,
    Studio,
    Navigate,
    Freeze,
}

impl Route {
    /// Method yang diizinkan untuk rute ini.
    pub fn method(self) -> Method {
        match self {
            Route::Ping
            | Route::Status
            | Route::GuardGet
            | Route::Spaces
            | Route::Page
            | Route::PromptStatus
            | Route::TtsStatus
            | Route::TtsRecordStatus
            | Route::StudioStatus
            | Route::Files
            | Route::Download
            | Route::Thumb => Method::Get,
            _ => Method::Post,
        }
    }

    pub fn path(self) -> &'static str {
        match self {
            Route::Ping => "/ping",
            Route::Status => "/status",
            Route::GuardGet | Route::GuardPost => "/guard",
            Route::Spaces => "/spaces",
            Route::Page => "/page",
            Route::PromptStatus => "/prompt-status",
            Route::TtsStatus => "/tts-status",
            Route::TtsRecordStatus => "/tts-record-status",
            Route::StudioStatus => "/studio-status",
            Route::Files => "/files",
            Route::Download => "/download",
            Route::Thumb => "/thumb",
            Route::Open => "/open",
            Route::Upload => "/upload",
            Route::Stage => "/stage",
            Route::Delete => "/delete",
            Route::Prompt => "/prompt",
            Route::Tts => "/tts",
            Route::TtsRecord => "/tts-record",
            Route::Studio => "/studio",
            Route::Navigate => "/navigate",
            Route::Freeze => "/freeze",
        }
    }
}

/// Klasifikasi hasil routing (cermin cabang `when` di `serve`/`route`).
/// Method salah -> `NotFound`: tidak ada cabang 405 di Kotlin, method
/// yang tidak cocok jatuh ke `else` -> 404 "rute tidak dikenal".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteMatch {
    /// Rute dikenal + method cocok.
    Found(Route),
    /// Path tidak dikenal ATAU method tidak cocok -> 404.
    NotFound,
}

/// Routing persis `route()`: path dipotong di '?' (rawUrl.substringBefore("?")),
/// lalu dicocokkan method + path.
pub fn route_kind(method: Method, raw_url: &str) -> RouteMatch {
    let path = raw_url.split('?').next().unwrap_or(raw_url);
    let route = match path {
        "/ping" => Some(Route::Ping),
        "/status" => Some(Route::Status),
        "/guard" => Some(if method == Method::Get {
            Route::GuardGet
        } else {
            Route::GuardPost
        }),
        "/spaces" => Some(Route::Spaces),
        "/page" => Some(Route::Page),
        "/prompt-status" => Some(Route::PromptStatus),
        "/tts-status" => Some(Route::TtsStatus),
        "/tts-record-status" => Some(Route::TtsRecordStatus),
        "/studio-status" => Some(Route::StudioStatus),
        "/files" => Some(Route::Files),
        "/download" => Some(Route::Download),
        "/thumb" => Some(Route::Thumb),
        "/open" => Some(Route::Open),
        "/upload" => Some(Route::Upload),
        "/stage" => Some(Route::Stage),
        "/delete" => Some(Route::Delete),
        "/prompt" => Some(Route::Prompt),
        "/tts" => Some(Route::Tts),
        "/tts-record" => Some(Route::TtsRecord),
        "/studio" => Some(Route::Studio),
        "/navigate" => Some(Route::Navigate),
        "/freeze" => Some(Route::Freeze),
        _ => None,
    };
    match route {
        Some(r) if r.method() == method => RouteMatch::Found(r),
        _ => RouteMatch::NotFound,
    }
}

/// Batas body (byte) untuk rute ini — cermin `bodyCapFor`:
/// POST /upload = 100 MB, POST lain = 1 MB, selain itu = 0
/// (GET ber-Content-Length > 0 -> 413 "body terlalu besar").
pub fn body_cap(route: Route) -> i64 {
    match route {
        Route::Upload => MAX_UPLOAD_BYTES,
        r if r.method() == Method::Post => MAX_JSON_BODY_BYTES,
        _ => 0,
    }
}

/// Batas body dari method + path mentah (untuk pemakaian sebelum
/// routing lengkap — cermin `bodyCapFor(method, path)`).
pub fn body_cap_for(method: Method, path: &str) -> i64 {
    if method == Method::Post && path == "/upload" {
        MAX_UPLOAD_BYTES
    } else if method == Method::Post {
        MAX_JSON_BODY_BYTES
    } else {
        0
    }
}

/// Deadline body (ms) — /upload 600 dtk, POST lain 60 dtk.
pub fn body_deadline_ms(route: Route) -> i64 {
    if route == Route::Upload {
        BODY_DEADLINE_UPLOAD_MS
    } else {
        BODY_DEADLINE_OTHER_MS
    }
}

/// Apakah rute ini butuh auth Bearer — SELALU true: `handle()` mengecek
/// token untuk SEMUA rute termasuk /ping, tanpa pengecualian path.
pub fn needs_auth(_route: Route) -> bool {
    true
}

/// Perbandingan byte waktu-konstan (cermin `MessageDigest.isEqual`).
/// Panjang beda -> false (tetap tanpa short-circuit pada isi).
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Cek token Bearer persis `ApiToken.check`: header harus "Bearer " +
/// token; token kosong / tidak ada -> false.
pub fn check_auth(auth_header: Option<&str>, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let header = match auth_header {
        Some(h) => h,
        None => return false,
    };
    let presented = match header.strip_prefix("Bearer ") {
        Some(p) => p,
        None => return false,
    };
    constant_time_eq(presented.as_bytes(), token.as_bytes())
}

/// Keadaan rate limit auth (cermin `authFailures` + `authBlockedUntil`).
/// Diserialisasi ke JSON di batas JNI (`{"failures":[...],"blocked_until_ms":N}`).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct AuthRateState {
    pub failures: Vec<i64>,
    pub blocked_until_ms: i64,
}

impl AuthRateState {
    /// Hasil cek sebelum memproses auth (cermin `isAuthRateLimited` +
    /// `recordFailedAuth` di `handle()`):
    /// - `Blocked` bila `now < blockedUntil` -> 429 (tanpa mencatat).
    /// - `Allowed` bila token benar — TANPA mengubah keadaan: Kotlin
    ///   tidak membersihkan `failedAuthTimes` saat sukses.
    /// - `Failed(n)` bila token salah (n = jumlah gagal dalam jendela).
    /// - `JustBlocked` bila gagal ke-10 dalam 60 dtk -> blokir 60 dtk.
    pub fn record(&mut self, now_ms: i64, ok: bool) -> AuthOutcome {
        if now_ms < self.blocked_until_ms {
            return AuthOutcome::Blocked;
        }
        if ok {
            return AuthOutcome::Allowed;
        }
        // Kotlin: buang yang pertama() < now - 60_000 (usia > 60 dtk).
        self.failures.retain(|&t| now_ms - t <= AUTH_WINDOW_MS);
        self.failures.push(now_ms);
        if self.failures.len() as i64 >= AUTH_FAIL_LIMIT && now_ms >= self.blocked_until_ms {
            self.blocked_until_ms = now_ms + AUTH_BLOCK_MS;
            self.failures.clear();
            AuthOutcome::JustBlocked
        } else {
            AuthOutcome::Failed(self.failures.len() as i64)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthOutcome {
    Allowed,
    Blocked,
    JustBlocked,
    Failed(i64),
}

/// Parse query string seperti `parseQuery`: "k=v&k2" -> map;
/// nilai di-decode URL; kunci tanpa '=' -> "". Pasangan KOSONG
/// dilewati (`if (pair.isEmpty()) continue`). '%' rusak ->
/// Err: Kotlin `URLDecoder.decode` melempar, `handle()`
/// menangkapnya -> 500 "internal error".
pub fn parse_query(query: &str) -> Result<Vec<(String, String)>, crate::jsonx::UrlDecodeError> {
    let mut out = Vec::new();
    if query.is_empty() {
        return Ok(out);
    }
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.find('=') {
            Some(i) => (&pair[..i], &pair[i + 1..]),
            None => (pair, ""),
        };
        let key = url_decode(k)?;
        let value = url_decode(v)?;
        out.push((key, value));
    }
    Ok(out)
}

/// Ambil nilai pertama untuk kunci (cermin `params[key]`).
pub fn query_get<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// `params[key]?.toIntOrNull() ?: default` — parse i32 ketat Kotlin
/// (spasi / desimal / overflow -> default).
pub fn query_int(params: &[(String, String)], key: &str, default: i32) -> i32 {
    match query_get(params, key) {
        Some(v) => v.parse::<i32>().unwrap_or(default),
        None => default,
    }
}

/// `JSONObject` error persis `errJson`: `{"error":"..."}` tanpa
/// ganti baris. Pesan di-escape JSON (Kotlin memakai org.json).
pub fn err_json(message: &str) -> String {
    let escaped = escape_json_string(message);
    format!("{{\"error\":\"{}\"}}", escaped)
}

/// Escape string untuk JSON (cermin org.json JSONObject.quote).
pub fn escape_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Head respons HTTP persis `send()`: status line + Content-Type +
/// Content-Length + Connection: close. Body ditulis terpisah oleh
/// Kotlin. Peta reason = peta `send()` persis (kode lain -> "OK").
pub fn response_head(status: i32, content_type: &str, body_len: usize) -> String {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "OK",
    };
    format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status, reason, content_type, body_len
    )
}

/// Parse request line seperti `handle()`: `split(" ")` (kosong
/// dipertahankan), < 2 bagian -> None (400 "bad request"); method =
/// `uppercase()`; target = bagian ke-2.
pub fn parse_request_line(line: &str) -> Option<(String, String)> {
    let mut parts = line.split(' ');
    let method = parts.next()?;
    let target = parts.next()?;
    Some((method.to_ascii_uppercase(), target.to_string()))
}

/// Parse satu baris header seperti `handle()`: butuh ':' bukan di
/// posisi 0; kunci = trim + lowercase; nilai = trim; duplikat ditimpa
/// (map Kotlin — yang terakhir menang). None = baris diabaikan.
pub fn parse_header_line(line: &str) -> Option<(String, String)> {
    let idx = line.find(':')?;
    if idx == 0 {
        return None;
    }
    let key = line[..idx].trim().to_ascii_lowercase();
    let value = line[idx + 1..].trim().to_string();
    Some((key, value))
}

/// `headers["transfer-encoding"]` mengandung "chunked" (tanpa peduli
/// huruf) -> 400 "transfer-encoding chunked tidak didukung".
pub fn is_chunked(headers: &[(String, String)]) -> bool {
    headers
        .iter()
        .find(|(k, _)| k == "transfer-encoding")
        .map(|(_, v)| v.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false)
}

/// `headers["content-length"]?.toIntOrNull() ?: 0` — tidak ada /
/// tidak bisa di-parse -> 0; negatif diteruskan (pemanggil 400).
pub fn content_length(headers: &[(String, String)]) -> i32 {
    headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse::<i32>().ok())
        .unwrap_or(0)
}

/// Nama file aman untuk header Content-Disposition (cermin /download):
/// sanitize, lalu `filename=` memakai versi ASCII (karakter di luar
/// 32..126 atau '"' -> '_') + `filename*=` RFC 5987 (UTF-8,
/// persen-encode, '+' -> "%20").
pub fn download_disposition(file_name: &str) -> String {
    let safe = crate::file_store::sanitize_file_name(file_name);
    let ascii_name: String = safe
        .chars()
        .map(|c| {
            if (' '..='~').contains(&c) && c != '"' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded = crate::jsonx::url_encode_form(&safe).replace('+', "%20");
    format!(
        "attachment; filename=\"{}\"; filename*=UTF-8''{}",
        ascii_name, encoded
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_semua_endpoint() {
        // GET
        assert_eq!(
            route_kind(Method::Get, "/ping"),
            RouteMatch::Found(Route::Ping)
        );
        assert_eq!(
            route_kind(Method::Get, "/status"),
            RouteMatch::Found(Route::Status)
        );
        assert_eq!(
            route_kind(Method::Get, "/guard"),
            RouteMatch::Found(Route::GuardGet)
        );
        assert_eq!(
            route_kind(Method::Get, "/spaces"),
            RouteMatch::Found(Route::Spaces)
        );
        assert_eq!(
            route_kind(Method::Get, "/page?slot=3"),
            RouteMatch::Found(Route::Page)
        );
        assert_eq!(
            route_kind(Method::Get, "/prompt-status"),
            RouteMatch::Found(Route::PromptStatus)
        );
        assert_eq!(
            route_kind(Method::Get, "/tts-status"),
            RouteMatch::Found(Route::TtsStatus)
        );
        assert_eq!(
            route_kind(Method::Get, "/tts-record-status"),
            RouteMatch::Found(Route::TtsRecordStatus)
        );
        assert_eq!(
            route_kind(Method::Get, "/studio-status"),
            RouteMatch::Found(Route::StudioStatus)
        );
        assert_eq!(
            route_kind(Method::Get, "/files?space=_inbox"),
            RouteMatch::Found(Route::Files)
        );
        assert_eq!(
            route_kind(Method::Get, "/download"),
            RouteMatch::Found(Route::Download)
        );
        assert_eq!(
            route_kind(Method::Get, "/thumb"),
            RouteMatch::Found(Route::Thumb)
        );
        // POST
        assert_eq!(
            route_kind(Method::Post, "/guard"),
            RouteMatch::Found(Route::GuardPost)
        );
        assert_eq!(
            route_kind(Method::Post, "/open"),
            RouteMatch::Found(Route::Open)
        );
        assert_eq!(
            route_kind(Method::Post, "/upload?space=_inbox"),
            RouteMatch::Found(Route::Upload)
        );
        assert_eq!(
            route_kind(Method::Post, "/stage"),
            RouteMatch::Found(Route::Stage)
        );
        assert_eq!(
            route_kind(Method::Post, "/delete"),
            RouteMatch::Found(Route::Delete)
        );
        assert_eq!(
            route_kind(Method::Post, "/prompt"),
            RouteMatch::Found(Route::Prompt)
        );
        assert_eq!(
            route_kind(Method::Post, "/tts"),
            RouteMatch::Found(Route::Tts)
        );
        assert_eq!(
            route_kind(Method::Post, "/tts-record"),
            RouteMatch::Found(Route::TtsRecord)
        );
        assert_eq!(
            route_kind(Method::Post, "/studio"),
            RouteMatch::Found(Route::Studio)
        );
        assert_eq!(
            route_kind(Method::Post, "/navigate"),
            RouteMatch::Found(Route::Navigate)
        );
        assert_eq!(
            route_kind(Method::Post, "/freeze"),
            RouteMatch::Found(Route::Freeze)
        );
        // 404: path tidak dikenal ATAU method tidak cocok (TIDAK ADA 405).
        assert_eq!(route_kind(Method::Get, "/tidak-ada"), RouteMatch::NotFound);
        assert_eq!(route_kind(Method::Get, "/"), RouteMatch::NotFound);
        assert_eq!(route_kind(Method::Get, "/open"), RouteMatch::NotFound);
        assert_eq!(route_kind(Method::Post, "/ping"), RouteMatch::NotFound);
        assert_eq!(route_kind(Method::Post, "/spaces"), RouteMatch::NotFound);
        assert_eq!(route_kind(Method::Get, "/upload"), RouteMatch::NotFound);
        assert_eq!(route_kind(Method::Other, "/ping"), RouteMatch::NotFound);
        // Query tidak mengubah path; path case-sensitive.
        assert_eq!(route_kind(Method::Get, "/PING"), RouteMatch::NotFound);
        assert_eq!(
            route_kind(Method::Get, "/ping?x=1&y=2"),
            RouteMatch::Found(Route::Ping)
        );
    }

    #[test]
    fn body_cap_dan_deadline() {
        assert_eq!(body_cap(Route::Upload), 100 * 1024 * 1024);
        assert_eq!(body_cap(Route::Prompt), 1024 * 1024);
        assert_eq!(body_cap(Route::Open), 1024 * 1024);
        assert_eq!(body_cap(Route::Ping), 0);
        assert_eq!(body_cap(Route::Spaces), 0);
        assert_eq!(body_cap_for(Method::Post, "/upload"), 100 * 1024 * 1024);
        assert_eq!(body_cap_for(Method::Post, "/prompt"), 1024 * 1024);
        assert_eq!(body_cap_for(Method::Get, "/spaces"), 0);
        assert_eq!(body_cap_for(Method::Other, "/x"), 0);
        assert_eq!(body_deadline_ms(Route::Upload), 600_000);
        assert_eq!(body_deadline_ms(Route::Prompt), 60_000);
        // Auth berlaku untuk SEMUA rute termasuk /ping.
        assert!(needs_auth(Route::Spaces));
        assert!(needs_auth(Route::Ping));
    }

    #[test]
    fn check_auth_semantik_kotlin() {
        let token = "abc-123";
        assert!(check_auth(Some("Bearer abc-123"), token));
        assert!(!check_auth(Some("Bearer abc-124"), token));
        assert!(!check_auth(Some("Bearer abc-12"), token));
        assert!(!check_auth(Some("Bearer abc-1234"), token));
        assert!(!check_auth(Some("abc-123"), token));
        assert!(!check_auth(Some("bearer abc-123"), token));
        assert!(!check_auth(Some("Bearer "), token));
        assert!(!check_auth(None, token));
        assert!(!check_auth(Some("Bearer abc-123"), ""));
        // Waktu-konstan: panjang beda -> false tanpa banding isi.
        assert!(!constant_time_eq(b"ab", b"abc"));
        assert!(constant_time_eq(b"", b""));
        assert!(!constant_time_eq(b"a", b"b"));
    }

    #[test]
    fn rate_limit_auth_10_gagal_lalu_429() {
        let mut st = AuthRateState::default();
        // 9 gagal -> Failed, ke-10 -> JustBlocked.
        for i in 0..9 {
            assert_eq!(st.record(1000 + i * 100, false), AuthOutcome::Failed(i + 1));
        }
        assert_eq!(st.record(2000, false), AuthOutcome::JustBlocked);
        // Masih dalam blok 60 dtk -> Blocked (walau token benar).
        assert_eq!(st.record(3000, true), AuthOutcome::Blocked);
        assert_eq!(st.record(61_999, true), AuthOutcome::Blocked);
        // Sesudah 60 dtk -> token benar lolos.
        assert_eq!(st.record(62_000, true), AuthOutcome::Allowed);
        // Gagal lama (>60 dtk) tidak dihitung.
        assert_eq!(st.record(200_000, false), AuthOutcome::Failed(1));
        // Sukses TIDAK mereset hitungan gagal (Kotlin tidak
        // membersihkan failedAuthTimes saat sukses).
        st.record(201_000, false);
        assert_eq!(st.record(202_000, true), AuthOutcome::Allowed);
        assert_eq!(st.record(203_000, false), AuthOutcome::Failed(3));
    }

    #[test]
    fn parse_query_semantik_kotlin() {
        let p = parse_query("slot=3&space=_inbox&x").unwrap();
        assert_eq!(query_get(&p, "slot"), Some("3"));
        assert_eq!(query_get(&p, "space"), Some("_inbox"));
        assert_eq!(query_get(&p, "x"), Some(""));
        assert_eq!(query_get(&p, "hilang"), None);
        assert_eq!(query_int(&p, "slot", -1), 3);
        assert_eq!(query_int(&p, "space", -1), -1);
        assert_eq!(query_int(&p, "hilang", -1), -1);
        let p2 = parse_query("a=hello+world&b=%C3%A9").unwrap();
        assert_eq!(query_get(&p2, "a"), Some("hello world"));
        assert_eq!(query_get(&p2, "b"), Some("é"));
        // Pasangan kosong dilewati.
        let p3 = parse_query("a=1&&b=2&").unwrap();
        assert_eq!(p3.len(), 2);
        // '%' rusak -> Err (Kotlin: throw -> handle catch -> 500).
        assert!(parse_query("a=%zz").is_err());
        assert!(parse_query("a=%").is_err());
        assert!(parse_query("").unwrap().is_empty());
    }

    #[test]
    fn request_line_dan_header() {
        assert_eq!(
            parse_request_line("GET /ping HTTP/1.1"),
            Some(("GET".to_string(), "/ping".to_string()))
        );
        assert_eq!(
            parse_request_line("get /spaces"),
            Some(("GET".to_string(), "/spaces".to_string()))
        );
        assert_eq!(parse_request_line("GET"), None);
        assert_eq!(parse_request_line(""), None);
        // " " -> ("","") -> path "" -> 404 (bukan 400).
        assert_eq!(
            parse_request_line(" "),
            Some(("".to_string(), "".to_string()))
        );
        // Spasi ganda: bagian ke-2 kosong (Kotlin split(" ") sama).
        assert_eq!(
            parse_request_line("GET  /ping"),
            Some(("GET".to_string(), "".to_string()))
        );
        assert_eq!(
            parse_header_line("Authorization: Bearer abc"),
            Some(("authorization".to_string(), "Bearer abc".to_string()))
        );
        assert_eq!(
            parse_header_line("Content-Length:  42 "),
            Some(("content-length".to_string(), "42".to_string()))
        );
        assert_eq!(parse_header_line(": tanpa-kunci"), None);
        assert_eq!(parse_header_line("tanpa-titik-dua"), None);
        let h = vec![
            ("transfer-encoding".to_string(), "Chunked".to_string()),
            ("content-length".to_string(), "42".to_string()),
        ];
        assert!(is_chunked(&h));
        assert_eq!(content_length(&h), 42);
        let h2 = vec![("content-length".to_string(), "xx".to_string())];
        assert_eq!(content_length(&h2), 0);
        let h3 = vec![("content-length".to_string(), "-5".to_string())];
        assert_eq!(content_length(&h3), -5);
    }

    #[test]
    fn err_json_dan_head() {
        assert_eq!(
            err_json("rute tidak dikenal"),
            "{\"error\":\"rute tidak dikenal\"}"
        );
        assert_eq!(err_json("a\"b\nc"), "{\"error\":\"a\\\"b\\nc\"}");
        let h = response_head(200, "application/json", 12);
        assert!(h.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(h.contains("Content-Type: application/json\r\n"));
        assert!(h.contains("Content-Length: 12\r\n"));
        assert!(h.contains("Connection: close\r\n\r\n"));
        assert!(response_head(404, "application/json", 0).starts_with("HTTP/1.1 404 Not Found\r\n"));
        assert!(response_head(429, "application/json", 0)
            .starts_with("HTTP/1.1 429 Too Many Requests\r\n"));
        // 202 berbunyi "OK" (peta reason send() Kotlin — else -> "OK").
        assert!(response_head(202, "application/json", 0).starts_with("HTTP/1.1 202 OK\r\n"));
    }

    #[test]
    fn download_disposition_bentuk() {
        let d = super::download_disposition("VO Nyamuk.webm");
        assert!(d.starts_with(
            "attachment; filename=\"VO Nyamuk.webm\"; filename*=UTF-8''VO%20Nyamuk.webm"
        ));
        let d2 = super::download_disposition("a/b.txt");
        assert!(d2.contains("filename=\"a_b.txt\""));
        // Non-ASCII: filename= diganti '_' per karakter, filename*=
        // persen-encode UTF-8.
        let d3 = super::download_disposition("café.mp3");
        assert!(d3.contains("filename=\"caf_.mp3\""));
        assert!(d3.contains("filename*=UTF-8''caf%C3%A9.mp3"));
    }
}
