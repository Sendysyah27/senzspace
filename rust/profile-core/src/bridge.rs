//! Jembatan + penjaga BrowserActivity / WatchdogGuardService — FASE 7.
//!
//! Cermin persis `BrowserActivity.kt` (gerbang origin jembatan JS,
//! watchdog TTS, penulis status, validasi consume Studio, parse status
//! live) dan `WatchdogGuardService.kt` (parse hasil JSON Rust, parse
//! status `_live`) serta `KeepAliveService.kt` (filter suffix hidup).
//! Efek samping Android (WebView, file, ActivityManager, Handler)
//! TETAP di Kotlin — Rust hanya memutuskan + membangun/mengurai data.
//!
//! Perbedaan byte yang diketahui (tidak terjangkau input nyata):
//! `studio_status_json` mengurutkan kunci `data` secara alfabetis
//! (serde_json default), sementara org.json mempertahankan urutan
//! sisip. Tidak ada konsumen yang membaca urutan kunci (semua parse
//! JSON lalu akses per kunci) — perilaku identik.

use crate::executor::tts_watchdog_budget_ms;
use crate::jsonx::is_blank_java;
use serde_json::Value;

/// Host trap blob (UX 31 / v0.1.31): hanya Claude + AI Studio.
pub const TRAP_HOSTS: [&str; 2] = ["claude.ai", "aistudio.google.com"];

/// Host login Google yang tidak di-trap (gerbang origin jembatan).
pub const NO_INJECT_HOSTS: [&str; 2] = ["accounts.google.com", "myaccount.google.com"];

/// Host di daftar trap (persis atau subdomain).
pub fn is_trap_host(host: &str) -> bool {
    if TRAP_HOSTS.contains(&host) {
        return true;
    }
    TRAP_HOSTS.iter().any(|t| host.ends_with(&format!(".{}", t)))
}

/// Host dari URL — cermin `android.net.Uri.parse(url).host` (best effort):
/// butuh skema (`://`); authority sampai `/` `?` `#`; userinfo + port
/// dibuang; tanpa skema / host kosong -> `None`. Huruf TIDAK diubah
/// (Kotlin membandingkan case-sensitive dengan daftar host).
pub fn url_host(url: &str) -> Option<String> {
    let after_scheme = url.split("://").nth(1)?;
    let authority = after_scheme
        .split(|c| c == '/' || c == '?' || c == '#')
        .next()?;
    let hostport = authority.rsplit('@').next()?;
    if hostport.is_empty() {
        return None;
    }
    if let Some(rest) = hostport.strip_prefix('[') {
        // IPv6: sampai ']'.
        let host = rest.split(']').next()?;
        if host.is_empty() {
            None
        } else {
            Some(host.to_string())
        }
    } else {
        let host = hostport.split(':').next()?;
        if host.is_empty() {
            None
        } else {
            Some(host.to_string())
        }
    }
}

fn host_allowed(host: &str, home_url: &str) -> bool {
    if is_trap_host(host) {
        return true;
    }
    if NO_INJECT_HOSTS.contains(&host) {
        return true;
    }
    if NO_INJECT_HOSTS
        .iter()
        .any(|h| host.ends_with(&format!(".{}", h)))
    {
        return true;
    }
    if let Some(home_host) = url_host(home_url) {
        if host == home_host || host.ends_with(&format!(".{}", home_host)) {
            return true;
        }
    }
    false
}

/// Gerbang origin jembatan JS (`isBridgeOriginAllowed`): URL halaman
/// sekarang di host home Space ini, host trap, atau host login Google
/// (+ subdomain). URL kosong / host tak terurai -> tolak.
pub fn bridge_origin_allowed(current_url: &str, home_url: &str) -> bool {
    match url_host(current_url) {
        Some(host) => host_allowed(&host, home_url),
        None => false,
    }
}

/// Gerbang host pop-up (`isPopupHostAllowed`): aturan sama, diperiksa
/// dari URL yang AKAN dimuat (bukan currentUrl frame utama).
pub fn popup_host_allowed(url: &str, home_url: &str) -> bool {
    bridge_origin_allowed(url, home_url)
}

