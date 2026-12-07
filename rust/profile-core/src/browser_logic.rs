//! Logika murni BrowserActivity — FASE 8.
//!
//! Cermin persis `BrowserActivity.kt` (bagian yang tidak menyentuh
//! WebView / View / Context / callback Android):
//! - [`clean_js`]: `cleanJs` — rapikan hasil `evaluateJavascript`.
//! - [`snapshot_generating`]: `snapshotGenerating` — baca flag
//!   `generating` dari file snapshot halaman.
//! - [`apply_orch_flags`]: `applyOrchFlags` — terapkan flag
//!   orkestrator ke state eksekutor; kembalikan packed penugasan
//!   (`"editor_found=1;cycles+=1;..."`) yang diterapkan Kotlin
//!   (state + efek `removeCallbacks` tetap milik Kotlin).
//! - [`tts_record_status_json`]: JSON file status tts-record
//!   (skema sama dengan `api-tts-*.json`).
//! - [`studio_dashboard_empty_data_json`] +
//!   [`studio_dashboard_empty_detail`]: `finishStudioDashboardEmpty`.
//! - [`studio_publish_labels`] + [`studio_publish_running_text`]:
//!   `runStudioClickPublish` (label tombol + teks status).
//! - [`parse_switch_pool`]: `parseSwitchPool` — urai rencana pool
//!   `"only_one" / "none" / "ok|slot,slot"` dari `ui_nav::switch_pool`.
//! - [`tts_record_save_decision`]: keputusan status sesudah
//!   `saveDownloadedBytes` menyimpan rekaman manual.

use crate::jsonx::kotlin_trim;

/// Rapikan hasil `evaluateJavascript`: trim + buang satu pasang
/// tanda kutip pembungkus — persis `cleanJs` Kotlin.
pub fn clean_js(raw: Option<&str>) -> String {
    match raw {
        None => String::new(),
        Some(s) => {
            let t = kotlin_trim(s);
            t.strip_prefix('"')
                .and_then(|x| x.strip_suffix('"'))
                .unwrap_or(t)
                .to_string()
        }
    }
}

/// Baca flag `generating` dari isi file snapshot halaman
/// (`api-page-<suffix>.json`); `false` bila file tidak ada / rusak.
pub fn snapshot_generating(file_text: Option<&str>) -> bool {
    let Some(text) = file_text else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    v.get("generating").and_then(|g| g.as_bool()).unwrap_or(false)
}

/// Terapkan flag orkestrator ke state eksekutor.
///
/// Masukan: flag dipisah `,` (persis `applyOrchFlags` Kotlin).
/// Keluaran: penugasan dipisah `;`, diterapkan Kotlin ke field-nya:
/// - `editor_found=1` — `ttsEditorFound=true`, `ttsCreateAttempts=0`.
/// - `cycles+=1` — `ttsDiagnoseCycles++`.
/// - `clear_prompt=1` — `promptRunning=false`, `pendingPromptText`
///   + `pendingPromptFiles` dikosongkan.
/// - `clear_studio=1` — `studioRunning=false`, `pendingStudioAction`
///   dikosongkan.
/// - `clear_studio_upload=1` — seperti `clear_studio` + `pendingStudioFile`,
///   `pendingStudioTitle`, `pendingStudioDescription`,
///   `pendingStudioSchedule`, `studioUploadFileName` dikosongkan.
/// - `select_clicked=1` — `studioSelectFilesClicked=true`.
/// - `empty_retried=1` — `studioDashboardEmptyRetried=true`.
/// - `run_reset=1` — `ttsDownloadRetried=false`, `ttsDownloadInfo` +
///   `ttsDownloadCandidates` dikosongkan.
/// - `tts_done=1` — `ttsRunning=false`, `pendingTtsScript` dikosongkan,
///   `ttsFallbackDeadlineMs=0` (Kotlin JUGA memanggil
///   `ttsHandler.removeCallbacks(ttsWatchdogRunnable)` — efek, bukan state).
/// - `download_retried=1` — `ttsDownloadRetried=true`.
/// - `style_attempt=N` — `ttsStyleAttempt=N` (bila N angka).
/// - `load_home` / `direct_record` — ditangani `applyTtsTransition`,
///   di sini tanpa keluaran. Flag tak dikenal diabaikan.
pub fn apply_orch_flags(flags: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    if flags.is_empty() {
        return String::new();
    }
    for f in flags.split(',') {
        match f {
            "editor_found" => out.push("editor_found=1".to_string()),
            "cycles" => out.push("cycles+=1".to_string()),
            "clear_prompt" => out.push("clear_prompt=1".to_string()),
            "clear_studio" => out.push("clear_studio=1".to_string()),
            "clear_studio_upload" => out.push("clear_studio_upload=1".to_string()),
            "select_clicked" => out.push("select_clicked=1".to_string()),
            "empty_retried" => out.push("empty_retried=1".to_string()),
            "run_reset" => out.push("run_reset=1".to_string()),
            "tts_done" => out.push("tts_done=1".to_string()),
            "download_retried" => out.push("download_retried=1".to_string()),
            "load_home" | "direct_record" => {}
            _ => {
                if let Some(n) = f.strip_prefix("style_attempt=") {
                    if n.parse::<i64>().is_ok() {
                        out.push(format!("style_attempt={}", n));
                    }
                }
            }
        }
    }
    out.join(";")
}

