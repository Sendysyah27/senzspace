//! Orkestrasi eksekutor prompt/TTS/Studio — FASE 7.
//!
//! Cermin persis percabangan `when (decision)` di `BrowserActivity.kt`
//! (langkah-langkah `runPrompt*`, `runTts*`, `runStudio*`, `wait*`).
//! Tiap fungsi di sini MENERIMA hasil evaluasi JS yang sudah diparse
//! (keputusan + angka + teks) dan mengembalikan SATU transisi packed:
//!
//! ```text
//! next|arg|tries|delay|kind|flags|text
//! ```
//!
//! - `next`: nama langkah berikut dalam keluarga yang sama
//!   (`diagnose`, `fill`, `style`, `wait_done`, `processing`, ...),
//!   atau `none` (tidak ada langkah berikut) atau `continue` (Kotlin
//!   melanjutkan logika bersarangnya sendiri — transisi tidak memutuskan).
//! - `arg`: parameter langkah berikut (mis. nama langkah Studio
//!   `elements`/`checks`/`visibility`, alasan dump, nama file).
//! - `tries`: `triesLeft` baru untuk langkah berikut (0 bila tidak ada).
//! - `delay`: milidetik `postDelayed`; 0 = panggil langsung.
//! - `kind`: penulisan status sebelum langkah berikut — `running`,
//!   `done`, `sent`, `fail`, `fail_evidence` (gagal + bukti halaman),
//!   atau `none` (tidak menulis status).
//! - `flags`: efek samping bidang, pisah koma — `editor_found`
//!   (ttsEditorFound=true, ttsCreateAttempts=0), `cycles`
//!   (ttsDiagnoseCycles++), `clear_prompt`, `clear_studio`,
//!   `clear_studio_upload`, `select_clicked`, `load_home`
//!   (muat beranda AI Studio), `direct_record`, `download_retried`,
//!   `run_reset`, `tts_done`, `empty_retried`, `style_attempt=N`.
//! - `text`: pesan status/gagal VERBATIM dari Kotlin — PALING AKHIR
//!   supaya karakter `|` di dalam pesan tidak merusak pemisah
//!   (Kotlin `split("|", limit = 7)`).
//!
//! Efek samping Android (WebView, tap, Handler, file) TETAP di Kotlin —
//! Rust hanya memutuskan langkah + pesan. Pesan di sini HARUS sama persis
//! dengan yang dulu ditulis Kotlin, termasuk tanda baca dan ejaan.

use crate::jsonx::is_blank_java;

/// Satu transisi orkestrator.
pub fn pack(
    next: &str,
    arg: &str,
    tries: i64,
    delay: i64,
    kind: &str,
    flags: &str,
    text: &str,
) -> String {
    format!("{}|{}|{}|{}|{}|{}|{}", next, arg, tries, delay, kind, flags, text)
}

/// Transisi gagal jujur (tidak ada langkah berikut).
fn fail(text: &str) -> String {
    pack("none", "", 0, 0, "fail", "", text)
}

/// Transisi gagal jujur + bukti halaman (failStudioWithEvidence).
fn fail_evidence(text: &str) -> String {
    pack("none", "", 0, 0, "fail_evidence", "", text)
}

// ================= PROMPT =================

/// `runPromptDiagnose`: keputusan diagnose composer.
/// `has_files` = ada file lampiran pending (lanjut attach, bukan isi).
pub fn prompt_diagnose(decision: &str, labels: &str, has_files: bool, tries_left: i64) -> String {
    match decision {
        "found" => {
            let next = if has_files { "attach" } else { "fill" };
            pack(
                next,
                "",
                0,
                0,
                "running",
                "",
                &format!("kolom chat ketemu; tombol: {}", labels),
            )
        }
        "retry" => pack("diagnose", "", tries_left - 1, 2000, "none", "", ""),
        _ => fail(&format!(
            "kolom chat Claude tidak ketemu (tombol: {} - mungkin belum login)",
            labels
        )),
    }
}

/// `runPromptFill`: klasifikasi hasil isi kolom.
pub fn prompt_fill(code: &str, detail: &str) -> String {
    match code {
        "other" => fail(&format!("kolom chat berisi teks lain: {}", detail)),
        "nocomposer" => fail("kolom chat tidak ketemu"),
        "clearfail" => fail(&format!(
            "teks lama di kolom chat tidak bisa dihapus: {}",
            detail
        )),
        _ => pack("fill_verify", "", 0, 500, "none", "", ""),
    }
}

/// `runPromptFillVerify`: klasifikasi verifikasi isi kolom.
pub fn prompt_fill_verify(code: &str, detail: &str) -> String {
    match code {
        "ok" => pack("send", "", 0, 0, "none", "", ""),
        "nocomposer" => fail("kolom chat tidak ketemu (sesudah isi teks)"),
        "mismatch" => fail(&format!(
            "teks tidak terdaftar di composer (isi kolom: {})",
            detail
        )),
        "nosend" => fail("tombol kirim tidak ketemu sesudah isi teks"),
        "senddisabled" => fail(
            "tombol kirim nonaktif sesudah isi teks (teks sudah terdaftar di composer)",
        ),
        _ => fail("teks prompt tidak terverifikasi di kolom chat"),
    }
}

/// `runPromptSend`: klasifikasi hasil klik kirim.
pub fn prompt_send(code: &str) -> String {
    match code {
        "clicked" => pack(
            "verify_send",
            "",
            5,
            0,
            "running",
            "",
            "tombol kirim diklik - memverifikasi pesan terkirim",
        ),
        "disabled" => fail("tombol kirim nonaktif (teks/lampiran belum diterima Claude)"),
        "responding" => fail("Claude sedang menjawab (pesan masih di kolom chat)"),
        _ => fail("tombol kirim tidak ketemu"),
    }
}

/// `runPromptVerifySend`: keputusan verifikasi kirim.
pub fn prompt_verify_send(decision: &str, tries_left: i64) -> String {
    match decision {
        "ok" => pack(
            "none",
            "",
            0,
            0,
            "sent",
            "clear_prompt",
            "terkirim - Claude sedang menjawab",
        ),
        "retry" => pack("verify_send", "", tries_left - 1, 2000, "none", "", ""),
        "fail_incomposer" => fail("pesan tidak terkirim (masih di kolom chat)"),
        _ => fail("pesan tidak terverifikasi terkirim sesudah klik Send"),
    }
}

// ================= TTS =================

/// `runTtsDiagnose`: keputusan diagnose halaman TTS.
/// `cycles` = nilai ttsDiagnoseCycles SAAT INI (teks memakai cycles+1).
pub fn tts_diagnose(
    decision: &str,
    ta_labels: &str,
    model_text: &str,
    url_path: &str,
    tries_left: i64,
    cycles: i64,
) -> String {
    match decision {
        "editor" => pack(
            "style",
            "",
            0,
            0,
            "running",
            "editor_found",
            &format!(
                "editor dialog TTS ketemu (kolom: {}; model aktif: {})",
                ta_labels, model_text
            ),
        ),
        "create" => pack(
            "create_dialog",
            "",
            0,
            0,
            "running",
            "",
            "halaman TTS ketemu - membuka dialog baru",
        ),
        "retry" => pack(
            "diagnose",
            "",
            tries_left - 1,
            2000,
            "running",
            "",
            &format!(
                "mencari halaman TTS AI Studio (percobaan {}/5)",
                6 - tries_left
            ),
        ),
        "model_flow" => pack(
            "model_flow",
            "",
            0,
            0,
            "running",
            "",
            "menuju pemilihan model TTS (Run settings)",
        ),
        "docs_home" => {
            let where_ = if url_path.contains("/docs") {
                "halaman /docs".to_string()
            } else {
                format!("halaman bukan TTS ({})", url_path)
            };
            pack(
                "diagnose",
                "",
                5,
                4000,
                "running",
                "cycles,load_home",
                &format!("{} — kembali ke beranda TTS (siklus {})", where_, cycles + 1),
            )
        }
        _ => pack(
            "diagnose",
            "",
            5,
            2000,
            "running",
            "cycles",
            &format!("menunggu render halaman TTS (siklus {})", cycles + 1),
        ),
    }
}

/// `runTtsModelFlow`: tombol Run settings ada (`clean == "1"`) atau tidak.
pub fn tts_model_flow(clean: &str) -> String {
    if clean == "1" {
        pack("pick_model_card", "", 0, 1500, "none", "", "")
    } else {
        pack("dump_inventory", "tombol Run settings tidak ketemu", 0, 0, "none", "", "")
    }
}

/// `runTtsPickModelCard`: kartu model aktif ketemu atau tidak.
pub fn tts_pick_model_card(picked: &str) -> String {
    if is_blank_java(picked) || picked == "0" {
        pack(
            "dump_inventory",
            "kartu model tidak ketemu di panel Run settings",
            0,
            0,
            "none",
            "",
            "",
        )
    } else {
        pack(
            "pick_model_entry",
            "",
            0,
            2000,
            "running",
            "",
            &format!("kartu model dibuka: {} - memilih model TTS", picked),
        )
    }
}

/// `runTtsPickModelEntry`: entri model TTS ketemu atau tidak.
pub fn tts_pick_model_entry(picked: &str, want: &str) -> String {
    if is_blank_java(picked) || picked == "0" {
        pack("dump_menu", want, 0, 0, "none", "", "")
    } else {
        pack(
            "create_dialog",
            "",
            0,
            2000,
            "running",
            "",
            &format!("model TTS dipilih: {} - membuka dialog baru", picked),
        )
    }
}