/// Nonce jembatan valid? (`isBridgeNonceValid`, CODE-02):
/// banding constant-time ala `MessageDigest.isEqual` — kosong -> tolak,
/// panjang beda -> tolak, selain itu XOR semua byte.
pub fn bridge_nonce_valid(nonce: &str, expected: &str) -> bool {
    if nonce.is_empty() || expected.is_empty() {
        return false;
    }
    let a = nonce.as_bytes();
    let b = expected.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Watchdog TTS (`checkTtsWatchdog`): "ok" (belum habis), "fire" (baru
/// habis — tulis status timeout + dump inventaris), "fired" (sudah
/// pernah menembak). `pending` = ada naskah pending; `running` =
/// ttsRunning; `fired` = ttsWatchdogFired.
pub fn tts_watchdog_state(
    pending: bool,
    running: bool,
    fired: bool,
    fallback_deadline_ms: i64,
    now_ms: i64,
    start_ms: i64,
    editor_found: bool,
) -> &'static str {
    if !pending || !running {
        return "ok";
    }
    if fired {
        return "fired";
    }
    if fallback_deadline_ms > 0 && now_ms < fallback_deadline_ms {
        return "ok";
    }
    if start_ms <= 0 {
        return "ok";
    }
    if now_ms - start_ms > tts_watchdog_budget_ms(editor_found) {
        "fire"
    } else {
        "ok"
    }
}

/// Pesan timeout watchdog TTS (status + awalan dump inventaris).
pub fn tts_watchdog_timeout_text(editor_found: bool, url: &str) -> String {
    format!(
        "TTS timeout {} menit di halaman {} - mengumpulkan inventaris halaman",
        if editor_found { 10 } else { 3 },
        url
    )
}

/// JSON string nilai (escape persis serde_json).
fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

/// File status prompt/TTS: `{"status","detail","updated"}` — urutan
/// kunci persis org.json Kotlin (status, detail, updated).
pub fn status_json(status: &str, detail: &str, now_ms: i64) -> String {
    format!(
        "{{\"status\":{},\"detail\":{},\"updated\":{}}}",
        json_str(status),
        json_str(detail),
        now_ms
    )
}

/// File status Studio: status/detail/updated/action + gabung `data`
/// (bila ada). Kunci `data` terurut alfabetis (lihat catatan modul).
pub fn studio_status_json(
    status: &str,
    detail: &str,
    now_ms: i64,
    action: &str,
    data_json: Option<&str>,
) -> String {
    let mut out = format!(
        "{{\"status\":{},\"detail\":{},\"updated\":{},\"action\":{}",
        json_str(status),
        json_str(detail),
        now_ms,
        json_str(action)
    );
    if let Some(data) = data_json {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(data) {
            for (k, v) in map {
                out.push(',');
                out.push_str(&json_str(&k));
                out.push(':');
                out.push_str(&serde_json::to_string(&v).unwrap_or_else(|_| "null".to_string()));
            }
        }
    }
    out.push('}');
    out
}

/// Validasi consume Studio (`consumeApiStudio`): "" = lanjut;
/// selain itu pesan gagal yang ditulis ke status ("failed").
/// `file_exists` = file upload ada di _inbox (hanya dibaca bila
/// action == "upload").
pub fn studio_consume_validate(
    action: &str,
    file_name: Option<&str>,
    file_exists: bool,
    title: Option<&str>,
) -> String {
    if action != "dashboard" && action != "videos" && action != "upload" {
        return format!("aksi tidak dikenal: {}", action);
    }
    if action == "upload" {
        match file_name {
            None => return "upload butuh nama file di _inbox".to_string(),
            Some(name) if is_blank_java(name) => {
                return "upload butuh nama file di _inbox".to_string()
            }
            Some(name) => {
                if !file_exists {
                    return format!("file upload tidak ketemu di _inbox: {}", name);
                }
            }
        }
        match title {
            None => return "upload butuh judul video".to_string(),
            Some(t) if is_blank_java(t) => return "upload butuh judul video".to_string(),
            _ => {}
        }
    }
    String::new()
}

/// Dispatch `maybeRunApiStudio`: "fail_not_studio" (host bukan
/// studio.youtube.com), "dashboard" / "videos" / "upload", atau
/// "none" (tidak ada aksi / sudah berjalan / WebView belum siap).
pub fn studio_maybe_run(host: Option<&str>, action: Option<&str>, running: bool) -> &'static str {
    let action = match action {
        Some(a) => a,
        None => return "none",
    };
    if running {
        return "none";
    }
    match host {
        None => "none",
        Some(h) => {
            if h != "studio.youtube.com" {
                "fail_not_studio"
            } else {
                match action {
                    "dashboard" => "dashboard",
                    "videos" => "videos",
                    "upload" => "upload",
                    _ => "none",
                }
            }
        }
    }
}

/// Parse file `_live/<suffix>-status.txt`.
/// Format lama `alive|dom|pixels` (3 bidang) dan format baru
/// `alive|dom|pixels|processStartMs` (4 bidang) sama-sama diterima;
/// hasil tervalidasi mempertahankan jumlah bidang aslinya, atau ""
/// bila tidak ada / rusak. Dipakai `MainActivity.refreshLiveTiles`,
/// panel Dashboard (runtime), + guard LRU.
pub fn parse_live_status(text: &str) -> String {
    let p: Vec<&str> = text.trim().split('|').collect();
    if p.len() != 3 && p.len() != 4 {
        return String::new();
    }
    let ok = p.iter().all(|s| s.parse::<i64>().is_ok());
    if !ok {
        return String::new();
    }
    p.join("|")
}

/// Suffix Space yang prosesnya hidup (`KeepAliveService.liveSpaceSuffixes`):
/// nama proses diawali `<package>:` lalu `space*` / `aistudio`.
/// `names_json` = array JSON nama proses. Hasil: suffix pisah koma.
pub fn live_space_suffixes(package_name: &str, names_json: &str) -> String {
    let names: Vec<String> = match serde_json::from_str(names_json) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let prefix = format!("{}:", package_name);
    let mut out: Vec<String> = Vec::new();
    for name in names {
        if let Some(rest) = name.strip_prefix(&prefix) {
            if rest.starts_with("space") || rest == "aistudio" {
                out.push(rest.to_string());
            }
        }
    }
    out.join(",")
}

/// Rencana revive dari JSON keputusan Rust (`applyReviveDecision`):
/// "queue_csv|held|revive_csv" — queue = antrean baru (slot pisah koma),
/// held = "" / "api-dead" / "ram" / "foreign", revive = slot yang
/// dibuka ulang (maks 2, pisah koma).
pub fn guard_revive_plan(decision_json: &str) -> String {
    let v: Value = match serde_json::from_str(decision_json) {
        Ok(v) => v,
        Err(_) => return "||".to_string(),
    };
    let queue = v
        .get("queue")
        .and_then(|q| q.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_i64())
                .filter(|s| *s >= 0)
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    let held = v
        .get("held")
        .and_then(|h| h.as_str())
        .unwrap_or("")
        .to_string();
    let revive = v
        .get("revive")
        .and_then(|q| q.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_i64())
                .filter(|s| *s >= 0)
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    format!("{}|{}|{}", queue, held, revive)
}

/// Parse objek JSON fgs -> packed "suffix|0/1" per baris, slot 1..30
/// default false (`WatchdogGuardService.parseFgsJson`).
/// `suffix_for_slot` diberikan Kotlin sebagai CSV "space1,...,aistudio".
pub fn guard_parse_fgs(json: &str, suffix_csv: &str) -> String {
    let suffixes: Vec<&str> = suffix_csv.split(',').collect();
    let mut out: Vec<String> = Vec::new();
    let v: Value = serde_json::from_str(json).unwrap_or(Value::Null);
    for suffix in suffixes {
        let on = v
            .get(suffix)
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
        out.push(format!("{}|{}", suffix, if on { 1 } else { 0 }));
    }
    out.join("\n")
}