/// JSON file status tts-record — urutan kunci persis Kotlin
/// (`status`, `detail`, `updated`, lalu `file` bila tidak kosong,
/// `bytes` bila > 0).
pub fn tts_record_status_json(
    state: &str,
    message: &str,
    file: &str,
    bytes: i64,
    now_ms: i64,
) -> String {
    let mut s = format!(
        "{{\"status\":{},\"detail\":{},\"updated\":{}",
        serde_json::to_string(state).unwrap_or_else(|_| "\"\"".to_string()),
        serde_json::to_string(message).unwrap_or_else(|_| "\"\"".to_string()),
        now_ms
    );
    if !file.is_empty() {
        s.push_str(&format!(
            ",\"file\":{}",
            serde_json::to_string(file).unwrap_or_else(|_| "\"\"".to_string())
        ));
    }
    if bytes > 0 {
        s.push_str(&format!(",\"bytes\":{}", bytes));
    }
    s.push('}');
    s
}

/// Data JSON dasbor kosong — semua field string kosong, `topVideos` [].
/// Persis `finishStudioDashboardEmpty` Kotlin.
pub fn studio_dashboard_empty_data_json() -> String {
    "{\"channel\":\"\",\"subscribers\":\"\",\"views28d\":\"\",\"watchHours28d\":\"\",\"topVideos\":[]}".to_string()
}

/// Teks detail dasbor kosong — persis `finishStudioDashboardEmpty` Kotlin.
pub fn studio_dashboard_empty_detail(reason: &str) -> String {
    format!(
        "dasbor dibaca KOSONG — {}; halaman mungkin belum lengkap (channel: ?, subscriber: ?, 0 video teratas)",
        reason
    )
}

/// Label tombol Publish/Schedule sebagai array JSON — persis
/// `runStudioClickPublish` Kotlin (`["schedule","jadwalkan"]` bila
/// dijadwalkan, `["publish","publikasikan"]` bila langsung terbit).
pub fn studio_publish_labels(scheduled: bool) -> String {
    if scheduled {
        "[\"schedule\",\"jadwalkan\"]".to_string()
    } else {
        "[\"publish\",\"publikasikan\"]".to_string()
    }
}

/// Teks status saat tombol Publish/Schedule diklik — persis Kotlin.
pub fn studio_publish_running_text(scheduled: bool) -> &'static str {
    if scheduled {
        "menjadwalkan video"
    } else {
        "menerbitkan video"
    }
}

/// Urai rencana pool kandidat pindah Space — persis `parseSwitchPool`
/// Kotlin. `slots_csv` = slot yang dikenal, dipisah `,`.
/// - `"only_one"` -> `Ok("null")` (pemanggil menampilkan "Hanya 1 Space").
/// - `"none"` -> `Ok("empty")` (pemanggil menampilkan "Tidak ada Space aktif lain").
/// - `"ok|1,2"` -> `Ok("ok|1,2")` (slot HARUS dikenal).
/// - Selain itu / slot tak dikenal / bukan angka -> `Err` dengan pesan
///   persis Kotlin (`"switch_pool slot tak dikenal: N"` /
///   `"switch_pool cacat: <plan>"`); bukan angka -> `"angka slot tidak valid: <tok>"`.
pub fn parse_switch_pool(plan: &str, slots_csv: &str) -> Result<String, String> {
    if plan == "only_one" {
        return Ok("null".to_string());
    }
    if plan == "none" {
        return Ok("empty".to_string());
    }
    if let Some(rest) = plan.strip_prefix("ok|") {
        let known: Vec<&str> = slots_csv.split(',').collect();
        let mut out: Vec<String> = Vec::new();
        for tok in rest.split(',') {
            if tok.parse::<i64>().is_err() {
                return Err(format!("angka slot tidak valid: {}", tok));
            }
            if !known.contains(&tok) {
                return Err(format!("switch_pool slot tak dikenal: {}", tok));
            }
            out.push(tok.to_string());
        }
        return Ok(format!("ok|{}", out.join(",")));
    }
    Err(format!("switch_pool cacat: {}", plan))
}

