//! Logika rute ApiServer — cermin persis `ApiServer.kt`.
//!
//! Yang di-port ke sini: validator tiap rute POST, pembangun respons
//! JSON, `spaces`/`guard`/`page`/`files`/`download`/`thumb`,
//! `resolveFile`, `shedTargetState`, status file, dan baris log audit.
//! Efek samping Android (SpaceLauncher, notifikasi, thread
//! watchPickup, socket I/O) TETAP di Kotlin — Rust hanya menerima
//! data mentah (path, JSON, angka) dan mengembalikan keputusan +
//! JSON. `filesDir` + root FileStore diterima sebagai path string.
//!
//! Aturan envelope validator (ke Kotlin): sukses ->
//! `{"ok":true, ...field}`; gagal validasi ->
//! `{"ok":false,"code":400,"message":"..."}` (pesan + kode persis
//! Kotlin); JSON body tidak bisa di-parse STRICT (serde_json) ->
//! `{"ok":false,"parse_fail":true}` -> Kotlin jatuh ke validasi
//! legacy org.json (yang lenient: terima single-quote, kunci tanpa
//! kutip, koma akhir).

use crate::api_http::err_json;
use crate::file_store;
use crate::jsonx::{
    array_opt_string, has_key, kotlin_trim, opt_array, opt_bool, opt_int, opt_long, opt_string,
    uri_host, utf16_len,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const DEFAULT_VOICE: &str = "Very bright, high-pitched, cheerful Indonesian male voice, fast-paced, energetic, punchy, crisp, lively, natural Indonesian accent, speed 1.4x";
pub const DEFAULT_TTS_MODEL: &str = "Gemini 3.8 Flash Lite TTS";
pub const DEFAULT_TTS_SPEAKER: &str = "Sadaltager";

/// Kunci folder kerja yang diizinkan (cermin `FILE_KEYS` ApiServer).
pub const FILE_KEYS: [&str; 36] = [
    "space1",
    "space2",
    "space3",
    "space4",
    "space5",
    "space6",
    "aistudio",
    "space8",
    "space9",
    "space10",
    "space11",
    "space12",
    "space13",
    "space14",
    "space15",
    "space16",
    "space17",
    "space18",
    "space19",
    "space20",
    "space21",
    "space22",
    "space23",
    "space24",
    "space25",
    "space26",
    "space27",
    "space28",
    "space29",
    "space30",
    "_inbox",
    "_arsip",
    "_log-blob",
    "_log-crash",
    "_live",
    "_log-api",
];

pub fn is_file_key(key: &str) -> bool {
    FILE_KEYS.contains(&key)
}

/// Suffix Space yang dikenal (slot 1..30) — dipakai validasi /thumb.
pub fn known_suffixes() -> Vec<String> {
    (1..=30)
        .map(crate::slot_registry::suffix_for_slot)
        .collect()
}

/// Satu balasan API: kode HTTP + body JSON (string UTF-8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiResponse {
    pub status: i32,
    pub body: String,
}

pub fn ok_json(body: String) -> ApiResponse {
    ApiResponse { status: 200, body }
}

pub fn ok_json_status(status: i32, body: String) -> ApiResponse {
    ApiResponse { status, body }
}

pub fn err(status: i32, message: &str) -> ApiResponse {
    ApiResponse {
        status,
        body: err_json(message),
    }
}

/// Parse body JSON STRICT (serde_json). Gagal -> Err (Kotlin memakai
/// fallback legacy org.json yang lenient).
pub fn parse_body_json(body: &str) -> Result<Value, serde_json::Error> {
    serde_json::from_str(body)
}

/// Envelope gagal validasi: {"ok":false,"code":N,"message":"..."}.
pub fn fail_envelope(code: i32, message: &str) -> String {
    json!({"ok": false, "code": code, "message": message}).to_string()
}

/// Envelope parse-gagal: Kotlin jatuh ke validasi legacy.
pub fn parse_fail_envelope() -> String {
    json!({"ok": false, "parse_fail": true}).to_string()
}

// ================= KONTRAK RESPONS HTTP v1 (Fase A, pola OpenCLI) =================
// Envelope HTTP — JANGAN dikacaukan dengan envelope validator di atas
// (`fail_envelope`: `{"ok":false,"code":N,"message":"..."}` — itu
// envelope INTERNAL Rust -> Kotlin untuk hasil validasi, dibaca
// `parseValidation` di ApiServer, BUKAN respons HTTP).
// Envelope HTTP v1 membungkus SEMUA respons JSON ApiServer
// (diterapkan sekali di `ApiServer.sendJson` + `errJson`, bukan
// per-endpoint): sukses `{"ok":true,"v":1,"data":{...}}`, gagal
// `{"ok":false,"v":1,"error":{"code":..,"message":..,"hint":..}}`.
// Isi "data" = payload lama tiap endpoint APA ADANYA (kunci + nilai
// + urutan tidak berubah; /status tetap tanpa field "version" —
// bukti Rust-live adalah kunci alfabetis serde_json). "v" naik
// bila bentuk envelope berubah. /download + /thumb (biner) TIDAK
// dibungkus.

/// Versi kontrak respons HTTP.
pub const CONTRACT_VERSION: i64 = 1;

/// Envelope sukses: `data_json` disisipkan verbatim sebagai "data".
pub fn envelope_ok(data_json: &str) -> String {
    format!(
        "{{\"ok\":true,\"v\":{},\"data\":{}}}",
        CONTRACT_VERSION, data_json
    )
}

/// Envelope gagal: kode mesin stabil + pesan manusiawi + hint langkah berikut.
pub fn envelope_err(code: &str, message: &str, hint: &str) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap();
    format!(
        "{{\"ok\":false,\"v\":{},\"error\":{{\"code\":{},\"message\":{},\"hint\":{}}}}}",
        CONTRACT_VERSION,
        q(code),
        q(message),
        q(hint)
    )
}

/// Petakan (kode HTTP, pesan error lama) -> envelope gagal v1.
/// Kode hanya untuk kegagalan NYATA di ApiServer (bukan inventaris
/// fiktif): auth, rate limit, sibuk, body, rute/slot/file/folder
/// tidak ketemu, chunked, validasi, internal.
pub fn error_envelope(http_status: i32, message: &str) -> String {
    let (code, hint): (&str, &str) = match http_status {
        401 => (
            "UNAUTHORIZED",
            "Periksa token Bearer (Pengaturan → API Kontrol), lalu kirim ulang.",
        ),
        429 => (
            "RATE_LIMITED",
            "Tunggu 60 detik lalu coba lagi dengan token yang benar.",
        ),
        503 => (
            "SERVER_BUSY",
            "Server sedang sibuk — tunggu sebentar lalu coba lagi.",
        ),
        413 => (
            "BODY_TOO_LARGE",
            "Perkecil body (batas 1 MB JSON, 100 MB upload) lalu kirim ulang.",
        ),
        404 if message.contains("no Space on slot") => (
            "SLOT_NOT_FOUND",
            "Periksa nomor slot 1–10 di /spaces lalu kirim ulang.",
        ),
        404 if message.contains("thumbnail") => (
            "NOT_FOUND",
            "Thumbnail belum ada — buka Space-nya dulu supaya thumbnail dibuat.",
        ),
        404 if message.contains("file") || message.contains("folder") => (
            "NOT_FOUND",
            "Periksa nama space + path, lalu coba lagi.",
        ),
        404 => (
            "NOT_FOUND",
            "Periksa method dan path — rute itu tidak dikenal server ini.",
        ),
        400 if message.contains("chunked") => (
            "UNSUPPORTED_TRANSFER_ENCODING",
            "Kirim body dengan Content-Length, bukan chunked.",
        ),
        400 => (
            "BAD_REQUEST",
            "Periksa isi body JSON (slot, file, url) lalu kirim ulang.",
        ),
        409 => (
            "SPACE_COLD",
            "Panaskan Space sekali (visible:true atau buka manual), lalu kirim ulang.",
        ),
        500 => (
            "INTERNAL",
            "Coba lagi; bila tetap gagal, periksa log API di app.",
        ),
        _ => (
            "INTERNAL",
            "Coba lagi; bila tetap gagal, periksa log API di app.",
        ),
    };
    envelope_err(code, message, hint)
}

/// Entri registry minimal yang dibutuhkan validator (slot + nama +
/// url). Diambil dari JSON registry efektif (SpaceRegistry.loadJson).
#[derive(Debug, Clone)]
pub struct RegistryEntry {
    pub slot: i32,
    pub name: String,
    pub url: String,
}

pub fn find_entry(registry_json: &str, slot: i32) -> Option<RegistryEntry> {
    let entries = crate::slot_registry::parse_entries(registry_json).ok()?;
    entries
        .into_iter()
        .find(|e| e.slot == slot)
        .map(|e| RegistryEntry {
            slot: e.slot,
            name: e.name,
            url: e.url,
        })
}

/// Selesaikan space + path relatif ke satu File di dalam folder kerja
/// (cermin `resolveFile`): space harus di FILE_KEYS; canonical target
/// WAJIB di bawah canonical folder; harus ada; mustBeDir -> harus
/// folder. Mengembalikan path TERBENTUK (normalisasi Java), bukan
/// canonical — sama seperti Kotlin.
pub fn resolve_file(root: &Path, space: &str, rel: &str, must_be_dir: bool) -> Option<PathBuf> {
    if !is_file_key(space) {
        return None;
    }
    let base = file_store::folder_dir(root, space);
    let target = if rel.is_empty() {
        base.clone()
    } else {
        file_store::java_join(&base, rel)
    };
    let base_canon = file_store::java_canonical(&base);
    let target_canon = file_store::java_canonical(&target);
    let base_s = base_canon.to_string_lossy().into_owned();
    let target_s = target_canon.to_string_lossy().into_owned();
    if target_s != base_s && !target_s.starts_with(&format!("{}/", base_s)) {
        return None;
    }
    if !target.exists() {
        return None;
    }
    if must_be_dir && !target.is_dir() {
        return None;
    }
    Some(target)
}

/// Baca teks file, trim, lalu parse i64 (cermin `readText().trim().toLongOrNull() ?: 0`).
fn read_long_file(path: &Path) -> i64 {
    match std::fs::read_to_string(path) {
        Ok(s) => s.trim().parse::<i64>().unwrap_or(0),
        Err(_) => 0,
    }
}