/// `runTtsAutoOpenPanel` (v0.1.87): verifikasi langkah B auto-open —
/// panel Run settings kebuka (`probe` = `"open|<id model>"`) atau
/// belum (`"closed"`). `attempts` = ketuk yang sudah dilakukan
/// (termasuk yang barusan). Panel kebuka + model sudah Flash Lite
/// TTS -> tutup panel; panel kebuka + model lain -> buka pilihan
/// model; panel ketutup -> ketuk lagi (maks 2 ketuk total).
pub fn tts_auto_open_panel(probe: &str, attempts: i64) -> String {
    if let Some(id) = probe.strip_prefix("open|") {
        if id.to_lowercase().contains("lite") {
            pack(
                "auto_open_close",
                "",
                0,
                0,
                "running",
                "",
                "model TTS sudah Gemini 3.8 Flash Lite TTS - menutup panel Run settings",
            )
        } else {
            pack(
                "auto_open_picker",
                "",
                0,
                0,
                "running",
                "",
                &format!(
                    "panel Run settings kebuka (model: {}) - membuka pilihan model",
                    if id.is_empty() { "?" } else { id }
                ),
            )
        }
    } else if attempts < 2 {
        pack(
            "auto_open_panel",
            "",
            attempts,
            1200,
            "running",
            "",
            &format!(
                "panel Run settings belum kebuka (ketuk {}/2) - ketuk lagi tombol kanan atas",
                attempts
            ),
        )
    } else {
        pack(
            "dump_inventory",
            "panel Run settings tidak kebuka sesudah 2 ketuk tombol kanan atas",
            0,
            0,
            "none",
            "",
            "",
        )
    }
}

/// `runTtsAutoOpenPicker` (v0.1.87): verifikasi langkah C auto-open —
/// Model selection kebuka + tab Starred (`probe == "1"`) atau tidak.
pub fn tts_auto_open_picker(probe: &str) -> String {
    if probe == "1" {
        pack(
            "auto_open_pick",
            "",
            0,
            0,
            "running",
            "",
            "Model selection kebuka (tab Starred) - memilih model TTS",
        )
    } else {
        pack(
            "dump_inventory",
            "Model selection tidak kebuka sesudah ketuk kartu model",
            0,
            0,
            "none",
            "",
            "",
        )
    }
}

/// `runTtsAutoOpenPick` (v0.1.87): verifikasi langkah D auto-open —
/// sesudah ketuk entri model + buka lagi panel, kartu panel harus
/// menunjukkan Flash Lite TTS (`probe` = `"open|<id model>"`).
pub fn tts_auto_open_pick(probe: &str) -> String {
    if let Some(id) = probe.strip_prefix("open|") {
        if id.to_lowercase().contains("lite") {
            pack(
                "auto_open_close",
                "",
                0,
                0,
                "running",
                "",
                &format!("model TTS dipilih: {} - menutup panel Run settings", id),
            )
        } else {
            pack(
                "dump_inventory",
                &format!(
                    "model TTS tidak berubah jadi Flash Lite TTS sesudah dipilih ({})",
                    if id.is_empty() { "?" } else { id }
                ),
                0,
                0,
                "none",
                "",
                "",
            )
        }
    } else {
        pack(
            "dump_inventory",
            "panel Run settings tidak kebuka sesudah pilih model",
            0,
            0,
            "none",
            "",
            "",
        )
    }
}

/// `runTtsCreateDialog`: kartu "Create new dialog" ketemu (`valid`)
/// atau tidak. `cx`/`cy` = titik tap (CSS px x scale, dibulatkan Kotlin).
pub fn tts_create_dialog(valid: bool, label: &str, cx: i64, cy: i64, attempts: i64) -> String {
    if !valid {
        pack(
            "dump_inventory",
            "tombol 'Create new dialog' tidak ketemu setelah pilih model",
            0,
            0,
            "none",
            "",
            "",
        )
    } else {
        pack(
            "tap_create",
            "",
            5,
            2000,
            "running",
            "",
            &format!(
                "kartu dialog baru diketuk: {} @{},{} (percobaan {}/3)",
                label, cx, cy, attempts
            ),
        )
    }
}

/// `runTtsStyle` (label tombol Style): format suara sudah menempel
/// (`label` mengandung `probe`) atau belum.
pub fn tts_style_label(label: &str, probe: &str) -> String {
    if !probe.is_empty() && label.contains(probe) {
        pack(
            "speaker",
            "",
            0,
            0,
            "running",
            "",
            "format suara sudah menempel (sebelum percobaan 1) - lanjut pilih speaker",
        )
    } else {
        pack(
            "wait_style_button",
            "",
            10,
            0,
            "running",
            "",
            "membuka pengaturan Style",
        )
    }
}

/// `waitTtsStyleButton`: tombol Style ketemu (`clean` = via btn/role/leaf)
/// atau belum (`"0"`).
pub fn tts_style_button(clean: &str, tries_left: i64) -> String {
    if clean == "0" {
        if tries_left <= 0 {
            pack("dump_buttons", "", 0, 0, "none", "", "")
        } else {
            pack("wait_style_button", "", tries_left - 1, 1000, "none", "", "")
        }
    } else {
        pack(
            "wait_style_field",
            "",
            10,
            0,
            "running",
            "",
            &format!("tombol Style ketemu (via {}) - mengisi format suara", clean),
        )
    }
}

/// `waitTtsStyleField` (langkah cari kolom): kolom ketemu (`clean == "1"`)
/// atau belum. Ketemu -> `attempt_fill` (Kotlin lanjut ke percobaan isi
/// sesuai nomor `attempt`); belum -> retry / gagal.
pub fn tts_style_field_found(clean: &str, tries_left: i64, attempt: i64) -> String {
    if clean != "1" {
        if tries_left <= 0 {
            fail(&format!(
                "kolom 'Describe the voice style' tidak muncul setelah Style dibuka (percobaan {})",
                attempt
            ))
        } else {
            pack("wait_style_field", "", tries_left - 1, 1000, "none", "", "")
        }
    } else {
        pack("attempt_fill", "", 0, 0, "none", "", "")
    }
}

/// `waitTtsStyleField` (percobaan 1, isi lewat JS): panjang isi balik.
pub fn tts_style_fill_len(len: i64, attempt: i64) -> String {
    if len <= 0 {
        fail(&format!(
            "kolom 'Describe the voice style' tidak terisi (percobaan {})",
            attempt
        ))
    } else {
        pack("verify_style", "", 0, 600, "none", "", "")
    }
}

/// `verifyTtsStyleClosed` verifikasi 1 (isi kotak sebelum tutup):
/// `v1` mengandung `probe` atau tidak.
pub fn tts_style_verify1(v1: &str, probe: &str) -> String {
    if !probe.is_empty() && v1.contains(probe) {
        pack("continue", "", 0, 0, "none", "", "")
    } else {
        pack("retry_style", "", 0, 0, "none", "", "")
    }
}

/// `verifyTtsStyleClosed` verifikasi 2 (label tombol tertutup):
/// `label` mengandung `probe` atau tidak.
pub fn tts_style_verify2(label: &str, probe: &str, attempt: i64) -> String {
    if !probe.is_empty() && label.contains(probe) {
        pack(
            "speaker",
            "",
            0,
            0,
            "running",
            &format!("style_attempt={}", attempt),
            &format!(
                "format suara menempel (percobaan {}, tombol Style menampilkan format) - lanjut pilih speaker",
                attempt
            ),
        )
    } else {
        pack("retry_style", "", 0, 0, "none", "", "")
    }
}

/// `retryTtsStyle`: percobaan berikut (1->2 ketik IME, 2->3 KeyEvent,
/// 3->4 tap+IME) atau gagal total sesudah percobaan 4.
pub fn tts_style_retry(attempt: i64) -> String {
    if attempt < 4 {
        let next = match attempt {
            1 => "coba ketik lewat keyboard",
            2 => "coba ketik lewat tombol keyboard",
            _ => "coba tap beneran + IME hidup",
        };
        pack(
            "style_retry",
            "",
            attempt + 1,
            1000,
            "running",
            "",
            &format!(
                "format suara belum menempel (percobaan {}) - {}",
                attempt, next
            ),
        )
    } else {
        pack("dump_style", "", 0, 0, "none", "", "")
    }
}

/// `ensureStyleMenuOpen` (cek pertama): kolom ada (`state` diawali
/// `field`) -> `continue` (Kotlin panggil onReady); tidak ada -> buka lagi.
pub fn tts_style_menu_open(state: &str, attempt: i64) -> String {
    if state.starts_with("field") {
        pack("continue", "", 0, 0, "none", "", "")
    } else {
        pack(
            "menu_reopen",
            "",
            0,
            0,
            "running",
            "",
            &format!("menu Style ketutup (percobaan {}) - membuka lagi", attempt),
        )
    }
}

/// `ensureStyleMenuOpen` (cek ulang sesudah klik + 1000 ms).
pub fn tts_style_menu_recheck(state: &str, attempt: i64) -> String {
    if state.starts_with("field") {
        pack("continue", "", 0, 0, "none", "", "")
    } else {
        fail(&format!(
            "kolom 'Describe the voice style' tidak muncul setelah Style dibuka (percobaan {})",
            attempt
        ))
    }
}

/// `runTtsSpeaker`: dropdown Speaker 1 ketemu (`clean == "1"`) atau tidak.
pub fn tts_speaker(clean: &str) -> String {
    if clean == "1" {
        pack("pick_speaker", "", 0, 1500, "none", "", "")
    } else {
        fail("dropdown Speaker 1 tidak ketemu di editor dialog")
    }
}

