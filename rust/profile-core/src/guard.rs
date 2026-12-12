//! Keputusan guard anti-kill + watchdog — cermin persis
//! `WatchdogGuardService.kt` (MemoryGuard, revive, heartbeat/state),
//! `KeepAliveService.kt` (GuardPromoter, notifikasi KeepAlive) dan
//! `ApiService.kt` (`isAppVisible`).
//!
//! Aturan yang ditegakkan di sini (angka TIDAK boleh berubah):
//! - shed: `lowMemory` ATAU RAM tersedia < 300 MB (`SHED_AVAIL_MB`);
//!   korban = SATU Space background per tick, proses hidup, TIDAK
//!   foreground, snapshot TIDAK generating, paling lama tidak aktif
//!   (LRU); bila semua background generating -> shed NOL.
//! - revive: maks 2 slot per tick; HANYA bila API hidup + RAM tidak
//!   kritis + TIDAK ADA app asing di foreground; slot yang hilang
//!   masuk antrean (dibangun ulang tiap tick dari registry vs proses
//!   hidup; hanya slot yang pernah dibuka).
//! - promoteAll: idempotent; clear flag `guard_needs_promotion` HANYA
//!   bila probe visible benar saat dipanggil; KeepAlive hanya untuk
//!   Space yang prosesnya sedang hidup (jangan bangkitkan yang mati).
//! - heartbeat/state: `guard-heartbeat` = epoch ms tick terakhir;
//!   `guard-state.json` = heartbeat + shed/revive counters + fgs.
//!
//! Seperti fase 1/2, Rust hanya memutuskan + membaca/menulis file
//! state (filesDir/rootDir dilewatkan dari Kotlin); semua efek samping
//! Android (startForeground, broadcast, startService, ActivityManager,
//! SharedPreferences) TETAP di Kotlin. JSON yang ditulis Rust dibaca
//! konsumen dengan parser (org.json / serde) — urutan kunci alfabetis
//! serde_json tidak berpengaruh, seperti fase 2.
//!
//! Format JSON di batas JNI (lihat `senzspace-core/src/lib.rs`):
//! - proses: `[{"name":"<pkg>:<suffix>","importance":100}]`.
//! - nama proses: `["<pkg>:<suffix>", ...]`.
//! - service: `[{"class_name":"...","foreground":true}]`.
//! - registry: JSON array entri `slot_registry` (lihat `loadJson`).
//! - antrean revive: `[1, 2]` (slot, terurut).
//! - watermark konfirmasi shed: `{"<suffix>": <shed_ms>}`.

use crate::file_store;
use crate::jsonx;
use crate::slot_registry::{self, SlotEntry};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::time::UNIX_EPOCH;

/// Interval tick guardian (WatchdogGuardService.CHECK_INTERVAL_MS).
pub const CHECK_INTERVAL_MS: i64 = 60_000;

/// Ambang shed / tahan revive (WatchdogGuardService.SHED_AVAIL_MB).
pub const SHED_AVAIL_MB: i64 = 300;

/// Revive maks per tick (v0.1.86 §3 P0-C).
pub const REVIVE_MAX_PER_TICK: usize = 2;

/// `ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND`.
pub const IMPORTANCE_FOREGROUND: i32 = 100;
/// `IMPORTANCE_FOREGROUND_SERVICE` (125).
pub const IMPORTANCE_FOREGROUND_SERVICE: i32 = 125;
/// `IMPORTANCE_TOP_SLEEPING` (150).
pub const IMPORTANCE_TOP_SLEEPING: i32 = 150;
/// `IMPORTANCE_VISIBLE` (200).
pub const IMPORTANCE_VISIBLE: i32 = 200;

/// Keadaan RAM dari `ActivityManager.MemoryInfo` (dipakai keputusan
/// shed + revive): `avail_mb` = `availMem` dalam MB, `low_memory` =
/// flag `lowMemory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemState {
    pub avail_mb: i64,
    pub low_memory: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcInfo {
    pub name: String,
    pub importance: i32,
}

/// Satu service dari `ActivityManager.getRunningServices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SvcInfo {
    pub class_name: String,
    pub foreground: bool,
}

/// Penghitung guard (dipulihkan dari guard-state.json, seperti Kotlin).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GuardCounters {
    pub shed_count: i64,
    pub last_shed_ms: i64,
    pub shed_confirmed_count: i64,
    pub shed_refused_count: i64,
    pub revive_count: i64,
    pub last_revive_ms: i64,
    /// Watermark konfirmasi shed per suffix (`last_confirmed_shed_ms`).
    pub last_confirmed_shed_ms: BTreeMap<String, i64>,
}

/// Hasil konsumsi marker shed (`consume_shed_markers`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ConsumeOutcome {
    /// Shed manual (pending) yang dikonsumsi.
    pub shed_delta: i64,
    /// `sent_ms` terbesar dari marker pending (0 bila tidak ada).
    pub last_shed_ms: i64,
    /// Shed terkonfirmasi baru.
    pub confirmed_delta: i64,
    /// Shed ditolak yang dikonsumsi.
    pub refused_delta: i64,
    /// Watermark sesudah konsumsi (lama + konfirmasi baru).
    pub watermark: BTreeMap<String, i64>,
}

/// Keputusan `GuardPromoter.promoteAll`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PromoteDecision {
    /// Promosikan ApiService (bila saklar API hidup).
    pub promote_api: bool,
    /// Promosikan WatchdogGuardService (bila saklar API hidup).
    pub promote_guard: bool,
    /// KeepAlive.start per Space hidup: (suffix, nama).
    pub keepalive: Vec<(String, String)>,
    /// Clear flag `guard_needs_promotion` (== probe visible).
    pub clear_flag: bool,
}

/// Keputusan `reviveDeadSpaces`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviveDecision {
    /// Antrean sesudah pemutakhiran (terurut).
    pub queue: Vec<i32>,
    /// Slot yang boleh di-revive tick ini (maks 2, terurut).
    pub revive: Vec<i32>,
    /// Alasan ditahan: "api-dead" / "ram" / "foreign" / null.
    pub held: Option<String>,
}

/// Probe `ApiService.isAppVisible`: ada proses app sendiri dengan
/// importance FOREGROUND (100), FOREGROUND_SERVICE (125),
/// TOP_SLEEPING (150) atau VISIBLE (200). TIDAK dihitung:
/// PERCEPTIBLE (130), SERVICE (300), CACHED (400+). Daftar proses
/// null/gagal -> Kotlin kembalikan true TANPA memanggil ini.
pub fn is_app_visible(procs: &[ProcInfo], package_name: &str) -> bool {
    procs.iter().any(|p| {
        p.name.starts_with(package_name)
            && matches!(
                p.importance,
                IMPORTANCE_FOREGROUND
                    | IMPORTANCE_FOREGROUND_SERVICE
                    | IMPORTANCE_TOP_SLEEPING
                    | IMPORTANCE_VISIBLE
            )
    })
}

/// Suffix Space yang prosesnya sedang hidup
/// (`GuardPromoter.liveSpaceSuffixes`): nama diawali
/// `"<package>:"`, suffix diawali "space" atau == "aistudio".
/// Terurut + tanpa duplikat (Kotlin mengembalikan Set).
pub fn live_space_suffixes(process_names: &[String], package_name: &str) -> Vec<String> {
    let prefix = format!("{}:", package_name);
    let mut out: BTreeSet<String> = BTreeSet::new();
    for name in process_names {
        if let Some(suffix) = name.strip_prefix(&prefix) {
            if suffix.starts_with("space") || suffix == "aistudio" {
                out.insert(suffix.to_string());
            }
        }
    }
    out.into_iter().collect()
}