/// Baca teks file -> Some bila ada (cermin `readText()` dengan catch).
fn read_text_file(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

// ---------- /ping /status /guard ----------

/// GET /ping: {"ok":true,"app":"SenzSpace","version":...,"build":...}.
pub fn ping_json(version: &str, build: i64) -> String {
    json!({"ok": true, "app": "SenzSpace", "version": version, "build": build}).to_string()
}

/// Field guard yang sama di /status dan /guard (cermin `putGuardFields`).
/// `guard_state_json`: isi guard-state.json (None = tidak ada / rusak).
/// `heartbeat_ms`: isi file guard-heartbeat (0 = tidak ada).
/// `mem_avail_mb`/`mem_low`: dari ActivityManager (Kotlin).
#[allow(clippy::too_many_arguments)]
pub fn guard_fields_json(
    guard_state_json: Option<&str>,
    heartbeat_ms: i64,
    mem_avail_mb: i64,
    mem_low: bool,
    now_ms: i64,
) -> Value {
    let state: Value = guard_state_json
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null);
    let heartbeat_age_sec = if heartbeat_ms > 0 {
        ((now_ms - heartbeat_ms) / 1000).max(0)
    } else {
        -1
    };
    let revive_queue = match state.get("revive_queue") {
        Some(Value::Array(a)) => Value::Array(a.clone()),
        _ => json!([]),
    };
    json!({
        "mem_avail_mb": mem_avail_mb,
        "mem_low": mem_low,
        "guard_heartbeat_age_sec": heartbeat_age_sec,
        "shed_count": opt_int(&state, "shed_count", 0),
        "last_shed_ms": opt_long(&state, "last_shed_ms", 0),
        "shed_confirmed_count": opt_int(&state, "shed_confirmed_count", 0),
        "shed_refused_count": opt_int(&state, "shed_refused_count", 0),
        "revive_queue": revive_queue,
        "revive_count": opt_int(&state, "revive_count", 0),
        "last_revive_ms": opt_long(&state, "last_revive_ms", 0),
    })
}

/// GET /status: app/version/build/overlay/live_interval + field guard
/// + array spaces (JSON string dari `spaces_json`).
pub fn status_json(
    version: &str,
    build: i64,
    overlay_permission: bool,
    live_interval_ms: i64,
    guard_fields: Value,
    spaces: Value,
) -> String {
    let mut obj = json!({
        "app": "SenzSpace",
        "version": version,
        "build": build,
        "overlay_permission": overlay_permission,
        "live_interval_ms": live_interval_ms,
        "spaces": spaces,
    });
    if let Value::Object(map) = &mut obj {
        if let Value::Object(gf) = guard_fields {
            for (k, v) in gf {
                map.insert(k, v);
            }
        }
    }
    obj.to_string()
}

/// GET /guard: field guard + peta fgs (JSON object string dari
/// guard-state.json, atau {} bila tidak ada).
pub fn guard_json(guard_fields: Value, fgs_json: Option<&str>) -> String {
    let fgs: Value = fgs_json
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .filter(Value::is_object)
        .unwrap_or(json!({}));
    let mut obj = guard_fields;
    if let Value::Object(map) = &mut obj {
        map.insert("fgs".to_string(), fgs);
    }
    obj.to_string()
}

// ---------- /spaces ----------

/// Satu entri /spaces (cermin `spaceJsonList`).
/// - `root`: root FileStore; `files_dir`: filesDir internal.
/// - `procs_csv`: suffix proses hidup, pisah koma (dari
///   liveProcessNames Kotlin, sudah dipotong prefix paket).
/// - `fgs_json`: objek "fgs" guard-state.json (None = tidak ada).
/// - `frozen_csv`: suffix yang dibekukan LiveFreeze, pisah koma.
pub fn spaces_json(
    root: &Path,
    files_dir: &Path,
    registry_json: &str,
    procs_csv: &str,
    fgs_json: Option<&str>,
    frozen_csv: &str,
    now_ms: i64,
) -> Value {
    let registry: Value = match serde_json::from_str(registry_json) {
        Ok(v) => v,
        Err(_) => return json!([]),
    };
    let entries = match registry.as_array() {
        Some(a) => a,
        None => return json!([]),
    };
    let procs: Vec<&str> = procs_csv.split(',').filter(|s| !s.is_empty()).collect();
    let fgs: Value = fgs_json
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null);
    let frozen: Vec<&str> = frozen_csv.split(',').filter(|s| !s.is_empty()).collect();
    let mut out = Vec::new();
    for item in entries {
        let slot = opt_int(item, "slot", -1);
        let suffix = crate::slot_registry::suffix_for_slot(slot);
        let thumb = file_store::live_thumb_file(root, &suffix);
        let thumb_age_sec = match std::fs::metadata(&thumb) {
            Ok(md) => {
                let m = md
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                (now_ms - m) / 1000
            }
            Err(_) => -1,
        };
        let live_parts = read_text_file(&file_store::live_status_file(root, &suffix))
            .map(|s| s.trim().to_string());
        let parts: Vec<&str> = live_parts
            .as_deref()
            .map(|s| s.split('|').collect())
            .unwrap_or_default();
        let parse_part = |i: usize| -> i64 {
            parts
                .get(i)
                .and_then(|p| p.parse::<i64>().ok())
                .unwrap_or(0)
        };
        let snap_stuck_ms = read_long_file(&file_store::snap_stuck_file(root, &suffix));
        let newest = file_store::newest_file(root, &suffix);
        let last_file = match newest {
            Some(f) => json!({"name": f.name, "modified": f.modified}),
            None => Value::Null,
        };
        let limit = match crate::space_status::read_limit(files_dir, &suffix) {
            Some(s) => Value::String(s),
            None => Value::Null,
        };
        out.push(json!({
            "slot": slot,
            "name": opt_string(item, "name"),
            "color": opt_string(item, "color"),
            "url": opt_string(item, "url"),
            "preset": opt_bool(item, "preset", false),
            "logged_in": crate::space_status::read_login(files_dir, &suffix),
            "limit": limit,
            "frozen": frozen.contains(&suffix.as_str()),
            "process_alive": procs.contains(&suffix.as_str()),
            "files": file_store::count(root, &suffix),
            "thumb_age_sec": thumb_age_sec,
            "last_alive_ms": parse_part(0),
            "last_dom_ms": parse_part(1),
            "last_pixel_ms": parse_part(2),
            "snapshot_stuck_ms": snap_stuck_ms,
            "fgs": opt_bool(&fgs, &suffix, false),
            "last_file": last_file,
        }));
    }
    Value::Array(out)
}

// ---------- /page + status file ----------

/// GET /page: perkaya isi api-page-<suffix>.json dengan ageSec + stale
/// (cermin handler /page). `content`: None = file tidak ada.
/// ageSec = ((now - updated)/1000).coerceAtLeast(0); stale = ageSec > 120.
pub fn page_enrich(content: Option<&str>, now_ms: i64) -> ApiResponse {
    let text = match content {
        None => return ok_json(json!({"status": "none"}).to_string()),
        Some(t) => t,
    };
    let mut obj: Value = match serde_json::from_str(text) {
        Ok(v @ Value::Object(_)) => v,
        _ => return ok_json(json!({"status": "unreadable"}).to_string()),
    };
    let updated = opt_long(&obj, "updated", 0);
    let age_sec = ((now_ms - updated) / 1000).max(0);
    if let Value::Object(map) = &mut obj {
        map.insert("ageSec".to_string(), json!(age_sec));
        map.insert("stale".to_string(), json!(age_sec > 120));
    }
    ok_json(obj.to_string())
}

/// Baca file status eksekutor (api-prompt/tts/ttsrecord/studio):
/// tidak ada -> {"status":"none"}; bukan JSON object -> {"status":"unreadable"};
/// selain itu isi file apa adanya (di-serialisasi ulang).
pub fn status_file_read(content: Option<&str>) -> ApiResponse {
    let text = match content {
        None => return ok_json(json!({"status": "none"}).to_string()),
        Some(t) => t,
    };
    match serde_json::from_str::<Value>(text) {
        Ok(v @ Value::Object(_)) => ok_json(v.to_string()),
        _ => ok_json(json!({"status": "unreadable"}).to_string()),
    }
}

/// JSON file status awal "queued" (cermin write*Status):
/// {status, detail, updated} + "file" bila diisi (tts-record).
pub fn status_file_new(status: &str, detail: &str, updated_ms: i64, file: Option<&str>) -> String {
    let mut obj = json!({"status": status, "detail": detail, "updated": updated_ms});
    if let (Some(f), Value::Object(map)) = (file, &mut obj) {
        if !f.is_empty() {
            map.insert("file".to_string(), json!(f));
        }
    }
    obj.to_string()
}

// ---------- shed / guard ----------

/// Keadaan target shed (cermin `shedTargetState`): `live` = proses
/// Space hidup; `foreground` = importance FOREGROUND/VISIBLE;
/// `marker_ms` = isi shed-<suffix>.json (0 = tidak ada).
/// Marker segar: > 0 dan (now - marker) <= 600_000 (10 mnt).
pub fn shed_target_state(
    live: bool,
    foreground: bool,
    marker_ms: i64,
    now_ms: i64,
) -> &'static str {
    if !live {
        if marker_ms > 0 && now_ms - marker_ms <= 600_000 {
            "already-shed"
        } else {
            "dead"
        }
    } else if foreground {
        "foreground"
    } else {
        "background"
    }
}

/// Balasan POST /guard per keadaan target (cermin handler /guard).
pub fn guard_shed_response(state: &str, slot: i32) -> ApiResponse {
    let body = match state {
        "foreground" => {
            json!({"action": "shed", "slot": slot, "sent": false, "landed": false, "reason": "foreground-refused"})
        }
        "dead" => {
            json!({"action": "shed", "slot": slot, "sent": false, "landed": false, "reason": "dead-activity"})
        }
        "already-shed" => {
            json!({"action": "shed", "slot": slot, "sent": false, "landed": true, "reason": "confirmed"})
        }
        _ => {
            json!({"action": "shed", "slot": slot, "sent": true, "landed": "unknown", "reason": "sent-awaiting-confirmation"})
        }
    };
    ok_json(body.to_string())
}

// ---------- validator rute POST ----------

/// POST /open: {slot, clearData?, splitWith?}.
/// splitWith: ada (walau null) -> optInt (default -1); tidak ada -> null.
pub fn validate_open(body: &str, registry_json: &str) -> String {
    let req = match parse_body_json(body) {
        Ok(v) => v,
        Err(_) => return parse_fail_envelope(),
    };
    let slot = opt_int(&req, "slot", -1);
    let entry = match find_entry(registry_json, slot) {
        Some(e) => e,
        None => return fail_envelope(404, &format!("no Space on slot {}", slot)),
    };
    let _ = entry;
    let visible = match visible_value(&req) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let split_with = if has_key(&req, "splitWith") {
        Value::from(opt_int(&req, "splitWith", -1))
    } else {
        Value::Null
    };
    json!({"ok": true, "slot": slot, "clearData": opt_bool(&req, "clearData", false), "splitWith": split_with, "visible": visible}).to_string()
}