/// Keputusan status sesudah rekaman manual tersimpan — persis
/// `saveDownloadedBytes` Kotlin. Keluaran packed
/// `"status|detail|file|bytes"`; `verdict=="ok"` -> done, bila tidak
/// failed (detail = `gate_detail` bila verdict tidak kosong — persis
/// cabang Kotlin `if (ttsRecordGateVerdict.isNotEmpty())`, walau
/// `gate_detail` sendiri kosong; bila verdict kosong -> kalimat baku).
pub fn tts_record_save_decision(
    verdict: &str,
    gate_detail: &str,
    dest_name: &str,
    dest_len: i64,
) -> String {
    if verdict == "ok" {
        format!(
            "done|rekaman tersimpan: {} ({})|{}|{}",
            dest_name, gate_detail, dest_name, dest_len
        )
    } else {
        let detail = if verdict.is_empty() {
            "rekaman tidak lengkap (verdict tidak diterima)".to_string()
        } else {
            gate_detail.to_string()
        };
        format!("failed|{}|{}|{}", detail, dest_name, dest_len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_js_buang_kutip_dan_trim() {
        assert_eq!(clean_js(None), "");
        assert_eq!(clean_js(Some("  \"abc\"  ")), "abc");
        assert_eq!(clean_js(Some("\"a\\\"b\"")), "a\\\"b");
        assert_eq!(clean_js(Some("tanpa-kutip")), "tanpa-kutip");
        assert_eq!(clean_js(Some("\"cuma-depan")), "\"cuma-depan");
    }

    #[test]
    fn snapshot_generating_baca_flag() {
        assert!(snapshot_generating(Some(
            "{\"generating\":true,\"url\":\"https://claude.ai\"}"
        )));
        assert!(!snapshot_generating(Some("{\"generating\":false}")));
        assert!(!snapshot_generating(Some("{\"url\":\"x\"}")));
        assert!(!snapshot_generating(Some("bukan-json")));
        assert!(!snapshot_generating(None));
    }

    #[test]
    fn orch_flags_semua_cabang() {
        assert_eq!(apply_orch_flags(""), "");
        assert_eq!(
            apply_orch_flags("editor_found,cycles,clear_prompt,clear_studio,clear_studio_upload,select_clicked,empty_retried,run_reset,tts_done,download_retried,style_attempt=3,load_home,direct_record,aneh"),
            "editor_found=1;cycles+=1;clear_prompt=1;clear_studio=1;clear_studio_upload=1;select_clicked=1;empty_retried=1;run_reset=1;tts_done=1;download_retried=1;style_attempt=3"
        );
        assert_eq!(apply_orch_flags("style_attempt=xx"), "");
        assert_eq!(apply_orch_flags("style_attempt="), "");
    }

    #[test]
    fn tts_record_status_json_urutan_dan_field() {
        assert_eq!(
            tts_record_status_json("done", "ok", "", 0, 1000),
            "{\"status\":\"done\",\"detail\":\"ok\",\"updated\":1000}"
        );
        assert_eq!(
            tts_record_status_json("done", "rekaman \"x\"", "a.webm", 42, 1000),
            "{\"status\":\"done\",\"detail\":\"rekaman \\\"x\\\"\",\"updated\":1000,\"file\":\"a.webm\",\"bytes\":42}"
        );
    }

    #[test]
    fn studio_dashboard_empty_persis_kotlin() {
        assert_eq!(
            studio_dashboard_empty_data_json(),
            "{\"channel\":\"\",\"subscribers\":\"\",\"views28d\":\"\",\"watchHours28d\":\"\",\"topVideos\":[]}"
        );
        assert_eq!(
            studio_dashboard_empty_detail("tunggu habis"),
            "dasbor dibaca KOSONG — tunggu habis; halaman mungkin belum lengkap (channel: ?, subscriber: ?, 0 video teratas)"
        );
    }

    #[test]
    fn studio_publish_label_dan_teks() {
        assert_eq!(studio_publish_labels(true), "[\"schedule\",\"jadwalkan\"]");
        assert_eq!(studio_publish_labels(false), "[\"publish\",\"publikasikan\"]");
        assert_eq!(studio_publish_running_text(true), "menjadwalkan video");
        assert_eq!(studio_publish_running_text(false), "menerbitkan video");
    }

    #[test]
    fn switch_pool_tiga_bentuk_dan_gagal() {
        assert_eq!(parse_switch_pool("only_one", "1,2").unwrap(), "null");
        assert_eq!(parse_switch_pool("none", "1,2").unwrap(), "empty");
        assert_eq!(parse_switch_pool("ok|2,1", "1,2,3").unwrap(), "ok|2,1");
        assert_eq!(
            parse_switch_pool("ok|9", "1,2").unwrap_err(),
            "switch_pool slot tak dikenal: 9"
        );
        assert_eq!(
            parse_switch_pool("ok|x", "1,2").unwrap_err(),
            "angka slot tidak valid: x"
        );
        assert_eq!(
            parse_switch_pool("rusak", "1,2").unwrap_err(),
            "switch_pool cacat: rusak"
        );
    }

    #[test]
    fn tts_record_save_decision_verdict() {
        assert_eq!(
            tts_record_save_decision("ok", "72 dtk", "a.webm", 100),
            "done|rekaman tersimpan: a.webm (72 dtk)|a.webm|100"
        );
        assert_eq!(
            tts_record_save_decision("gagal", "audio pendek", "a.webm", 50),
            "failed|audio pendek|a.webm|50"
        );
        assert_eq!(
            tts_record_save_decision("", "", "a.webm", 50),
            "failed|rekaman tidak lengkap (verdict tidak diterima)|a.webm|50"
        );
        // Persis Kotlin: verdict tidak kosong tapi gate detail kosong
        // -> detail kosong (bukan kalimat baku).
        assert_eq!(
            tts_record_save_decision("gagal", "", "a.webm", 50),
            "failed||a.webm|50"
        );
    }
}