/// Keputusan `GuardPromoter.promoteAll` (probe visible dibaca SEKALI
/// di awal oleh Kotlin dan dilewatkan sebagai `visible`).
pub fn promote_all_decision(
    visible: bool,
    api_enabled: bool,
    guard_on: bool,
    process_names: &[String],
    package_name: &str,
    registry: &[SlotEntry],
) -> PromoteDecision {
    let mut keepalive: Vec<(String, String)> = Vec::new();
    if guard_on {
        let live: HashSet<String> = live_space_suffixes(process_names, package_name)
            .into_iter()
            .collect();
        for entry in registry {
            let suffix = slot_registry::suffix_for_slot(entry.slot);
            if live.contains(&suffix) {
                keepalive.push((suffix, entry.name.clone()));
            }
        }
    }
    PromoteDecision {
        promote_api: api_enabled,
        promote_guard: api_enabled,
        keepalive,
        clear_flag: visible,
    }
}

/// Snapshot terakhir Space ini bilang generating? File tidak ada /
/// tidak bisa dibaca / parse gagal = tidak generating (seperti
/// `WatchdogGuardService.snapshotGenerating`).
pub fn snapshot_generating(files_dir: &Path, suffix: &str) -> bool {
    let path = files_dir.join(format!("api-page-{}.json", suffix));
    match std::fs::read_to_string(path) {
        Ok(content) => match serde_json::from_str::<Value>(&content) {
            Ok(v) => jsonx::opt_bool(&v, "generating", false),
            Err(_) => false,
        },
        Err(_) => false,
    }
}

/// mtime thumbnail live (`<suffix>.jpg` di root/_live); 0 bila tidak
/// ada / gagal (seperti `File.lastModified()`).
fn thumb_ms(root_dir: &Path, suffix: &str) -> i64 {
    let path = file_store::live_thumb_file(root_dir, suffix);
    if !path.exists() {
        return 0;
    }
    match std::fs::metadata(&path).and_then(|m| m.modified()) {
        Ok(t) => t
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0),
        Err(_) => 0,
    }
}

/// Aktivitas terakhir Space (untuk LRU), seperti
/// `WatchdogGuardService.lastActivityMs`: DOM/piksel terakhir dari
/// `_live/<suffix>-status.txt` (`"<...>|<dom>|<pix>|..."`), atau mtime
/// thumbnail bila tidak ada / nilainya 0; file status ada tapi gagal
/// dibaca -> 0 (bukan thumbnail — sesuai `catch -> 0L` Kotlin).
pub fn last_activity_ms(root_dir: &Path, suffix: &str) -> i64 {
    let path = file_store::live_status_file(root_dir, suffix);
    if path.exists() {
        match std::fs::read_to_string(&path) {
            Ok(content) => {
                let parts: Vec<&str> = content.trim().split('|').collect();
                let dom = parts
                    .get(1)
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(0);
                let pix = parts
                    .get(2)
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(0);
                let m = dom.max(pix);
                if m > 0 {
                    m
                } else {
                    thumb_ms(root_dir, suffix)
                }
            }
            Err(_) => 0,
        }
    } else {
        thumb_ms(root_dir, suffix)
    }
}

/// Pilih korban shed (`WatchdogGuardService.memoryGuardTick`, tanpa
/// konsumsi marker — itu `consume_shed_markers`, dipanggil tiap tick
/// apa pun kondisi RAM). Kembalikan slot korban, atau -1 bila RAM
/// aman / tidak ada Space yang bisa di-shed. Urutan registry
/// dipertahankan; seri idle dimenangkan entri pertama (`<` ketat,
/// seperti Kotlin).
pub fn pick_shed_victim(
    mem: &MemState,
    procs: &[ProcInfo],
    package_name: &str,
    registry: &[SlotEntry],
    files_dir: &Path,
    root_dir: &Path,
) -> i32 {
    if !mem.low_memory && mem.avail_mb >= SHED_AVAIL_MB {
        return -1;
    }
    let prefix = format!("{}:", package_name);
    let mut foreground_suffixes: HashSet<&str> = HashSet::new();
    let mut live_suffixes: HashSet<&str> = HashSet::new();
    for p in procs {
        if let Some(suffix) = p.name.strip_prefix(&prefix) {
            live_suffixes.insert(suffix);
            if p.importance == IMPORTANCE_FOREGROUND || p.importance == IMPORTANCE_VISIBLE {
                foreground_suffixes.insert(suffix);
            }
        }
    }
    let mut victim_slot = -1;
    let mut victim_idle = i64::MAX;
    for entry in registry {
        let suffix = slot_registry::suffix_for_slot(entry.slot);
        if foreground_suffixes.contains(suffix.as_str()) {
            continue;
        }
        if !live_suffixes.contains(suffix.as_str()) {
            continue;
        }
        if snapshot_generating(files_dir, &suffix) {
            continue;
        }
        let idle = last_activity_ms(root_dir, &suffix);
        if idle < victim_idle {
            victim_idle = idle;
            victim_slot = entry.slot;
        }
    }
    victim_slot
}

/// "Pernah dibuka": file snapshot `api-page-<suffix>.json` ada
/// (seperti `WatchdogGuardService.everOpened`).
pub fn ever_opened(files_dir: &Path, suffix: &str) -> bool {
    files_dir
        .join(format!("api-page-{}.json", suffix))
        .is_file()
}

/// Keputusan `WatchdogGuardService.reviveDeadSpaces`. Antrean
/// dimutakhirkan dari registry vs proses hidup (slot hidup keluar,
/// slot hilang + pernah dibuka masuk); revive maks 2 slot terurut,
/// ditahan bila API mati / RAM kritis / app asing di foreground.
/// Pada penahanan API/RAM, antrean TIDAK dimutakhirkan (early return
/// Kotlin); pada penahanan app asing, antrean SUDAH dimutakhirkan.
pub fn revive_decision(
    api_alive: bool,
    mem: &MemState,
    procs: &[ProcInfo],
    package_name: &str,
    registry: &[SlotEntry],
    files_dir: &Path,
    revive_queue: &[i32],
) -> ReviveDecision {
    if !api_alive {
        return ReviveDecision {
            queue: revive_queue.to_vec(),
            revive: Vec::new(),
            held: Some("api-dead".to_string()),
        };
    }
    if mem.low_memory || mem.avail_mb < SHED_AVAIL_MB {
        return ReviveDecision {
            queue: revive_queue.to_vec(),
            revive: Vec::new(),
            held: Some("ram".to_string()),
        };
    }
    let prefix = format!("{}:", package_name);
    let mut live_suffixes: HashSet<&str> = HashSet::new();
    let mut foreign_foreground = false;
    for p in procs {
        if let Some(suffix) = p.name.strip_prefix(&prefix) {
            live_suffixes.insert(suffix);
        }
        if p.importance == IMPORTANCE_FOREGROUND && !p.name.starts_with(package_name) {
            foreign_foreground = true;
        }
    }
    let mut queue: BTreeSet<i32> = revive_queue.iter().copied().collect();
    for entry in registry {
        let suffix = slot_registry::suffix_for_slot(entry.slot);
        if live_suffixes.contains(suffix.as_str()) {
            queue.remove(&entry.slot);
            continue;
        }
        if !ever_opened(files_dir, &suffix) {
            continue;
        }
        queue.insert(entry.slot);
    }
    let queue_vec: Vec<i32> = queue.iter().copied().collect();
    if queue_vec.is_empty() {
        return ReviveDecision {
            queue: queue_vec,
            revive: Vec::new(),
            held: None,
        };
    }
    if foreign_foreground {
        return ReviveDecision {
            queue: queue_vec,
            revive: Vec::new(),
            held: Some("foreign".to_string()),
        };
    }
    ReviveDecision {
        queue: queue_vec.clone(),
        revive: queue_vec.into_iter().take(REVIVE_MAX_PER_TICK).collect(),
        held: None,
    }
}