/// POST /guard: {action, slot}. Keadaan target dihitung Kotlin
/// (live/foreground/marker) lalu `guard_shed_response` membangun balasannya.
pub fn validate_guard(body: &str, registry_json: &str) -> String {
    let req = match parse_body_json(body) {
        Ok(v) => v,
        Err(_) => return parse_fail_envelope(),
    };
    let action = opt_string(&req, "action");
    if action != "shed" {
        return fail_envelope(400, &format!("action tidak dikenal: {}", action));
    }
    let slot = opt_int(&req, "slot", -1);
    if find_entry(registry_json, slot).is_none() {
        return fail_envelope(404, &format!("no Space on slot {}", slot));
    }
    json!({"ok": true, "slot": slot, "action": "shed"}).to_string()
}

/// Validasi query /upload (SEBELUM satu byte body dibaca):
/// folder default "_inbox"; folder harus di FILE_KEYS; nama harus
/// `isSafeFileName`. Pesan persis `handleUpload`.
pub fn validate_upload_query(folder: &str, name: &str) -> Result<(String, String), ApiResponse> {
    let folder = if folder.is_empty() {
        "_inbox".to_string()
    } else {
        folder.to_string()
    };
    if !is_file_key(&folder) {
        return Err(err(400, "folder tidak diizinkan"));
    }
    if !file_store::is_safe_file_name(name) {
        return Err(err(400, "nama file tidak valid"));
    }
    Ok((folder, name.to_string()))
}

/// Balasan sukses /upload: {"uploaded": nama-final, "folder": ..., "size": ...}.
pub fn upload_success_json(name: &str, folder: &str, size: i64) -> String {
    json!({"uploaded": name, "folder": folder, "size": size}).to_string()
}

/// POST /stage: {space, path, move?} — validasi saja (eksekusi copy/
/// move + balasan di `stage_execute`).
pub fn validate_stage(body: &str) -> Result<(String, String, bool), String> {
    let req = match parse_body_json(body) {
        Ok(v) => v,
        Err(_) => return Err(parse_fail_envelope()),
    };
    let space = opt_string(&req, "space");
    let path = opt_string(&req, "path");
    if crate::jsonx::is_blank_java(&space) || crate::jsonx::is_blank_java(&path) {
        return Err(fail_envelope(400, "space + path wajib diisi"));
    }
    Ok((space, path, opt_bool(&req, "move", false)))
}

/// Eksekusi POST /stage penuh (cermin handler): resolve + sudah-di-_inbox
/// + copy/move + balasan. `root`: root FileStore.
pub fn stage_execute(root: &Path, space: &str, path: &str, move_: bool) -> ApiResponse {
    let src = match resolve_file(root, space, path, false) {
        Some(f) if f.is_file() => f,
        _ => return err(404, &format!("file tidak ketemu: {}", path)),
    };
    let inbox_dir = file_store::folder_dir(root, "_inbox");
    let parent = src.parent().map(|p| p.to_path_buf());
    if parent.as_deref() == Some(inbox_dir.as_path()) {
        let size = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
        return ok_json(
            json!({"staged": file_store::file_name(&src), "folder": "_inbox", "size": size, "moved": false, "already_staged": true}).to_string(),
        );
    }
    let staged = if move_ {
        file_store::move_file(root, &src, "_inbox")
    } else {
        file_store::copy_file(root, &src, "_inbox")
    };
    match staged {
        Some(dest) => {
            let size = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
            ok_json(
                json!({"staged": file_store::file_name(&dest), "folder": "_inbox", "size": size, "moved": move_}).to_string(),
            )
        }
        None => err(500, "gagal menyalin file ke _inbox"),
    }
}

/// POST /delete: validasi (cermin handler) — parse-fail dikembalikan
/// sebagai envelope agar Kotlin bisa jatuh ke validasi legacy.
pub fn validate_delete(body: &str) -> Result<(String, String), String> {
    let req = match parse_body_json(body) {
        Ok(v) => v,
        Err(_) => return Err(parse_fail_envelope()),
    };
    let space = opt_string(&req, "space");
    let path = opt_string(&req, "path");
    if crate::jsonx::is_blank_java(&space) || crate::jsonx::is_blank_java(&path) {
        return Err(fail_envelope(400, "space + path wajib diisi"));
    }
    Ok((space, path))
}

/// Eksekusi POST /delete (cermin handler): resolve + root folder
/// TIDAK BOLEH dihapus (canonical target == canonical base) + hapus.
pub fn delete_execute(root: &Path, space: &str, path: &str) -> ApiResponse {
    let target = match resolve_file(root, space, path, false) {
        Some(f) if f.exists() => f,
        _ => return err(404, &format!("file tidak ketemu: {}", path)),
    };
    let base = file_store::folder_dir(root, space);
    let base_canon = file_store::java_canonical(&base);
    let target_canon = file_store::java_canonical(&target);
    if target_canon == base_canon {
        return err(400, "tidak boleh menghapus folder itu sendiri");
    }
    if !file_store::delete_file(root, &target) {
        return err(500, &format!("gagal menghapus: {}", path));
    }
    ok_json(json!({"deleted": file_store::file_name(&target), "space": space}).to_string())
}

/// POST /prompt: validasi penuh (cermin handler).
/// Urutan: slot ada? -> teks (blank / >50000 UTF-16) -> url
/// (https://claude.ai/...) -> tiap file ada di _inbox.
pub fn validate_prompt(body: &str, registry_json: &str, root: &Path) -> String {
    let req = match parse_body_json(body) {
        Ok(v) => v,
        Err(_) => return parse_fail_envelope(),
    };
    let slot = opt_int(&req, "slot", -1);
    if find_entry(registry_json, slot).is_none() {
        return fail_envelope(404, &format!("no Space on slot {}", slot));
    }
    let visible = match visible_value(&req) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let text = opt_string(&req, "text");
    if crate::jsonx::is_blank_java(&text) || utf16_len(&text) > 50000 {
        return fail_envelope(400, "teks kosong / terlalu panjang");
    }
    let url_raw = opt_string(&req, "url");
    let url = if crate::jsonx::is_blank_java(&url_raw) {
        None
    } else {
        Some(url_raw.clone())
    };
    let project_raw = opt_string(&req, "project");
    let project = if crate::jsonx::is_blank_java(&project_raw) {
        None
    } else {
        Some(project_raw.clone())
    };
    if let Some(u) = &url {
        if !u.starts_with("https://claude.ai/") {
            return fail_envelope(400, "url harus https://claude.ai/...");
        }
    }
    let mut files: Vec<String> = Vec::new();
    if let Some(arr) = opt_array(&req, "files") {
        for i in 0..arr.len() {
            let name = array_opt_string(arr, i, "");
            let f = resolve_file(root, "_inbox", &name, false);
            match f {
                Some(p) if p.is_file() => files.push(name),
                _ => return fail_envelope(404, &format!("file _inbox tidak ketemu: {}", name)),
            }
        }
    }
    json!({"ok": true, "slot": slot, "text": text, "url": url, "project": project, "files": files, "visible": visible})
        .to_string()
}

/// POST /tts: validasi penuh (cermin handler). Slot default 7.
/// voice/model/speaker: blank -> default.
pub fn validate_tts(body: &str, registry_json: &str) -> String {
    let req = match parse_body_json(body) {
        Ok(v) => v,
        Err(_) => return parse_fail_envelope(),
    };
    let slot = opt_int(&req, "slot", 7);
    if find_entry(registry_json, slot).is_none() {
        return fail_envelope(404, &format!("no Space on slot {}", slot));
    }
    let visible = match visible_value(&req) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let script = opt_string(&req, "script");
    if crate::jsonx::is_blank_java(&script) || utf16_len(&script) > 50000 {
        return fail_envelope(400, "naskah kosong / terlalu panjang");
    }
    let blank_to_default = |key: &str, default: &str| -> String {
        let v = opt_string(&req, key);
        if crate::jsonx::is_blank_java(&v) {
            default.to_string()
        } else {
            v
        }
    };
    let voice = blank_to_default("voice", DEFAULT_VOICE);
    let model = blank_to_default("model", DEFAULT_TTS_MODEL);
    let speaker = blank_to_default("speaker", DEFAULT_TTS_SPEAKER);
    let url_raw = opt_string(&req, "url");
    let url = if crate::jsonx::is_blank_java(&url_raw) {
        None
    } else {
        Some(url_raw.clone())
    };
    if let Some(u) = &url {
        if !u.starts_with("https://aistudio.google.com/") {
            return fail_envelope(400, "url harus https://aistudio.google.com/...");
        }
    }
    json!({"ok": true, "slot": slot, "script": script, "voice": voice, "model": model, "speaker": speaker, "url": url, "visible": visible}).to_string()
}

/// POST /tts-record: validasi penuh (cermin handler). Slot default 7;
/// host entry HARUS aistudio.google.com (berbasis host, bukan nomor).
/// `now_ms` dipakai bila nama file kosong (default tts-record-...).
pub fn validate_tts_record(body: &str, registry_json: &str, now_ms: i64) -> String {
    let req = match parse_body_json(body) {
        Ok(v) => v,
        Err(_) => return parse_fail_envelope(),
    };
    let slot = opt_int(&req, "slot", 7);
    let entry = match find_entry(registry_json, slot) {
        Some(e) => e,
        None => return fail_envelope(404, &format!("no Space on slot {}", slot)),
    };
    let own_host = uri_host(&entry.url);
    if own_host != "aistudio.google.com" {
        return fail_envelope(
            400,
            &format!("slot {} bukan AI Studio (host: {})", slot, own_host),
        );
    }
    let visible = match visible_value(&req) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let file = sanitize_record_file_name(&opt_string(&req, "file"), slot, now_ms);
    json!({"ok": true, "slot": slot, "file": file, "visible": visible}).to_string()
}