/// `runTtsPickSpeaker`: nama voice ketemu atau tidak.
/// `arg` = nama voice yang dipilih (dipakai pesan sheet kedua).
pub fn tts_pick_speaker(picked: &str, want: &str) -> String {
    if is_blank_java(picked) {
        pack("dump_menu", want, 0, 0, "none", "", "")
    } else {
        pack(
            "script_after_sheet",
            picked,
            0,
            0,
            "running",
            "",
            &format!(
                "voice dipilih: {} - menutup sheet Speaker lalu mengisi naskah",
                picked
            ),
        )
    }
}

/// `runTtsScript`: panjang isi balik kolom naskah.
pub fn tts_script(len: i64) -> String {
    if len > 0 {
        pack("run", "", 0, 0, "none", "", "")
    } else {
        fail("kolom naskah tidak terisi")
    }
}

/// `runTtsRun`: tombol Run ditekan (`"1"`), nonaktif (`"disabled"`), atau
/// tidak ketemu. `"1"` -> tunggu selesai 60x10 dtk + reset penanda unduh.
pub fn tts_run(clean: &str) -> String {
    match clean {
        "1" => pack(
            "wait_done",
            "",
            60,
            0,
            "running",
            "run_reset",
            "VO sedang digenerate - tunggu sampai selesai",
        ),
        "disabled" => fail("tombol Run nonaktif (naskah/format suara belum diterima)"),
        _ => fail("tombol Run tidak ketemu"),
    }
}

/// `waitTtsDone`: keputusan tunggu VO selesai.
pub fn tts_wait_done(decision: &str, tries_left: i64) -> String {
    match decision {
        "ready" => pack("download", "", 0, 0, "none", "", ""),
        "retry" => pack("wait_done", "", tries_left - 1, 10000, "none", "", ""),
        _ => fail("VO tidak selesai dalam 10 menit (tombol unduh / audio siap tidak muncul)"),
    }
}

/// `runTtsDownload`: tombol unduh ketemu (`valid`) atau tidak.
/// `count` = jumlah kandidat, `cx`/`cy` = titik tap (CSS px x scale).
pub fn tts_download(valid: bool, count: i64, cx: i64, cy: i64) -> String {
    if !valid {
        fail("tombol unduh tidak ketemu")
    } else {
        pack(
            "tap_download",
            "",
            6,
            1000,
            "running",
            "",
            &format!(
                "mengunduh VO (tombol unduh ditap beneran (1 dari {}, titik={}x{}))",
                count, cx, cy
            ),
        )
    }
}

/// `waitTtsFile`: cari file VO segar di daftar nama file `now`
/// (berurutan seperti `FileStore.listFiles`) yang belum ada di `before`
/// dan berekstensi audio (.wav/.mp3/.ogg/.webm, tanpa peduli huruf).
/// Mengembalikan nama file atau "" bila tidak ada. `before_json` /
/// `now_json` = array JSON nama file.
pub fn tts_fresh_file(before_json: &str, now_json: &str) -> String {
    // JSON rusak -> tidak ada file segar (fail closed: jangan klaim
    // ada file baru dari input yang tidak bisa diurai).
    let before: Vec<String> = match serde_json::from_str(before_json) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let now: Vec<String> = match serde_json::from_str(now_json) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    for name in now {
        if before.iter().any(|b| b == &name) {
            continue;
        }
        let lower = name.to_lowercase();
        if lower.ends_with(".wav")
            || lower.ends_with(".mp3")
            || lower.ends_with(".ogg")
            || lower.ends_with(".webm")
        {
            return name;
        }
    }
    String::new()
}

/// `waitTtsFile` (file segar ketemu): gate v0.1.84 — file .webm HANYA
/// dari rekam langsung dan HANYA boleh "done" bila gate lolos.
/// `style_attempt` = 0 bila Style sudah menempel.
pub fn tts_wait_file_gate(
    name: &str,
    len: i64,
    from_recorder: bool,
    verdict: &str,
    verdict_detail: &str,
    style_attempt: i64,
) -> String {
    if from_recorder && len == 0 {
        return fail("fallback: rekaman kosong (0 byte) — file VO tidak tersimpan");
    }
    if from_recorder && verdict != "ok" {
        let detail = if verdict_detail.is_empty() {
            "rekaman tidak lengkap (verdict tidak diterima)".to_string()
        } else {
            verdict_detail.to_string()
        };
        return fail(&format!("fallback: {} — file VO tidak tersimpan", detail));
    }
    let gate_note = if from_recorder {
        format!(" ({})", verdict_detail)
    } else {
        String::new()
    };
    let style_note = if style_attempt == 0 {
        "Style sudah menempel".to_string()
    } else {
        format!("Style percobaan {}", style_attempt)
    };
    pack(
        "done",
        "",
        0,
        0,
        "done",
        "tts_done",
        &format!("VO tersimpan: {} ({} byte){} ({})", name, len, gate_note, style_note),
    )
}

/// `waitTtsFile` (tidak ada file segar): cabang tunggu / rekam-ulang /
/// tap-ulang / gagal. Urutan persis Kotlin: tenggat fallback dulu,
/// lalu rekam langsung (tries<=3), lalu tap ulang (tries<=0 sekali),
/// lalu gagal, lalu retry biasa.
pub fn tts_wait_file_nofresh(
    tries_left: i64,
    fallback_active: bool,
    direct_started: bool,
    download_retried: bool,
    download_info: &str,
    candidates: &str,
    blob_error: &str,
) -> String {
    if fallback_active {
        return pack("wait_file", "", tries_left, 5000, "none", "", "");
    }
    if tries_left <= 3 && !direct_started {
        return pack(
            "wait_file",
            "",
            tries_left - 1,
            5000,
            "running",
            "direct_record",
            "tombol unduh tidak memicu unduhan — merekam ulang audio dari player (langsung)",
        );
    }
    if tries_left <= 0 {
        if !download_retried {
            return pack(
                "download",
                "",
                0,
                0,
                "running",
                "download_retried",
                "file VO belum muncul - tap tombol unduh sekali lagi",
            );
        }
        let info = if is_blank_java(download_info) {
            "tombol unduh ditap".to_string()
        } else {
            download_info.to_string()
        };
        let dump_note = if is_blank_java(candidates) {
            String::new()
        } else {
            format!(" Kandidat unduh: {}", candidates)
        };
        let blob_note = if is_blank_java(blob_error) {
            String::new()
        } else {
            format!(" Diagnosa blob: {}", blob_error)
        };
        return fail(&format!(
            "{} tapi file VO tidak muncul di folder aistudio (cek _log-blob/blob-debug.txt).{}{}",
            info, dump_note, blob_note
        ));
    }
    pack("wait_file", "", tries_left - 1, 5000, "none", "", "")
}

// ================= STUDIO =================

/// `runStudioDashboard` (cek siap): dasbor belum siap -> retry / selesai
/// kosong. Siap -> `continue` (Kotlin lanjut baca dasbor).
pub fn studio_dashboard_ready(ready: bool, tries_left: i64) -> String {
    if !ready {
        if tries_left > 1 {
            pack("dashboard", "", tries_left - 1, 10000, "none", "", "")
        } else {
            pack(
                "dashboard_empty",
                "dasbor belum siap sesudah menunggu",
                0,
                0,
                "none",
                "",
                "",
            )
        }
    } else {
        pack("continue", "", 0, 0, "none", "", "")
    }
}

/// `runStudioDashboard` (sesudah parse): dasbor kosong + belum pernah
/// retry kosong -> retry sekali; selain itu selesai ("done") dengan pesan
/// kosong / berisi. `top_n` = jumlah video teratas.
pub fn studio_dashboard_parsed(
    all_empty: bool,
    empty_retried: bool,
    channel: &str,
    subs: &str,
    top_n: i64,
) -> String {
    if all_empty && !empty_retried {
        return pack("dashboard", "", 1, 10000, "none", "empty_retried", "");
    }
    if all_empty {
        pack(
            "done",
            "",
            0,
            0,
            "done",
            "clear_studio",
            "dasbor dibaca KOSONG — halaman mungkin belum lengkap (channel: ?, subscriber: ?, 0 video teratas)",
        )
    } else {
        let ch = if is_blank_java(channel) { "?" } else { channel };
        let sb = if is_blank_java(subs) { "?" } else { subs };
        pack(
            "done",
            "",
            0,
            0,
            "done",
            "clear_studio",
            &format!(
                "dasbor dibaca (channel: {}, subscriber: {}, {} video teratas)",
                ch, sb, top_n
            ),
        )
    }
}

/// `runStudioVideos` (daftar kosong): retry / gagal.
/// Tidak kosong -> `continue` (Kotlin lanjut parse + tulis done).
pub fn studio_videos_blank(tries_left: i64) -> String {
    if tries_left > 1 {
        pack("videos", "", tries_left - 1, 2000, "none", "", "")
    } else {
        fail("daftar video Content kosong/tidak terbaca")
    }
}

/// `runStudioVideos` (sesudah parse): selesai dengan jumlah video.
pub fn studio_videos_done(n: i64) -> String {
    pack(
        "done",
        "",
        0,
        0,
        "done",
        "clear_studio",
        &format!("daftar Content dibaca: {} video", n),
    )
}

/// `runStudioUploadDiagnose`: keputusan diagnose halaman upload.
pub fn studio_upload_diagnose(decision: &str, tries_left: i64) -> String {
    match decision {
        "not_signed_in" => fail("belum login di Space ini — masih di halaman sign-in Google"),
        "retry" => pack("upload_diagnose", "", tries_left - 1, 2000, "none", "", ""),
        "fail_no_create" => pack("dump_fail_create", "", 0, 0, "none", "", ""),
        _ => pack(
            "open_create_menu",
            "",
            0,
            0,
            "running",
            "",
            "tombol Create ketemu — membuka menu upload",
        ),
    }
}