/// Peta service KeepAlive yang sedang foreground
/// (`WatchdogGuardService.foregroundServiceMap`): kunci = suffix
/// slot 1..=30 (default false); `className` diawali
/// "id.senzspace.KeepAlive", suffix dari `KeepAliveAiStudioService`
/// (aistudio) atau `KeepAliveSpace<N>Service` (regex `find`, tidak
/// di-jangkar — dicari di mana saja dalam string). Kunci di luar
/// 30 slot tetap ditulis (seperti `out[suffix] = true` Kotlin yang
/// menambah kunci baru ke MutableMap).
pub fn foreground_service_map(services: &[SvcInfo]) -> Value {
    let mut out = serde_json::Map::new();
    for slot in 1..=30 {
        out.insert(slot_registry::suffix_for_slot(slot), Value::Bool(false));
    }
    for svc in services {
        if !svc.class_name.starts_with("id.senzspace.KeepAlive") {
            continue;
        }
        let suffix = if svc.class_name.ends_with("KeepAliveAiStudioService") {
            Some("aistudio".to_string())
        } else {
            keep_alive_space_suffix(&svc.class_name)
        };
        let Some(suffix) = suffix else { continue };
        if svc.foreground {
            out.insert(suffix, Value::Bool(true));
        }
    }
    Value::Object(out)
}

/// Suffix dari `KeepAliveSpace<N>Service` (cari "KeepAliveSpace" di
/// mana saja, lalu digit, lalu "Service" persis sesudah digit —
/// setara `Regex("KeepAliveSpace(\\d+)Service").find(cls)`).
fn keep_alive_space_suffix(class_name: &str) -> Option<String> {
    let marker = "KeepAliveSpace";
    let idx = class_name.find(marker)?;
    let rest = &class_name[idx + marker.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let after = &rest[digits.len()..];
    if !after.starts_with("Service") {
        return None;
    }
    Some(format!("space{}", digits))
}

/// Bangun JSON guard-state.json dari penghitung + antrean + fgs
/// (seperti `WatchdogGuardService.writeGuardState`, tanpa tulis
/// file). `fgs_json` / `last_confirmed_json`: objek JSON (parse
/// gagal -> `{}`).
pub fn build_guard_state_json(
    heartbeat_ms: i64,
    counters: &GuardCounters,
    revive_queue: &[i32],
    fgs_json: Option<&str>,
    last_confirmed_json: Option<&str>,
) -> String {
    let mut sorted_queue: Vec<i32> = revive_queue.to_vec();
    sorted_queue.sort_unstable();
    let fgs: Value = fgs_json
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .filter(|v| v.is_object())
        .unwrap_or(Value::Object(serde_json::Map::new()));
    let confirmed: Value = match last_confirmed_json {
        // Watermark eksplisit dari Kotlin (dipakai writeGuardState).
        Some(s) => serde_json::from_str::<Value>(s)
            .ok()
            .filter(|v| v.is_object())
            .unwrap_or(Value::Object(serde_json::Map::new())),
        // Bila tidak ada, pakai watermark dari counters.
        None => {
            let map: BTreeMap<String, i64> = counters
                .last_confirmed_shed_ms
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect();
            serde_json::to_value(&map).unwrap_or(Value::Object(serde_json::Map::new()))
        }
    };
    serde_json::json!({
        "heartbeat_ms": heartbeat_ms,
        "shed_count": counters.shed_count,
        "last_shed_ms": counters.last_shed_ms,
        "shed_confirmed_count": counters.shed_confirmed_count,
        "shed_refused_count": counters.shed_refused_count,
        "revive_queue": sorted_queue,
        "revive_count": counters.revive_count,
        "last_revive_ms": counters.last_revive_ms,
        "last_confirmed_shed_ms": confirmed,
        "fgs": fgs,
    })
    .to_string()
}

/// Pulihkan penghitung dari guard-state.json (best effort, seperti
/// `WatchdogGuardService.restoreShedCounters`): file tidak ada /
/// parse gagal -> semua nol + watermark kosong.
pub fn restore_guard_counters(files_dir: &Path) -> GuardCounters {
    let path = files_dir.join("guard-state.json");
    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(_) => return GuardCounters::default(),
    };
    let v: Value = match serde_json::from_str(&content) {
        Ok(v) => v,
        Err(_) => return GuardCounters::default(),
    };
    let mut watermark = BTreeMap::new();
    if let Some(Value::Object(map)) = v.get("last_confirmed_shed_ms") {
        for (k, val) in map {
            if let Value::Number(n) = val {
                let ms = n.as_i64().unwrap_or(0);
                watermark.insert(k.clone(), ms);
            }
        }
    }
    GuardCounters {
        shed_count: jsonx::opt_long(&v, "shed_count", 0),
        last_shed_ms: jsonx::opt_long(&v, "last_shed_ms", 0),
        shed_confirmed_count: jsonx::opt_long(&v, "shed_confirmed_count", 0),
        shed_refused_count: jsonx::opt_long(&v, "shed_refused_count", 0),
        revive_count: jsonx::opt_long(&v, "revive_count", 0),
        last_revive_ms: jsonx::opt_long(&v, "last_revive_ms", 0),
        last_confirmed_shed_ms: watermark,
    }
}

/// Tulis atomik tmp+rename (pola api-token v0.1.77): tulis tmp dulu;
/// bila tulis tmp gagal -> file TIDAK ditulis (seperti `writeText`
/// yang melempar ke `catch` Kotlin); bila rename gagal -> tulis
/// langsung (seperti `if (!tmp.renameTo(f)) f.writeText(...)`).
fn write_atomic(path: &Path, content: &str) {
    let file_name = match path.file_name().and_then(|n| n.to_str()) {
        Some(n) => n.to_string(),
        None => return,
    };
    let tmp_path = path.with_file_name(format!("{}.tmp", file_name));
    if std::fs::write(&tmp_path, content).is_ok() && std::fs::rename(&tmp_path, path).is_err() {
        let _ = std::fs::write(path, content);
    }
}

/// Tulis heartbeat + guard-state.json (seperti
/// `WatchdogGuardService.writeGuardState`); semua error I/O ditelan
/// diam (Kotlin: `catch (_: Exception) {}` per file).
pub fn write_guard_state(
    files_dir: &Path,
    now_ms: i64,
    counters: &GuardCounters,
    revive_queue: &[i32],
    fgs_json: Option<&str>,
    last_confirmed_json: Option<&str>,
) {
    write_atomic(&files_dir.join("guard-heartbeat"), &now_ms.to_string());
    let state = build_guard_state_json(
        now_ms,
        counters,
        revive_queue,
        fgs_json,
        last_confirmed_json,
    );
    write_atomic(&files_dir.join("guard-state.json"), &state);
}