/// POST /studio: validasi penuh (cermin handler). Slot default -1;
/// host entry HARUS studio.youtube.com; action dashboard/videos/upload.
/// Upload: file wajib + ada di _inbox; title 1..100 (UTF-16);
/// description <= 5000; schedule "now" atau YYYY-MM-DD HH:MM.
pub fn validate_studio(body: &str, registry_json: &str, root: &Path) -> String {
    let req = match parse_body_json(body) {
        Ok(v) => v,
        Err(_) => return parse_fail_envelope(),
    };
    let slot = opt_int(&req, "slot", -1);
    let entry = match find_entry(registry_json, slot) {
        Some(e) => e,
        None => return fail_envelope(404, &format!("no Space on slot {}", slot)),
    };
    let own_host = uri_host(&entry.url);
    if own_host != "studio.youtube.com" {
        return fail_envelope(400, "Space ini bukan YouTube Studio");
    }
    let visible = match visible_value(&req) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let action = opt_string(&req, "action");
    if action != "dashboard" && action != "videos" && action != "upload" {
        return fail_envelope(400, "action harus dashboard / videos / upload");
    }
    let mut file: Option<String> = None;
    let mut title = String::new();
    let mut description = String::new();
    let mut schedule = "now".to_string();
    if action == "upload" {
        let f = opt_string(&req, "file");
        if crate::jsonx::is_blank_java(&f) {
            return fail_envelope(400, "file wajib diisi (nama file di _inbox)");
        }
        match resolve_file(root, "_inbox", &f, false) {
            Some(p) if p.is_file() => file = Some(f),
            _ => return fail_envelope(404, &format!("file _inbox tidak ketemu: {}", f)),
        }
        title = opt_string(&req, "title");
        if crate::jsonx::is_blank_java(&title) || utf16_len(&title) > 100 {
            return fail_envelope(400, "title wajib diisi (maks 100 karakter)");
        }
        description = opt_string(&req, "description");
        if utf16_len(&description) > 5000 {
            return fail_envelope(400, "description terlalu panjang (maks 5000)");
        }
        let s = opt_string(&req, "schedule");
        schedule = if crate::jsonx::is_blank_java(&s) {
            "now".to_string()
        } else {
            s
        };
        if schedule != "now" && !valid_schedule(&schedule) {
            return fail_envelope(400, "schedule harus 'now' atau 'YYYY-MM-DD HH:MM'");
        }
    }
    json!({"ok": true, "slot": slot, "action": action, "file": file, "title": title, "description": description, "schedule": schedule, "visible": visible}).to_string()
}

/// Regex `^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$` (Kotlin `Regex.matches` =
/// cocok penuh) — dicek manual tanpa crate regex.
pub fn valid_schedule(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 16 {
        return false;
    }
    for (i, &c) in b.iter().enumerate() {
        match i {
            4 | 7 => {
                if c != b'-' {
                    return false;
                }
            }
            10 => {
                if c != b' ' {
                    return false;
                }
            }
            13 => {
                if c != b':' {
                    return false;
                }
            }
            _ => {
                if !c.is_ascii_digit() {
                    return false;
                }
            }
        }
    }
    true
}

/// POST /navigate: validasi penuh (cermin handler). URL HARUS
/// "https://" + host sama dengan host entry.url.
pub fn validate_navigate(body: &str, registry_json: &str) -> String {
    let req = match parse_body_json(body) {
        Ok(v) => v,
        Err(_) => return parse_fail_envelope(),
    };
    let slot = opt_int(&req, "slot", -1);
    let entry = match find_entry(registry_json, slot) {
        Some(e) => e,
        None => return fail_envelope(404, &format!("no Space on slot {}", slot)),
    };
    let visible = match visible_value(&req) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let url = opt_string(&req, "url");
    let want_host = uri_host(&url);
    let own_host = uri_host(&entry.url);
    if !url.starts_with("https://") || want_host.is_empty() || want_host != own_host {
        return fail_envelope(400, "url harus https://<situs Space ini>/...");
    }
    json!({"ok": true, "slot": slot, "url": url, "visible": visible}).to_string()
}

/// POST /freeze: validasi penuh (cermin handler).
pub fn validate_freeze(body: &str, registry_json: &str) -> String {
    let req = match parse_body_json(body) {
        Ok(v) => v,
        Err(_) => return parse_fail_envelope(),
    };
    let slot = opt_int(&req, "slot", -1);
    if find_entry(registry_json, slot).is_none() {
        return fail_envelope(404, &format!("no Space on slot {}", slot));
    }
    let frozen = opt_bool(&req, "frozen", false);
    json!({"ok": true, "slot": slot, "frozen": frozen}).to_string()
}

// ---------- balasan 200/202 tugas ----------

/// Balasan /open: foreground/overlay -> 200 visible:true (+ "via":
/// "overlay" bila overlay tanpa visible); background -> 202
/// visible:false + needs_tap + note.
/// v0.1.88: `background` (tugas diminta `visible:false`, Space
/// hangat) -> 200 visible:false + note background, TANPA needs_tap
/// (tidak ada yang perlu diketuk — tugas tidak butuh layar).
pub fn open_response(name: &str, slot: i32, visible: bool, overlay: bool, background: bool) -> ApiResponse {
    if background {
        return ok_json(
            json!({"opened": name, "slot": slot, "visible": false, "note": BG_NOTE_OPEN}).to_string(),
        );
    }
    if visible || overlay {
        let mut obj = json!({"opened": name, "slot": slot, "visible": true});
        if overlay && !visible {
            if let Value::Object(map) = &mut obj {
                map.insert("via".to_string(), json!("overlay"));
            }
        }
        ok_json(obj.to_string())
    } else {
        ok_json_status(
            202,
            json!({"opened": name, "slot": slot, "visible": false, "needs_tap": true, "note": format!("app di background — ketuk notifikasi 'Buka {}' untuk menampilkan Space", name)}).to_string(),
        )
    }
}

/// Balasan /navigate: bentuk sama dengan /open, kunci "navigated".
/// v0.1.88: `background` -> 200 visible:false + note background.
pub fn navigate_response(
    name: &str,
    slot: i32,
    url: &str,
    visible: bool,
    overlay: bool,
    background: bool,
) -> ApiResponse {
    if background {
        return ok_json(
            json!({"navigated": name, "slot": slot, "url": url, "visible": false, "note": BG_NOTE}).to_string(),
        );
    }
    if visible || overlay {
        let mut obj = json!({"navigated": name, "slot": slot, "url": url, "visible": true});
        if overlay && !visible {
            if let Value::Object(map) = &mut obj {
                map.insert("via".to_string(), json!("overlay"));
            }
        }
        ok_json(obj.to_string())
    } else {
        ok_json_status(
            202,
            json!({"navigated": name, "slot": slot, "url": url, "visible": false, "needs_tap": true, "note": format!("app di background — ketuk notifikasi 'Buka {}' untuk menampilkan Space", name)}).to_string(),
        )
    }
}

/// Balasan 202 /prompt dan /tts (bentuk sama; /prompt membawa "files").
/// "visible" di JSON = (visible || overlay) seperti Kotlin.
/// v0.1.88: `background` -> 202 visible:false + note background,
/// TANPA needs_tap.
pub fn queued_response(
    name: &str,
    slot: i32,
    visible: bool,
    overlay: bool,
    files: Option<&[String]>,
    background: bool,
) -> ApiResponse {
    if background {
        let mut obj = json!({"queued": name, "slot": slot, "visible": false, "status": "queued", "note": BG_NOTE});
        if let Value::Object(map) = &mut obj {
            if let Some(f) = files {
                map.insert("files".to_string(), json!(f));
            }
        }
        return ok_json_status(202, obj.to_string());
    }
    let shown = visible || overlay;
    let mut obj = json!({"queued": name, "slot": slot, "visible": shown, "status": "queued"});
    if let Value::Object(map) = &mut obj {
        if shown {
            if overlay && !visible {
                map.insert("via".to_string(), json!("overlay"));
            }
        } else {
            map.insert("needs_tap".to_string(), json!(true));
            map.insert(
                "note".to_string(),
                json!("Tugas sedang berjalan di background — hasilnya dilaporkan setelah selesai (ketuk notifikasi kalau mau lihat)"),
            );
        }
        if let Some(f) = files {
            map.insert("files".to_string(), json!(f));
        }
    }
    ok_json_status(202, obj.to_string())
}

/// Balasan 202 /tts-record (kunci "recording":true + "file" + note khusus).
/// Tanpa nama Space (Kotlin tidak memasukkannya di rute ini).
/// v0.1.88: `background` -> 202 visible:false + note background.
pub fn tts_record_response(slot: i32, file: &str, visible: bool, overlay: bool, background: bool) -> ApiResponse {
    if background {
        return ok_json_status(
            202,
            json!({"recording": true, "slot": slot, "file": file, "visible": false, "status": "queued", "note": BG_NOTE}).to_string(),
        );
    }
    let shown = visible || overlay;
    let mut obj = if shown {
        json!({"recording": true, "slot": slot, "file": file, "visible": true, "status": "queued", "note": "rekaman berjalan di Space — cek /tts-record-status untuk nama + ukuran final"})
    } else {
        json!({"recording": true, "slot": slot, "file": file, "visible": false, "needs_tap": true, "status": "queued", "note": "Tugas sedang berjalan di background — hasilnya dilaporkan setelah selesai (ketuk notifikasi kalau mau lihat)"})
    };
    if shown && overlay && !visible {
        if let Value::Object(map) = &mut obj {
            map.insert("via".to_string(), json!("overlay"));
        }
    }
    ok_json_status(202, obj.to_string())
}

/// Balasan 202 /studio (membawa "action").
/// v0.1.88: `background` -> 202 visible:false + note background.
pub fn studio_response(
    name: &str,
    slot: i32,
    action: &str,
    visible: bool,
    overlay: bool,
    background: bool,
) -> ApiResponse {
    if background {
        return ok_json_status(
            202,
            json!({"queued": name, "slot": slot, "action": action, "visible": false, "status": "queued", "note": BG_NOTE}).to_string(),
        );
    }
    let mut obj = json!({"queued": name, "slot": slot, "action": action, "visible": visible || overlay, "status": "queued"});
    if let Value::Object(map) = &mut obj {
        if overlay && !visible {
            map.insert("via".to_string(), json!("overlay"));
        }
        if !visible && !overlay {
            map.insert("visible".to_string(), json!(false));
            map.insert("needs_tap".to_string(), json!(true));
            map.insert(
                "note".to_string(),
                json!("Tugas sedang berjalan di background — hasilnya dilaporkan setelah selesai (ketuk notifikasi kalau mau lihat)"),
            );
        }
    }
    ok_json_status(202, obj.to_string())
}

/// Balasan /freeze: {"slot":N,"frozen":bool}.
pub fn freeze_response(slot: i32, frozen: bool) -> ApiResponse {
    ok_json(json!({"slot": slot, "frozen": frozen}).to_string())
}

// ---------- GET /files /download /thumb ----------

/// GET /files: {space, path?} -> {"entries":[{name,dir,size,modified}]}.
/// Entri: folder dulu (nama A-Z tanpa peduli huruf), lalu file terbaru dulu.
pub fn files_response(root: &Path, space: &str, rel: &str) -> ApiResponse {
    let dir = match resolve_file(root, space, rel, true) {
        Some(d) => d,
        None => return err(404, "folder tidak ketemu"),
    };
    let entries = file_store::list_entries(&dir);
    let arr: Vec<Value> = entries
        .iter()
        .map(|f| json!({"name": f.name, "dir": f.dir, "size": f.size, "modified": f.modified}))
        .collect();
    ok_json(json!({"entries": arr}).to_string())
}