/// Parse hasil `nativeGuardConsumeShedMarkers`:
/// "shed_delta|last_shed_ms|confirmed_delta|refused_delta|watermark".
/// Watermark = "suffix:ms" pisah koma ("" bila kosong).
pub fn guard_consume_result(packed: &str) -> String {
    let v: Value = match serde_json::from_str(packed) {
        Ok(v) => v,
        Err(_) => return "0|0|0|0|".to_string(),
    };
    let wm = v
        .get("watermark")
        .and_then(|w| w.as_object())
        .map(|m| {
            m.iter()
                .map(|(k, val)| format!("{}:{}", k, val.as_i64().unwrap_or(0)))
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    format!(
        "{}|{}|{}|{}|{}",
        v.get("shed_delta").and_then(|x| x.as_i64()).unwrap_or(0),
        v.get("last_shed_ms").and_then(|x| x.as_i64()).unwrap_or(0),
        v.get("confirmed_delta").and_then(|x| x.as_i64()).unwrap_or(0),
        v.get("refused_delta").and_then(|x| x.as_i64()).unwrap_or(0),
        wm
    )
}

/// Parse hasil `nativeGuardRestoreCounters`:
/// "shed_count|last_shed_ms|confirmed|refused|revive_count|last_revive_ms|watermark".
pub fn guard_restore_result(packed: &str) -> String {
    let v: Value = match serde_json::from_str(packed) {
        Ok(v) => v,
        Err(_) => return "0|0|0|0|0|0|".to_string(),
    };
    let wm = v
        .get("last_confirmed_shed_ms")
        .and_then(|w| w.as_object())
        .map(|m| {
            m.iter()
                .map(|(k, val)| format!("{}:{}", k, val.as_i64().unwrap_or(0)))
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    format!(
        "{}|{}|{}|{}|{}|{}|{}",
        v.get("shed_count").and_then(|x| x.as_i64()).unwrap_or(0),
        v.get("last_shed_ms").and_then(|x| x.as_i64()).unwrap_or(0),
        v.get("shed_confirmed_count").and_then(|x| x.as_i64()).unwrap_or(0),
        v.get("shed_refused_count").and_then(|x| x.as_i64()).unwrap_or(0),
        v.get("revive_count").and_then(|x| x.as_i64()).unwrap_or(0),
        v.get("last_revive_ms").and_then(|x| x.as_i64()).unwrap_or(0),
        wm
    )
}

/// Aktivitas terakhir Space (`lastActivityMs`): isi file status
/// `_live` ("alive|dom|pix" / +"|processStartMs") -> max(dom, pix)
/// bila > 0, selain itu
/// mtime thumbnail. `thumb_ms` = mtime thumbnail (0 bila tidak ada).
pub fn guard_last_activity(status_text: Option<&str>, thumb_ms: i64) -> i64 {
    if let Some(text) = status_text {
        let p: Vec<&str> = text.trim().split('|').collect();
        if p.len() == 3 || p.len() == 4 {
            let dom = p[1].parse::<i64>().unwrap_or(0);
            let pix = p[2].parse::<i64>().unwrap_or(0);
            let m = dom.max(pix);
            if m > 0 {
                return m;
            }
        }
    }
    thumb_ms
}

/// Fase 7: rakit JSON api-page final dari JSON snapshot Rust
/// (`nativeExecutorParsePageSnapshot`) + nama Space + timestamp —
/// menggantikan rakitan `JSONObject` di `capturePageSnapshot`.
/// Urutan kunci = urutan `put` asli (name, url, title, generating,
/// limit, limitReset, text, tail, chats, chatLinksSeen, sbClicked,
/// uiLang, updated) — dibangun manual agar urutan persis
/// (serde_json mengurutkan kunci alfabetis, org.json tidak).
/// Escape string = `api_http::escape_json_string` (cermin
/// org.json quote); `chats` disalin lewat serde (array objek
/// string — serialisasi ulang identik dengan org.json).
/// Format kembalian: "limited|reset|generating|json" — `limited` +
/// `reset` untuk `writeLimit`, `generating` untuk
/// `lastSnapGenerating`, `json` untuk pageStatusFile. `reset` teks
/// waktu + `generating` true/false tidak mengandung `|`; `json`
/// paling akhir sehingga `|` di teks aman. Input tidak bisa diurai
/// (atau bukan objek) -> "" — Kotlin no-op seperti sebelumnya.
pub fn snapshot_page_json(snap_json: &str, space_name: &str, now_ms: i64) -> String {
    let snap: Value = match serde_json::from_str(snap_json) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    if !snap.is_object() {
        return String::new();
    }
    let limited = crate::jsonx::opt_bool(&snap, "limit", false);
    let reset = crate::jsonx::opt_string(&snap, "limitReset");
    let generating = crate::jsonx::opt_bool(&snap, "generating", false);
    let chats = match crate::jsonx::opt_array(&snap, "chats") {
        Some(a) => serde_json::to_string(a).unwrap_or_else(|_| "[]".to_string()),
        None => "[]".to_string(),
    };
    let esc = crate::api_http::escape_json_string;
    let json = format!(
        "{{\"name\":\"{}\",\"url\":\"{}\",\"title\":\"{}\",\"generating\":{},\"limit\":{},\"limitReset\":\"{}\",\"text\":\"{}\",\"tail\":\"{}\",\"chats\":{},\"chatLinksSeen\":{},\"sbClicked\":\"{}\",\"uiLang\":\"{}\",\"updated\":{}}}",
        esc(space_name),
        esc(&crate::jsonx::opt_string(&snap, "url")),
        esc(&crate::jsonx::opt_string(&snap, "title")),
        generating,
        limited,
        esc(&reset),
        esc(&crate::jsonx::opt_string(&snap, "text")),
        esc(&crate::jsonx::opt_string(&snap, "tail")),
        chats,
        crate::jsonx::opt_int(&snap, "chatLinksSeen", 0),
        esc(&crate::jsonx::opt_string(&snap, "sbClicked")),
        esc(&crate::jsonx::opt_string(&snap, "uiLang")),
        now_ms
    );
    format!("{}|{}|{}|{}", limited, reset, generating, json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trap_host_rules() {
        assert!(is_trap_host("claude.ai"));
        assert!(is_trap_host("aistudio.google.com"));
        assert!(is_trap_host("api.claude.ai"));
        assert!(is_trap_host("x.aistudio.google.com"));
        assert!(!is_trap_host("claude.ai.evil.com"));
        assert!(!is_trap_host("notclaude.ai"));
        assert!(!is_trap_host("google.com"));
        assert!(!is_trap_host(""));
    }

    #[test]
    fn url_host_rules() {
        assert_eq!(url_host("https://claude.ai/chat/abc"), Some("claude.ai".to_string()));
        assert_eq!(url_host("https://aistudio.google.com/generate-speech"), Some("aistudio.google.com".to_string()));
        assert_eq!(url_host("https://accounts.google.com/o/oauth2/auth"), Some("accounts.google.com".to_string()));
        // Port + userinfo dibuang.
        assert_eq!(url_host("https://user:pw@claude.ai:8443/x"), Some("claude.ai".to_string()));
        // Query/fragment bukan bagian host.
        assert_eq!(url_host("https://claude.ai?x=1#y"), Some("claude.ai".to_string()));
        // Tanpa skema -> None (Android Uri: host null).
        assert_eq!(url_host("claude.ai/chat"), None);
        assert_eq!(url_host("/chat/abc"), None);
        assert_eq!(url_host(""), None);
        assert_eq!(url_host("https://"), None);
        // IPv6.
        assert_eq!(url_host("https://[::1]:8080/x"), Some("::1".to_string()));
    }

    #[test]
    fn bridge_origin_gate() {
        let home = "https://claude.ai/new";
        assert!(bridge_origin_allowed("https://claude.ai/chat/x", home));
        assert!(bridge_origin_allowed("https://api.claude.ai/x", home));
        assert!(bridge_origin_allowed("https://aistudio.google.com/", home));
        assert!(bridge_origin_allowed("https://accounts.google.com/o/oauth2/auth", home));
        assert!(bridge_origin_allowed("https://mail.accounts.google.com/x", home));
        // Home host + subdomain.
        assert!(bridge_origin_allowed("https://claude.ai/", "https://claude.ai/"));
        assert!(bridge_origin_allowed("https://x.claude.ai/", "https://claude.ai/"));
        // Asing ditolak.
        assert!(!bridge_origin_allowed("https://evil.com/", home));
        assert!(!bridge_origin_allowed("https://claude.ai.evil.com/", home));
        assert!(!bridge_origin_allowed("https://chatgpt.com/", home));
        assert!(!bridge_origin_allowed("", home));
        // Popup: aturan sama dari URL tujuan.
        assert!(popup_host_allowed("https://accounts.google.com/", home));
        assert!(!popup_host_allowed("https://evil.com/", home));
        // Home AI Studio: host home-nya sendiri lolos.
        assert!(bridge_origin_allowed(
            "https://aistudio.google.com/generate-speech",
            "https://aistudio.google.com/"
        ));
    }

    #[test]
    fn bridge_nonce_constant_time() {
        assert!(bridge_nonce_valid("abc-123", "abc-123"));
        assert!(!bridge_nonce_valid("abc-123", "abc-124"));
        assert!(!bridge_nonce_valid("abc-12", "abc-123"));
        assert!(!bridge_nonce_valid("", "abc-123"));
        assert!(!bridge_nonce_valid("abc-123", ""));
        assert!(!bridge_nonce_valid("", ""));
        // Satu byte beda di akhir tetap ketahuan.
        assert!(!bridge_nonce_valid("aaaaaaaaab", "aaaaaaaaaa"));
    }

    #[test]
    fn tts_watchdog_states() {
        // Tanpa pending / tidak running -> ok.
        assert_eq!(tts_watchdog_state(false, true, false, 0, 1000, 0, false), "ok");
        assert_eq!(tts_watchdog_state(true, false, false, 0, 1000, 0, false), "ok");
        // Sudah menembak -> fired.
        assert_eq!(tts_watchdog_state(true, true, true, 0, 1000, 0, false), "fired");
        // Tenggat fallback aktif -> ok (belum habis).
        assert_eq!(tts_watchdog_state(true, true, false, 5000, 1000, 0, false), "ok");
        // startMs <= 0 -> ok.
        assert_eq!(tts_watchdog_state(true, true, false, 0, 1000, 0, false), "ok");
        // Belum habis (3 menit, editor belum ketemu): start=1000, now=+100 detik.
        assert_eq!(tts_watchdog_state(true, true, false, 0, 101_000, 1000, false), "ok");
        // Habis (3 menit + 1 ms).
        assert_eq!(tts_watchdog_state(true, true, false, 0, 181_001, 1000, false), "fire");
        // Tepat 3 menit -> belum (Kotlin: > budget, bukan >=).
        assert_eq!(tts_watchdog_state(true, true, false, 0, 181_000, 1000, false), "ok");
        // Editor ketemu -> anggaran 10 menit.
        assert_eq!(tts_watchdog_state(true, true, false, 0, 301_000, 1000, true), "ok");
        assert_eq!(tts_watchdog_state(true, true, false, 0, 601_001, 1000, true), "fire");
        assert_eq!(
            tts_watchdog_timeout_text(false, "https://aistudio.google.com/"),
            "TTS timeout 3 menit di halaman https://aistudio.google.com/ - mengumpulkan inventaris halaman"
        );
        assert!(tts_watchdog_timeout_text(true, "u").starts_with("TTS timeout 10 menit"));
    }

    #[test]
    fn status_json_exact_and_studio() {
        assert_eq!(
            status_json("running", "mengisi teks prompt", 1700000000000),
            "{\"status\":\"running\",\"detail\":\"mengisi teks prompt\",\"updated\":1700000000000}"
        );
        // Escape JSON dipertahankan (kutip + backslash + newline).
        assert_eq!(
            status_json("failed", "a\"b\\c\nd", 1),
            "{\"status\":\"failed\",\"detail\":\"a\\\"b\\\\c\\nd\",\"updated\":1}"
        );
        // Studio: tanpa data.
        assert_eq!(
            studio_status_json("done", "ok", 5, "dashboard", None),
            "{\"status\":\"done\",\"detail\":\"ok\",\"updated\":5,\"action\":\"dashboard\"}"
        );
        // Studio: dengan data (kunci data terurut alfabetis).
        assert_eq!(
            studio_status_json("done", "ok", 5, "videos", Some("{\"videos\":[],\"n\":3}")),
            "{\"status\":\"done\",\"detail\":\"ok\",\"updated\":5,\"action\":\"videos\",\"n\":3,\"videos\":[]}"
        );
        // Data rusak -> diabaikan (bukan gagal).
        assert_eq!(
            studio_status_json("failed", "x", 5, "", Some("bukan-json")),
            "{\"status\":\"failed\",\"detail\":\"x\",\"updated\":5,\"action\":\"\"}"
        );
    }

    #[test]
    fn studio_consume_validate_rules() {
        assert_eq!(studio_consume_validate("dashboard", None, false, None), "");
        assert_eq!(studio_consume_validate("videos", None, false, None), "");
        assert_eq!(studio_consume_validate("upload", Some("v.mp4"), true, Some("Judul")), "");
        assert_eq!(studio_consume_validate("aneh", None, false, None), "aksi tidak dikenal: aneh");
        assert_eq!(studio_consume_validate("", None, false, None), "aksi tidak dikenal: ");
        assert_eq!(studio_consume_validate("upload", None, false, Some("J")), "upload butuh nama file di _inbox");
        assert_eq!(studio_consume_validate("upload", Some("   "), false, Some("J")), "upload butuh nama file di _inbox");
        assert_eq!(studio_consume_validate("upload", Some("v.mp4"), false, Some("J")), "file upload tidak ketemu di _inbox: v.mp4");
        assert_eq!(studio_consume_validate("upload", Some("v.mp4"), true, None), "upload butuh judul video");
        assert_eq!(studio_consume_validate("upload", Some("v.mp4"), true, Some("  ")), "upload butuh judul video");
        // dashboard/videos tidak peduli file/judul.
        assert_eq!(studio_consume_validate("dashboard", Some("x"), false, None), "");
    }

    #[test]
    fn studio_maybe_run_rules() {
        assert_eq!(studio_maybe_run(Some("studio.youtube.com"), Some("dashboard"), false), "dashboard");
        assert_eq!(studio_maybe_run(Some("studio.youtube.com"), Some("videos"), false), "videos");
        assert_eq!(studio_maybe_run(Some("studio.youtube.com"), Some("upload"), false), "upload");
        assert_eq!(studio_maybe_run(Some("www.youtube.com"), Some("dashboard"), false), "fail_not_studio");
        assert_eq!(studio_maybe_run(None, Some("dashboard"), false), "none");
        assert_eq!(studio_maybe_run(Some("studio.youtube.com"), None, false), "none");
        assert_eq!(studio_maybe_run(Some("studio.youtube.com"), Some("dashboard"), true), "none");
        assert_eq!(studio_maybe_run(Some("studio.youtube.com"), Some("aneh"), false), "none");
    }

    #[test]
    fn live_status_and_suffixes() {
        assert_eq!(parse_live_status("1|1700000000000|1700000001000"), "1|1700000000000|1700000001000");
        assert_eq!(parse_live_status("  0|0|0  "), "0|0|0");
        assert_eq!(parse_live_status("1|2"), "");
        assert_eq!(parse_live_status("1|2|3|4"), "1|2|3|4");
        assert_eq!(parse_live_status("1|2|3|4|5"), "");
        assert_eq!(parse_live_status("1|2|3|rusak"), "");
        assert_eq!(parse_live_status("a|2|3"), "");
        assert_eq!(parse_live_status(""), "");
        let names = "[\"id.senzspace.debug:space1\",\"id.senzspace.debug:aistudio\",\"id.senzspace.debug:watchdog\",\"com.other.app:space2\",\"id.senzspace.debug:space10\"]";
        assert_eq!(live_space_suffixes("id.senzspace.debug", names), "space1,aistudio,space10");
        assert_eq!(live_space_suffixes("id.senzspace.debug", "[]"), "");
        assert_eq!(live_space_suffixes("id.senzspace.debug", "rusak"), "");
        // Proses utama (tanpa suffix) tidak ikut.
        assert_eq!(live_space_suffixes("id.senzspace.debug", "[\"id.senzspace.debug\"]"), "");
    }

    #[test]
    fn guard_plan_and_parsers() {
        assert_eq!(
            guard_revive_plan("{\"queue\":[1,5],\"held\":\"\",\"revive\":[1,5]}"),
            "1,5||1,5"
        );
        assert_eq!(guard_revive_plan("{\"queue\":[],\"held\":\"foreign\",\"revive\":[]}"), "|foreign|");
        assert_eq!(guard_revive_plan("{\"queue\":[2],\"held\":\"ram\"}"), "2|ram|");
        // Slot negatif dibuang; JSON rusak -> kosong.
        assert_eq!(guard_revive_plan("{\"queue\":[-1,3],\"held\":\"\",\"revive\":[-1]}"), "3||");
        assert_eq!(guard_revive_plan("rusak"), "||");
        assert_eq!(guard_revive_plan(""), "||");
        let suffixes = "space1,space2,space3,space4,space5,space6,aistudio,space8,space9,space10";
        let out = guard_parse_fgs("{\"space1\":true,\"space5\":true}", suffixes);
        assert!(out.contains("space1|1"));
        assert!(out.contains("space5|1"));
        assert!(out.contains("space2|0"));
        assert!(out.contains("aistudio|0"));
        assert_eq!(out.lines().count(), 10);
        assert_eq!(guard_parse_fgs("rusak", suffixes).lines().count(), 10);
        assert_eq!(
            guard_consume_result("{\"shed_delta\":2,\"last_shed_ms\":100,\"confirmed_delta\":1,\"refused_delta\":0,\"watermark\":{\"space3\":90}}"),
            "2|100|1|0|space3:90"
        );
        assert_eq!(guard_consume_result("rusak"), "0|0|0|0|");
        assert_eq!(
            guard_restore_result("{\"shed_count\":9,\"last_shed_ms\":100,\"shed_confirmed_count\":4,\"shed_refused_count\":2,\"revive_count\":3,\"last_revive_ms\":200,\"last_confirmed_shed_ms\":{\"space1\":50}}"),
            "9|100|4|2|3|200|space1:50"
        );
        assert_eq!(guard_restore_result(""), "0|0|0|0|0|0|");
        // lastActivity: max(dom,pix) bila > 0, selain itu thumb.
        assert_eq!(guard_last_activity(Some("1|100|200"), 50), 200);
        assert_eq!(guard_last_activity(Some("1|0|0"), 50), 50);
        assert_eq!(guard_last_activity(Some("rusak"), 50), 50);
        assert_eq!(guard_last_activity(None, 77), 77);
        assert_eq!(guard_last_activity(Some("1|5"), 9), 9);
    }

    #[test]
    fn snapshot_page_json_packed() {
        // Urutan kunci persis urutan put asli; pipe di teks aman
        // karena json paling akhir.
        let snap = "{\"url\":\"https://claude.ai/chat/x\",\"title\":\"T | U\",\"generating\":true,\"limit\":false,\"limitReset\":\"\",\"text\":\"a|b\",\"tail\":\"t\",\"chats\":[{\"title\":\"c1\",\"url\":\"https://x\"}],\"chatLinksSeen\":3,\"sbClicked\":\"\",\"uiLang\":\"id\"}";
        let out = snapshot_page_json(snap, "Gigi", 1700000000000);
        // splitn(4): json boleh berisi '|' (judul/teks).
        let parts: Vec<&str> = out.splitn(4, '|').collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], "false");
        assert_eq!(parts[1], "");
        assert_eq!(parts[2], "true");
        let json: Value = serde_json::from_str(parts[3]).unwrap();
        assert_eq!(json["name"], "Gigi");
        assert_eq!(json["title"], "T | U");
        assert_eq!(json["text"], "a|b");
        assert_eq!(json["chatLinksSeen"], 3);
        assert_eq!(json["updated"], 1700000000000i64);
        assert_eq!(json["chats"].as_array().unwrap().len(), 1);
        // Urutan kunci mentah: name dulu, updated terakhir.
        assert!(parts[3].starts_with("{\"name\":\"Gigi\""));
        assert!(parts[3].ends_with("\"updated\":1700000000000}"));
        // Default bila field hilang: string "", bool false, array [].
        let out2 = snapshot_page_json("{\"url\":\"u\"}", "S1", 5);
        assert!(out2.starts_with("false||false|"));
        let j2: Value = serde_json::from_str(out2.splitn(4, '|').nth(3).unwrap()).unwrap();
        assert_eq!(j2["title"], "");
        assert_eq!(j2["chats"].as_array().unwrap().len(), 0);
        assert_eq!(j2["updated"], 5);
        // Limited: flag + reset ikut di pack untuk writeLimit.
        let out3 = snapshot_page_json("{\"limit\":true,\"limitReset\":\"04.30\"}", "S2", 9);
        assert!(out3.starts_with("true|04.30|false|"));
        // Escape: kutip + newline di teks tidak merusak JSON.
        let out4 = snapshot_page_json("{\"text\":\"a\\\"b\\nc\"}", "S3", 1);
        let j4: Value = serde_json::from_str(out4.splitn(4, '|').nth(3).unwrap()).unwrap();
        assert_eq!(j4["text"], "a\"b\nc");
        // Input rusak / bukan objek -> "" (Kotlin no-op).
        assert_eq!(snapshot_page_json("rusak", "S4", 1), "");
        assert_eq!(snapshot_page_json("", "S4", 1), "");
        assert_eq!(snapshot_page_json("[1,2]", "S4", 1), "");
        assert_eq!(snapshot_page_json("null", "S4", 1), "");
    }

    #[test]
    fn guard_parse_fgs_edges() {
        let suffixes = "space1,space2,space3,space4,space5,space6,aistudio,space8,space9,space10";
        // Semua true.
        let all = guard_parse_fgs(
            "{\"space1\":true,\"space2\":true,\"space3\":true,\"space4\":true,\"space5\":true,\"space6\":true,\"aistudio\":true,\"space8\":true,\"space9\":true,\"space10\":true}",
            suffixes,
        );
        assert_eq!(all.lines().count(), 10);
        assert!(all.lines().all(|l| l.ends_with("|1")));
        // Nilai bukan bool -> false; kunci di luar suffix tidak muncul.
        let out = guard_parse_fgs("{\"space1\":1,\"space2\":\"true\",\"lain\":true}", suffixes);
        assert!(out.contains("space1|0"));
        assert!(out.contains("space2|0"));
        assert!(!out.contains("lain"));
        // Bukan objek -> semua false; CSV kosong -> satu baris "|0"
        // (split(',') pada "" menghasilkan satu elemen kosong).
        assert_eq!(
            guard_parse_fgs("[1,2]", suffixes)
                .lines()
                .filter(|l| l.ends_with("|1"))
                .count(),
            0
        );
        assert_eq!(guard_parse_fgs("{\"space1\":true}", ""), "|0");
        // Urutan baris = urutan suffix CSV, bukan urutan kunci JSON.
        let ordered = guard_parse_fgs("{\"space10\":true,\"space1\":true}", "space1,space10");
        assert_eq!(ordered, "space1|1\nspace10|1");
    }

    #[test]
    fn guard_consume_restore_edges() {
        // Watermark multi-entri diurutkan alfabetis (BTreeMap serde);
        // nilai float/string -> 0.
        assert_eq!(
            guard_consume_result("{\"shed_delta\":-2,\"last_shed_ms\":100,\"confirmed_delta\":1,\"refused_delta\":0,\"watermark\":{\"space3\":90,\"space1\":50}}"),
            "-2|100|1|0|space1:50,space3:90"
        );
        assert_eq!(
            guard_consume_result("{\"shed_delta\":1.5,\"watermark\":{\"space1\":\"x\"}}"),
            "0|0|0|0|space1:0"
        );
        // Tanpa kunci watermark -> ekor kosong; tanpa kunci sama sekali -> nol.
        assert_eq!(guard_consume_result("{}"), "0|0|0|0|");
        assert_eq!(guard_consume_result("[]"), "0|0|0|0|");
        // Restore: kunci hilang -> 0; watermark objek kosong -> ekor kosong.
        assert_eq!(
            guard_restore_result("{\"shed_count\":5,\"last_confirmed_shed_ms\":{}}"),
            "5|0|0|0|0|0|"
        );
        assert_eq!(guard_restore_result("{}"), "0|0|0|0|0|0|");
        assert_eq!(
            guard_restore_result("{\"revive_count\":2,\"last_revive_ms\":7,\"last_confirmed_shed_ms\":{\"aistudio\":11}}"),
            "0|0|0|0|2|7|aistudio:11"
        );
    }

    #[test]
    fn guard_revive_plan_edges() {
        // held non-kosong dipertahankan apa adanya.
        assert_eq!(
            guard_revive_plan("{\"queue\":[1],\"held\":\"space2,space3\",\"revive\":[2]}"),
            "1|space2,space3|2"
        );
        // Slot 0 dan 11 LOLOS filter (hanya negatif yang dibuang —
        // tidak ada batas atas; revive dari Rust selalu 1..30).
        assert_eq!(guard_revive_plan("{\"queue\":[0,11],\"held\":\"\",\"revive\":[]}"), "0,11||");
        // Antrian kosong + revive saja; kunci hilang -> kosong.
        assert_eq!(guard_revive_plan("{\"revive\":[5]}"), "||5");
        assert_eq!(guard_revive_plan("{}"), "||");
        // Elemen bukan angka dibuang; held bukan string -> "".
        assert_eq!(
            guard_revive_plan("{\"queue\":[\"x\",3],\"held\":5,\"revive\":[null]}"),
            "3||"
        );
    }

    #[test]
    fn guard_last_activity_edges() {
        // pix > dom; negatif -> jatuh ke thumb; 4 field (runtime) diterima.
        assert_eq!(guard_last_activity(Some("1|100|300"), 50), 300);
        assert_eq!(guard_last_activity(Some("1|-5|-9"), 42), 42);
        assert_eq!(guard_last_activity(Some("1|2|3|4"), 42), 3);
        // Spasi di sekeliling -> trim dulu; field non-angka -> 0.
        assert_eq!(guard_last_activity(Some("  1|100|200  "), 50), 200);
        assert_eq!(guard_last_activity(Some("x|y|z"), 66), 66);
        // String kosong / hanya spasi -> thumb.
        assert_eq!(guard_last_activity(Some(""), 8), 8);
        assert_eq!(guard_last_activity(Some("   "), 8), 8);
    }

    #[test]
    fn parse_live_status_edges() {
        // Batas i64: maksimum lolos, overflow gagal.
        assert_eq!(parse_live_status("1|9223372036854775807|0"), "1|9223372036854775807|0");
        assert_eq!(parse_live_status("1|9223372036854775808|0"), "");
        // Tanda '+' diterima Rust (sama seperti toLong Kotlin).
        assert_eq!(parse_live_status("+1|2|3"), "+1|2|3");
        // Spasi DI DALAM field ditolak (trim hanya ujung string).
        assert_eq!(parse_live_status("1| 2|3"), "");
        assert_eq!(parse_live_status("1|2|3 "), "1|2|3");
        // Jumlah field salah / kosong.
        assert_eq!(parse_live_status("1|2"), "");
        assert_eq!(parse_live_status("1|2|3|4"), "1|2|3|4");
        assert_eq!(parse_live_status(""), "");
        assert_eq!(parse_live_status("1||3"), "");
        assert_eq!(parse_live_status("0|0|0"), "0|0|0");
        // Negatif lolos parse (bukan urusan validator).
        assert_eq!(parse_live_status("-1|-2|-3"), "-1|-2|-3");
    }

    #[test]
    fn tts_watchdog_budget_edges() {
        // Batas `>` (bukan `>=`): selisih tepat = anggaran -> "ok".
        // Editor ketemu = 10 mnt (600_000 ms); tanpa editor = 3 mnt.
        // start_ms HARUS > 0 (start 0 -> "ok" sebelum cek anggaran).
        assert_eq!(tts_watchdog_state(true, true, false, 0, 600_001, 1, true), "ok");
        assert_eq!(tts_watchdog_state(true, true, false, 0, 600_002, 1, true), "fire");
        assert_eq!(tts_watchdog_state(true, true, false, 0, 180_001, 1, false), "ok");
        assert_eq!(tts_watchdog_state(true, true, false, 0, 180_002, 1, false), "fire");
        // Deadline fallback aktif -> "ok" walau anggaran lewat.
        assert_eq!(tts_watchdog_state(true, true, false, 999_999_999, 700_000, 1, true), "ok");
        // Sudah meledak / tidak pending / tidak jalan -> bukan "fire".
        assert_eq!(tts_watchdog_state(true, true, true, 0, 700_000, 1, true), "fired");
        assert_eq!(tts_watchdog_state(false, true, false, 0, 700_000, 1, true), "ok");
        assert_eq!(tts_watchdog_state(true, false, false, 0, 700_000, 1, true), "ok");
        // start_ms 0 -> "ok" (belum mulai dihitung).
        assert_eq!(tts_watchdog_state(true, true, false, 0, 700_000, 0, true), "ok");
    }

    #[test]
    fn studio_consume_validate_edges() {
        // Aksi dashboard/videos lolos tanpa file/judul.
        assert_eq!(studio_consume_validate("dashboard", None, false, None), "");
        assert_eq!(studio_consume_validate("videos", None, false, None), "");
        // Aksi tak dikenal -> pesan (file/judul tidak diperiksa).
        assert_eq!(studio_consume_validate("hapus", None, false, None), "aksi tidak dikenal: hapus");
        assert_eq!(studio_consume_validate("", None, false, None), "aksi tidak dikenal: ");
        // Upload: nama kosong/blank (spasi, NBSP bukan blank Java —
        // is_blank_java: NBSP TIDAK blank) vs tidak ada.
        assert_eq!(studio_consume_validate("upload", None, true, Some("J")), "upload butuh nama file di _inbox");
        assert_eq!(studio_consume_validate("upload", Some("   "), true, Some("J")), "upload butuh nama file di _inbox");
        assert_eq!(studio_consume_validate("upload", Some("\u{00a0}"), false, Some("J")), "file upload tidak ketemu di _inbox: \u{00a0}");
        assert_eq!(studio_consume_validate("upload", Some("v.mp4"), false, Some("J")), "file upload tidak ketemu di _inbox: v.mp4");
        // Judul diperiksa sesudah file: kosong/blank -> pesan judul.
        assert_eq!(studio_consume_validate("upload", Some("v.mp4"), true, None), "upload butuh judul video");
        assert_eq!(studio_consume_validate("upload", Some("v.mp4"), true, Some("  ")), "upload butuh judul video");
        // Lengkap -> "".
        assert_eq!(studio_consume_validate("upload", Some("v.mp4"), true, Some("Judul")), "");
    }

    #[test]
    fn studio_maybe_run_edges() {
        // Host studio + aksi dikenal -> jalankan; aksi lain -> none.
        assert_eq!(studio_maybe_run(Some("studio.youtube.com"), Some("upload"), false), "upload");
        assert_eq!(studio_maybe_run(Some("studio.youtube.com"), Some("hapus"), false), "none");
        assert_eq!(studio_maybe_run(Some("studio.youtube.com"), Some(""), false), "none");
        // Host bukan Studio -> gagal jujur; host null -> none.
        assert_eq!(studio_maybe_run(Some("youtube.com"), Some("upload"), false), "fail_not_studio");
        assert_eq!(studio_maybe_run(None, Some("upload"), false), "none");
        // Sudah jalan / aksi null -> none.
        assert_eq!(studio_maybe_run(Some("studio.youtube.com"), Some("upload"), true), "none");
        assert_eq!(studio_maybe_run(Some("studio.youtube.com"), None, false), "none");
    }

    #[test]
    fn url_host_and_origin_edges() {
        // Port + userinfo dibuang; query/fragment tidak ikut.
        assert_eq!(url_host("https://user:pw@claude.ai:443/chat?x=1#f").as_deref(), Some("claude.ai"));
        // Tanpa skema -> None; host kosong -> None.
        assert_eq!(url_host("claude.ai/chat"), None);
        assert_eq!(url_host("https:///chat"), None);
        // Huruf TIDAK diubah: host huruf besar bukan trap.
        assert!(!is_trap_host("CLAUDE.AI"));
        assert!(is_trap_host("sub.claude.ai"));
        assert!(!is_trap_host("notclaude.ai"));
        assert!(!is_trap_host("claude.ai.evil.com"));
        // Origin: subdomain home host diizinkan; host login Google
        // JUGA diizinkan sebagai origin (NO_INJECT = injeksi JS yang
        // dilewati, bukan origin yang ditolak — popup login Google
        // harus bisa dibuka).
        assert!(bridge_origin_allowed("https://sub.claude.ai/x", "https://claude.ai"));
        assert!(bridge_origin_allowed("https://accounts.google.com/x", "https://claude.ai"));
        assert!(bridge_origin_allowed("https://myaccount.google.com/x", "https://claude.ai"));
        assert!(!bridge_origin_allowed("https://evil.com/x", "https://claude.ai"));
        // Popup: trap host + home host + subdomain home diizinkan.
        assert!(popup_host_allowed("https://aistudio.google.com/x", "https://claude.ai"));
        assert!(popup_host_allowed("https://claude.ai/x", "https://claude.ai"));
        assert!(popup_host_allowed("https://accounts.google.com/x", "https://claude.ai"));
    }

    #[test]
    fn status_json_escape_and_order() {
        // Urutan kunci persis status/detail/updated; escape org.json.
        let out = status_json("ok", "a\"b\nc\\d", 123);
        assert_eq!(out, "{\"status\":\"ok\",\"detail\":\"a\\\"b\\nc\\\\d\",\"updated\":123}");
        // Control char lain -> \u00XX.
        let out2 = status_json("x", "a\u{0001}b", 0);
        assert!(out2.contains("a\\u0001b"));
    }
}