/// Konsumsi marker shed (`WatchdogGuardService.consumeShedMarkers`,
/// satu-satunya tempat counter berubah selain kenaikan langsung
/// memoryGuard): (1) `shed-refused-*.json` -> hapus sesudah dibaca,
/// refused++; (2) `shed-pending-*.json` -> hapus sesudah dibaca,
/// shed++, last_shed_ms = maks(sent_ms); `sent_ms` <= 0 -> parse
/// dari nama file (`substringAfterLast("-")`, seperti Kotlin);
/// (3) `shed-<suffix>.json` -> JANGAN dihapus, hitung sekali per
/// marker baru (watermark per suffix). Urutan: refused, pending,
/// konfirmasi (seperti Kotlin); urutan listing direktori tidak
/// berpengaruh pada hitungan (maks + jumlah).
pub fn consume_shed_markers(files_dir: &Path, watermark: &BTreeMap<String, i64>) -> ConsumeOutcome {
    let mut out = ConsumeOutcome {
        shed_delta: 0,
        last_shed_ms: 0,
        confirmed_delta: 0,
        refused_delta: 0,
        watermark: watermark.clone(),
    };
    let entries: Vec<std::path::PathBuf> = match std::fs::read_dir(files_dir) {
        Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
        Err(_) => Vec::new(),
    };
    // (1) Penolakan.
    for path in &entries {
        let name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_string(),
            None => continue,
        };
        if !name.starts_with("shed-refused-") || !name.ends_with(".json") {
            continue;
        }
        let is_file = path.is_file();
        if !is_file {
            continue;
        }
        // Isi dibaca (refused_ms/reason hanya untuk log Kotlin —
        // Rust menghitung saja; parse gagal -> default 0/"").
        let _ = std::fs::read_to_string(path).unwrap_or_default();
        let _ = std::fs::remove_file(path);
        out.refused_delta += 1;
    }
    // (2) Pending (shed manual dari proses lain).
    for path in &entries {
        let name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_string(),
            None => continue,
        };
        if !name.starts_with("shed-pending-") || !name.ends_with(".json") {
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let mut sent_ms: i64 = 0;
        if let Ok(content) = std::fs::read_to_string(path) {
            if let Ok(v) = serde_json::from_str::<Value>(&content) {
                sent_ms = jsonx::opt_long(&v, "sent_ms", 0);
            }
        }
        if sent_ms <= 0 {
            // Nama file: "shed-pending-<slot>-<epoch>.json".
            let stripped = name
                .strip_prefix("shed-pending-")
                .unwrap_or(&name)
                .strip_suffix(".json")
                .unwrap_or(&name);
            let tail = stripped.rsplit('-').next().unwrap_or(stripped);
            sent_ms = tail.parse::<i64>().unwrap_or(0);
        }
        let _ = std::fs::remove_file(path);
        out.shed_delta += 1;
        if sent_ms > out.last_shed_ms {
            out.last_shed_ms = sent_ms;
        }
    }
    // (3) Konfirmasi (JANGAN dihapus).
    for slot in 1..=30 {
        let suffix = slot_registry::suffix_for_slot(slot);
        let path = files_dir.join(format!("shed-{}.json", suffix));
        if !path.is_file() {
            continue;
        }
        let shed_ms: i64 = match std::fs::read_to_string(&path) {
            Ok(content) => match serde_json::from_str::<Value>(&content) {
                Ok(v) => jsonx::opt_long(&v, "shed_ms", 0),
                Err(_) => 0,
            },
            Err(_) => 0,
        };
        let seen = out.watermark.get(&suffix).copied().unwrap_or(0);
        if shed_ms > 0 && shed_ms > seen {
            out.confirmed_delta += 1;
            out.watermark.insert(suffix, shed_ms);
        }
    }
    out
}

/// JSON marker shed pending (`sendShedBroadcast`):
/// `{"slot":N,"sent_ms":M,"source":"manual"}`.
pub fn shed_pending_marker_json(slot: i32, now_ms: i64) -> String {
    serde_json::json!({
        "slot": slot,
        "sent_ms": now_ms,
        "source": "manual",
    })
    .to_string()
}

/// JSON marker penolakan shed (`writeShedRefusedMarker`):
/// `{"slot":N,"refused_ms":M,"reason":"..."}`.
pub fn shed_refused_marker_json(slot: i32, now_ms: i64, reason: &str) -> String {
    serde_json::json!({
        "slot": slot,
        "refused_ms": now_ms,
        "reason": reason,
    })
    .to_string()
}

/// ID notifikasi KeepAlive per suffix (`KeepAliveService`):
/// space<N> -> 1100+N (space1 -> 1101 .. space30 -> 1130),
/// aistudio -> 1107, lain -> 1100 (jangan pakai hash — tabrakan ID
/// menghapus notifikasi service lain).
pub fn notif_id_for_suffix(suffix: &str) -> i32 {
    match suffix {
        "space1" => 1101,
        "space2" => 1102,
        "space3" => 1103,
        "space4" => 1104,
        "space5" => 1105,
        "space6" => 1106,
        "aistudio" => 1107,
        "space8" => 1108,
        "space9" => 1109,
        "space10" => 1110,
        "space11" => 1111,
        "space12" => 1112,
        "space13" => 1113,
        "space14" => 1114,
        "space15" => 1115,
        "space16" => 1116,
        "space17" => 1117,
        "space18" => 1118,
        "space19" => 1119,
        "space20" => 1120,
        "space21" => 1121,
        "space22" => 1122,
        "space23" => 1123,
        "space24" => 1124,
        "space25" => 1125,
        "space26" => 1126,
        "space27" => 1127,
        "space28" => 1128,
        "space29" => 1129,
        "space30" => 1130,
        _ => 1100,
    }
}

/// Suffix dari nama kelas service (`KeepAliveService.suffixFromServiceClass`).
pub fn suffix_from_service_class(class_name: &str) -> Option<String> {
    match class_name {
        "KeepAliveSpace1Service" => Some("space1".to_string()),
        "KeepAliveSpace2Service" => Some("space2".to_string()),
        "KeepAliveSpace3Service" => Some("space3".to_string()),
        "KeepAliveSpace4Service" => Some("space4".to_string()),
        "KeepAliveSpace5Service" => Some("space5".to_string()),
        "KeepAliveSpace6Service" => Some("space6".to_string()),
        "KeepAliveAiStudioService" => Some("aistudio".to_string()),
        "KeepAliveSpace8Service" => Some("space8".to_string()),
        "KeepAliveSpace9Service" => Some("space9".to_string()),
        "KeepAliveSpace10Service" => Some("space10".to_string()),
        "KeepAliveSpace11Service" => Some("space11".to_string()),
        "KeepAliveSpace12Service" => Some("space12".to_string()),
        "KeepAliveSpace13Service" => Some("space13".to_string()),
        "KeepAliveSpace14Service" => Some("space14".to_string()),
        "KeepAliveSpace15Service" => Some("space15".to_string()),
        "KeepAliveSpace16Service" => Some("space16".to_string()),
        "KeepAliveSpace17Service" => Some("space17".to_string()),
        "KeepAliveSpace18Service" => Some("space18".to_string()),
        "KeepAliveSpace19Service" => Some("space19".to_string()),
        "KeepAliveSpace20Service" => Some("space20".to_string()),
        "KeepAliveSpace21Service" => Some("space21".to_string()),
        "KeepAliveSpace22Service" => Some("space22".to_string()),
        "KeepAliveSpace23Service" => Some("space23".to_string()),
        "KeepAliveSpace24Service" => Some("space24".to_string()),
        "KeepAliveSpace25Service" => Some("space25".to_string()),
        "KeepAliveSpace26Service" => Some("space26".to_string()),
        "KeepAliveSpace27Service" => Some("space27".to_string()),
        "KeepAliveSpace28Service" => Some("space28".to_string()),
        "KeepAliveSpace29Service" => Some("space29".to_string()),
        "KeepAliveSpace30Service" => Some("space30".to_string()),
        _ => None,
    }
}