/// `runStudioWaitDialog`: keputusan tunggu dialog upload.
/// `file_seen` = nama file terlihat di teks halaman.
pub fn studio_wait_dialog(
    decision: &str,
    file_seen: bool,
    chooser_served: bool,
    tries_left: i64,
) -> String {
    match decision {
        "tap_select" => pack(
            "click_select_files",
            "",
            tries_left,
            0,
            "running",
            "select_clicked",
            "dialog upload kebuka — memilih file (tap 'Select files')",
        ),
        "fail_no_chooser" => fail_evidence("file tidak tersaji ke chooser sesudah klik 'Select files'"),
        "fill_title" => pack(
            "fill_title",
            "",
            0,
            0,
            "running",
            "",
            &format!(
                "dialog upload kebuka — mengisi judul (nama file terlihat: {})",
                if file_seen { "ya" } else { "tidak" }
            ),
        ),
        "fail_no_dialog" => pack(
            "diag_dump_fail",
            if chooser_served { "1" } else { "0" },
            0,
            0,
            "none",
            "",
            "",
        ),
        _ => pack("wait_dialog", "", tries_left - 1, 1000, "none", "", ""),
    }
}

/// `runStudioFillTitle`: verifikasi baca-balik judul.
/// `head_ok` = len>0 && head diawali judul; `head60` = 60 karakter pertama.
pub fn studio_fill_title(head_ok: bool, has_desc: bool, head60: &str) -> String {
    if !head_ok {
        return fail(&format!("judul tidak terisi (terbaca: {})", head60));
    }
    if has_desc {
        pack(
            "fill_description",
            "",
            0,
            0,
            "running",
            "",
            "judul terisi — mengisi deskripsi",
        )
    } else {
        pack(
            "pick_audience",
            "",
            0,
            0,
            "running",
            "",
            "judul terisi — memilih audience",
        )
    }
}

/// `runStudioFillDescription`: verifikasi baca-balik deskripsi.
pub fn studio_fill_description(head_ok: bool, head60: &str) -> String {
    if !head_ok {
        fail(&format!("deskripsi tidak terisi (terbaca: {})", head60))
    } else {
        pack(
            "pick_audience",
            "",
            0,
            0,
            "running",
            "",
            "deskripsi terisi — memilih audience",
        )
    }
}

/// `runStudioPickAudience`: radio audience ketemu/diklik atau tidak.
pub fn studio_pick_audience(part0: &str) -> String {
    if part0 == "1" || part0 == "clicked" {
        pack(
            "processing",
            "",
            180,
            0,
            "running",
            "",
            "audience dipilih — menunggu video selesai diproses",
        )
    } else {
        fail("pilihan audience 'not made for kids' tidak ketemu")
    }
}

/// `waitStudioProcessing`: keputusan tunggu pemrosesan.
/// Status progres HANYA tiap 1 menit (triesLeft % 6 == 0).
pub fn studio_processing(decision: &str, pct: &str, tries_left: i64) -> String {
    match decision {
        "done" => pack(
            "next_step",
            "elements",
            0,
            0,
            "running",
            "",
            "video selesai diproses — lanjut ke Video elements",
        ),
        "retry" => {
            if tries_left % 6 == 0 {
                let pct_part = if is_blank_java(pct) {
                    String::new()
                } else {
                    format!(" ({}%)", pct)
                };
                pack(
                    "processing",
                    "",
                    tries_left - 1,
                    10000,
                    "running",
                    "",
                    &format!("video sedang diproses{} — menunggu", pct_part),
                )
            } else {
                pack("processing", "", tries_left - 1, 10000, "none", "", "")
            }
        }
        _ => fail("video belum selesai diproses sesudah 30 menit"),
    }
}

/// `waitStudioNextEnabled`: keputusan tombol Next.
pub fn studio_next_enabled(decision: &str, step: &str, tries_left: i64) -> String {
    match decision {
        "click" => pack("click_then_verify_next", step, 0, 0, "none", "", ""),
        "retry" => pack("next_enabled", step, tries_left - 1, 2000, "none", "", ""),
        "fail_disabled" => fail(&format!("tombol Next tetap nonaktif di langkah {}", step)),
        _ => fail(&format!("tombol Next tidak ketemu di langkah {}", step)),
    }
}

/// Langkah berikut sesudah klik Next berhasil: elements -> checks,
/// checks -> visibility, visibility (dan lain) -> jalankan visibility.
/// Mengembalikan nama langkah berikut ("checks" / "visibility" /
/// "visibility_run").
pub fn studio_next_after_click(step: &str) -> String {
    match step {
        "elements" => "checks".to_string(),
        "checks" => "visibility".to_string(),
        _ => "visibility_run".to_string(),
    }
}

/// `runStudioVisibility`: radio visibilitas ketemu/diklik atau tidak.
pub fn studio_visibility(part0: &str, scheduled: bool) -> String {
    if part0 == "1" || part0 == "clicked" {
        if scheduled {
            pack("fill_schedule", "", 0, 0, "none", "", "")
        } else {
            pack("click_publish", "", 0, 0, "none", "", "")
        }
    } else if scheduled {
        fail("pilihan visibilitas Schedule tidak ketemu")
    } else {
        fail("pilihan visibilitas Public tidak ketemu")
    }
}

/// `runStudioFillSchedule` (tanggal): verifikasi baca-balik tanggal.
/// Lolos -> `continue` (Kotlin lanjut isi jam).
pub fn studio_schedule_date(head_ok: bool, date_val: &str) -> String {
    if !head_ok {
        fail(&format!("tanggal tayang tidak terisi (terbaca: {})", date_val))
    } else {
        pack("continue", "", 0, 0, "none", "", "")
    }
}

/// `runStudioFillSchedule` (jam 24-jam): menempel -> publish;
/// tidak + bahasa EN -> coba 12-jam; tidak + bukan EN -> gagal.
pub fn studio_schedule_time(time_val: &str, time_part: &str, lang: &str) -> String {
    if time_val.contains(time_part) {
        pack("click_publish", "", 0, 0, "none", "", "")
    } else if lang == "en" {
        pack("time12", "", 0, 0, "none", "", "")
    } else {
        fail(&format!("jam tayang tidak terisi (terbaca: {})", time_val))
    }
}

/// `runStudioFillSchedule` (jam 12-jam): menempel -> publish, tidak -> gagal.
pub fn studio_schedule_time12(time_val3: &str, time12: &str, hm: &str) -> String {
    if time_val3.contains(time12) || (!hm.is_empty() && time_val3.contains(hm)) {
        pack("click_publish", "", 0, 0, "none", "", "")
    } else {
        fail(&format!("jam tayang tidak terisi (terbaca: {})", time_val3))
    }
}

/// `runStudioVerifyUploadCheck` (sebelum eval): belum di halaman Content
/// -> retry / gagal.
pub fn studio_verify_check_page(has_videos: bool, tries_left: i64) -> String {
    if has_videos {
        pack("continue", "", 0, 0, "none", "", "")
    } else if tries_left <= 0 {
        fail("halaman Content tidak kebuka untuk verifikasi")
    } else {
        pack("verify_upload_check", "", tries_left - 1, 3000, "none", "", "")
    }
}

/// `runStudioVerifyUploadCheck` (sesudah eval): video ketemu -> selesai;
/// anggaran habis -> gagal; selain itu retry.
pub fn studio_verify_upload_check(found: bool, tries_left: i64, scheduled: bool, title: &str) -> String {
    let verb = if scheduled { "dijadwalkan" } else { "diterbitkan" };
    if found {
        pack(
            "done",
            "",
            0,
            0,
            "done",
            "clear_studio_upload",
            &format!("video {}: {}", verb, title),
        )
    } else if tries_left <= 0 {
        fail(&format!(
            "video tidak muncul di daftar Content sesudah {} — kemungkinan masih diproses; cek manual di Studio",
            verb
        ))
    } else {
        pack("verify_upload_check", "", tries_left - 1, 10000, "none", "", "")
    }
}

/// `runStudioVerifyUpload`: rute ke halaman Content — lewat URL langsung
/// (channel id ketahuan), klik nav (tidak ketahuan), atau langsung cek.
pub fn studio_verify_upload_route(
    has_channel: bool,
    current_is_url: bool,
    current_has_videos: bool,
) -> String {
    if has_channel && !current_is_url {
        pack("load_content_url", "", 0, 5000, "none", "", "")
    } else if !has_channel && !current_has_videos {
        pack("go_content", "", 0, 0, "none", "", "")
    } else {
        pack("check", "", 0, 0, "none", "", "")
    }
}

/// `runStudioGoContent`: klik href berhasil (`ok`) -> verifikasi loop;
/// tidak -> jalur label.
pub fn studio_go_content_href(ok: bool) -> String {
    if ok {
        pack("verify_loop", "", 0, 0, "none", "", "")
    } else {
        pack("by_label", "", 0, 0, "none", "", "")
    }
}