/// GET /download: info head untuk streaming Kotlin (file TIDAK dibaca
/// ke memori di sini). None -> 404 "file tidak ketemu".
pub struct DownloadHead {
    pub path: PathBuf,
    pub size: u64,
    pub mime: String,
    pub disposition: String,
}

pub fn download_head(root: &Path, space: &str, rel: &str) -> Result<DownloadHead, ApiResponse> {
    let file = match resolve_file(root, space, rel, false) {
        Some(f) if f.is_file() => f,
        _ => return Err(err(404, "file tidak ketemu")),
    };
    let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    let name = file_store::file_name(&file);
    Ok(DownloadHead {
        path: file.clone(),
        size,
        mime: file_store::mime_type(&name),
        disposition: crate::api_http::download_disposition(&name),
    })
}

/// GET /thumb: suffix harus suffix Space dikenal; file WAJIB di bawah
/// _live (canonical). None -> 404 "thumbnail tidak ada".
pub fn thumb_path(root: &Path, suffix: &str) -> Option<PathBuf> {
    if !known_suffixes().iter().any(|s| s == suffix) {
        return None;
    }
    let file = file_store::live_thumb_file(root, suffix);
    let live_canon = file_store::java_canonical(&file_store::live_dir(root));
    let file_canon = file_store::java_canonical(&file);
    let live_s = live_canon.to_string_lossy().into_owned();
    let file_s = file_canon.to_string_lossy().into_owned();
    if live_s.is_empty() || (file_s != live_s && !file_s.starts_with(&format!("{}/", live_s))) {
        return None;
    }
    if !file.exists() {
        return None;
    }
    Some(file)
}

// ---------- util ----------

/// Sanitasi nama rekaman (cermin `sanitizeRecordFileName` ApiServer +
/// BrowserActivity): buang direktori, paksa .webm, default
/// "tts-record-<slot>-<epoch>.webm".
pub fn sanitize_record_file_name(raw: &str, slot: i32, now_ms: i64) -> String {
    let base = kotlin_trim(raw);
    let base = base.rsplit('/').next().unwrap_or(base);
    let base = base.rsplit('\\').next().unwrap_or(base);
    if base.is_empty() {
        return format!("tts-record-{}-{}.webm", slot, now_ms);
    }
    let no_ext = match base.rfind('.') {
        Some(idx) => &base[..idx],
        None => base,
    };
    let cleaned: String = no_ext
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == ' ' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let no_ext = if cleaned.is_empty() {
        format!("tts-record-{}", slot)
    } else {
        cleaned
    };
    format!("{}.webm", no_ext)
}

/// Nama file status watchPickup per jenis tugas.
pub fn watch_pickup_file(kind: &str, suffix: &str) -> String {
    match kind {
        "prompt" => format!("api-prompt-{}.json", suffix),
        "tts" => format!("api-tts-{}.json", suffix),
        "ttsrecord" => format!("api-ttsrecord-{}.json", suffix),
        _ => format!("api-studio-{}.json", suffix),
    }
}

/// Alasan gagal-jujur watchPickup (verbatim Kotlin).
pub fn watch_pickup_reason(overlay: bool) -> &'static str {
    if !overlay {
        "Space tidak tampil dalam 60 detik — izin 'Tampil di atas aplikasi lain' belum diberikan. Buka SenzSpace → Pengaturan → API Kontrol → 'Beri izin', lalu kirim ulang tugasnya."
    } else {
        "Space tidak tampil dalam 60 detik walau izin overlay sudah ada — activity Space kemungkinan dimatikan Android (tekanan RAM) dan launch gagal. Buka Space sekali, lalu kirim ulang tugasnya."
    }
}

/// WatchPickup gagal bila status masih "queued" dengan timestamp YANG SAMA.
pub fn watch_pickup_should_fail(status: &str, updated: i64, queued_at: i64) -> bool {
    status == "queued" && updated == queued_at
}

// ---------- tugas background `visible:false` (v0.1.88) ----------

/// Note balasan tugas background: jalan tanpa ambil layar.
pub const BG_NOTE: &str = "Tugas berjalan di background — layar tidak diambil";
/// Note /open background: tidak ada yang dijalankan, Space sudah hangat.
pub const BG_NOTE_OPEN: &str = "Space sudah hangat — tetap di background, layar tidak diambil";
/// Alasan gagal-jujur bila tugas `visible:false` ditujukan ke Space
/// mati — WebView tidak ada tanpa activity, jadi eksekusi tidak
/// mungkin tanpa tampil. Dipakai status file + balasan 409 + alasan
/// watchPickup jalur background.
pub const SPACE_COLD_REASON: &str = "Space mati — visible:false tidak bisa memanaskan tanpa ambil layar; panaskan sekali dengan visible:true atau buka manual";

pub fn space_cold_reason() -> &'static str {
    SPACE_COLD_REASON
}

/// Alasan gagal-jujur watchPickup jalur background: Space hangat saat
/// dicek tapi tidak mengambil tugas dalam 60 detik.
pub fn watch_pickup_reason_bg() -> &'static str {
    "Space tidak mengambil tugas dalam 60 detik — visible:false tidak bisa memanaskan tanpa ambil layar; panaskan sekali dengan visible:true atau buka manual"
}

/// Space hangat = proses hidup DAN detak live < 30 dtk (aturan API 35:
/// detak >30 dtk = Space tidak berjalan). `last_alive_ms` = kolom
/// pertama file _live/<suffix>-status.txt (0 bila tidak ada).
pub fn space_is_warm(process_alive: bool, last_alive_ms: i64, now_ms: i64) -> bool {
    process_alive && last_alive_ms > 0 && (now_ms - last_alive_ms) <= 30_000
}

/// `visible` input: tidak ada (atau null) -> true = perilaku lama;
/// ada -> HARUS boolean, bila bukan -> 400. `opt_bool` org.json
/// memaksa string "true"/angka jadi boolean — di sini ditolak supaya
/// pemanggil tidak salah kira.
pub fn visible_value(req: &Value) -> Result<bool, String> {
    match req.get("visible") {
        None | Some(Value::Null) => Ok(true),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(fail_envelope(400, "visible harus boolean (true/false)")),
    }
}

/// Satu baris log audit (cermin `logApiRequest`):
/// "<epoch-ms> <method> <path> <status> <port-remote>\n".
pub fn api_log_line(
    now_ms: i64,
    method: &str,
    path: &str,
    status: i32,
    remote_port: i64,
) -> String {
    format!(
        "{} {} {} {} {}\n",
        now_ms, method, path, status, remote_port
    )
}