/// Slot dari suffix (`KeepAliveService.spaceOpenIntent`):
/// space<N> -> N (1..=30 kecuali 7), aistudio -> 7.
pub fn slot_for_suffix(suffix: &str) -> Option<i32> {
    match suffix {
        "space1" => Some(1),
        "space2" => Some(2),
        "space3" => Some(3),
        "space4" => Some(4),
        "space5" => Some(5),
        "space6" => Some(6),
        "aistudio" => Some(7),
        "space8" => Some(8),
        "space9" => Some(9),
        "space10" => Some(10),
        "space11" => Some(11),
        "space12" => Some(12),
        "space13" => Some(13),
        "space14" => Some(14),
        "space15" => Some(15),
        "space16" => Some(16),
        "space17" => Some(17),
        "space18" => Some(18),
        "space19" => Some(19),
        "space20" => Some(20),
        "space21" => Some(21),
        "space22" => Some(22),
        "space23" => Some(23),
        "space24" => Some(24),
        "space25" => Some(25),
        "space26" => Some(26),
        "space27" => Some(27),
        "space28" => Some(28),
        "space29" => Some(29),
        "space30" => Some(30),
        _ => None,
    }
}

/// Parse daftar proses dari JSON; gagal -> kosong (seperti
/// `?: emptyList()` di Kotlin).
pub fn parse_procs(json: &str) -> Vec<ProcInfo> {
    serde_json::from_str::<Vec<ProcInfo>>(json).unwrap_or_default()
}

/// Parse daftar nama proses dari JSON; gagal -> kosong.
pub fn parse_process_names(json: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(json).unwrap_or_default()
}

/// Parse daftar service dari JSON; gagal -> kosong.
pub fn parse_services(json: &str) -> Vec<SvcInfo> {
    serde_json::from_str::<Vec<SvcInfo>>(json).unwrap_or_default()
}

/// Parse antrean revive dari JSON; gagal -> kosong.
pub fn parse_revive_queue(json: &str) -> Vec<i32> {
    serde_json::from_str::<Vec<i32>>(json).unwrap_or_default()
}

/// Parse registry dari JSON; gagal -> kosong (keputusan guard lalu
/// tidak punya entri — aman: tidak ada shed/revive/promosi Space).
pub fn parse_registry(json: &str) -> Vec<SlotEntry> {
    slot_registry::parse_entries(json).unwrap_or_default()
}