/// `runStudioClickSelectFiles`: rect tombol "Select files" valid atau tidak.
/// `valid` = rect terurai (x|y angka); `tx`/`ty` = titik tap
/// (CSS px x scale, dibulatkan Kotlin). Valid -> tap + tunggu dialog;
/// tidak valid -> gagal + bukti halaman.
pub fn studio_select_files(valid: bool, tx: i64, ty: i64) -> String {
    if !valid {
        return fail_evidence("tombol 'Select files' tidak ketemu di dialog upload");
    }
    pack(
        "tap_select_files",
        "",
        0,
        2000,
        "running",
        "",
        &format!(
            "dialog upload kebuka — mengetuk tombol 'Select files' (tap beneran, titik={}x{})",
            tx, ty
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(packed: &str) -> Vec<String> {
        packed.split('|').map(|s| s.to_string()).collect()
    }

    /// next|arg|tries|delay|kind|flags|text
    fn expect(
        packed: &str,
        next: &str,
        arg: &str,
        tries: i64,
        delay: i64,
        kind: &str,
        flags: &str,
        text: &str,
    ) {
        let f = fields(packed);
        assert_eq!(f.len(), 7, "packed harus 7 bidang: {}", packed);
        assert_eq!(f[0], next, "next: {}", packed);
        assert_eq!(f[1], arg, "arg: {}", packed);
        assert_eq!(f[2], tries.to_string(), "tries: {}", packed);
        assert_eq!(f[3], delay.to_string(), "delay: {}", packed);
        assert_eq!(f[4], kind, "kind: {}", packed);
        assert_eq!(f[5], flags, "flags: {}", packed);
        assert_eq!(f[6], text, "text: {}", packed);
    }

    #[test]
    fn prompt_diagnose_found_with_files_goes_attach() {
        expect(
            &prompt_diagnose("found", "Send,Stop", false, 5),
            "fill",
            "",
            0,
            0,
            "running",
            "",
            "kolom chat ketemu; tombol: Send,Stop",
        );
        // has_files=true -> attach (bukan fill)
        let p = prompt_diagnose("found", "Send", true, 5);
        assert_eq!(fields(&p)[0], "attach");
    }

    #[test]
    fn prompt_diagnose_retry_and_fail() {
        expect(&prompt_diagnose("retry", "Send", false, 3), "diagnose", "", 2, 2000, "none", "", "");
        expect(
            &prompt_diagnose("other", "X", false, 1),
            "none",
            "",
            0,
            0,
            "fail",
            "",
            "kolom chat Claude tidak ketemu (tombol: X - mungkin belum login)",
        );
        // Keputusan kosong -> gagal (bukan retry diam-diam).
        assert_eq!(fields(&prompt_diagnose("", "", false, 5))[4], "fail");
    }

    #[test]
    fn prompt_fill_branches() {
        assert_eq!(fields(&prompt_fill("other", "abc"))[4], "fail");
        assert!(prompt_fill("other", "abc").ends_with("kolom chat berisi teks lain: abc"));
        assert!(prompt_fill("nocomposer", "").ends_with("kolom chat tidak ketemu"));
        assert!(prompt_fill("clearfail", "zz").ends_with("teks lama di kolom chat tidak bisa dihapus: zz"));
        expect(&prompt_fill("ok", ""), "fill_verify", "", 0, 500, "none", "", "");
        expect(&prompt_fill("", ""), "fill_verify", "", 0, 500, "none", "", "");
    }

    #[test]
    fn prompt_fill_verify_branches() {
        expect(&prompt_fill_verify("ok", ""), "send", "", 0, 0, "none", "", "");
        assert!(prompt_fill_verify("mismatch", "hello").ends_with("teks tidak terdaftar di composer (isi kolom: hello)"));
        assert!(prompt_fill_verify("nosend", "").ends_with("tombol kirim tidak ketemu sesudah isi teks"));
        assert!(prompt_fill_verify("senddisabled", "").ends_with("tombol kirim nonaktif sesudah isi teks (teks sudah terdaftar di composer)"));
        assert!(prompt_fill_verify("bogus", "").ends_with("teks prompt tidak terverifikasi di kolom chat"));
    }

    #[test]
    fn prompt_send_and_verify_send() {
        expect(
            &prompt_send("clicked"),
            "verify_send",
            "",
            5,
            0,
            "running",
            "",
            "tombol kirim diklik - memverifikasi pesan terkirim",
        );
        assert!(prompt_send("disabled").ends_with("tombol kirim nonaktif (teks/lampiran belum diterima Claude)"));
        assert!(prompt_send("responding").ends_with("Claude sedang menjawab (pesan masih di kolom chat)"));
        assert!(prompt_send("").ends_with("tombol kirim tidak ketemu"));
        expect(
            &prompt_verify_send("ok", 5),
            "none",
            "",
            0,
            0,
            "sent",
            "clear_prompt",
            "terkirim - Claude sedang menjawab",
        );
        expect(&prompt_verify_send("retry", 4), "verify_send", "", 3, 2000, "none", "", "");
        assert!(prompt_verify_send("fail_incomposer", 2).ends_with("pesan tidak terkirim (masih di kolom chat)"));
        assert!(prompt_verify_send("x", 1).ends_with("pesan tidak terverifikasi terkirim sesudah klik Send"));
    }

    #[test]
    fn tts_diagnose_all_branches() {
        expect(
            &tts_diagnose("editor", "ta1,ta2", "Gemini", "/generate-speech", 5, 0),
            "style",
            "",
            0,
            0,
            "running",
            "editor_found",
            "editor dialog TTS ketemu (kolom: ta1,ta2; model aktif: Gemini)",
        );
        expect(
            &tts_diagnose("create", "", "", "/", 5, 0),
            "create_dialog",
            "",
            0,
            0,
            "running",
            "",
            "halaman TTS ketemu - membuka dialog baru",
        );
        // Retry: percobaan dihitung dari triesLeft (6-5=1, 6-1=5).
        assert!(tts_diagnose("retry", "", "", "/", 5, 0).contains("percobaan 1/5"));
        assert!(tts_diagnose("retry", "", "", "/", 1, 0).contains("percobaan 5/5"));
        expect(&tts_diagnose("retry", "", "", "/", 3, 0), "diagnose", "", 2, 2000, "running", "", "mencari halaman TTS AI Studio (percobaan 3/5)");
        expect(
            &tts_diagnose("model_flow", "", "", "/", 5, 0),
            "model_flow",
            "",
            0,
            0,
            "running",
            "",
            "menuju pemilihan model TTS (Run settings)",
        );
        // docs_home: siklus memakai cycles+1 + flag cycles + load_home.
        let p = tts_diagnose("docs_home", "", "", "/docs", 5, 2);
        expect(&p, "diagnose", "", 5, 4000, "running", "cycles,load_home", "halaman /docs — kembali ke beranda TTS (siklus 3)");
        let p2 = tts_diagnose("docs_home", "", "", "/generate-speech", 5, 0);
        assert!(p2.ends_with("halaman bukan TTS (/generate-speech) — kembali ke beranda TTS (siklus 1)"));
        // else: retry dengan tries 5 + siklus+1.
        let p3 = tts_diagnose("", "", "", "/", 2, 4);
        expect(&p3, "diagnose", "", 5, 2000, "running", "cycles", "menunggu render halaman TTS (siklus 5)");
    }

    #[test]
    fn tts_model_flow_and_pick() {
        expect(&tts_model_flow("1"), "pick_model_card", "", 0, 1500, "none", "", "");
        expect(&tts_model_flow("0"), "dump_inventory", "tombol Run settings tidak ketemu", 0, 0, "none", "", "");
        expect(&tts_model_flow(""), "dump_inventory", "tombol Run settings tidak ketemu", 0, 0, "none", "", "");
        expect(
            &tts_pick_model_card("Gemini 3.8 Flash Lite TTS"),
            "pick_model_entry",
            "",
            0,
            2000,
            "running",
            "",
            "kartu model dibuka: Gemini 3.8 Flash Lite TTS - memilih model TTS",
        );
        assert_eq!(fields(&tts_pick_model_card("0"))[0], "dump_inventory");
        assert_eq!(fields(&tts_pick_model_card(""))[0], "dump_inventory");
        assert_eq!(fields(&tts_pick_model_card("   "))[0], "dump_inventory");
        expect(
            &tts_pick_model_entry("Gemini 3.8 Flash Lite TTS", "Gemini 3.8 Flash Lite TTS"),
            "create_dialog",
            "",
            0,
            2000,
            "running",
            "",
            "model TTS dipilih: Gemini 3.8 Flash Lite TTS - membuka dialog baru",
        );
        let p = tts_pick_model_entry("", "Gemini X");
        assert_eq!(fields(&p)[0], "dump_menu");
        assert_eq!(fields(&p)[1], "Gemini X");
    }

    #[test]
    fn tts_auto_open_panel_picker_pick() {
        // Panel kebuka + model sudah Flash Lite TTS -> tutup panel.
        expect(
            &tts_auto_open_panel("open|gemini-3.8-flash-lite-tts", 1),
            "auto_open_close",
            "",
            0,
            0,
            "running",
            "",
            "model TTS sudah Gemini 3.8 Flash Lite TTS - menutup panel Run settings",
        );
        // Panel kebuka + model lain -> buka pilihan model.
        expect(
            &tts_auto_open_panel("open|gemini-3.8-flash-tts", 1),
            "auto_open_picker",
            "",
            0,
            0,
            "running",
            "",
            "panel Run settings kebuka (model: gemini-3.8-flash-tts) - membuka pilihan model",
        );
        // Panel kebuka + id kosong -> tetap buka pilihan model.
        assert_eq!(fields(&tts_auto_open_panel("open|", 1))[0], "auto_open_picker");
        // Panel ketutup sesudah ketuk 1 -> ketuk lagi (tries = ketuk sudah).
        expect(
            &tts_auto_open_panel("closed", 1),
            "auto_open_panel",
            "",
            1,
            1200,
            "running",
            "",
            "panel Run settings belum kebuka (ketuk 1/2) - ketuk lagi tombol kanan atas",
        );
        // Panel ketutup sesudah ketuk 2 -> gagal jujur.
        assert_eq!(fields(&tts_auto_open_panel("closed", 2))[0], "dump_inventory");
        assert!(tts_auto_open_panel("closed", 2).contains("tidak kebuka sesudah 2 ketuk tombol kanan atas"));
        // Picker kebuka -> pilih entri; tidak kebuka -> gagal jujur.
        expect(
            &tts_auto_open_picker("1"),
            "auto_open_pick",
            "",
            0,
            0,
            "running",
            "",
            "Model selection kebuka (tab Starred) - memilih model TTS",
        );
        assert_eq!(fields(&tts_auto_open_picker("0"))[0], "dump_inventory");
        // Sesudah pilih: panel tunjuk Flash Lite TTS -> tutup panel.
        expect(
            &tts_auto_open_pick("open|gemini-3.8-flash-lite-tts"),
            "auto_open_close",
            "",
            0,
            0,
            "running",
            "",
            "model TTS dipilih: gemini-3.8-flash-lite-tts - menutup panel Run settings",
        );
        // Sesudah pilih: model tetap lain / panel ketutup -> gagal jujur.
        assert_eq!(fields(&tts_auto_open_pick("open|gemini-3.8-flash-tts"))[0], "dump_inventory");
        assert_eq!(fields(&tts_auto_open_pick("closed"))[0], "dump_inventory");
    }

    #[test]
    fn tts_create_dialog_and_style_label() {
        expect(
            &tts_create_dialog(true, "Create new dialog", 540, 340, 2),
            "tap_create",
            "",
            5,
            2000,
            "running",
            "",
            "kartu dialog baru diketuk: Create new dialog @540,340 (percobaan 2/3)",
        );
        assert_eq!(fields(&tts_create_dialog(false, "", 0, 0, 1))[0], "dump_inventory");
        expect(
            &tts_style_label("Very bright, high-pitched...", "Very bright"),
            "speaker",
            "",
            0,
            0,
            "running",
            "",
            "format suara sudah menempel (sebelum percobaan 1) - lanjut pilih speaker",
        );
        expect(&tts_style_label("Style", "Very bright"), "wait_style_button", "", 10, 0, "running", "", "membuka pengaturan Style");
        // Probe kosong tidak pernah cocok (jangan anggap menempel).
        assert_eq!(fields(&tts_style_label("apa saja", ""))[0], "wait_style_button");
    }

    #[test]
    fn tts_style_button_and_field() {
        expect(&tts_style_button("btn", 5), "wait_style_field", "", 10, 0, "running", "", "tombol Style ketemu (via btn) - mengisi format suara");
        expect(&tts_style_button("0", 3), "wait_style_button", "", 2, 1000, "none", "", "");
        assert_eq!(fields(&tts_style_button("0", 0))[0], "dump_buttons");
        expect(&tts_style_field_found("1", 5, 1), "attempt_fill", "", 0, 0, "none", "", "");
        expect(&tts_style_field_found("0", 4, 2), "wait_style_field", "", 3, 1000, "none", "", "");
        assert!(tts_style_field_found("0", 0, 3).ends_with("kolom 'Describe the voice style' tidak muncul setelah Style dibuka (percobaan 3)"));
        expect(&tts_style_fill_len(12, 1), "verify_style", "", 0, 600, "none", "", "");
        assert!(tts_style_fill_len(0, 2).ends_with("kolom 'Describe the voice style' tidak terisi (percobaan 2)"));
    }

    #[test]
    fn tts_style_verify_and_retry() {
        expect(&tts_style_verify1("Very bright, ...", "Very bright"), "continue", "", 0, 0, "none", "", "");
        expect(&tts_style_verify1("kosong", "Very bright"), "retry_style", "", 0, 0, "none", "", "");
        expect(
            &tts_style_verify2("Very bright, high-pitched...", "Very bright", 2),
            "speaker",
            "",
            0,
            0,
            "running",
            "style_attempt=2",
            "format suara menempel (percobaan 2, tombol Style menampilkan format) - lanjut pilih speaker",
        );
        assert_eq!(fields(&tts_style_verify2("Style", "Very bright", 1))[0], "retry_style");
        // retry: 1->ketik keyboard, 2->tombol keyboard, 3->tap+IME, 4->dump.
        assert!(tts_style_retry(1).contains("coba ketik lewat keyboard"));
        assert!(tts_style_retry(2).contains("coba ketik lewat tombol keyboard"));
        assert!(tts_style_retry(3).contains("coba tap beneran + IME hidup"));
        assert_eq!(fields(&tts_style_retry(1))[2], "2");
        assert_eq!(fields(&tts_style_retry(4))[0], "dump_style");
        expect(&tts_style_menu_open("field|active=TEXTAREA", 1), "continue", "", 0, 0, "none", "", "");
        assert!(tts_style_menu_open("nofield|active=BUTTON", 2).contains("menu Style ketutup (percobaan 2) - membuka lagi"));
        expect(&tts_style_menu_recheck("field|active=TEXTAREA", 2), "continue", "", 0, 0, "none", "", "");
        assert!(tts_style_menu_recheck("nofield", 2).ends_with("kolom 'Describe the voice style' tidak muncul setelah Style dibuka (percobaan 2)"));
    }

    #[test]
    fn tts_speaker_script_run_wait_download() {
        expect(&tts_speaker("1"), "pick_speaker", "", 0, 1500, "none", "", "");
        assert!(tts_speaker("0").ends_with("dropdown Speaker 1 tidak ketemu di editor dialog"));
        expect(
            &tts_pick_speaker("Sadaltager", "Sadaltager"),
            "script_after_sheet",
            "Sadaltager",
            0,
            0,
            "running",
            "",
            "voice dipilih: Sadaltager - menutup sheet Speaker lalu mengisi naskah",
        );
        assert_eq!(fields(&tts_pick_speaker("", "Sadaltager"))[0], "dump_menu");
        expect(&tts_script(42), "run", "", 0, 0, "none", "", "");
        assert!(tts_script(0).ends_with("kolom naskah tidak terisi"));
        expect(&tts_run("1"), "wait_done", "", 60, 0, "running", "run_reset", "VO sedang digenerate - tunggu sampai selesai");
        assert!(tts_run("disabled").ends_with("tombol Run nonaktif (naskah/format suara belum diterima)"));
        assert!(tts_run("").ends_with("tombol Run tidak ketemu"));
        expect(&tts_wait_done("ready", 60), "download", "", 0, 0, "none", "", "");
        expect(&tts_wait_done("retry", 10), "wait_done", "", 9, 10000, "none", "", "");
        assert!(tts_wait_done("x", 1).ends_with("VO tidak selesai dalam 10 menit (tombol unduh / audio siap tidak muncul)"));
        expect(
            &tts_download(true, 3, 540, 1200),
            "tap_download",
            "",
            6,
            1000,
            "running",
            "",
            "mengunduh VO (tombol unduh ditap beneran (1 dari 3, titik=540x1200))",
        );
        assert!(tts_download(false, 0, 0, 0).ends_with("tombol unduh tidak ketemu"));
    }

    #[test]
    fn tts_fresh_file_and_gate() {
        assert_eq!(tts_fresh_file("[\"a.wav\"]", "[\"a.wav\",\"b.webm\"]"), "b.webm");
        assert_eq!(tts_fresh_file("[\"a.wav\"]", "[\"a.wav\"]"), "");
        // Bukan audio -> dilewati; huruf besar tetap audio.
        assert_eq!(tts_fresh_file("[]", "[\"x.txt\",\"y.MP3\"]"), "y.MP3");
        assert_eq!(tts_fresh_file("[]", "[\"x.txt\"]"), "");
        // JSON rusak -> aman (tidak ada file segar).
        assert_eq!(tts_fresh_file("bukan-json", "[\"a.wav\"]"), "");
        // Gate: done biasa (bukan rekam).
        let p = tts_wait_file_gate("vo.wav", 1234, false, "", "", 0);
        assert!(p.ends_with("VO tersimpan: vo.wav (1234 byte) (Style sudah menempel)"));
        assert_eq!(fields(&p)[4], "done");
        // Gate: rekam + verdict ok + percobaan style 2.
        let p2 = tts_wait_file_gate("r.webm", 500, true, "ok", "72.3/72.3 dtk", 2);
        assert!(p2.ends_with("VO tersimpan: r.webm (500 byte) (72.3/72.3 dtk) (Style percobaan 2)"));
        // Gate: rekam 0-byte -> gagal.
        assert!(tts_wait_file_gate("r.webm", 0, true, "ok", "", 0).ends_with("fallback: rekaman kosong (0 byte) — file VO tidak tersimpan"));
        // Gate: verdict bukan ok + detail kosong -> pesan default.
        assert!(tts_wait_file_gate("r.webm", 10, true, "fail", "", 0).ends_with("fallback: rekaman tidak lengkap (verdict tidak diterima) — file VO tidak tersimpan"));
        assert!(tts_wait_file_gate("r.webm", 10, true, "fail", "durasi 0", 0).ends_with("fallback: durasi 0 — file VO tidak tersimpan"));
    }

    #[test]
    fn tts_wait_file_nofresh_order() {
        // Tenggat fallback aktif -> retry TANPA habiskan tries.
        expect(&tts_wait_file_nofresh(5, true, false, false, "", "", ""), "wait_file", "", 5, 5000, "none", "", "");
        // tries<=3 + belum rekam -> rekam langsung.
        let p = tts_wait_file_nofresh(3, false, false, false, "", "", "");
        assert_eq!(fields(&p)[0], "wait_file");
        assert_eq!(fields(&p)[5], "direct_record");
        // tries<=3 tapi sudah rekam -> retry biasa (bukan rekam lagi).
        assert_eq!(fields(&tts_wait_file_nofresh(2, false, true, false, "", "", ""))[5], "");
        // tries<=0 + belum tap ulang -> tap ulang.
        expect(&tts_wait_file_nofresh(0, false, true, false, "", "", ""), "download", "", 0, 0, "running", "download_retried", "file VO belum muncul - tap tombol unduh sekali lagi");
        // tries<=0 + sudah tap ulang -> gagal (info + kandidat + blob).
        let p2 = tts_wait_file_nofresh(0, false, true, true, "tombol unduh ditap beneran (1 dari 2, titik=1x2)", "Download@1,2", "timeout");
        assert!(p2.ends_with("tombol unduh ditap beneran (1 dari 2, titik=1x2) tapi file VO tidak muncul di folder aistudio (cek _log-blob/blob-debug.txt). Kandidat unduh: Download@1,2 Diagnosa blob: timeout"));
        // Info kosong -> default "tombol unduh ditap".
        assert!(tts_wait_file_nofresh(0, false, true, true, "", "", "").contains("tombol unduh ditap tapi file VO"));
        // Retry biasa.
        expect(&tts_wait_file_nofresh(5, false, true, false, "", "", ""), "wait_file", "", 4, 5000, "none", "", "");
    }

    #[test]
    fn studio_dashboard() {
        expect(&studio_dashboard_ready(false, 3), "dashboard", "", 2, 10000, "none", "", "");
        assert_eq!(fields(&studio_dashboard_ready(false, 1))[0], "dashboard_empty");
        assert_eq!(fields(&studio_dashboard_ready(false, 1))[1], "dasbor belum siap sesudah menunggu");
        expect(&studio_dashboard_ready(true, 3), "continue", "", 0, 0, "none", "", "");
        // Kosong + belum retry -> retry sekali (tries 1).
        expect(&studio_dashboard_parsed(true, false, "", "", 0), "dashboard", "", 1, 10000, "none", "empty_retried", "");
        // Kosong + sudah retry -> done KOSONG.
        let p = studio_dashboard_parsed(true, true, "", "", 0);
        assert!(p.ends_with("dasbor dibaca KOSONG — halaman mungkin belum lengkap (channel: ?, subscriber: ?, 0 video teratas)"));
        assert_eq!(fields(&p)[4], "done");
        // Berisi -> done dengan angka (kosong jadi "?").
        let p2 = studio_dashboard_parsed(false, false, "DInfokan", "", 3);
        assert!(p2.ends_with("dasbor dibaca (channel: DInfokan, subscriber: ?, 3 video teratas)"));
    }

    #[test]
    fn studio_videos_and_upload_diagnose() {
        expect(&studio_videos_blank(3), "videos", "", 2, 2000, "none", "", "");
        assert!(studio_videos_blank(1).ends_with("daftar video Content kosong/tidak terbaca"));
        expect(&studio_videos_done(7), "done", "", 0, 0, "done", "clear_studio", "daftar Content dibaca: 7 video");
        assert!(studio_upload_diagnose("not_signed_in", 5).ends_with("belum login di Space ini — masih di halaman sign-in Google"));
        expect(&studio_upload_diagnose("retry", 4), "upload_diagnose", "", 3, 2000, "none", "", "");
        assert_eq!(fields(&studio_upload_diagnose("fail_no_create", 2))[0], "dump_fail_create");
        expect(&studio_upload_diagnose("ok", 5), "open_create_menu", "", 0, 0, "running", "", "tombol Create ketemu — membuka menu upload");
    }

    #[test]
    fn studio_wait_dialog_fill_and_next() {
        expect(
            &studio_wait_dialog("tap_select", false, false, 20),
            "click_select_files",
            "",
            20,
            0,
            "running",
            "select_clicked",
            "dialog upload kebuka — memilih file (tap 'Select files')",
        );
        assert_eq!(fields(&studio_wait_dialog("fail_no_chooser", false, false, 5))[4], "fail_evidence");
        expect(
            &studio_wait_dialog("fill_title", true, true, 5),
            "fill_title",
            "",
            0,
            0,
            "running",
            "",
            "dialog upload kebuka — mengisi judul (nama file terlihat: ya)",
        );
        assert!(studio_wait_dialog("fill_title", false, true, 5).contains("nama file terlihat: tidak)"));
        let p = studio_wait_dialog("fail_no_dialog", false, true, 5);
        assert_eq!(fields(&p)[0], "diag_dump_fail");
        assert_eq!(fields(&p)[1], "1");
        expect(&studio_wait_dialog("wait", false, false, 8), "wait_dialog", "", 7, 1000, "none", "", "");
        expect(
            &studio_fill_title(true, true, ""),
            "fill_description",
            "",
            0,
            0,
            "running",
            "",
            "judul terisi — mengisi deskripsi",
        );
        expect(&studio_fill_title(true, false, ""), "pick_audience", "", 0, 0, "running", "", "judul terisi — memilih audience");
        assert!(studio_fill_title(false, true, "JudulX").ends_with("judul tidak terisi (terbaca: JudulX)"));
        expect(&studio_fill_description(true, ""), "pick_audience", "", 0, 0, "running", "", "deskripsi terisi — memilih audience");
        assert!(studio_fill_description(false, "abc").ends_with("deskripsi tidak terisi (terbaca: abc)"));
        expect(&studio_pick_audience("1"), "processing", "", 180, 0, "running", "", "audience dipilih — menunggu video selesai diproses");
        expect(&studio_pick_audience("clicked"), "processing", "", 180, 0, "running", "", "audience dipilih — menunggu video selesai diproses");
        assert!(studio_pick_audience("0").ends_with("pilihan audience 'not made for kids' tidak ketemu"));
    }

    #[test]
    fn studio_processing_next_visibility_schedule() {
        expect(
            &studio_processing("done", "", 180),
            "next_step",
            "elements",
            0,
            0,
            "running",
            "",
            "video selesai diproses — lanjut ke Video elements",
        );
        // Status progres HANYA tiap tries%6==0.
        let p = studio_processing("retry", "42", 12);
        assert!(p.ends_with("video sedang diproses (42%) — menunggu"));
        assert_eq!(fields(&p)[2], "11");
        let p2 = studio_processing("retry", "", 11);
        assert_eq!(fields(&p2)[4], "none");
        assert!(studio_processing("x", "", 1).ends_with("video belum selesai diproses sesudah 30 menit"));
        expect(&studio_next_enabled("click", "checks", 15), "click_then_verify_next", "checks", 0, 0, "none", "", "");
        expect(&studio_next_enabled("retry", "elements", 5), "next_enabled", "elements", 4, 2000, "none", "", "");
        assert!(studio_next_enabled("fail_disabled", "checks", 1).ends_with("tombol Next tetap nonaktif di langkah checks"));
        assert!(studio_next_enabled("", "visibility", 1).ends_with("tombol Next tidak ketemu di langkah visibility"));
        assert_eq!(studio_next_after_click("elements"), "checks");
        assert_eq!(studio_next_after_click("checks"), "visibility");
        assert_eq!(studio_next_after_click("visibility"), "visibility_run");
        assert_eq!(studio_next_after_click("aneh"), "visibility_run");
        expect(&studio_visibility("1", false), "click_publish", "", 0, 0, "none", "", "");
        expect(&studio_visibility("clicked", true), "fill_schedule", "", 0, 0, "none", "", "");
        assert!(studio_visibility("0", false).ends_with("pilihan visibilitas Public tidak ketemu"));
        assert!(studio_visibility("0", true).ends_with("pilihan visibilitas Schedule tidak ketemu"));
    }

    #[test]
    fn studio_schedule_verify_and_select() {
        expect(&studio_schedule_date(true, ""), "continue", "", 0, 0, "none", "", "");
        assert!(studio_schedule_date(false, "12/31/2026").ends_with("tanggal tayang tidak terisi (terbaca: 12/31/2026)"));
        expect(&studio_schedule_time("14:30", "14:30", "id"), "click_publish", "", 0, 0, "none", "", "");
        expect(&studio_schedule_time("2:30 PM", "14:30", "en"), "time12", "", 0, 0, "none", "", "");
        assert!(studio_schedule_time("2:30 PM", "14:30", "id").ends_with("jam tayang tidak terisi (terbaca: 2:30 PM)"));
        expect(&studio_schedule_time12("2:30 PM", "2:30 PM", "2:30"), "click_publish", "", 0, 0, "none", "", "");
        expect(&studio_schedule_time12("x 2:30 y", "2:30 PM", "2:30"), "click_publish", "", 0, 0, "none", "", "");
        assert!(studio_schedule_time12("kosong", "2:30 PM", "2:30").ends_with("jam tayang tidak terisi (terbaca: kosong)"));
        expect(&studio_verify_check_page(true, 3), "continue", "", 0, 0, "none", "", "");
        expect(&studio_verify_check_page(false, 2), "verify_upload_check", "", 1, 3000, "none", "", "");
        assert!(studio_verify_check_page(false, 0).ends_with("halaman Content tidak kebuka untuk verifikasi"));
        let p = studio_verify_upload_check(true, 3, false, "Judul Video");
        assert!(p.ends_with("video diterbitkan: Judul Video"));
        assert_eq!(fields(&p)[5], "clear_studio_upload");
        assert!(studio_verify_upload_check(false, 0, true, "J").ends_with("video tidak muncul di daftar Content sesudah dijadwalkan — kemungkinan masih diproses; cek manual di Studio"));
        expect(&studio_verify_upload_check(false, 2, false, "J"), "verify_upload_check", "", 1, 10000, "none", "", "");
        expect(&studio_verify_upload_route(true, false, false), "load_content_url", "", 0, 5000, "none", "", "");
        expect(&studio_verify_upload_route(false, false, false), "go_content", "", 0, 0, "none", "", "");
        expect(&studio_verify_upload_route(true, true, true), "check", "", 0, 0, "none", "", "");
        expect(&studio_verify_upload_route(false, false, true), "check", "", 0, 0, "none", "", "");
        expect(&studio_go_content_href(true), "verify_loop", "", 0, 0, "none", "", "");
        expect(&studio_go_content_href(false), "by_label", "", 0, 0, "none", "", "");
        expect(
            &studio_select_files(true, 540, 1200),
            "tap_select_files",
            "",
            0,
            2000,
            "running",
            "",
            "dialog upload kebuka — mengetuk tombol 'Select files' (tap beneran, titik=540x1200)",
        );
        assert_eq!(fields(&studio_select_files(false, 0, 0))[4], "fail_evidence");
    }

    #[test]
    fn prompt_and_style_arithmetic_edges() {
        // Retry dengan tries 0 -> tries "-1" (aritmetika murni; penjaga
        // tries<=0 hidup di Kotlin pemanggil, bukan di sini).
        assert_eq!(fields(&prompt_diagnose("retry", "", false, 0))[2], "-1");
        assert_eq!(fields(&studio_upload_diagnose("retry", 0))[2], "-1");
        assert_eq!(fields(&tts_wait_done("retry", 0))[2], "-1");
        // Verify dengan probe kosong TIDAK PERNAH cocok (jangan anggap
        // format menempel dari kotak kosong).
        assert_eq!(fields(&tts_style_verify1("Very bright", ""))[0], "retry_style");
        assert_eq!(fields(&tts_style_verify1("", ""))[0], "retry_style");
        assert_eq!(fields(&tts_style_verify2("Very bright", "", 1))[0], "retry_style");
        // Isi balik negatif tetap gagal (len <= 0).
        assert!(tts_style_fill_len(-5, 2).ends_with("kolom 'Describe the voice style' tidak terisi (percobaan 2)"));
        // Retry percobaan 0 -> cabang `_` ("coba tap beneran + IME hidup");
        // percobaan >= 4 -> dump.
        assert!(tts_style_retry(0).contains("coba tap beneran + IME hidup"));
        assert_eq!(fields(&tts_style_retry(0))[2], "1");
        assert_eq!(fields(&tts_style_retry(5))[0], "dump_style");
        // Menu: "field" persis -> continue; tombol belum ketemu +
        // tries negatif -> dump.
        expect(&tts_style_menu_open("field", 1), "continue", "", 0, 0, "none", "", "");
        assert_eq!(fields(&tts_style_button("0", -1))[0], "dump_buttons");
    }

    #[test]
    fn tts_pick_and_download_edges() {
        // Model dipilih TIDAK dibandingkan dengan yang diminta — nama
        // apa pun (bukan blank/"0") lanjut ke create_dialog.
        let p = tts_pick_model_entry("Other Model", "Gemini X");
        assert_eq!(fields(&p)[0], "create_dialog");
        assert!(p.ends_with("model TTS dipilih: Other Model - membuka dialog baru"));
        // Speaker blank (spasi saja) -> dump_menu dengan arg = want.
        let p2 = tts_pick_speaker("   ", "Sadaltager");
        assert_eq!(fields(&p2)[0], "dump_menu");
        assert_eq!(fields(&p2)[1], "Sadaltager");
        // Unduh: 0 kandidat tetap tap (jumlah hanya teks, bukan penjaga).
        let p3 = tts_download(true, 0, 0, 0);
        assert_eq!(fields(&p3)[0], "tap_download");
        assert!(p3.ends_with("mengunduh VO (tombol unduh ditap beneran (1 dari 0, titik=0x0))"));
    }

    #[test]
    fn tts_fresh_file_type_edges() {
        // Elemen bukan string / bukan array -> JSON tidak bisa diurai
        // sebagai Vec<String> -> fail closed ("").
        assert_eq!(tts_fresh_file("[\"a.wav\",5]", "[\"b.wav\"]"), "");
        assert_eq!(tts_fresh_file("{\"a\":1}", "[\"b.wav\"]"), "");
        assert_eq!(tts_fresh_file("[\"a.wav\"]", "{\"b\":1}"), "");
        // File lama di `before` dilewati, file baru SESUDAH-nya diambil.
        assert_eq!(tts_fresh_file("[\"a.wav\",\"b.mp3\"]", "[\"a.wav\",\"b.mp3\",\"c.ogg\"]"), "c.ogg");
        // Ekstensi .webm dari rekam langsung tetap dianggap segar.
        assert_eq!(tts_fresh_file("[]", "[\"r.webm\"]"), "r.webm");
        // Nama tanpa ekstensi / ekstensi lain dilewati semua.
        assert_eq!(tts_fresh_file("[]", "[\"README\",\"a.wav.bak\"]"), "");
    }

    #[test]
    fn tts_wait_file_gate_style_notes() {
        // Bukan rekam + percobaan style 3 -> catatan percobaan, tanpa gate.
        let p = tts_wait_file_gate("vo.wav", 10, false, "", "", 3);
        assert!(p.ends_with("VO tersimpan: vo.wav (10 byte) (Style percobaan 3)"));
        assert_eq!(fields(&p)[5], "tts_done");
        // Rekam + verdict ok + detail kosong -> gate note "()".
        let p2 = tts_wait_file_gate("r.webm", 10, true, "ok", "", 0);
        assert!(p2.ends_with("VO tersimpan: r.webm (10 byte) () (Style sudah menempel)"));
    }

    #[test]
    fn studio_dashboard_videos_boundaries() {
        // tries 0 -> dashboard_empty (cabang sama seperti tries 1).
        assert_eq!(fields(&studio_dashboard_ready(false, 0))[0], "dashboard_empty");
        // videos_blank: tries 2 -> retry 1; tries 0 -> gagal.
        expect(&studio_videos_blank(2), "videos", "", 1, 2000, "none", "", "");
        assert!(studio_videos_blank(0).ends_with("daftar video Content kosong/tidak terbaca"));
        // videos_done: 0 video tetap "done" dengan angka 0.
        expect(&studio_videos_done(0), "done", "", 0, 0, "done", "clear_studio", "daftar Content dibaca: 0 video");
        // Dashboard berisi + subs terisi (bukan "?").
        let p = studio_dashboard_parsed(false, false, "DInfokan", "1,2 rb", 5);
        assert!(p.ends_with("dasbor dibaca (channel: DInfokan, subscriber: 1,2 rb, 5 video teratas)"));
    }

    #[test]
    fn studio_processing_and_schedule_boundaries() {
        // tries 6 = batas %6==0 terkecil -> status + pct.
        let p = studio_processing("retry", "42", 6);
        assert!(p.ends_with("video sedang diproses (42%) — menunggu"));
        assert_eq!(fields(&p)[2], "5");
        // tries 6 + pct kosong -> status tanpa "(%)".
        let p2 = studio_processing("retry", "   ", 6);
        assert!(p2.ends_with("video sedang diproses — menunggu"));
        // Jam: contains, bukan equality — "14:30" cocok di "14:30:00".
        expect(&studio_schedule_time("14:30:00", "14:30", "id"), "click_publish", "", 0, 0, "none", "", "");
        // 12-jam: hm tidak cocok + time12 tidak cocok -> gagal.
        assert!(studio_schedule_time12("2:30", "2:30 PM", "9:00").ends_with("jam tayang tidak terisi (terbaca: 2:30)"));
        // Verifikasi: gagal + tidak dijadwalkan -> "diterbitkan".
        assert!(studio_verify_upload_check(false, 0, false, "J").ends_with("video tidak muncul di daftar Content sesudah diterbitkan — kemungkinan masih diproses; cek manual di Studio"));
    }

    #[test]
    fn studio_route_and_dialog_boundaries() {
        // Channel ketahuan + belum di URL + sudah ada video -> tetap
        // load_content_url (cabang pertama menang).
        expect(&studio_verify_upload_route(true, false, true), "load_content_url", "", 0, 5000, "none", "", "");
        // Tanpa channel + halaman Content sudah kebuka (video ada di
        // halaman saat ini) -> go_content.
        expect(&studio_verify_upload_route(false, true, false), "go_content", "", 0, 0, "none", "", "");
        // Dialog: chooser tidak tersaji -> arg "0".
        let p = studio_wait_dialog("fail_no_dialog", false, false, 5);
        assert_eq!(fields(&p)[0], "diag_dump_fail");
        assert_eq!(fields(&p)[1], "0");
        // Tunggu biasa tries 1 -> 0.
        expect(&studio_wait_dialog("wait", false, false, 1), "wait_dialog", "", 0, 1000, "none", "", "");
        // Judul: head60 diabaikan bila head_ok (hanya muncul di teks gagal).
        expect(&studio_fill_title(true, true, "Judul Panjang Sekali"), "fill_description", "", 0, 0, "running", "", "judul terisi — mengisi deskripsi");
    }

    #[test]
    fn pack_format_guarantee() {
        // `|` di dalam teks TIDAK menambah bidang bila dipisah dengan
        // limit 7 (jaminan yang dipegang applier Kotlin).
        let p = pack("next", "arg", 1, 2, "running", "flags", "a|b|c");
        assert_eq!(p.splitn(7, '|').count(), 7);
        assert_eq!(p.splitn(7, '|').nth(6).unwrap(), "a|b|c");
        assert!(p.starts_with("next|arg|1|2|running|flags|"));
        // fail / fail_evidence: bentuk persis.
        assert_eq!(prompt_fill("nocomposer", ""), "none||0|0|fail||kolom chat tidak ketemu");
        assert_eq!(
            studio_wait_dialog("fail_no_chooser", false, false, 5),
            "none||0|0|fail_evidence||file tidak tersaji ke chooser sesudah klik 'Select files'"
        );
    }
}