/// Retensi log audit: file > 1 MB dihapus lalu mulai baru.
pub fn api_log_should_rotate(file_len: u64) -> bool {
    file_len > 1024 * 1024
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(1000);

    fn temp_root() -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let base =
            std::env::temp_dir().join(format!("senzspace-api-test-{}-{}", std::process::id(), n));
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }

    const REGISTRY: &str = r##"[{"slot":1,"name":"Claude 1","color":"#5B5BD6","url":"https://claude.ai","preset":true},{"slot":7,"name":"AI Studio","color":"#38BDF8","url":"https://aistudio.google.com/","preset":true},{"slot":9,"name":"YT Studio","color":"#A78BFA","url":"https://studio.youtube.com","preset":true}]"##;

    fn ok(v: &Value) -> bool {
        v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false)
    }

    fn parse_envelope(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn file_keys_tiga_puluh_enam() {
        assert_eq!(FILE_KEYS.len(), 36);
        assert!(is_file_key("space1"));
        assert!(is_file_key("space30"));
        assert!(is_file_key("_log-api"));
        assert!(!is_file_key("space7"));
        assert!(!is_file_key("space31"));
        assert!(!is_file_key(""));
        assert!(known_suffixes().contains(&"aistudio".to_string()));
        assert!(known_suffixes().contains(&"space30".to_string()));
        assert!(!known_suffixes().contains(&"space7".to_string()));
        assert_eq!(known_suffixes().len(), 30);
    }

    #[test]
    fn find_entry_dari_registry() {
        let e = find_entry(REGISTRY, 7).unwrap();
        assert_eq!(e.name, "AI Studio");
        assert_eq!(e.url, "https://aistudio.google.com/");
        assert!(find_entry(REGISTRY, 3).is_none());
        assert!(find_entry("bukan json", 1).is_none());
        assert!(find_entry("[]", 1).is_none());
    }

    #[test]
    fn resolve_file_menolak_traversal() {
        let base = temp_root();
        let root = base.join("SenzSpace");
        std::fs::create_dir_all(root.join("_inbox").join("sub")).unwrap();
        std::fs::write(root.join("_inbox").join("a.txt"), b"x").unwrap();
        std::fs::write(root.join("_inbox").join("sub").join("b.txt"), b"y").unwrap();
        assert!(resolve_file(&root, "_inbox", "a.txt", false).is_some());
        assert!(resolve_file(&root, "_inbox", "sub/b.txt", false).is_some());
        assert!(resolve_file(&root, "_inbox", "", true).is_some());
        assert!(resolve_file(&root, "_inbox", "sub", true).is_some());
        assert!(resolve_file(&root, "_inbox", "a.txt", true).is_none());
        assert!(resolve_file(&root, "_inbox", "tidak-ada.txt", false).is_none());
        assert!(resolve_file(&root, "_inbox", "../space1", false).is_none());
        assert!(resolve_file(&root, "_inbox", "sub/../../space1", false).is_none());
        assert!(resolve_file(&root, "tidak-ada", "a.txt", false).is_none());
        assert!(resolve_file(&root, "_inbox", "/etc/hostname", false).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn ping_status_guard_json() {
        let p: Value = serde_json::from_str(&ping_json("0.1.86", 91)).unwrap();
        assert_eq!(p["ok"], true);
        assert_eq!(p["app"], "SenzSpace");
        assert_eq!(p["version"], "0.1.86");
        assert_eq!(p["build"], 91);
        let gf = guard_fields_json(
            Some(
                r#"{"shed_count":9,"last_shed_ms":1000,"shed_confirmed_count":4,"shed_refused_count":2,"revive_queue":[3],"revive_count":1,"last_revive_ms":2000}"#,
            ),
            0,
            2275,
            false,
            now_ms(),
        );
        assert_eq!(gf["guard_heartbeat_age_sec"], -1);
        assert_eq!(gf["shed_count"], 9);
        assert_eq!(gf["revive_queue"], json!([3]));
        let gf2 = guard_fields_json(None, now_ms() - 5000, 100, true, now_ms());
        assert_eq!(gf2["guard_heartbeat_age_sec"], 5);
        assert_eq!(gf2["shed_count"], 0);
        assert_eq!(gf2["revive_queue"], json!([]));
        assert_eq!(gf2["mem_low"], true);
        let s: Value =
            serde_json::from_str(&status_json("0.1.86", 91, true, 2000, gf, json!([]))).unwrap();
        assert_eq!(s["overlay_permission"], true);
        assert_eq!(s["live_interval_ms"], 2000);
        assert_eq!(s["shed_count"], 9);
        let g: Value = serde_json::from_str(&guard_json(
            guard_fields_json(None, 0, 100, false, now_ms()),
            Some(r#"{"space1":true}"#),
        ))
        .unwrap();
        assert_eq!(g["fgs"]["space1"], true);
        let g2: Value = serde_json::from_str(&guard_json(
            guard_fields_json(None, 0, 100, false, now_ms()),
            None,
        ))
        .unwrap();
        assert_eq!(g2["fgs"], json!({}));
    }

    #[test]
    fn spaces_json_lengkap() {
        let base = temp_root();
        let root = base.join("SenzSpace");
        let files_dir = base.join("filesDir");
        file_store::ensure_visible(&root, &["space1".to_string()]);
        std::fs::create_dir_all(&files_dir).unwrap();
        std::fs::write(root.join("space1").join("baru.txt"), b"isi").unwrap();
        std::fs::write(file_store::live_thumb_file(&root, "space1"), b"jpg").unwrap();
        std::fs::write(file_store::live_status_file(&root, "space1"), "111|222|333").unwrap();
        std::fs::write(file_store::snap_stuck_file(&root, "space1"), "444").unwrap();
        std::fs::write(files_dir.join("space_space1.txt"), "1").unwrap();
        std::fs::write(files_dir.join("space_space1_limit.txt"), "10:30 PM").unwrap();
        let now = now_ms();
        let v = spaces_json(
            &root,
            &files_dir,
            REGISTRY,
            "space1,aistudio",
            Some(r#"{"space1":true,"aistudio":false}"#),
            "aistudio",
            now,
        );
        let arr = v.as_array().unwrap();
        assert_eq!(arr.len(), 3);
        let s1 = &arr[0];
        assert_eq!(s1["slot"], 1);
        assert_eq!(s1["logged_in"], true);
        assert_eq!(s1["limit"], "10:30 PM");
        assert_eq!(s1["frozen"], false);
        assert_eq!(s1["process_alive"], true);
        assert_eq!(s1["files"], 1);
        assert!(s1["thumb_age_sec"].as_i64().unwrap() >= 0);
        assert!(s1["thumb_age_sec"].as_i64().unwrap() < 60);
        assert_eq!(s1["last_alive_ms"], 111);
        assert_eq!(s1["last_dom_ms"], 222);
        assert_eq!(s1["last_pixel_ms"], 333);
        assert_eq!(s1["snapshot_stuck_ms"], 444);
        assert_eq!(s1["fgs"], true);
        assert_eq!(s1["last_file"]["name"], "baru.txt");
        let s7 = &arr[1];
        assert_eq!(s7["logged_in"], false);
        assert_eq!(s7["limit"], Value::Null);
        assert_eq!(s7["frozen"], true);
        assert_eq!(s7["process_alive"], true);
        assert_eq!(s7["thumb_age_sec"], -1);
        assert_eq!(s7["last_file"], Value::Null);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn page_enrich_dan_status_file() {
        let now = now_ms();
        let r = page_enrich(None, now);
        assert_eq!(r.body, r#"{"status":"none"}"#);
        let r = page_enrich(Some("bukan json"), now);
        assert_eq!(r.body, r#"{"status":"unreadable"}"#);
        let content = format!(
            r#"{{"url":"https://claude.ai/chat/x","updated":{}}}"#,
            now - 30_000
        );
        let r = page_enrich(Some(&content), now);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["ageSec"], 30);
        assert_eq!(v["stale"], false);
        let content = format!(r#"{{"updated":{}}}"#, now - 200_000);
        let r = page_enrich(Some(&content), now);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["ageSec"], 200);
        assert_eq!(v["stale"], true);
        // Tanpa "updated" -> 0 -> umur raksasa -> stale.
        let r = page_enrich(Some(r#"{"url":"x"}"#), now);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["stale"], true);
        let r = status_file_read(None);
        assert_eq!(r.body, r#"{"status":"none"}"#);
        let r = status_file_read(Some(r#"{"status":"done"}"#));
        assert_eq!(r.body, r#"{"status":"done"}"#);
        let r = status_file_read(Some("[1,2]"));
        assert_eq!(r.body, r#"{"status":"unreadable"}"#);
        let s = status_file_new(
            "queued",
            "menunggu Space tampil",
            12345,
            Some("rekaman.webm"),
        );
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["file"], "rekaman.webm");
        assert_eq!(v["updated"], 12345);
        let s = status_file_new("queued", "x", 1, None);
        let v: Value = serde_json::from_str(&s).unwrap();
        assert!(v.get("file").is_none());
    }

    #[test]
    fn shed_target_dan_respons() {
        assert_eq!(shed_target_state(false, false, 0, 1000), "dead");
        assert_eq!(shed_target_state(false, false, 500, 1000), "already-shed");
        assert_eq!(shed_target_state(false, false, 500, 700_000), "dead");
        assert_eq!(shed_target_state(true, true, 0, 1000), "foreground");
        assert_eq!(shed_target_state(true, false, 0, 1000), "background");
        let r = guard_shed_response("foreground", 3);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["sent"], false);
        assert_eq!(v["landed"], false);
        assert_eq!(v["reason"], "foreground-refused");
        let r = guard_shed_response("already-shed", 3);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["landed"], true);
        assert_eq!(v["reason"], "confirmed");
        let r = guard_shed_response("background", 3);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["sent"], true);
        assert_eq!(v["landed"], "unknown");
        assert_eq!(v["reason"], "sent-awaiting-confirmation");
    }

    #[test]
    fn validator_open_guard_freeze() {
        let v = parse_envelope(&validate_open(r#"{"slot":1}"#, REGISTRY));
        assert!(ok(&v));
        assert_eq!(v["clearData"], false);
        assert_eq!(v["splitWith"], Value::Null);
        let v = parse_envelope(&validate_open(
            r#"{"slot":1,"clearData":true,"splitWith":3}"#,
            REGISTRY,
        ));
        assert_eq!(v["splitWith"], 3);
        // splitWith null (ada) -> optInt -> -1.
        let v = parse_envelope(&validate_open(r#"{"slot":1,"splitWith":null}"#, REGISTRY));
        assert_eq!(v["splitWith"], -1);
        let v = parse_envelope(&validate_open(r#"{"slot":5}"#, REGISTRY));
        assert!(!ok(&v));
        assert_eq!(v["code"], 404);
        // JSON lenient org.json (single-quote) -> parse_fail (fallback Kotlin).
        let v = parse_envelope(&validate_open("{'slot': 1}", REGISTRY));
        assert_eq!(v["parse_fail"], true);
        let v = parse_envelope(&validate_guard(r#"{"action":"shed","slot":7}"#, REGISTRY));
        assert!(ok(&v));
        let v = parse_envelope(&validate_guard(r#"{"action":"hapus","slot":7}"#, REGISTRY));
        assert_eq!(v["code"], 400);
        assert_eq!(v["message"], "action tidak dikenal: hapus");
        let v = parse_envelope(&validate_freeze(r#"{"slot":9,"frozen":true}"#, REGISTRY));
        assert!(ok(&v));
        assert_eq!(v["frozen"], true);
        let v = parse_envelope(&validate_freeze(r#"{"slot":9}"#, REGISTRY));
        assert_eq!(v["frozen"], false);
    }

    #[test]
    fn validator_prompt() {
        let base = temp_root();
        let root = base.join("SenzSpace");
        file_store::ensure_visible(&root, &["space1".to_string()]);
        std::fs::write(root.join("_inbox").join("lamp.pdf"), b"x").unwrap();
        let v = parse_envelope(&validate_prompt(
            r#"{"slot":1,"text":"halo","files":["lamp.pdf"]}"#,
            REGISTRY,
            &root,
        ));
        assert!(ok(&v));
        assert_eq!(v["files"], json!(["lamp.pdf"]));
        assert_eq!(v["url"], Value::Null);
        let v = parse_envelope(&validate_prompt(
            r#"{"slot":1,"text":"halo","url":"https://claude.ai/project/abc","project":"SSR"}"#,
            REGISTRY,
            &root,
        ));
        assert!(ok(&v));
        assert_eq!(v["url"], "https://claude.ai/project/abc");
        assert_eq!(v["project"], "SSR");
        // Urutan: slot -> teks -> url -> file.
        let v = parse_envelope(&validate_prompt(
            r#"{"slot":99,"text":""}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["code"], 404);
        let v = parse_envelope(&validate_prompt(
            r#"{"slot":1,"text":"   "}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["message"], "teks kosong / terlalu panjang");
        let v = parse_envelope(&validate_prompt(
            &format!(r#"{{"slot":1,"text":"{}"}}"#, "x".repeat(50001)),
            REGISTRY,
            &root,
        ));
        assert_eq!(v["code"], 400);
        let v = parse_envelope(&validate_prompt(
            r#"{"slot":1,"text":"halo","url":"https://google.com"}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["message"], "url harus https://claude.ai/...");
        let v = parse_envelope(&validate_prompt(
            r#"{"slot":1,"text":"halo","url":"https://claude.ai"}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["code"], 400);
        let v = parse_envelope(&validate_prompt(
            r#"{"slot":1,"text":"halo","files":["hilang.pdf"]}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["code"], 404);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn validator_tts_dan_tts_record() {
        let v = parse_envelope(&validate_tts(r#"{"script":"halo"}"#, REGISTRY));
        assert!(ok(&v));
        assert_eq!(v["slot"], 7);
        assert_eq!(v["voice"], DEFAULT_VOICE);
        assert_eq!(v["model"], DEFAULT_TTS_MODEL);
        assert_eq!(v["speaker"], DEFAULT_TTS_SPEAKER);
        let v = parse_envelope(&validate_tts(
            r#"{"slot":7,"script":"x","voice":"  ","model":"M","speaker":"S","url":"https://aistudio.google.com/"}"#,
            REGISTRY,
        ));
        assert_eq!(v["voice"], DEFAULT_VOICE);
        assert_eq!(v["model"], "M");
        let v = parse_envelope(&validate_tts(r#"{"script":""}"#, REGISTRY));
        assert_eq!(v["message"], "naskah kosong / terlalu panjang");
        let v = parse_envelope(&validate_tts(
            r#"{"script":"x","url":"https://aistudio.google.com"}"#,
            REGISTRY,
        ));
        assert_eq!(v["code"], 400);
        let now = now_ms();
        let v = parse_envelope(&validate_tts_record(
            r#"{"file":"VO Nyamuk.webm"}"#,
            REGISTRY,
            now,
        ));
        assert!(ok(&v));
        assert_eq!(v["file"], "VO Nyamuk.webm");
        let v = parse_envelope(&validate_tts_record(r#"{"slot":1}"#, REGISTRY, now));
        assert_eq!(v["code"], 400);
        assert_eq!(v["message"], "slot 1 bukan AI Studio (host: claude.ai)");
        let v = parse_envelope(&validate_tts_record(r#"{"file":""}"#, REGISTRY, 123));
        assert_eq!(v["file"], "tts-record-7-123.webm");
    }

    #[test]
    fn validator_studio_dan_navigate() {
        let base = temp_root();
        let root = base.join("SenzSpace");
        file_store::ensure_visible(&root, &["space1".to_string()]);
        std::fs::write(root.join("_inbox").join("vid.mp4"), b"x").unwrap();
        let v = parse_envelope(&validate_studio(
            r#"{"slot":9,"action":"dashboard"}"#,
            REGISTRY,
            &root,
        ));
        assert!(ok(&v));
        assert_eq!(v["schedule"], "now");
        let v = parse_envelope(&validate_studio(
            r#"{"slot":9,"action":"upload","file":"vid.mp4","title":"Judul","schedule":"2026-12-01 09:00"}"#,
            REGISTRY,
            &root,
        ));
        assert!(ok(&v));
        assert_eq!(v["schedule"], "2026-12-01 09:00");
        let v = parse_envelope(&validate_studio(
            r#"{"slot":9,"action":"hapus"}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["message"], "action harus dashboard / videos / upload");
        let v = parse_envelope(&validate_studio(
            r#"{"slot":9,"action":"upload","file":"","title":"x"}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["message"], "file wajib diisi (nama file di _inbox)");
        let v = parse_envelope(&validate_studio(
            r#"{"slot":9,"action":"upload","file":"vid.mp4","title":""}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["message"], "title wajib diisi (maks 100 karakter)");
        let v = parse_envelope(&validate_studio(
            &format!(
                r#"{{"slot":9,"action":"upload","file":"vid.mp4","title":"x","description":"{}"}}"#,
                "y".repeat(5001)
            ),
            REGISTRY,
            &root,
        ));
        assert_eq!(v["message"], "description terlalu panjang (maks 5000)");
        let v = parse_envelope(&validate_studio(
            r#"{"slot":9,"action":"upload","file":"vid.mp4","title":"x","schedule":"besok"}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["message"], "schedule harus 'now' atau 'YYYY-MM-DD HH:MM'");
        let v = parse_envelope(&validate_studio(
            r#"{"slot":1,"action":"dashboard"}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["message"], "Space ini bukan YouTube Studio");
        let v = parse_envelope(&validate_navigate(
            r#"{"slot":1,"url":"https://claude.ai/chat/abc"}"#,
            REGISTRY,
        ));
        assert!(ok(&v));
        let v = parse_envelope(&validate_navigate(
            r#"{"slot":1,"url":"http://claude.ai/chat/abc"}"#,
            REGISTRY,
        ));
        assert_eq!(v["code"], 400);
        let v = parse_envelope(&validate_navigate(
            r#"{"slot":1,"url":"https://google.com"}"#,
            REGISTRY,
        ));
        assert_eq!(v["message"], "url harus https://<situs Space ini>/...");
        let _ = std::fs::remove_dir_all(&base);
        assert!(valid_schedule("2026-12-01 09:00"));
        assert!(!valid_schedule("2026-12-01 9:00"));
        assert!(!valid_schedule("2026/12/01 09:00"));
        assert!(!valid_schedule("now"));
    }

    #[test]
    fn upload_query_dan_stage_delete() {
        assert!(validate_upload_query("_inbox", "a.mp4").is_ok());
        assert!(validate_upload_query("", "a.mp4").unwrap().0 == "_inbox");
        assert_eq!(
            validate_upload_query("space7", "a.mp4").unwrap_err().body,
            r#"{"error":"folder tidak diizinkan"}"#
        );
        assert_eq!(
            validate_upload_query("_inbox", "../x").unwrap_err().body,
            r#"{"error":"nama file tidak valid"}"#
        );
        // serde_json mengurutkan kunci alfabetis — konsumen mem-parse JSON.
        let v: Value =
            serde_json::from_str(&upload_success_json("a (1).mp4", "_inbox", 42)).unwrap();
        assert_eq!(v["uploaded"], "a (1).mp4");
        assert_eq!(v["folder"], "_inbox");
        assert_eq!(v["size"], 42);
        let base = temp_root();
        let root = base.join("SenzSpace");
        file_store::ensure_visible(&root, &["space1".to_string()]);
        std::fs::write(root.join("space1").join("asal.txt"), b"isi").unwrap();
        // stage copy
        let r = stage_execute(&root, "space1", "asal.txt", false);
        assert_eq!(r.status, 200);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["staged"], "asal.txt");
        assert_eq!(v["moved"], false);
        assert!(v.get("already_staged").is_none());
        assert!(root.join("space1").join("asal.txt").exists());
        // stage dari _inbox -> already_staged
        let r = stage_execute(&root, "_inbox", "asal.txt", false);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["already_staged"], true);
        assert_eq!(v["moved"], false);
        // stage move
        let r = stage_execute(&root, "space1", "asal.txt", true);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["moved"], true);
        assert!(!root.join("space1").join("asal.txt").exists());
        // stage 404
        let r = stage_execute(&root, "space1", "hilang.txt", false);
        assert_eq!(r.status, 404);
        // delete: folder itu sendiri tidak boleh
        let v = parse_envelope(&validate_delete(r#"{"space":"","path":"x"}"#).unwrap_err());
        assert_eq!(v["code"], 400);
        let r = delete_execute(&root, "_inbox", "");
        // path kosong tidak lolos resolve (base) — tapi delete_execute
        // dipanggil sesudah validate; di sini langsung: base ada ->
        // guard root folder menolak.
        assert_eq!(r.status, 400);
        assert!(r.body.contains("tidak boleh menghapus folder itu sendiri"));
        let r = delete_execute(&root, "_inbox", "asal.txt");
        assert_eq!(r.status, 200);
        assert!(!root.join("_inbox").join("asal.txt").exists());
        let r = delete_execute(&root, "_inbox", "asal.txt");
        assert_eq!(r.status, 404);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn files_download_thumb() {
        let base = temp_root();
        let root = base.join("SenzSpace");
        file_store::ensure_visible(&root, &["space1".to_string()]);
        std::fs::write(root.join("_inbox").join("b.txt"), b"22").unwrap();
        std::fs::write(root.join("_inbox").join("a.txt"), b"1").unwrap();
        std::fs::create_dir(root.join("_inbox").join("Sub")).unwrap();
        let r = files_response(&root, "_inbox", "");
        let v: Value = serde_json::from_str(&r.body).unwrap();
        let entries = v["entries"].as_array().unwrap();
        assert_eq!(entries[0]["name"], "Sub");
        assert_eq!(entries[0]["dir"], true);
        assert_eq!(entries[1]["dir"], false);
        assert_eq!(files_response(&root, "_inbox", "hilang").status, 404);
        let h = download_head(&root, "_inbox", "a.txt").unwrap();
        assert_eq!(h.size, 1);
        assert_eq!(h.mime, "text/plain");
        assert!(h.disposition.starts_with("attachment;"));
        assert!(download_head(&root, "_inbox", "hilang.txt").is_err());
        assert!(thumb_path(&root, "space1").is_none());
        std::fs::write(root.join("_live").join("space1.jpg"), b"jpg").unwrap();
        assert!(thumb_path(&root, "space1").is_some());
        assert!(thumb_path(&root, "space7").is_none());
        assert!(thumb_path(&root, "../space1").is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn balasan_tugas_202() {
        let r = open_response("Claude 1", 1, true, false, false);
        assert_eq!(r.status, 200);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["visible"], true);
        assert!(v.get("via").is_none());
        let r = open_response("Claude 1", 1, false, true, false);
        assert_eq!(r.status, 200);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["via"], "overlay");
        let r = open_response("Claude 1", 1, false, false, false);
        assert_eq!(r.status, 202);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["needs_tap"], true);
        let r = queued_response("Claude 1", 1, false, true, Some(&["a.pdf".to_string()]), false);
        assert_eq!(r.status, 202);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["visible"], true);
        assert_eq!(v["via"], "overlay");
        assert_eq!(v["files"], json!(["a.pdf"]));
        let r = queued_response("AI Studio", 7, false, false, None, false);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["visible"], false);
        assert!(v.get("files").is_none());
        let r = tts_record_response(7, "r.webm", true, false, false);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["recording"], true);
        assert_eq!(v["file"], "r.webm");
        let r = studio_response("YT Studio", 9, "upload", false, false, false);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["action"], "upload");
        assert_eq!(v["needs_tap"], true);
        let r = freeze_response(9, true);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["slot"], 9);
        assert_eq!(v["frozen"], true);
        let r = navigate_response("Claude 1", 1, "https://claude.ai/chat/x", true, false, false);
        assert_eq!(r.status, 200);
    }

    #[test]
    fn visible_input_validator() {
        // Default: tidak ada -> true (perilaku lama).
        let v = parse_envelope(&validate_open(r#"{"slot":1}"#, REGISTRY));
        assert!(ok(&v));
        assert_eq!(v["visible"], true);
        // visible:false diterima keenam rute.
        let v = parse_envelope(&validate_open(r#"{"slot":1,"visible":false}"#, REGISTRY));
        assert!(ok(&v));
        assert_eq!(v["visible"], false);
        let base = temp_root();
        let root = base.join("SenzSpace");
        file_store::ensure_visible(&root, &["space1".to_string()]);
        std::fs::write(root.join("_inbox").join("lamp.pdf"), b"x").unwrap();
        std::fs::write(root.join("_inbox").join("vid.mp4"), b"x").unwrap();
        let v = parse_envelope(&validate_prompt(
            r#"{"slot":1,"text":"halo","visible":false}"#,
            REGISTRY,
            &root,
        ));
        assert!(ok(&v));
        assert_eq!(v["visible"], false);
        let v = parse_envelope(&validate_tts(r#"{"script":"x","visible":false}"#, REGISTRY));
        assert!(ok(&v));
        assert_eq!(v["visible"], false);
        let v = parse_envelope(&validate_tts_record(r#"{"visible":false}"#, REGISTRY, 1));
        assert!(ok(&v));
        assert_eq!(v["visible"], false);
        let v = parse_envelope(&validate_studio(
            r#"{"slot":9,"action":"dashboard","visible":false}"#,
            REGISTRY,
            &root,
        ));
        assert!(ok(&v));
        assert_eq!(v["visible"], false);
        let v = parse_envelope(&validate_navigate(
            r#"{"slot":1,"url":"https://claude.ai/chat/abc","visible":false}"#,
            REGISTRY,
        ));
        assert!(ok(&v));
        assert_eq!(v["visible"], false);
        // visible bukan boolean -> 400 keenam rute (string / angka / objek).
        let v = parse_envelope(&validate_open(r#"{"slot":1,"visible":"false"}"#, REGISTRY));
        assert_eq!(v["code"], 400);
        assert_eq!(v["message"], "visible harus boolean (true/false)");
        let v = parse_envelope(&validate_prompt(
            r#"{"slot":1,"text":"halo","visible":0}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["code"], 400);
        let v = parse_envelope(&validate_tts(r#"{"script":"x","visible":1}"#, REGISTRY));
        assert_eq!(v["code"], 400);
        let v = parse_envelope(&validate_tts_record(r#"{"visible":{}}"#, REGISTRY, 1));
        assert_eq!(v["code"], 400);
        let v = parse_envelope(&validate_studio(
            r#"{"slot":9,"action":"dashboard","visible":"ya"}"#,
            REGISTRY,
            &root,
        ));
        assert_eq!(v["code"], 400);
        let v = parse_envelope(&validate_navigate(
            r#"{"slot":1,"url":"https://claude.ai/chat/abc","visible":[false]}"#,
            REGISTRY,
        ));
        assert_eq!(v["code"], 400);
        // visible null = tidak ada -> true.
        let v = parse_envelope(&validate_open(r#"{"slot":1,"visible":null}"#, REGISTRY));
        assert!(ok(&v));
        assert_eq!(v["visible"], true);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn balasan_tugas_background() {
        // Keenam rute: background -> visible:false + note background,
        // TANPA needs_tap; /open + /navigate tetap 200, antrean 202.
        let r = open_response("Claude 1", 1, false, false, true);
        assert_eq!(r.status, 200);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["visible"], false);
        assert!(v.get("needs_tap").is_none());
        assert_eq!(v["note"], BG_NOTE_OPEN);
        let r = navigate_response("Claude 1", 1, "https://claude.ai/chat/x", false, false, true);
        assert_eq!(r.status, 200);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["visible"], false);
        assert!(v.get("needs_tap").is_none());
        assert_eq!(v["note"], BG_NOTE);
        let r = queued_response("Claude 1", 1, false, false, Some(&["a.pdf".to_string()]), true);
        assert_eq!(r.status, 202);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["visible"], false);
        assert!(v.get("needs_tap").is_none());
        assert_eq!(v["note"], BG_NOTE);
        assert_eq!(v["files"], json!(["a.pdf"]));
        let r = queued_response("AI Studio", 7, false, false, None, true);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["visible"], false);
        assert_eq!(v["status"], "queued");
        let r = tts_record_response(7, "r.webm", false, false, true);
        assert_eq!(r.status, 202);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["recording"], true);
        assert_eq!(v["visible"], false);
        assert!(v.get("needs_tap").is_none());
        let r = studio_response("YT Studio", 9, "upload", false, false, true);
        assert_eq!(r.status, 202);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["action"], "upload");
        assert_eq!(v["visible"], false);
        assert!(v.get("needs_tap").is_none());
        // background mengalahkan visible/overlay: tetap false.
        let r = open_response("Claude 1", 1, true, true, true);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["visible"], false);
        assert!(v.get("via").is_none());
    }

    #[test]
    fn space_hangat_batas() {
        assert!(space_is_warm(true, 1000, 1000 + 30_000));
        assert!(!space_is_warm(true, 1000, 1000 + 30_001));
        assert!(!space_is_warm(false, 1000, 1000));
        assert!(!space_is_warm(true, 0, 1000));
        // Detak dari masa depan (jam miring) tetap hangat.
        assert!(space_is_warm(true, 2000, 1000));
        assert!(space_cold_reason().contains("visible:false"));
        assert!(space_cold_reason().contains("visible:true"));
        assert!(watch_pickup_reason_bg().contains("60 detik"));
    }

    #[test]
    fn sanitize_record_watch_log() {
        assert_eq!(
            sanitize_record_file_name("VO Nyamuk.webm", 7, 1),
            "VO Nyamuk.webm"
        );
        assert_eq!(sanitize_record_file_name("/a/b/c.webm", 7, 1), "c.webm");
        assert_eq!(sanitize_record_file_name("a/b\\c.mp3", 7, 1), "c.webm");
        assert_eq!(
            sanitize_record_file_name("", 7, 123),
            "tts-record-7-123.webm"
        );
        assert_eq!(
            sanitize_record_file_name("   ", 7, 123),
            "tts-record-7-123.webm"
        );
        assert_eq!(
            sanitize_record_file_name(".webm", 7, 1),
            "tts-record-7.webm"
        );
        assert_eq!(sanitize_record_file_name("a:b*c.webm", 7, 1), "a_b_c.webm");
        assert_eq!(
            sanitize_record_file_name("tanpa-ext", 7, 1),
            "tanpa-ext.webm"
        );
        assert_eq!(
            watch_pickup_file("prompt", "space1"),
            "api-prompt-space1.json"
        );
        assert_eq!(
            watch_pickup_file("ttsrecord", "aistudio"),
            "api-ttsrecord-aistudio.json"
        );
        assert_eq!(
            watch_pickup_file("lain", "space9"),
            "api-studio-space9.json"
        );
        assert!(watch_pickup_should_fail("queued", 500, 500));
        assert!(!watch_pickup_should_fail("queued", 501, 500));
        assert!(!watch_pickup_should_fail("running", 500, 500));
        assert!(watch_pickup_reason(false).contains("Tampil di atas aplikasi lain"));
        assert!(watch_pickup_reason(true).contains("tekanan RAM"));
        assert_eq!(
            api_log_line(1000, "GET", "/ping", 200, 54321),
            "1000 GET /ping 200 54321\n"
        );
        assert!(!api_log_should_rotate(1024 * 1024));
        assert!(api_log_should_rotate(1024 * 1024 + 1));
    }

    #[test]
    fn envelope_ok_data_verbatim() {
        // Isi "data" disisipkan verbatim — kunci + nilai + urutan
        // payload lama tidak berubah; envelope hanya di luarnya.
        assert_eq!(
            envelope_ok(r#"{"app":"SenzSpace","build":92}"#),
            r#"{"ok":true,"v":1,"data":{"app":"SenzSpace","build":92}}"#
        );
        // /status: tanpa field "version", kunci alfabetis tetap.
        let s = envelope_ok(r#"{"app":"SenzSpace","build":92,"guard_heartbeat_age_sec":24}"#);
        assert!(s.starts_with(r#"{"ok":true,"v":1,"data":{"#));
        assert!(!s.contains("\"version\""));
        // Data kosong / array tetap verbatim.
        assert_eq!(envelope_ok("{}"), r#"{"ok":true,"v":1,"data":{}}"#);
        assert_eq!(envelope_ok("[1,2]"), r#"{"ok":true,"v":1,"data":[1,2]}"#);
    }

    #[test]
    fn envelope_err_bentuk() {
        assert_eq!(
            envelope_err("BAD_REQUEST", "teks kosong", "Periksa isi body lalu kirim ulang."),
            r#"{"ok":false,"v":1,"error":{"code":"BAD_REQUEST","message":"teks kosong","hint":"Periksa isi body lalu kirim ulang."}}"#
        );
        // Pesan + hint di-escape JSON (kutip / newline).
        let e = envelope_err("INTERNAL", "a\"b\nc", "h\"i");
        assert_eq!(
            e,
            r#"{"ok":false,"v":1,"error":{"code":"INTERNAL","message":"a\"b\nc","hint":"h\"i"}}"#
        );
    }

    #[test]
    fn error_envelope_pemetaan() {
        // Auth + rate limit + sibuk + body.
        assert!(error_envelope(401, "unauthorized").contains("\"code\":\"UNAUTHORIZED\""));
        assert!(error_envelope(429, "terlalu banyak percobaan auth").contains("\"code\":\"RATE_LIMITED\""));
        assert!(error_envelope(503, "server sibuk").contains("\"code\":\"SERVER_BUSY\""));
        assert!(error_envelope(413, "body terlalu besar").contains("\"code\":\"BODY_TOO_LARGE\""));
        // 404: slot (validator + entryOr404, pesan sama) vs file/folder
        // vs thumbnail vs rute tidak dikenal.
        assert!(error_envelope(404, "no Space on slot 3").contains("\"code\":\"SLOT_NOT_FOUND\""));
        assert!(error_envelope(404, "file _inbox tidak ketemu: x").contains("\"code\":\"NOT_FOUND\""));
        assert!(error_envelope(404, "folder tidak ketemu").contains("\"code\":\"NOT_FOUND\""));
        assert!(error_envelope(404, "thumbnail tidak ada").contains("\"code\":\"NOT_FOUND\""));
        assert!(error_envelope(404, "rute tidak dikenal").contains("\"code\":\"NOT_FOUND\""));
        // 400: chunked dibedakan dari validasi umum.
        assert!(error_envelope(400, "transfer-encoding chunked tidak didukung")
            .contains("\"code\":\"UNSUPPORTED_TRANSFER_ENCODING\""));
        assert!(error_envelope(400, "teks kosong / terlalu panjang").contains("\"code\":\"BAD_REQUEST\""));
        assert!(error_envelope(400, "bad request").contains("\"code\":\"BAD_REQUEST\""));
        // 500 + kode tak dikenal -> INTERNAL.
        assert!(error_envelope(500, "internal error").contains("\"code\":\"INTERNAL\""));
        assert!(error_envelope(418, "aneh").contains("\"code\":\"INTERNAL\""));
        // 409: Space mati untuk tugas background.
        assert!(error_envelope(409, "Space mati — visible:false tidak bisa memanaskan tanpa ambil layar; panaskan sekali dengan visible:true atau buka manual").contains("\"code\":\"SPACE_COLD\""));
        assert!(error_envelope(409, "Space mati — x").contains("Panaskan Space sekali"));
        // Pesan asli dipertahankan di "message", hint terisi.
        let e = error_envelope(404, "no Space on slot 3");
        assert!(e.contains("\"message\":\"no Space on slot 3\""));
        assert!(e.contains("\"hint\":\"Periksa nomor slot"));
    }
}