/// Parse watermark konfirmasi shed dari JSON; gagal -> kosong.
pub fn parse_watermark(json: &str) -> BTreeMap<String, i64> {
    match serde_json::from_str::<Value>(json) {
        Ok(Value::Object(map)) => map
            .iter()
            .filter_map(|(k, v)| match v {
                Value::Number(n) => n.as_i64().map(|ms| (k.clone(), ms)),
                _ => None,
            })
            .collect(),
        _ => BTreeMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir() -> std::path::PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("senzspace-guard-test-{}-{}", std::process::id(), n));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn proc(name: &str, importance: i32) -> ProcInfo {
        ProcInfo {
            name: name.to_string(),
            importance,
        }
    }

    fn entries(slots: &[i32]) -> Vec<SlotEntry> {
        slots
            .iter()
            .map(|s| SlotEntry::new(*s, "X", "#5B5BD6", "https://claude.ai", true))
            .collect()
    }

    fn write_status(root: &std::path::Path, suffix: &str, content: &str) {
        let dir = root.join("_live");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{}-status.txt", suffix)), content).unwrap();
    }

    fn write_snapshot(files: &std::path::Path, suffix: &str, content: &str) {
        std::fs::write(files.join(format!("api-page-{}.json", suffix)), content).unwrap();
    }

    const PKG: &str = "id.senzspace.debug";

    // ---- is_app_visible ----

    #[test]
    fn visible_hitung_empat_importance() {
        for imp in [
            IMPORTANCE_FOREGROUND,
            IMPORTANCE_FOREGROUND_SERVICE,
            IMPORTANCE_TOP_SLEEPING,
            IMPORTANCE_VISIBLE,
        ] {
            assert!(
                is_app_visible(&[proc("id.senzspace.debug:space1", imp)], PKG),
                "importance {} harus visible",
                imp
            );
        }
    }

    #[test]
    fn visible_tolak_importance_lain() {
        for imp in [130, 300, 400, 500] {
            assert!(
                !is_app_visible(&[proc("id.senzspace.debug:space1", imp)], PKG),
                "importance {} tidak boleh visible",
                imp
            );
        }
    }

    #[test]
    fn visible_tolak_paket_lain_dan_kosong() {
        assert!(!is_app_visible(
            &[proc("com.ss.android.ugc.trill", IMPORTANCE_FOREGROUND)],
            PKG
        ));
        assert!(!is_app_visible(&[], PKG));
        // Nama diawali paket tapi tanpa ":" tetap dihitung Kotlin
        // (startsWith(packageName)) — cermin persis.
        assert!(is_app_visible(
            &[proc("id.senzspace.debug", IMPORTANCE_FOREGROUND)],
            PKG
        ));
    }

    // ---- live_space_suffixes ----

    #[test]
    fn live_suffixes_filter_dan_dedup() {
        let names = vec![
            "id.senzspace.debug:space1".to_string(),
            "id.senzspace.debug:space1".to_string(),
            "id.senzspace.debug:aistudio".to_string(),
            "id.senzspace.debug:watchdog".to_string(),
            "id.senzspace.debug".to_string(),
            "com.ss.android.ugc.trill".to_string(),
        ];
        assert_eq!(
            live_space_suffixes(&names, PKG),
            vec!["aistudio".to_string(), "space1".to_string()]
        );
    }

    // ---- promote_all_decision ----

    #[test]
    fn promote_all_idempotent_dan_flag() {
        let names = vec!["id.senzspace.debug:space1".to_string()];
        let reg = entries(&[1, 2]);
        let d = promote_all_decision(true, true, true, &names, PKG, &reg);
        assert!(d.promote_api && d.promote_guard);
        assert_eq!(d.keepalive, vec![("space1".to_string(), "X".to_string())]);
        assert!(d.clear_flag);
        // Probe salah -> flag TETAP (clear_flag false), promosi tetap dicoba.
        let d2 = promote_all_decision(false, true, true, &names, PKG, &reg);
        assert!(!d2.clear_flag);
        assert!(d2.promote_api);
    }

    #[test]
    fn promote_all_api_mati_dan_guard_mati() {
        let names = vec!["id.senzspace.debug:space1".to_string()];
        let reg = entries(&[1]);
        let d = promote_all_decision(true, false, false, &names, PKG, &reg);
        assert!(!d.promote_api && !d.promote_guard);
        assert!(d.keepalive.is_empty());
        // guard_on=false tapi api hidup: api/guard dipromosikan, KeepAlive tidak.
        let d2 = promote_all_decision(true, true, false, &names, PKG, &reg);
        assert!(d2.promote_api && d2.promote_guard);
        assert!(d2.keepalive.is_empty());
    }

    // ---- pick_shed_victim ----

    #[test]
    fn shed_ram_aman_tidak_ada_korban() {
        let files = temp_dir();
        let root = temp_dir();
        // Proses background yang hidup (importance 400 = CACHED, bukan foreground).
        let procs = vec![proc("id.senzspace.debug:space1", 400)];
        assert_eq!(
            pick_shed_victim(
                &MemState {
                    avail_mb: 1000,
                    low_memory: false
                },
                &procs,
                PKG,
                &entries(&[1]),
                &files,
                &root
            ),
            -1
        );
        // Tepat 300 MB bukan kritis (Kotlin: availMb >= 300 -> return).
        assert_eq!(
            pick_shed_victim(
                &MemState {
                    avail_mb: 300,
                    low_memory: false
                },
                &procs,
                PKG,
                &entries(&[1]),
                &files,
                &root
            ),
            -1
        );
        // 299 MB kritis.
        assert_eq!(
            pick_shed_victim(
                &MemState {
                    avail_mb: 299,
                    low_memory: false
                },
                &procs,
                PKG,
                &entries(&[1]),
                &files,
                &root
            ),
            1,
            "299 MB + tidak foreground + hidup -> korban"
        );
        // lowMemory=true walau RAM besar.
        assert_eq!(
            pick_shed_victim(
                &MemState {
                    avail_mb: 5000,
                    low_memory: true
                },
                &procs,
                PKG,
                &entries(&[1]),
                &files,
                &root
            ),
            1
        );
    }

    #[test]
    fn shed_lewati_foreground_generating_mati() {
        let files = temp_dir();
        let root = temp_dir();
        // space1 foreground, space2 generating, space3 mati, space4 kandidat.
        write_snapshot(&files, "space2", "{\"generating\":true}");
        let procs = vec![
            proc("id.senzspace.debug:space1", 100),
            proc("id.senzspace.debug:space2", 400),
            proc("id.senzspace.debug:space4", 400),
        ];
        let reg = entries(&[1, 2, 3, 4]);
        assert_eq!(
            pick_shed_victim(
                &MemState {
                    avail_mb: 100,
                    low_memory: false
                },
                &procs,
                PKG,
                &reg,
                &files,
                &root
            ),
            4
        );
    }

    #[test]
    fn shed_semua_generating_nol() {
        let files = temp_dir();
        let root = temp_dir();
        write_snapshot(&files, "space1", "{\"generating\":true}");
        write_snapshot(&files, "space2", "{\"generating\":true}");
        let procs = vec![
            proc("id.senzspace.debug:space1", 400),
            proc("id.senzspace.debug:space2", 400),
        ];
        assert_eq!(
            pick_shed_victim(
                &MemState {
                    avail_mb: 100,
                    low_memory: false
                },
                &procs,
                PKG,
                &entries(&[1, 2]),
                &files,
                &root
            ),
            -1
        );
    }

    #[test]
    fn shed_pilih_lru_dan_seri_pertama_menang() {
        let files = temp_dir();
        let root = temp_dir();
        // space1 idle 5000, space2 idle 1000, space3 idle 1000 (seri -> space2).
        write_status(&root, "space1", "x|5000|5000");
        write_status(&root, "space2", "x|1000|1000");
        write_status(&root, "space3", "x|1000|1000");
        let procs = vec![
            proc("id.senzspace.debug:space1", 400),
            proc("id.senzspace.debug:space2", 400),
            proc("id.senzspace.debug:space3", 400),
        ];
        assert_eq!(
            pick_shed_victim(
                &MemState {
                    avail_mb: 100,
                    low_memory: false
                },
                &procs,
                PKG,
                &entries(&[1, 2, 3]),
                &files,
                &root
            ),
            2
        );
    }

    #[test]
    fn shed_visible_juga_foreground() {
        let files = temp_dir();
        let root = temp_dir();
        // Importance VISIBLE (200) dihitung foreground oleh MemoryGuard.
        let procs = vec![
            proc("id.senzspace.debug:space1", 200),
            proc("id.senzspace.debug:space2", 400),
        ];
        assert_eq!(
            pick_shed_victim(
                &MemState {
                    avail_mb: 100,
                    low_memory: false
                },
                &procs,
                PKG,
                &entries(&[1, 2]),
                &files,
                &root
            ),
            2
        );
    }

    #[test]
    fn last_activity_status_thumb_dan_gagal_baca() {
        let root = temp_dir();
        // Status: dom 7000, pix 9000 -> 9000.
        write_status(&root, "space1", "x|7000|9000|");
        assert_eq!(last_activity_ms(&root, "space1"), 9000);
        // Status ada tapi nilai 0 -> jatuh ke thumbnail (tidak ada -> 0).
        write_status(&root, "space2", "x|0|0");
        assert_eq!(last_activity_ms(&root, "space2"), 0);
        // Status tidak ada -> thumbnail (tidak ada -> 0).
        assert_eq!(last_activity_ms(&root, "space3"), 0);
        // Status isi rusak -> 0 semua -> thumbnail 0.
        write_status(&root, "space4", "bukan|angka|angka");
        assert_eq!(last_activity_ms(&root, "space4"), 0);
    }

    // ---- revive_decision ----

    #[test]
    fn revive_ditahan_api_mati_ram_kritis_asing() {
        let files = temp_dir();
        write_snapshot(&files, "space1", "{}");
        let procs = vec![proc("id.senzspace.debug:space1", 400)];
        let reg = entries(&[1]);
        // API mati -> antrean TIDAK berubah.
        let d = revive_decision(
            false,
            &MemState {
                avail_mb: 1000,
                low_memory: false,
            },
            &procs,
            PKG,
            &reg,
            &files,
            &[9],
        );
        assert_eq!(d.queue, vec![9]);
        assert!(d.revive.is_empty());
        assert_eq!(d.held.as_deref(), Some("api-dead"));
        // RAM kritis -> antrean TIDAK berubah.
        let d = revive_decision(
            true,
            &MemState {
                avail_mb: 1000,
                low_memory: true,
            },
            &procs,
            PKG,
            &reg,
            &files,
            &[9],
        );
        assert_eq!(d.queue, vec![9]);
        assert_eq!(d.held.as_deref(), Some("ram"));
        let d = revive_decision(
            true,
            &MemState {
                avail_mb: 299,
                low_memory: false,
            },
            &procs,
            PKG,
            &reg,
            &files,
            &[9],
        );
        assert_eq!(d.queue, vec![9]);
        assert_eq!(d.held.as_deref(), Some("ram"));
        // App asing foreground -> antrean dimutakhirkan, revive ditahan.
        let procs2 = vec![
            proc("id.senzspace.debug:space1", 400),
            proc("com.ss.android.ugc.trill", 100),
        ];
        let d = revive_decision(
            true,
            &MemState {
                avail_mb: 1000,
                low_memory: false,
            },
            &procs2,
            PKG,
            &entries(&[1, 2]),
            &files,
            &[],
        );
        assert!(d.queue.is_empty(), "space1 hidup, space2 belum dibuka");
        write_snapshot(&files, "space2", "{}");
        let d = revive_decision(
            true,
            &MemState {
                avail_mb: 1000,
                low_memory: false,
            },
            &procs2,
            PKG,
            &entries(&[1, 2]),
            &files,
            &[],
        );
        assert_eq!(d.queue, vec![2]);
        assert!(d.revive.is_empty());
        assert_eq!(d.held.as_deref(), Some("foreign"));
    }

    #[test]
    fn revive_maks_dua_terurut_dan_hidup_keluar_antrean() {
        let files = temp_dir();
        for s in ["space1", "space2", "space3"] {
            write_snapshot(&files, s, "{}");
        }
        let procs = vec![proc("id.senzspace.debug:space2", 400)];
        let reg = entries(&[1, 2, 3]);
        // Antrean awal berisi 2 (sudah hidup) + 5 (tidak di registry).
        let d = revive_decision(
            true,
            &MemState {
                avail_mb: 1000,
                low_memory: false,
            },
            &procs,
            PKG,
            &reg,
            &files,
            &[2, 5],
        );
        assert_eq!(d.queue, vec![1, 3, 5], "2 keluar, 1+3 masuk, 5 bertahan");
        assert_eq!(d.revive, vec![1, 3], "maks 2, terurut");
        assert!(d.held.is_none());
    }

    #[test]
    fn revive_tidak_membangkitkan_yang_belum_dibuka() {
        let files = temp_dir();
        let procs: Vec<ProcInfo> = vec![];
        let d = revive_decision(
            true,
            &MemState {
                avail_mb: 1000,
                low_memory: false,
            },
            &procs,
            PKG,
            &entries(&[1]),
            &files,
            &[],
        );
        assert!(d.queue.is_empty());
        assert!(d.revive.is_empty());
    }

    // ---- foreground_service_map ----

    #[test]
    fn fgs_map_kelas_dan_default() {
        let svcs = vec![
            SvcInfo {
                class_name: "id.senzspace.KeepAliveSpace1Service".to_string(),
                foreground: true,
            },
            SvcInfo {
                class_name: "id.senzspace.KeepAliveAiStudioService".to_string(),
                foreground: false,
            },
            SvcInfo {
                class_name: "id.senzspace.KeepAliveSpace9Service".to_string(),
                foreground: true,
            },
            SvcInfo {
                class_name: "id.senzspace.ApiService".to_string(),
                foreground: true,
            },
            SvcInfo {
                class_name: "com.lain.KeepAliveSpace2Service".to_string(),
                foreground: true,
            },
        ];
        let m = foreground_service_map(&svcs);
        assert_eq!(m.get("space1").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(m.get("aistudio").and_then(|v| v.as_bool()), Some(false));
        assert_eq!(m.get("space9").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(m.get("space2").and_then(|v| v.as_bool()), Some(false));
        assert_eq!(m.get("space10").and_then(|v| v.as_bool()), Some(false));
        assert_eq!(m.get("space30").and_then(|v| v.as_bool()), Some(false));
        assert_eq!(m.as_object().map(|o| o.len()), Some(30));
    }

    // ---- guard state ----

    #[test]
    fn state_bangun_dan_pulih() {
        let files = temp_dir();
        let mut counters = GuardCounters {
            shed_count: 3,
            last_shed_ms: 111,
            shed_confirmed_count: 2,
            shed_refused_count: 1,
            revive_count: 4,
            last_revive_ms: 222,
            ..Default::default()
        };
        counters
            .last_confirmed_shed_ms
            .insert("space1".to_string(), 99);
        write_guard_state(
            &files,
            1000,
            &counters,
            &[3, 1],
            Some("{\"space1\":true}"),
            None,
        );
        // Heartbeat + state tertulis atomik.
        assert_eq!(
            std::fs::read_to_string(files.join("guard-heartbeat")).unwrap(),
            "1000"
        );
        assert!(!files.join("guard-state.json.tmp").exists());
        let back = restore_guard_counters(&files);
        assert_eq!(back, counters);
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(files.join("guard-state.json")).unwrap())
                .unwrap();
        assert_eq!(v.get("heartbeat_ms").and_then(|x| x.as_i64()), Some(1000));
        assert_eq!(
            v.get("revive_queue")
                .and_then(|x| x.as_array())
                .map(|a| a.len()),
            Some(2)
        );
        assert_eq!(
            v.get("revive_queue")
                .and_then(|x| x.as_array())
                .and_then(|a| a.first())
                .and_then(|x| x.as_i64()),
            Some(1),
            "antrean terurut"
        );
        assert_eq!(
            v.get("fgs")
                .and_then(|x| x.get("space1"))
                .and_then(|x| x.as_bool()),
            Some(true)
        );
    }

    #[test]
    fn restore_tanpa_file_dan_rusak_nol() {
        let files = temp_dir();
        assert_eq!(restore_guard_counters(&files), GuardCounters::default());
        std::fs::write(files.join("guard-state.json"), "{bukan json").unwrap();
        assert_eq!(restore_guard_counters(&files), GuardCounters::default());
    }

    // ---- consume_shed_markers ----

    #[test]
    fn konsumsi_marker_tiga_jenis() {
        let files = temp_dir();
        // Ditolak (dihapus, dihitung).
        std::fs::write(
            files.join("shed-refused-2-5000.json"),
            "{\"slot\":2,\"refused_ms\":5000,\"reason\":\"foreground-refused\"}",
        )
        .unwrap();
        // Pending valid (dihapus, dihitung, last_shed_ms=6000).
        std::fs::write(
            files.join("shed-pending-3-6000.json"),
            "{\"slot\":3,\"sent_ms\":6000,\"source\":\"manual\"}",
        )
        .unwrap();
        // Pending sent_ms<=0 -> parse dari nama file (7000).
        std::fs::write(
            files.join("shed-pending-4-7000.json"),
            "{\"slot\":4,\"sent_ms\":0}",
        )
        .unwrap();
        // Konfirmasi (TIDAK dihapus, dihitung sekali).
        std::fs::write(files.join("shed-space1.json"), "{\"shed_ms\":8000}").unwrap();
        let mut wm = BTreeMap::new();
        wm.insert("space1".to_string(), 100);
        let out = consume_shed_markers(&files, &wm);
        assert_eq!(out.refused_delta, 1);
        assert_eq!(out.shed_delta, 2);
        assert_eq!(out.last_shed_ms, 7000);
        assert_eq!(out.confirmed_delta, 1);
        assert_eq!(out.watermark.get("space1"), Some(&8000));
        assert!(!files.join("shed-refused-2-5000.json").exists());
        assert!(!files.join("shed-pending-3-6000.json").exists());
        assert!(!files.join("shed-pending-4-7000.json").exists());
        assert!(
            files.join("shed-space1.json").exists(),
            "konfirmasi tidak dihapus"
        );
        // Konsumsi kedua: tidak ada yang baru dihitung.
        let out2 = consume_shed_markers(&files, &out.watermark);
        assert_eq!(out2.shed_delta, 0);
        assert_eq!(out2.refused_delta, 0);
        assert_eq!(out2.confirmed_delta, 0, "watermark mencegah hitung ganda");
    }

    // ---- marker JSON ----

    #[test]
    fn marker_json_bentuk() {
        let v: Value = serde_json::from_str(&shed_pending_marker_json(3, 6000)).unwrap();
        assert_eq!(v.get("slot").and_then(|x| x.as_i64()), Some(3));
        assert_eq!(v.get("sent_ms").and_then(|x| x.as_i64()), Some(6000));
        assert_eq!(v.get("source").and_then(|x| x.as_str()), Some("manual"));
        let v: Value =
            serde_json::from_str(&shed_refused_marker_json(2, 5000, "dead-activity")).unwrap();
        assert_eq!(
            v.get("reason").and_then(|x| x.as_str()),
            Some("dead-activity")
        );
    }

    // ---- KeepAlive helpers ----

    #[test]
    fn notif_id_suffix() {
        assert_eq!(notif_id_for_suffix("space1"), 1101);
        assert_eq!(notif_id_for_suffix("space6"), 1106);
        assert_eq!(notif_id_for_suffix("aistudio"), 1107);
        assert_eq!(notif_id_for_suffix("space8"), 1108);
        assert_eq!(notif_id_for_suffix("space10"), 1110);
        assert_eq!(notif_id_for_suffix("space11"), 1111);
        assert_eq!(notif_id_for_suffix("space30"), 1130);
        assert_eq!(notif_id_for_suffix("space"), 1100);
        assert_eq!(notif_id_for_suffix(""), 1100);
    }

    #[test]
    fn suffix_dari_kelas_dan_slot() {
        assert_eq!(
            suffix_from_service_class("KeepAliveSpace3Service").as_deref(),
            Some("space3")
        );
        assert_eq!(
            suffix_from_service_class("KeepAliveAiStudioService").as_deref(),
            Some("aistudio")
        );
        assert_eq!(
            suffix_from_service_class("KeepAliveSpace30Service").as_deref(),
            Some("space30")
        );
        assert_eq!(suffix_from_service_class("ApiService"), None);
        assert_eq!(slot_for_suffix("space1"), Some(1));
        assert_eq!(slot_for_suffix("aistudio"), Some(7));
        assert_eq!(slot_for_suffix("space10"), Some(10));
        assert_eq!(slot_for_suffix("space30"), Some(30));
        assert_eq!(slot_for_suffix("space"), None);
    }

    #[test]
    fn keep_alive_space_suffix_regex() {
        assert_eq!(
            keep_alive_space_suffix("id.senzspace.KeepAliveSpace12Service").as_deref(),
            Some("space12")
        );
        assert_eq!(
            keep_alive_space_suffix("id.senzspace.KeepAliveService"),
            None
        );
        assert_eq!(
            keep_alive_space_suffix("xKeepAliveSpace2ServiceY").as_deref(),
            Some("space2"),
            "find tidak di-jangkar seperti Regex Kotlin"
        );
        assert_eq!(keep_alive_space_suffix("KeepAliveSpaceXService"), None);
    }

    #[test]
    fn parse_json_gagal_jadi_kosong() {
        // Procs: valid -> isi; rusak / tipe salah -> kosong.
        let procs = parse_procs("[{\"name\":\"id.senzspace:space1\",\"importance\":100}]");
        assert_eq!(procs.len(), 1);
        assert_eq!(procs[0].name, "id.senzspace:space1");
        assert_eq!(procs[0].importance, 100);
        assert!(parse_procs("rusak").is_empty());
        assert!(parse_procs("[]").is_empty());
        assert!(parse_procs("[{\"name\":1}]").is_empty(), "tipe field salah -> gagal parse");
        // Nama proses: string saja; angka -> gagal.
        assert_eq!(parse_process_names("[\"a\",\"b\"]"), vec!["a".to_string(), "b".to_string()]);
        assert!(parse_process_names("[1]").is_empty());
        assert!(parse_process_names("").is_empty());
        // Services: foreground bool.
        let svcs = parse_services("[{\"class_name\":\"KeepAliveSpace1Service\",\"foreground\":true}]");
        assert_eq!(svcs.len(), 1);
        assert!(svcs[0].foreground);
        assert!(parse_services("null").is_empty());
        // Revive queue: int saja; string -> gagal total (bukan sebagian).
        assert_eq!(parse_revive_queue("[3,1,2]"), vec![3, 1, 2]);
        assert!(parse_revive_queue("[3,\"x\"]").is_empty());
        assert!(parse_revive_queue("{}").is_empty());
        // Registry: entri lengkap; preset default false bila hilang.
        let reg = parse_registry("[{\"slot\":1,\"name\":\"Gigi\",\"color\":\"#fff\",\"url\":\"https://claude.ai\"}]");
        assert_eq!(reg.len(), 1);
        assert_eq!(reg[0].slot, 1);
        assert!(!reg[0].preset);
        assert!(parse_registry("rusak").is_empty());
        assert!(parse_registry("[]").is_empty());
        // Watermark: angka saja yang masuk; string/float/bool dibuang;
        // bukan objek -> kosong.
        let wm = parse_watermark("{\"space1\":100,\"space2\":\"x\",\"space3\":1.5,\"space4\":true}");
        assert_eq!(wm.len(), 1);
        assert_eq!(wm["space1"], 100);
        assert!(parse_watermark("[1,2]").is_empty());
        assert!(parse_watermark("rusak").is_empty());
    }

    #[test]
    fn build_guard_state_json_batas() {
        let mut counters = GuardCounters::default();
        counters.shed_count = 2;
        counters.last_shed_ms = 500;
        counters.last_confirmed_shed_ms.insert("space1".to_string(), 50);
        // Antrean diurutkan; watermark dari counters bila None.
        let out = build_guard_state_json(1700000000000, &counters, &[3, 1, 2], None, None);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["heartbeat_ms"], 1700000000000i64);
        assert_eq!(v["shed_count"], 2);
        assert_eq!(v["revive_queue"], serde_json::json!([1, 2, 3]));
        assert_eq!(v["last_confirmed_shed_ms"]["space1"], 50);
        assert_eq!(v["fgs"], serde_json::json!({}));
        // fgs rusak -> {}; fgs bukan objek -> {}; confirmed eksplisit menang.
        let out2 = build_guard_state_json(0, &counters, &[], Some("rusak"), Some("{\"space2\":70}"));
        let v2: Value = serde_json::from_str(&out2).unwrap();
        assert_eq!(v2["fgs"], serde_json::json!({}));
        assert_eq!(v2["last_confirmed_shed_ms"]["space2"], 70);
        assert!(v2["last_confirmed_shed_ms"].get("space1").is_none());
        let out3 = build_guard_state_json(0, &counters, &[], Some("[1]"), None);
        let v3: Value = serde_json::from_str(&out3).unwrap();
        assert_eq!(v3["fgs"], serde_json::json!({}));
    }

    #[test]
    fn snapshot_generating_dan_ever_opened() {
        let dir = temp_dir();
        // Belum ada file -> false / false.
        assert!(!snapshot_generating(&dir, "space1"));
        assert!(!ever_opened(&dir, "space1"));
        // File ada tapi generating false -> false / true.
        std::fs::write(dir.join("api-page-space1.json"), "{\"generating\":false}").unwrap();
        assert!(!snapshot_generating(&dir, "space1"));
        assert!(ever_opened(&dir, "space1"));
        // generating true (string "true" juga true via opt_bool) -> true.
        std::fs::write(dir.join("api-page-space1.json"), "{\"generating\":true}").unwrap();
        assert!(snapshot_generating(&dir, "space1"));
        std::fs::write(dir.join("api-page-space1.json"), "{\"generating\":\"true\"}").unwrap();
        assert!(snapshot_generating(&dir, "space1"));
        // JSON rusak -> false (ever_opened tetap true: file ada).
        std::fs::write(dir.join("api-page-space1.json"), "rusak").unwrap();
        assert!(!snapshot_generating(&dir, "space1"));
        assert!(ever_opened(&dir, "space1"));
    }
}
