//! Mesin langkah effect-program — FASE 9.
//!
//! Pengganti badan langkah eksekutor Kotlin (`runPrompt*` di
//! `BrowserActivity.kt`): Rust memutuskan langkah + urutan efek,
//! Kotlin hanya menjalankan efeknya (eval JS, tap beneran, tunggu,
//! tulis status) lalu memberi hasil eval kembali ke program.
//!
//! Protokol (JSON, lewat satu JNI `nativeProgramPromptNext`):
//!
//! - Masukan program: `state` (JSON object, dipegang Kotlin secara
//!   opak, dikembalikan verbatim tiap panggil) + `event`.
//! - `state`: `{"step","tries","occ","turns","files":[nama...],
//!   "text","project","project_done","menu_after_button"}`.
//! - `event`: `{"ev":"start"|"eval"|"timer","r":"<hasil eval bersih>",
//!   "chooser_served":bool}` — `chooser_served` dibaca Kotlin live
//!   dari field-nya sendiri tiap event (pemilih file disodori
//!   callback Android, bukan program).
//! - Keluaran program: `{"state":{...},"effects":[...]}`.
//! - Efek, dieksekusi Kotlin berurutan:
//!   `{"k":"status","s":"running","t":"..."}` — tulis status.
//!   `{"k":"eval","id":"<step>","js":"..."}` — eval JS, hasilnya
//!     (sudah dibersihkan Kotlin) kembali sebagai event `eval`.
//!   `{"k":"tap","x":f64,"y":f64}` — tap beneran (CSS px).
//!   `{"k":"wait","ms":n}` — tunggu, lalu event `timer`.
//!   `{"k":"set","f":"project_done"|"chooser_served","v":bool}`
//!     — set field Kotlin.
//!   `{"k":"fail","t":"..."}` — gagal (terminal).
//!   `{"k":"done","s":"sent","t":"..."}` — selesai (terminal,
//!     pending dibersihkan Kotlin seperti flag `clear_prompt`).
//!
//! Jaminan protokol (dijaga konstruksi + tes unit): `wait`/`eval`/
//! `fail`/`done` hanya sebagai efek TERAKHIR tiap daftar; tiap daftar
//! paling banyak satu `eval`. Aturan timer seragam: event `timer`
//! memancarkan ulang probe langkah yang sedang berjalan (state sudah
//! dimajukan saat `wait` dikeluarkan) — kecuali `wait_chooser` yang
//! probe-nya flag `chooser_served`, bukan JS.
//!
//! Keputusan langkah + pesan VERBATIM tetap milik
//! `orchestrator.rs` / `executor.rs` — program ini hanya menyusun
//! pemanggilan yang dulu dilakukan badan langkah Kotlin, tanpa
//! mengubah satu pesan, satu jeda, atau satu anggaran percobaan.

use serde_json::{json, Value};

use crate::bridge;
use crate::executor;
use crate::executor_js;
use crate::jsonx;
use crate::orchestrator;

// ---------- util JSON ----------

fn get_s(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn get_i(v: &Value, key: &str, default: i64) -> i64 {
    v.get(key).and_then(|x| x.as_i64()).unwrap_or(default)
}

fn get_b(v: &Value, key: &str, default: bool) -> bool {
    v.get(key).and_then(|x| x.as_bool()).unwrap_or(default)
}

fn get_files(v: &Value) -> Vec<String> {
    match v.get("files").and_then(|x| x.as_array()) {
        Some(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        None => Vec::new(),
    }
}

fn set_step(state: &mut Value, step: &str) {
    if let Some(o) = state.as_object_mut() {
        o.insert("step".to_string(), json!(step));
    }
}

fn set_tries(state: &mut Value, tries: i64) {
    if let Some(o) = state.as_object_mut() {
        o.insert("tries".to_string(), json!(tries));
    }
}

// ---------- efek ----------

fn eff_status(s: &str, t: &str) -> Value {
    json!({"k": "status", "s": s, "t": t})
}

fn eff_eval(id: &str, js: String) -> Value {
    json!({"k": "eval", "id": id, "js": js})
}

fn eff_tap(x: f64, y: f64) -> Value {
    json!({"k": "tap", "x": x, "y": y})
}

fn eff_wait(ms: i64) -> Value {
    json!({"k": "wait", "ms": ms})
}

fn eff_set(f: &str, v: bool) -> Value {
    json!({"k": "set", "f": f, "v": v})
}

fn eff_fail(t: &str) -> Value {
    json!({"k": "fail", "t": t})
}

fn eff_done(s: &str, t: &str) -> Value {
    json!({"k": "done", "s": s, "t": t})
}

fn out(state: Value, effects: Vec<Value>) -> String {
    serde_json::to_string(&json!({"state": state, "effects": effects})).unwrap_or_default()
}

/// Parse transisi packed orkestrator "next|arg|tries|delay|kind|flags|text"
/// (cermin `parseOrchTransition` Kotlin, `split("|", limit = 7)`).
/// Kembalikan (next, arg, tries, delay, kind, flags, text).
fn parse_packed(packed: &str) -> (String, String, i64, i64, String, String, String) {
    let mut p = packed.splitn(7, '|');
    let next = p.next().unwrap_or("").to_string();
    let arg = p.next().unwrap_or("").to_string();
    let tries = p.next().unwrap_or("").parse().unwrap_or(0);
    let delay = p.next().unwrap_or("").parse().unwrap_or(0);
    let kind = p.next().unwrap_or("").to_string();
    let flags = p.next().unwrap_or("").to_string();
    let text = p.next().unwrap_or("").to_string();
    (next, arg, tries, delay, kind, flags, text)
}

// ---------- program prompt ----------

/// JS probe untuk langkah yang sedang berjalan (`None` = langkah
/// tanpa probe JS: `wait_chooser` probe-nya flag, `start` dirutekan
/// event `start`).
fn probe_js(state: &Value) -> Option<String> {
    let step = get_s(state, "step");
    let text = get_s(state, "text");
    let project = get_s(state, "project");
    let files = get_files(state);
    match step.as_str() {
        "project" => Some(executor_js::prompt_project_js(&project)),
        "pick_project" => Some(executor_js::prompt_pick_project_js(&project)),
        "wait_project_url" => Some(executor_js::prompt_project_url_js()),
        "diagnose" => Some(executor_js::prompt_diagnose_js()),
        "attach_menu" => Some(executor_js::prompt_attach_menu_item_js()),
        "attach_button" => Some(executor_js::prompt_attach_button_js()),
        "check_attached" => {
            let names = serde_json::to_string(&files).unwrap_or_else(|_| "[]".to_string());
            Some(executor_js::prompt_check_attached_js(&names))
        }
        "fill" => Some(executor_js::prompt_fill_js(&text)),
        "fill_verify" => Some(executor_js::prompt_fill_verify_js(&text)),
        "send" => Some(executor_js::prompt_send_js(&text)),
        "verify_send" => Some(executor_js::prompt_verify_send_js(
            &text,
            get_i(state, "occ", 0),
            get_i(state, "turns", 0),
        )),
        _ => None,
    }
}

/// Pindah ke `wait_chooser` (dipakai attach_menu/attach_button):
/// pemilih sudah tersaji -> tunggu 3 dtk lalu cek lampiran;
/// belum -> poll tiap 500 ms (anggaran 20x).
fn to_wait_chooser(state: &mut Value, chooser_served: bool) -> Vec<Value> {
    if chooser_served {
        set_step(state, "check_attached");
        vec![eff_wait(3000)]
    } else {
        set_step(state, "wait_chooser");
        set_tries(state, 20);
        vec![eff_wait(500)]
    }
}

/// Tick `wait_chooser` (event timer): pemilih tersaji -> tunggu 3 dtk
/// lalu cek lampiran; anggaran habis -> gagal; kalau tidak -> poll lagi.
fn wait_chooser_tick(state: &mut Value, chooser_served: bool) -> Vec<Value> {
    if chooser_served {
        set_step(state, "check_attached");
        return vec![eff_wait(3000)];
    }
    let tries = get_i(state, "tries", 0);
    if tries <= 0 {
        return vec![eff_fail("tombol attach diklik tapi pemilih file tidak muncul")];
    }
    set_tries(state, tries - 1);
    vec![eff_wait(500)]
}

/// Rute awal (event `start`): ada Project yang belum dimasuki ->
/// alur Project; kalau tidak -> langsung diagnose composer.
fn start(state: &mut Value) -> Vec<Value> {
    let project = get_s(state, "project");
    let project_done = get_b(state, "project_done", false);
    if !project.is_empty() && !project_done {
        set_step(state, "project");
        vec![
            eff_status("running", &format!("menuju Project {}", project)),
            eff_eval("project", executor_js::prompt_project_js(&project)),
        ]
    } else {
        set_step(state, "diagnose");
        set_tries(state, 5);
        vec![
            eff_status("running", "mencari kolom chat Claude"),
            eff_eval("diagnose", executor_js::prompt_diagnose_js()),
        ]
    }
}

/// Cabang hasil eval menurut langkah yang sedang berjalan.
fn handle_eval(state: &mut Value, r: &str, chooser_served: bool) -> Vec<Value> {
    let step = get_s(state, "step");
    match step.as_str() {
        "project" => match r {
            "open" => {
                set_step(state, "pick_project");
                vec![eff_eval(
                    "pick_project",
                    executor_js::prompt_pick_project_js(&get_s(state, "project")),
                )]
            }
            "1" => {
                // Tombol sidebar diketuk — beri 1,5 dtk lalu pilih Project.
                set_step(state, "pick_project");
                vec![eff_wait(1500)]
            }
            _ => vec![eff_fail(
                "tombol sidebar (kiri atas) tidak ketemu - tidak bisa masuk Project",
            )],
        },
        "pick_project" => {
            if r.is_blank_java() {
                vec![eff_fail(&format!(
                    "Project '{}' tidak ketemu di sidebar (cek nama Project-nya)",
                    get_s(state, "project")
                ))]
            } else {
                set_step(state, "wait_project_url");
                set_tries(state, 5);
                vec![
                    eff_status("running", &format!("Project dipilih: {}", r)),
                    eff_eval("wait_project_url", executor_js::prompt_project_url_js()),
                ]
            }
        }
        "wait_project_url" => {
            if r.contains("/project/") {
                set_step(state, "diagnose");
                set_tries(state, 5);
                vec![
                    eff_set("project_done", true),
                    eff_eval("diagnose", executor_js::prompt_diagnose_js()),
                ]
            } else if get_i(state, "tries", 0) <= 0 {
                vec![eff_fail(&format!(
                    "halaman Project tidak kebuka (URL sekarang: {})",
                    r
                ))]
            } else {
                set_tries(state, get_i(state, "tries", 0) - 1);
                vec![eff_wait(2000)]
            }
        }
        "diagnose" => {
            let tries = get_i(state, "tries", 0);
            let (decision, labels) = executor::prompt_diagnose_decision(r, tries);
            let has_files = !get_files(state).is_empty();
            let packed =
                orchestrator::prompt_diagnose(&decision, &labels, has_files, tries);
            let (next, _arg, ntries, delay, kind, _flags, text) = parse_packed(&packed);
            if kind == "fail" {
                return vec![eff_fail(&text)];
            }
            match next.as_str() {
                "diagnose" => {
                    set_tries(state, ntries);
                    vec![eff_wait(delay)]
                }
                "attach" => {
                    set_step(state, "attach_menu");
                    if let Some(o) = state.as_object_mut() {
                        o.insert("menu_after_button".to_string(), json!(false));
                    }
                    let n = get_files(state).len();
                    vec![
                        eff_status("running", &text),
                        eff_status(
                            "running",
                            &format!("mencari item menu unduh ({} file)", n),
                        ),
                        eff_set("chooser_served", false),
                        eff_eval("attach_menu", executor_js::prompt_attach_menu_item_js()),
                    ]
                }
                "fill" => {
                    set_step(state, "fill");
                    vec![
                        eff_status("running", &text),
                        eff_eval("fill", executor_js::prompt_fill_js(&get_s(state, "text"))),
                    ]
                }
                _ => vec![eff_fail(&format!(
                    "program prompt: transisi diagnose tidak dikenal: {}",
                    next
                ))],
            }
        }
        "attach_menu" => {
            let parts: Vec<&str> = r.split('|').collect();
            let x = parts.first().and_then(|v| v.parse::<f64>().ok());
            let y = parts.get(1).and_then(|v| v.parse::<f64>().ok());
            let ok = parts.len() >= 4 && x.is_some() && y.is_some();
            if ok {
                let tag = parts.get(2).copied().unwrap_or("");
                let label = parts.get(3).copied().unwrap_or("");
                let (x, y) = (x.unwrap(), y.unwrap());
                let mut effs = vec![
                    eff_status(
                        "running",
                        &format!("item menu unduh diketuk: {} ({}) @{},{}", label, tag, x, y),
                    ),
                    eff_tap(x, y),
                ];
                effs.extend(to_wait_chooser(state, chooser_served));
                effs
            } else if get_b(state, "menu_after_button", false) {
                // Sesudah tombol attach: menu tidak ada pun langsung
                // tunggu chooser (chooser bisa terbuka langsung).
                to_wait_chooser(state, chooser_served)
            } else {
                set_step(state, "attach_button");
                let n = get_files(state).len();
                vec![
                    eff_status("running", &format!("mencari tombol attach ({} file)", n)),
                    eff_eval("attach_button", executor_js::prompt_attach_button_js()),
                ]
            }
        }
        "attach_button" => {
            let parts: Vec<&str> = r.split('|').collect();
            let x = parts.first().and_then(|v| v.parse::<f64>().ok());
            let y = parts.get(1).and_then(|v| v.parse::<f64>().ok());
            let label = if parts.len() > 2 {
                parts[2..].join("|")
            } else {
                String::new()
            };
            match (x, y) {
                (Some(x), Some(y)) if !label.is_blank_java() => {
                    set_step(state, "attach_menu");
                    if let Some(o) = state.as_object_mut() {
                        o.insert("menu_after_button".to_string(), json!(true));
                    }
                    vec![
                        eff_status(
                            "running",
                            &format!("tombol attach diketuk: {} @{},{}", label, x, y),
                        ),
                        eff_tap(x, y),
                        eff_wait(1500),
                    ]
                }
                _ => vec![eff_fail(
                    "tombol attach Claude tidak ketemu - cek /prompt-status tombol",
                )],
            }
        }
        "wait_chooser" => wait_chooser_tick(state, chooser_served),
        "check_attached" => {
            let files = get_files(state);
            let n = if r.is_blank_java() {
                0
            } else {
                r.split(',').count()
            };
            if n >= files.len() {
                set_step(state, "fill");
                vec![
                    eff_status("running", &format!("lampiran muncul: {}", r)),
                    eff_eval("fill", executor_js::prompt_fill_js(&get_s(state, "text"))),
                ]
            } else {
                vec![eff_fail(&format!(
                    "lampiran tidak muncul semua ({} dari {})",
                    r,
                    files.len()
                ))]
            }
        }
        "fill" => {
            let (code, detail) = executor::classify_prompt_fill(r);
            let packed = orchestrator::prompt_fill(&code, &detail);
            let (next, _arg, _ntries, delay, kind, _flags, text) = parse_packed(&packed);
            if kind == "fail" {
                return vec![eff_fail(&text)];
            }
            match next.as_str() {
                "fill_verify" => {
                    set_step(state, "fill_verify");
                    vec![eff_wait(delay)]
                }
                _ => vec![eff_fail(&format!(
                    "program prompt: transisi fill tidak dikenal: {}",
                    next
                ))],
            }
        }
        "fill_verify" => {
            let (code, detail) = executor::classify_prompt_fill_verify(r);
            let packed = orchestrator::prompt_fill_verify(&code, &detail);
            let (next, _arg, _ntries, _delay, kind, _flags, text) = parse_packed(&packed);
            if kind == "fail" {
                return vec![eff_fail(&text)];
            }
            match next.as_str() {
                "send" => {
                    set_step(state, "send");
                    vec![eff_eval("send", executor_js::prompt_send_js(&get_s(state, "text")))]
                }
                _ => vec![eff_fail(&format!(
                    "program prompt: transisi fill_verify tidak dikenal: {}",
                    next
                ))],
            }
        }
        "send" => {
            let ps = executor::classify_prompt_send(r);
            let packed = orchestrator::prompt_send(&ps.code);
            let (next, _arg, ntries, _delay, kind, _flags, text) = parse_packed(&packed);
            if kind == "fail" {
                return vec![eff_fail(&text)];
            }
            match next.as_str() {
                "verify_send" => {
                    set_step(state, "verify_send");
                    set_tries(state, ntries);
                    if let Some(o) = state.as_object_mut() {
                        o.insert("occ".to_string(), json!(ps.occ_before));
                        o.insert("turns".to_string(), json!(ps.turns_before));
                    }
                    vec![
                        eff_status("running", &text),
                        eff_eval(
                            "verify_send",
                            executor_js::prompt_verify_send_js(
                                &get_s(state, "text"),
                                ps.occ_before,
                                ps.turns_before,
                            ),
                        ),
                    ]
                }
                _ => vec![eff_fail(&format!(
                    "program prompt: transisi send tidak dikenal: {}",
                    next
                ))],
            }
        }
        "verify_send" => {
            let tries = get_i(state, "tries", 0);
            let decision = executor::prompt_verify_send_decision(r, tries);
            let packed = orchestrator::prompt_verify_send(decision, tries);
            let (next, _arg, ntries, delay, kind, _flags, text) = parse_packed(&packed);
            match kind.as_str() {
                "sent" => vec![eff_done("sent", &text)],
                "fail" => vec![eff_fail(&text)],
                _ => match next.as_str() {
                    "verify_send" => {
                        set_tries(state, ntries);
                        vec![eff_wait(delay)]
                    }
                    _ => vec![eff_fail(&format!(
                        "program prompt: transisi verify_send tidak dikenal: {}",
                        next
                    ))],
                },
            }
        }
        _ => vec![eff_fail(&format!(
            "program prompt: langkah tidak dikenal: {}",
            step
        ))],
    }
}

/// Satu langkah program prompt. `state_json`/`event_json` seperti
/// protokol di atas; kembalikan `{"state":{...},"effects":[...]}`.
/// Murni (tanpa Android) — bisa dites unit penuh.
pub fn prompt_next(state_json: &str, event_json: &str) -> String {
    let mut state: Value = serde_json::from_str(state_json).unwrap_or(Value::Null);
    let event: Value = serde_json::from_str(event_json).unwrap_or(Value::Null);
    if !state.is_object() || !event.is_object() {
        return out(
            json!({"step": "start"}),
            vec![eff_fail("program prompt gagal (state tidak bisa dibaca)")],
        );
    }
    let ev = get_s(&event, "ev");
    let chooser = get_b(&event, "chooser_served", false);
    let effects = match ev.as_str() {
        "start" => start(&mut state),
        "timer" => {
            let step = get_s(&state, "step");
            if step == "start" {
                start(&mut state)
            } else if step == "wait_chooser" {
                wait_chooser_tick(&mut state, chooser)
            } else {
                match probe_js(&state) {
                    Some(js) => vec![eff_eval(&step, js)],
                    None => vec![eff_fail(&format!(
                        "program prompt macet di langkah {}",
                        step
                    ))],
                }
            }
        }
        "eval" => handle_eval(&mut state, &get_s(&event, "r"), chooser),
        _ => match probe_js(&state) {
            Some(js) => {
                let step = get_s(&state, "step");
                vec![eff_eval(&step, js)]
            }
            None => vec![eff_fail("program prompt: event tidak dikenal")],
        },
    };
    out(state, effects)
}

/// Satu langkah program TTS. Sama seperti [`prompt_next`], dengan
/// protokol efek yang diperluas (lihat header modul): `load_home`,
/// `type_ime` / `type_keys` / `type_live_ime` (ketik beneran —
/// primitif Kotlin `ttsTypeReal` / `ttsTypeKeys` / `ttsTypeLiveIme`),
/// `close_sheet`, `direct_record` (rekam langsung — primitif Kotlin
/// `startDirectRecord`), `dump` (eval dump JS lalu failTts),
/// `eval` dengan `post` (`scale_xy_label` / `scale_xy_count_dump` —
/// kali `webView.scale` di driver), dan `set` bernilai string/int/
/// bool/array (cermin field Kotlin untuk watchdog + callback bridge).
///
/// Fakta live Kotlin (bukan milik program) menumpang tiap event:
/// `files_now` (isi folder aistudio: nama/isFile/panjang),
/// `fallback_active`, `gate_verdict`, `gate_detail`, `tap_info`,
/// `blob_error`. Langkah `wait_file` + snapshot `run` membacanya
/// dari event — sama waktunya dengan baca langsung di Kotlin lama.
pub fn tts_next(state_json: &str, event_json: &str) -> String {
    let mut state: Value = serde_json::from_str(state_json).unwrap_or(Value::Null);
    let event: Value = serde_json::from_str(event_json).unwrap_or(Value::Null);
    if !state.is_object() || !event.is_object() {
        return out(
            json!({"step": "start"}),
            vec![eff_fail("program tts gagal (state tidak bisa dibaca)")],
        );
    }
    let ev = get_s(&event, "ev");
    let effects = match ev.as_str() {
        "start" => tts_start(&mut state),
        "timer" => tts_timer(&mut state, &event),
        "eval" => tts_handle_eval(&mut state, &get_s(&event, "r"), &event),
        "typed" => tts_handle_typed(&mut state, get_b(&event, "ok", false)),
        "sheet" => tts_handle_sheet(&mut state, get_b(&event, "closed", false)),
        _ => vec![eff_fail("program tts: event tidak dikenal")],
    };
    out(state, effects)
}

// ---------- util state TTS ----------

fn get_f(v: &Value, key: &str, default: f64) -> f64 {
    v.get(key).and_then(|x| x.as_f64()).unwrap_or(default)
}

fn get_arr(v: &Value, key: &str) -> Vec<String> {
    match v.get(key).and_then(|x| x.as_array()) {
        Some(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        None => Vec::new(),
    }
}

fn set_s(state: &mut Value, key: &str, val: &str) {
    if let Some(o) = state.as_object_mut() {
        o.insert(key.to_string(), json!(val));
    }
}

fn set_i(state: &mut Value, key: &str, val: i64) {
    if let Some(o) = state.as_object_mut() {
        o.insert(key.to_string(), json!(val));
    }
}

fn set_b(state: &mut Value, key: &str, val: bool) {
    if let Some(o) = state.as_object_mut() {
        o.insert(key.to_string(), json!(val));
    }
}

fn set_f(state: &mut Value, key: &str, val: f64) {
    if let Some(o) = state.as_object_mut() {
        o.insert(key.to_string(), json!(val));
    }
}

fn set_arr(state: &mut Value, key: &str, val: &[String]) {
    if let Some(o) = state.as_object_mut() {
        o.insert(key.to_string(), json!(val));
    }
}

fn set_phase(state: &mut Value, phase: &str) {
    set_s(state, "phase", phase);
}

/// Satu entri `files_now` event: (nama, is_file, panjang byte).
fn ev_files(event: &Value) -> Vec<(String, bool, i64)> {
    match event.get("files_now").and_then(|x| x.as_array()) {
        Some(a) => a
            .iter()
            .filter_map(|x| {
                let n = x.get("n").and_then(|v| v.as_str())?.to_string();
                let f = x.get("f").and_then(|v| v.as_i64()).unwrap_or(0) != 0;
                let l = x.get("l").and_then(|v| v.as_i64()).unwrap_or(0);
                Some((n, f, l))
            })
            .collect(),
        None => Vec::new(),
    }
}

fn eff_set_s(f: &str, v: &str) -> Value {
    json!({"k": "set", "f": f, "v": v})
}

fn eff_set_i(f: &str, v: i64) -> Value {
    json!({"k": "set", "f": f, "v": v})
}

fn eff_set_b(f: &str, v: bool) -> Value {
    json!({"k": "set", "f": f, "v": v})
}

fn eff_set_arr(f: &str, v: &[String]) -> Value {
    json!({"k": "set", "f": f, "v": v})
}

fn eff_load_home() -> Value {
    json!({"k": "load_home"})
}

fn eff_direct_record() -> Value {
    json!({"k": "direct_record"})
}

fn eff_close_sheet() -> Value {
    json!({"k": "close_sheet"})
}

fn eff_dump(kind: &str, arg: &str) -> Value {
    // JS dump ikut di efek supaya driver tidak butuh wrapper *Js().
    let js = match kind {
        "inventory" => executor_js::tts_dump_inventory_js(),
        "menu" => executor_js::tts_dump_menu_js(),
        "buttons" => executor_js::tts_dump_buttons_js(),
        "style" => executor_js::tts_dump_style_js(),
        _ => String::new(),
    };
    json!({"k": "dump", "kind": kind, "arg": arg, "js": js})
}

fn eff_type_ime(text: &str) -> Value {
    json!({"k": "type_ime", "text": text})
}

fn eff_type_keys(text: &str, note: &str) -> Value {
    json!({"k": "type_keys", "text": text, "note": note})
}

fn eff_type_live_ime(text: &str) -> Value {
    json!({"k": "type_live_ime", "text": text})
}

fn eff_eval_post(id: &str, js: String, post: &str) -> Value {
    json!({"k": "eval", "id": id, "js": js, "post": post})
}

// ---------- router transisi packed TTS ----------

/// Terapkan flag packed ke state + kumpulkan efek flag yang butuh
/// aksi driver (`load_home`, `direct_record`) + efek `set` cermin
/// field Kotlin. Urutan persis `applyTtsTransition`: flag dulu,
/// lalu status, lalu aksi flag, lalu langkah berikut. `editor_found`
/// juga mereset `create_attempts` (cermin `applyOrchFlags`).
fn tts_apply_flags(state: &mut Value, flags: &str) -> Vec<Value> {
    let mut effs = Vec::new();
    for a in flags.split(',') {
        let mut kv = a.splitn(2, '=');
        let k = kv.next().unwrap_or("");
        let v = kv.next().unwrap_or("");
        match k {
            "editor_found" => {
                set_b(state, "editor_found", true);
                set_i(state, "create_attempts", 0);
                effs.push(eff_set_b("editor_found", true));
                effs.push(eff_set_i("create_attempts", 0));
            }
            "cycles" => {
                let c = get_i(state, "cycles", 0) + 1;
                set_i(state, "cycles", c);
                effs.push(eff_set_i("cycles", c));
            }
            "style_attempt" => {
                if let Ok(n) = v.parse::<i64>() {
                    set_i(state, "style_attempt", n);
                    effs.push(eff_set_i("style_attempt", n));
                }
            }
            "download_retried" => {
                set_b(state, "download_retried", true);
                effs.push(eff_set_b("download_retried", true));
            }
            "run_reset" => {
                set_b(state, "download_retried", false);
                set_s(state, "download_info", "");
                set_s(state, "download_candidates", "");
                effs.push(eff_set_b("download_retried", false));
                effs.push(eff_set_s("download_info", ""));
                effs.push(eff_set_s("download_candidates", ""));
            }
            "load_home" => effs.push(eff_load_home()),
            "direct_record" => {
                set_b(state, "direct_record_started", true);
                effs.push(eff_set_b("direct_record_started", true));
                effs.push(eff_direct_record());
            }
            "tts_done" => {}
            _ => {}
        }
    }
    effs
}

/// Masuk ke satu langkah TTS (dipanggil router saat delay 0, dan
/// timer sesudah delay). `phase` langkah sudah diset router.
fn tts_enter(state: &mut Value) -> Vec<Value> {
    let step = get_s(state, "step");
    let phase = get_s(state, "phase");
    let voice = get_s(state, "voice");
    let probe = get_s(state, "probe");
    match step.as_str() {
        "diagnose" => vec![eff_eval(
            "diagnose",
            executor_js::tts_diagnose_js(),
        )],
        "model_flow" => vec![eff_eval(
            "model_flow",
            executor_js::tts_model_flow_js(),
        )],
        "pick_model_card" => vec![eff_eval(
            "pick_model_card",
            executor_js::tts_pick_model_card_js(&get_s(state, "active_model")),
        )],
        "pick_model_entry" => match phase.as_str() {
            "pre" => {
                set_phase(state, "eval");
                vec![eff_wait(1000)]
            }
            _ => vec![eff_eval(
                "pick_model_entry",
                executor_js::tts_pick_model_entry_js(&get_s(state, "model")),
            )],
        },
        "create_dialog" => {
            if phase == "enter" {
                let n = get_i(state, "create_attempts", 0) + 1;
                set_i(state, "create_attempts", n);
                set_phase(state, "eval");
                if n > 3 {
                    return vec![eff_dump(
                        "inventory",
                        "kartu 'Create new dialog' sudah diketuk 3x tapi dialog tidak terbuka",
                    )];
                }
                return vec![eff_set_i("create_attempts", n), eff_eval_post(
                    "create_dialog",
                    executor_js::tts_create_dialog_js(),
                    "scale_xy_label",
                )];
            }
            vec![eff_eval_post(
                "create_dialog",
                executor_js::tts_create_dialog_js(),
                "scale_xy_label",
            )]
        }
        "style" => {
            if voice.is_empty() {
                // Tanpa voice: lewati isi Style, langsung Speaker.
                set_step(state, "speaker");
                set_phase(state, "");
                return tts_enter(state);
            }
            vec![eff_eval(
                "style_label",
                executor_js::tts_style_button_label_js(&probe),
            )]
        }
        "wait_style_button" => vec![eff_eval(
            "style_button",
            executor_js::tts_click_style_js(&probe),
        )],
        "wait_style_field" => vec![eff_eval(
            "style_field",
            executor_js::tts_style_field_find_js(),
        )],
        "verify_style" => match phase.as_str() {
            "v1" => vec![eff_eval(
                "style_verify1",
                executor_js::tts_style_value_js(),
            )],
            "close" => vec![eff_eval(
                "style_close",
                executor_js::tts_click_style_js(&probe),
            )],
            "v2" => vec![eff_eval(
                "style_verify2",
                executor_js::tts_style_button_label_js(&probe),
            )],
            _ => vec![eff_fail("program tts: fase verify_style tidak dikenal")],
        },
        "fill" => match phase.as_str() {
            // Timer sesudah klik kolom (percobaan 2/3): ketik beneran.
            "a2wait" => {
                set_phase(state, "a2typed");
                vec![eff_type_ime(&voice)]
            }
            "a3wait" => {
                set_phase(state, "a3typed");
                let note = format!(", fokus={}", get_s(state, "focus"));
                vec![eff_type_keys(&voice, &note)]
            }
            _ => vec![eff_fail("program tts: fase fill tidak dikenal (timer)")],
        },
        "menu_open" => match phase.as_str() {
            "check" | "recheck" => vec![eff_eval(
                "style_menu_state",
                executor_js::tts_style_field_state_js(),
            )],
            "reopen" => vec![eff_eval(
                "style_menu_reopen",
                executor_js::tts_click_style_js(&probe),
            )],
            _ => vec![eff_fail("program tts: fase menu_open tidak dikenal")],
        },
        "speaker" => vec![
            eff_status("running", "membuka pilihan Speaker"),
            eff_eval("speaker", executor_js::tts_speaker_js()),
        ],
        "pick_speaker" => vec![eff_eval(
            "pick_speaker",
            executor_js::tts_pick_speaker_js(&get_s(state, "speaker")),
        )],
        "script" => vec![
            eff_status("running", "mengisi naskah"),
            eff_eval(
                "script",
                executor_js::tts_fill_js("script", &get_s(state, "script")),
            ),
        ],
        "run" => vec![
            eff_status("running", "menekan Run"),
            eff_eval("run", executor_js::tts_run_js()),
        ],
        "wait_done" => vec![eff_eval(
            "wait_done",
            executor_js::tts_done_js(),
        )],
        "download" => vec![eff_close_sheet()],
        "download_rect" => vec![eff_eval_post(
            "download_rect",
            executor_js::tts_download_button_rect_js(),
            "scale_xy_count_dump",
        )],
        "wait_file" => vec![eff_fail("program tts: wait_file tanpa timer")],
        _ => vec![eff_fail(&format!(
            "program tts: langkah tidak dikenal: {}",
            step
        ))],
    }
}

/// Masuk ke satu langkah adapter (`panel`/`picker`/`pick`/
/// `pick_verify`/`close`): tap + jeda; probe / langkah berikut
/// menyusul di timer. Langkah tidak dikenal -> dump_inventory.
fn tts_enter_adapter(state: &mut Value, step: &str) -> Vec<Value> {
    let packed = match crate::adapter::adapter_step_packed("aistudio", "auto_open", step) {
        Some(p) => p,
        None => {
            return vec![eff_dump(
                "inventory",
                &format!("adapter aistudio/auto_open langkah '{}' tidak dikenal", step),
            )];
        }
    };
    let p: Vec<&str> = packed.split('|').collect();
    let kind = p.first().copied().unwrap_or("");
    let tap_x = p.get(1).and_then(|v| v.parse::<f64>().ok());
    let tap_y = p.get(2).and_then(|v| v.parse::<f64>().ok());
    let delay = p.get(3).and_then(|v| v.parse::<i64>().ok()).unwrap_or(1200);
    set_s(state, "adapter_step", step);
    set_phase(state, "tap_wait");
    let mut effs = Vec::new();
    if let (Some(x), Some(y)) = (tap_x, tap_y) {
        effs.push(eff_tap(x, y));
    }
    effs.push(eff_wait(delay));
    let _ = kind;
    effs
}

/// Router transisi packed (`next|arg|tries|delay|kind|flags|text`):
/// terapkan flag, tulis status, lalu masuk langkah berikut (langsung
/// bila delay 0, lewat timer bila delay > 0).
fn tts_route(state: &mut Value, packed: &str) -> Vec<Value> {
    let (next, arg, tries, delay, kind, flags, text) = parse_packed(packed);
    let mut effs = tts_apply_flags(state, &flags);
    match kind.as_str() {
        "running" => effs.push(eff_status("running", &text)),
        "done" => {
            effs.push(eff_done("done", &text));
            return effs;
        }
        "fail" => {
            effs.push(eff_fail(&text));
            return effs;
        }
        _ => {}
    }
    if next == "none" || next.is_empty() || next == "done" {
        return effs;
    }
    // Rute "retry_style": bukan langkah — hitung percobaan berikut
    // + rute hasilnya langsung.
    if next == "retry_style" {
        let packed2 = orchestrator::tts_style_retry(get_i(state, "attempt", 1));
        return [effs, tts_route(state, &packed2)].concat();
    }
    // Rute "attempt_fill": isi kolom sesuai nomor percobaan.
    if next == "attempt_fill" {
        set_step(state, "fill");
        let attempt = get_i(state, "attempt", 1);
        let voice = get_s(state, "voice");
        return match attempt {
            1 => {
                set_phase(state, "a1");
                [effs, vec![eff_eval(
                    "fill1",
                    executor_js::tts_fill_js("voice", &voice),
                )]]
                .concat()
            }
            2 => {
                set_phase(state, "a2click");
                [effs, vec![eff_eval(
                    "fill_click",
                    executor_js::tts_click_style_field_js(),
                )]]
                .concat()
            }
            3 => {
                set_phase(state, "a3click");
                [effs, vec![eff_eval(
                    "fill_click",
                    executor_js::tts_click_style_field_js(),
                )]]
                .concat()
            }
            _ => {
                set_phase(state, "a4typed");
                [effs, vec![eff_type_live_ime(&voice)]].concat()
            }
        };
    }
    // Langkah adapter.
    if let Some(ast) = next.strip_prefix("auto_open_") {
        let astep = match ast {
            "panel" => "panel",
            "picker" => "picker",
            "pick" => "pick",
            "close" => "close",
            _ => "",
        };
        if astep.is_empty() {
            effs.push(eff_fail(&format!(
                "program tts: langkah adapter tidak dikenal: {}",
                next
            )));
            return effs;
        }
        if ast == "panel" {
            set_i(state, "adapter_attempts", tries);
        }
        set_step(state, "adapter");
        set_s(state, "adapter_step", astep);
        if delay > 0 {
            // Jeda transisi dulu (cermin postDelayed Kotlin),
            // lalu tap + jeda langkah adapter di timer.
            set_phase(state, "enter_adapter");
            effs.push(eff_wait(delay));
            return effs;
        }
        let mut enter = tts_enter_adapter(state, astep);
        effs.append(&mut enter);
        return effs;
    }
    // Tap beneran kartu / tombol unduh (koordinat dari state).
    if next == "tap_create" || next == "tap_download" {
        let (x, y) = (get_f(state, "tap_x", 0.0), get_f(state, "tap_y", 0.0));
        set_step(state, if next == "tap_create" { "diagnose" } else { "wait_file" });
        set_tries(state, tries);
        set_phase(state, "");
        effs.push(eff_tap(x, y));
        effs.push(eff_wait(delay.max(100)));
        return effs;
    }
    // Tutup sheet Speaker lalu isi naskah.
    if next == "script_after_sheet" {
        set_s(state, "picked", &arg);
        set_step(state, "pick_speaker");
        set_phase(state, "sheet");
        effs.push(eff_close_sheet());
        return effs;
    }
    // "style_retry": tunggu 1 dtk lalu pastikan menu Style kebuka.
    if next == "style_retry" {
        set_i(state, "attempt", tries);
        set_step(state, "menu_open");
        set_phase(state, "check");
        effs.push(eff_wait(delay));
        return effs;
    }
    // Dump diagnostik -> efek dump (terminal via driver failTts).
    if let Some(dkind) = next.strip_prefix("dump_") {
        let dkind = match dkind {
            "inventory" | "menu" | "buttons" | "style" => dkind,
            _ => "",
        };
        if dkind.is_empty() {
            effs.push(eff_fail(&format!("program tts: dump tidak dikenal: {}", next)));
        } else {
            effs.push(eff_dump(dkind, &arg));
        }
        return effs;
    }
    // Langkah biasa.
    set_step(state, &next);
    set_tries(state, tries);
    match next.as_str() {
        "pick_model_entry" => set_phase(state, "pre"),
        "create_dialog" => set_phase(state, "enter"),
        "verify_style" => set_phase(state, "v1"),
        "menu_open" => set_phase(state, "check"),
        _ => set_phase(state, ""),
    }
    if delay > 0 {
        effs.push(eff_wait(delay));
        return effs;
    }
    let mut enter = tts_enter(state);
    effs.append(&mut enter);
    effs
}

/// Rute awal: status + diagnose (tries 5).
fn tts_start(state: &mut Value) -> Vec<Value> {
    set_step(state, "diagnose");
    set_tries(state, 5);
    set_phase(state, "");
    let probe = get_s(state, "voice")
        .chars()
        .take(11)
        .collect::<String>();
    set_s(state, "probe", &probe);
    vec![
        eff_status("running", "mencari halaman TTS AI Studio"),
        eff_eval("diagnose", executor_js::tts_diagnose_js()),
    ]
}

/// Logika `wait_file` (timer): cari file VO segar di `files_now`
/// event, lalu gate / cabang nofresh.
fn tts_wait_file_tick(state: &mut Value, event: &Value) -> Vec<Value> {
    let files = ev_files(event);
    let file_names: Vec<String> = files
        .iter()
        .filter(|(_, f, _)| *f)
        .map(|(n, _, _)| n.clone())
        .collect();
    let before = get_arr(state, "files_before");
    let before_json = serde_json::to_string(&before).unwrap_or_else(|_| "[]".to_string());
    let now_json = serde_json::to_string(&file_names).unwrap_or_else(|_| "[]".to_string());
    let fresh_name = orchestrator::tts_fresh_file(&before_json, &now_json);
    if !fresh_name.is_empty() {
        let len = files
            .iter()
            .find(|(n, _, _)| *n == fresh_name)
            .map(|(_, _, l)| *l)
            .unwrap_or(0);
        let from_recorder = fresh_name.to_lowercase().ends_with(".webm");
        let packed = orchestrator::tts_wait_file_gate(
            &fresh_name,
            len,
            from_recorder,
            &get_s(event, "gate_verdict"),
            &get_s(event, "gate_detail"),
            get_i(state, "style_attempt", 0),
        );
        return tts_route(state, &packed);
    }
    let packed = orchestrator::tts_wait_file_nofresh(
        get_i(state, "tries", 0),
        get_b(event, "fallback_active", false),
        get_b(state, "direct_record_started", false),
        get_b(state, "download_retried", false),
        &get_s(state, "download_info"),
        &get_s(state, "download_candidates"),
        &get_s(event, "blob_error"),
    );
    tts_route(state, &packed)
}

/// Timer: masuk langkah yang sedang berjalan (fase-aware); adapter
/// lanjut probe / langkah berikut; `wait_file` jalankan logika file.
fn tts_timer(state: &mut Value, event: &Value) -> Vec<Value> {
    let step = get_s(state, "step");
    if step == "start" {
        return tts_start(state);
    }
    if step == "wait_file" {
        return tts_wait_file_tick(state, event);
    }
    if step == "adapter" {
        let astep = get_s(state, "adapter_step");
        let phase = get_s(state, "phase");
        if phase == "enter_adapter" {
            // Jeda transisi selesai — tap + jeda langkah adapter.
            return tts_enter_adapter(state, &astep);
        }
        let packed =
            match crate::adapter::adapter_step_packed("aistudio", "auto_open", &astep) {
                Some(p) => p,
                None => {
                    return vec![eff_dump(
                        "inventory",
                        &format!(
                            "adapter aistudio/auto_open langkah '{}' tidak dikenal",
                            astep
                        ),
                    )];
                }
            };
        let p: Vec<&str> = packed.split('|').collect();
        let kind = p.first().copied().unwrap_or("");
        let probe_id = p.get(4).copied().unwrap_or("");
        let next_step = p.get(6).copied().unwrap_or("");
        if kind == "probe" {
            let js = match probe_id {
                "panel" => executor_js::tts_auto_open_panel_js(),
                "picker" => executor_js::tts_auto_open_picker_js(),
                _ => String::new(),
            };
            return vec![eff_eval("adapter_probe", js)];
        }
        // kind "next": lanjut langkah berikut / keluar adapter.
        if next_step == "create_dialog" {
            set_step(state, "create_dialog");
            set_phase(state, "enter");
            return tts_enter(state);
        }
        if next_step.is_empty() {
            return vec![eff_dump(
                "inventory",
                &format!(
                    "adapter aistudio/auto_open langkah '{}' tanpa langkah berikut",
                    astep
                ),
            )];
        }
        set_step(state, "adapter");
        return tts_enter_adapter(state, next_step);
    }
    tts_enter(state)
}

/// Cabang hasil eval menurut (langkah, fase).
fn tts_handle_eval(state: &mut Value, r: &str, event: &Value) -> Vec<Value> {
    let step = get_s(state, "step");
    let phase = get_s(state, "phase");
    match step.as_str() {
        "diagnose" => {
            let tries = get_i(state, "tries", 0);
            let d = executor::tts_diagnose_decision(r, tries);
            if !d.model_text.is_empty() {
                set_s(state, "active_model", &d.model_text);
            }
            let packed = orchestrator::tts_diagnose(
                &d.decision,
                &d.ta_labels,
                &d.model_text,
                &d.url_path,
                tries,
                get_i(state, "cycles", 0),
            );
            // "model_flow" di slot aistudio = adapter; slot lain =
            // alur model lama (klik JS Run settings).
            let (next, _arg, _tries, _delay, kind, _flags, text) = parse_packed(&packed);
            if next == "model_flow" && get_s(state, "suffix") == "aistudio" {
                set_i(state, "adapter_attempts", 0);
                set_step(state, "adapter");
                let mut effs = Vec::new();
                if kind == "running" {
                    effs.push(eff_status("running", &text));
                }
                effs.extend(tts_enter_adapter(state, "panel"));
                return effs;
            }
            tts_route(state, &packed)
        }
        "model_flow" => {
            let packed = orchestrator::tts_model_flow(r);
            tts_route(state, &packed)
        }
        "pick_model_card" => {
            let packed = orchestrator::tts_pick_model_card(r);
            tts_route(state, &packed)
        }
        "pick_model_entry" => {
            let packed =
                orchestrator::tts_pick_model_entry(r, &get_s(state, "model"));
            tts_route(state, &packed)
        }
        "adapter" => {
            let astep = get_s(state, "adapter_step");
            let delta = match crate::adapter::adapter_step_packed(
                "aistudio", "auto_open", &astep,
            ) {
                Some(p) => p
                    .split('|')
                    .nth(7)
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(0),
                None => 0,
            };
            let attempts = get_i(state, "adapter_attempts", 0) + delta;
            let packed = crate::adapter::adapter_decide(
                "aistudio", "auto_open", &astep, r, attempts,
            );
            tts_route(state, &packed)
        }
        "create_dialog" => {
            // Driver sudah kali scale + hitung valid:
            // "cx|cy|label|valid".
            let parts: Vec<&str> = r.split('|').collect();
            let cx = parts.first().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            let cy = parts.get(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            let label = parts.get(2).copied().unwrap_or("");
            let valid = parts.get(3).copied().unwrap_or("0") == "1";
            set_f(state, "tap_x", cx);
            set_f(state, "tap_y", cy);
            let packed = orchestrator::tts_create_dialog(
                valid,
                label,
                cx as i64,
                cy as i64,
                get_i(state, "create_attempts", 0),
            );
            tts_route(state, &packed)
        }
        "style" => {
            let packed =
                orchestrator::tts_style_label(r, &get_s(state, "probe"));
            tts_route(state, &packed)
        }
        "wait_style_button" => {
            let packed = orchestrator::tts_style_button(r, get_i(state, "tries", 0));
            tts_route(state, &packed)
        }
        "wait_style_field" => {
            let packed = orchestrator::tts_style_field_found(
                r,
                get_i(state, "tries", 0),
                get_i(state, "attempt", 1),
            );
            tts_route(state, &packed)
        }
        "fill" => match phase.as_str() {
            "a1" => {
                let len = r.parse::<i64>().unwrap_or(0);
                let packed = orchestrator::tts_style_fill_len(len, get_i(state, "attempt", 1));
                tts_route(state, &packed)
            }
            "a2click" | "a3click" => {
                // Hasil klik kolom ("focus"/"nofocus"/"0") -> jeda
                // 400 ms lalu ketik.
                set_s(state, "focus", r);
                set_phase(state, if phase == "a2click" { "a2wait" } else { "a3wait" });
                vec![eff_wait(400)]
            }
            _ => vec![eff_fail("program tts: fase fill tidak dikenal")],
        },
        "verify_style" => match phase.as_str() {
            "v1" => {
                let packed = orchestrator::tts_style_verify1(r, &get_s(state, "probe"));
                let (next, _, _, _, _, _, _) = parse_packed(&packed);
                if next == "continue" {
                    // Verifikasi 1 lolos — tutup menu (klik tombol
                    // Style), lalu verifikasi 2 dari label tombol.
                    set_phase(state, "close");
                    vec![eff_eval(
                        "style_close",
                        executor_js::tts_click_style_js(&get_s(state, "probe")),
                    )]
                } else {
                    tts_route(state, &packed)
                }
            }
            "close" => {
                // Hasil klik tutup diabaikan — tunggu 1 dtk lalu
                // baca label tombol yang tertutup.
                set_phase(state, "v2");
                vec![eff_wait(1000)]
            }
            "v2" => {
                let packed = orchestrator::tts_style_verify2(
                    r,
                    &get_s(state, "probe"),
                    get_i(state, "attempt", 1),
                );
                tts_route(state, &packed)
            }
            _ => vec![eff_fail("program tts: fase verify_style tidak dikenal")],
        },
        "menu_open" => match phase.as_str() {
            "check" => {
                let packed = orchestrator::tts_style_menu_open(r, get_i(state, "attempt", 1));
                let (next, _, _, _, _, _, _) = parse_packed(&packed);
                if next == "continue" {
                    // Kolom ada — langsung isi (tries 10).
                    set_step(state, "wait_style_field");
                    set_tries(state, 10);
                    set_phase(state, "");
                    tts_enter(state)
                } else {
                    // menu_reopen: klik tombol Style, tunggu 1 dtk,
                    // cek lagi.
                    set_phase(state, "reopen");
                    vec![eff_eval(
                        "style_menu_reopen",
                        executor_js::tts_click_style_js(&get_s(state, "probe")),
                    )]
                }
            }
            "reopen" => {
                set_phase(state, "recheck");
                vec![eff_wait(1000)]
            }
            "recheck" => {
                let packed =
                    orchestrator::tts_style_menu_recheck(r, get_i(state, "attempt", 1));
                let (next, _, _, _, _, _, _) = parse_packed(&packed);
                if next == "continue" {
                    set_step(state, "wait_style_field");
                    set_tries(state, 10);
                    set_phase(state, "");
                    tts_enter(state)
                } else {
                    tts_route(state, &packed)
                }
            }
            _ => vec![eff_fail("program tts: fase menu_open tidak dikenal")],
        },
        "speaker" => {
            let packed = orchestrator::tts_speaker(r);
            tts_route(state, &packed)
        }
        "pick_speaker" => {
            let packed =
                orchestrator::tts_pick_speaker(r, &get_s(state, "speaker"));
            tts_route(state, &packed)
        }
        "script" => {
            let len = r.parse::<i64>().unwrap_or(0);
            let packed = orchestrator::tts_script(len);
            tts_route(state, &packed)
        }
        "run" => {
            if r == "1" {
                // Catat isi folder aistudio SEBELUM generate
                // (dari files_now event — sama waktunya dengan
                // snapshot Kotlin lama di callback eval).
                let names: Vec<String> = ev_files(event)
                    .into_iter()
                    .map(|(n, _, _)| n)
                    .collect();
                set_arr(state, "files_before", &names);
                let packed = orchestrator::tts_run(r);
                let mut effs = vec![eff_set_arr("files_before", &names)];
                effs.extend(tts_route(state, &packed));
                return effs;
            }
            let packed = orchestrator::tts_run(r);
            tts_route(state, &packed)
        }
        "wait_done" => {
            let decision =
                executor::wait_tts_done_decision(r, get_i(state, "tries", 0));
            let packed = orchestrator::tts_wait_done(decision, get_i(state, "tries", 0));
            tts_route(state, &packed)
        }
        "download_rect" => {
            // Driver sudah kali scale: "cx|cy|count|dump|valid".
            let parts: Vec<&str> = r.split('|').collect();
            let cx = parts.first().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            let cy = parts.get(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            let count = parts.get(2).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            let dump = parts.get(3).copied().unwrap_or("");
            let valid = parts.get(4).copied().unwrap_or("0") == "1";
            set_s(state, "download_candidates", dump);
            let mut effs = vec![eff_set_s("download_candidates", dump)];
            if valid {
                let info = format!(
                    "tombol unduh ditap beneran (1 dari {}, titik={}x{})",
                    count,
                    cx as i64,
                    cy as i64
                );
                set_s(state, "download_info", &info);
                effs.push(eff_set_s("download_info", &info));
            }
            set_f(state, "tap_x", cx);
            set_f(state, "tap_y", cy);
            let packed = orchestrator::tts_download(valid, count, cx as i64, cy as i64);
            effs.extend(tts_route(state, &packed));
            effs
        }
        _ => vec![eff_fail(&format!(
            "program tts: eval di langkah tidak dikenal: {}",
            step
        ))],
    }
}

/// Selesai ketik (`type_ime` / `type_keys` / `type_live_ime`).
fn tts_handle_typed(state: &mut Value, ok: bool) -> Vec<Value> {
    let step = get_s(state, "step");
    let phase = get_s(state, "phase");
    if step != "fill" {
        return vec![eff_fail("program tts: typed di luar langkah fill")];
    }
    match phase.as_str() {
        "a2typed" => {
            // Percobaan 2: status + jeda 800 ms lalu verifikasi.
            set_step(state, "verify_style");
            set_phase(state, "v1");
            vec![
                eff_status(
                    "running",
                    &format!(
                        "mengetik format suara lewat keyboard (percobaan 2, fokus={}, commitText={})",
                        get_s(state, "focus"),
                        ok
                    ),
                ),
                eff_wait(800),
            ]
        }
        "a3typed" | "a4typed" => {
            set_step(state, "verify_style");
            set_phase(state, "v1");
            tts_enter(state)
        }
        _ => vec![eff_fail("program tts: fase typed tidak dikenal")],
    }
}

/// Sheet Speaker ditutup (atau tidak ketemu tombol tutupnya).
fn tts_handle_sheet(state: &mut Value, closed: bool) -> Vec<Value> {
    let step = get_s(state, "step");
    let phase = get_s(state, "phase");
    if step == "download" {
        // Unduh: hasil tutup diabaikan — baca rect tombol unduh.
        set_step(state, "download_rect");
        set_phase(state, "");
        return tts_enter(state);
    }
    if step == "pick_speaker" && phase == "sheet" {
        let picked = get_s(state, "picked");
        set_step(state, "script");
        set_phase(state, "");
        return vec![
            eff_status(
                "running",
                &format!(
                    "voice dipilih: {} - sheet Speaker {} - mengisi naskah",
                    picked,
                    if closed {
                        "ditutup"
                    } else {
                        "tidak ketemu tombol tutupnya, lanjut"
                    }
                ),
            ),
            eff_wait(800),
        ];
    }
    vec![eff_fail("program tts: sheet di luar langkah download/pick_speaker")]
}

// ---------- util is_blank_java (cermin jsonx) ----------

trait BlankJava {
    fn is_blank_java(&self) -> bool;
}

impl BlankJava for str {
    fn is_blank_java(&self) -> bool {
        crate::jsonx::is_blank_java(self)
    }
}

// ---------- tes unit ----------

// ---------- program studio ----------
//
// Cermin setia rantai Studio Kotlin (runStudio* + applyStudioTransition):
// dashboard (ringkasan channel), videos (daftar Content), upload
// (diagnose -> Create -> Upload videos -> chooser -> judul -> deskripsi
// -> audience -> processing -> Next x3 -> Visibility -> Schedule/Publish
// -> verifikasi Content). Keputusan di orchestrator/executor (sudah ada);
// Kotlin hanya menjalankan efek + memberi fakta live (url, scale,
// chooser_served) lewat event.
//
// Efek baru (di samping yang dipakai prompt/TTS):
// - {"k":"verify_loop","js":...,"tries":n,"interval":ms} — poll
//   studioVerifyLoop; hasil balik {"ev":"verify","ok":bool}.
// - {"k":"click_verify","js_click":...,"js_rect":...,"verify_js":...,
//   "allow_tap":bool,"interval":ms} — studioClickThenVerify; hasil
//   balik {"ev":"click_verify","ok":bool,"reason":"..."}.
// - {"k":"load_url","url":...} — muat URL (sinkron, selalu diikuti wait).
// - done membawa "data" (JSON mentah untuk status) + "clear"
//   ("studio" / "studio_upload" / "").
// Rantai bukti gagal (probe -> evidence diag -> dump -> fail) dijalankan
// program lewat eval biasa dengan phase "ev_*", bukan efek khusus —
// supaya driver tetap bodoh dan komposisi teks gagal tinggal di Rust.

fn eff_done_data(s: &str, t: &str, data: &str, clear: &str) -> Value {
    json!({"k": "done", "s": s, "t": t, "data": data, "clear": clear})
}

fn eff_verify_loop(js: String, tries: i64, interval: i64) -> Value {
    json!({"k": "verify_loop", "js": js, "tries": tries, "interval": interval})
}

fn eff_click_verify(
    js_click: String,
    js_rect: String,
    verify_js: String,
    allow_tap: bool,
    interval: i64,
) -> Value {
    json!({"k": "click_verify", "js_click": js_click, "js_rect": js_rect,
           "verify_js": verify_js, "allow_tap": allow_tap, "interval": interval})
}

fn eff_load_url(url: &str) -> Value {
    json!({"k": "load_url", "url": url})
}

/// Daftar label tombol sebagai JSON (`["create","buat"]`, cermin
/// `org.json.JSONArray(listOf(...)).toString()` Kotlin).
fn studio_labels(labels: &[&str]) -> String {
    serde_json::to_string(&labels).unwrap_or_else(|_| "[]".to_string())
}

/// Ambil n karakter pertama (cermin `String.take(n)` Kotlin).
fn take_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub fn studio_next(state_json: &str, event_json: &str) -> String {
    let mut state: Value = serde_json::from_str(state_json).unwrap_or(Value::Null);
    let event: Value = serde_json::from_str(event_json).unwrap_or(Value::Null);
    if !state.is_object() || !event.is_object() {
        return out(
            json!({"step": "start"}),
            vec![eff_fail("program studio gagal (state tidak bisa dibaca)")],
        );
    }
    let ev = get_s(&event, "ev");
    let effects = match ev.as_str() {
        "start" => studio_start(&mut state, &event),
        "timer" => studio_timer(&mut state, &event),
        "eval" => studio_handle_eval(&mut state, &get_s(&event, "r"), &event),
        "verify" => studio_handle_verify(&mut state, get_b(&event, "ok", false), &event),
        "click_verify" => studio_handle_click_verify(
            &mut state,
            get_b(&event, "ok", false),
            &get_s(&event, "reason"),
            &event,
        ),
        _ => vec![eff_fail("program studio: event tidak dikenal")],
    };
    out(state, effects)
}

/// Dispatch awal (cermin `maybeRunApiStudio` + `bridge::studio_maybe_run`):
/// host bukan Studio -> gagal; aksi -> interstitial dulu.
fn studio_start(state: &mut Value, event: &Value) -> Vec<Value> {
    let host = get_s(state, "host");
    let action = get_s(state, "action");
    let url = get_s(state, "url");
    let next = bridge::studio_maybe_run(
        if host.is_empty() { None } else { Some(host.as_str()) },
        if action.is_empty() { None } else { Some(action.as_str()) },
        false,
    );
    match next {
        "fail_not_studio" => vec![eff_fail(&format!(
            "bukan halaman YouTube Studio: {} (mungkin belum login di Space ini)",
            url
        ))],
        "dashboard" | "videos" | "upload" => {
            set_step(state, "interstitial");
            set_phase(state, "");
            vec![
                eff_status("running", "memeriksa interstitial Studio"),
                eff_eval("interstitial", executor_js::studio_interstitial_js()),
            ]
        }
        _ => vec![eff_fail(
            "studio tidak bisa dimulai (host/aksi tidak valid)",
        )],
    }
}

/// Lanjut sesudah interstitial bersih (cermin cabang `onOk` di
/// `maybeRunApiStudio`): dashboard -> baca dasbor; videos -> Content;
/// upload -> diagnose Create.
fn studio_dispatch(state: &mut Value, event: &Value) -> Vec<Value> {
    match get_s(state, "action").as_str() {
        "dashboard" => {
            set_step(state, "dashboard");
            set_phase(state, "");
            set_tries(state, 2);
            vec![
                eff_status("running", "membaca dasbor channel"),
                eff_eval("dashboard_ready", executor_js::studio_dashboard_ready_js()),
            ]
        }
        "videos" => {
            set_step(state, "go_content");
            set_phase(state, "");
            set_s(state, "go_then", "videos");
            studio_enter_go_content(state, event)
        }
        _ => {
            set_step(state, "upload_diagnose");
            set_phase(state, "");
            set_tries(state, 5);
            vec![
                eff_status("running", "mencari tombol Create di Studio"),
                eff_eval(
                    "upload_diagnose",
                    executor_js::studio_upload_diagnose_js(),
                ),
            ]
        }
    }
}

/// Terapkan flag transisi yang menyentuh state program. Flag
/// "clear_studio" / "clear_studio_upload" BUKAN milik program —
/// driver yang membersihkan field Kotlin saat efek done.
fn studio_apply_flags(state: &mut Value, flags: &str) {
    for f in flags.split(',') {
        match f {
            "empty_retried" => set_b(state, "empty_retried", true),
            "select_clicked" => set_b(state, "select_clicked", true),
            _ => {}
        }
    }
}

/// Rute transisi packed orkestrator (cermin `applyStudioTransition`,
/// tanpa "continue"/"time12" yang ditangani inline di handler eval,
/// tanpa "load_content_url"/"go_content"/"check" yang ditangani
/// `studio_verify_upload_entry`). `ev_kind` = jenis rantai bukti bila
/// kind == "fail_evidence" ("select" / "no_chooser", "" = bukan bukti).
fn studio_route(
    state: &mut Value,
    packed: &str,
    event: &Value,
    ev_kind: &str,
) -> Vec<Value> {
    let (next, arg, tries, delay, kind, flags, text) = parse_packed(packed);
    studio_apply_flags(state, &flags);
    let mut head: Vec<Value> = Vec::new();
    if kind == "running" && !text.is_empty() {
        head.push(eff_status("running", &text));
    }
    if kind == "done" {
        let data = get_s(state, "data_json");
        let clear = if flags.split(',').any(|f| f == "clear_studio_upload") {
            "studio_upload"
        } else if flags.split(',').any(|f| f == "clear_studio") {
            "studio"
        } else {
            ""
        };
        head.push(eff_done_data("done", &text, &data, clear));
        return head;
    }
    if kind == "fail" {
        head.push(eff_fail(&text));
        return head;
    }
    if kind == "fail_evidence" {
        head.extend(studio_evidence(state, ev_kind, ""));
        return head;
    }
    match next.as_str() {
        "none" | "" | "done" => head,
        "dashboard_empty" => {
            let data = json!({"channel": "", "subscribers": "", "views28d": "",
                              "watchHours28d": "", "topVideos": []})
            .to_string();
            head.push(eff_done_data(
                "done",
                &format!(
                    "dasbor dibaca KOSONG — {}; halaman mungkin belum lengkap (channel: ?, subscriber: ?, 0 video teratas)",
                    arg
                ),
                &data,
                "studio",
            ));
            head
        }
        "diag_dump_fail" => {
            set_s(state, "ev_chooser", &arg);
            head.extend(studio_evidence(state, "dialog", ""));
            head
        }
        "dump_fail_create" => {
            set_phase(state, "ev_diag");
            set_s(state, "ev_kind", "dump_create");
            head.push(eff_eval("evidence_dump", executor_js::studio_dump_js()));
            head
        }
        "dashboard" | "videos" | "upload_diagnose" | "wait_dialog" | "processing"
        | "next_enabled" | "verify_upload_check" => {
            set_step(state, &next);
            set_phase(state, "");
            set_tries(state, tries);
            if delay > 0 {
                head.push(eff_wait(delay));
            } else {
                head.extend(studio_enter(state, event));
            }
            head
        }
        "fill_title" | "fill_description" | "pick_audience" | "visibility"
        | "fill_schedule" | "click_publish" => {
            set_step(state, &next);
            set_phase(state, "");
            head.extend(studio_enter(state, event));
            head
        }
        "next_step" => {
            set_step(state, "next_enabled");
            set_phase(state, "");
            set_s(state, "next_step", &arg);
            set_tries(state, if arg == "checks" { 90 } else { 15 });
            head.extend(studio_enter(state, event));
            head
        }
        "click_then_verify_next" => {
            set_step(state, "click_next");
            set_phase(state, "");
            set_s(state, "next_step", &arg);
            let labels = studio_labels(&["next", "berikutnya"]);
            head.push(eff_click_verify(
                executor_js::studio_button_js("click", &labels, true),
                executor_js::studio_button_js("rect", &labels, true),
                executor_js::studio_next_verify_js(&arg),
                false,
                1000,
            ));
            head
        }
        "click_select_files" => {
            set_step(state, "click_select_files");
            set_phase(state, "");
            set_tries(state, tries);
            head.push(eff_eval(
                "click_select_files",
                executor_js::studio_select_files_js(&studio_labels(&[
                    "select files",
                    "pilih file",
                ])),
            ));
            head
        }
        "tap_select_files" => {
            set_step(state, "wait_dialog");
            set_phase(state, "");
            head.push(eff_tap(get_f(state, "tap_x", 0.0), get_f(state, "tap_y", 0.0)));
            head.push(eff_wait(delay.max(100)));
            head
        }
        "open_create_menu" => {
            // Channel id ditangkap dari URL saat menu dibuka (cermin
            // `runStudioUploadDiagnose`: ekstraksi sebelum transisi).
            let url = get_s(event, "url");
            if let Some(id) = executor::extract_studio_channel_id(&url) {
                set_s(state, "channel_id", &id);
            }
            set_step(state, "create_menu");
            set_phase(state, "");
            let labels = studio_labels(&["create", "buat"]);
            head.push(eff_click_verify(
                executor_js::studio_button_js("click", &labels, false),
                executor_js::studio_button_js("rect", &labels, false),
                executor_js::studio_create_menu_open_js(),
                true,
                2000,
            ));
            head
        }
        "by_label" => {
            set_step(state, "go_content_label");
            set_phase(state, "");
            let labels = studio_labels(&["content", "konten"]);
            head.push(eff_click_verify(
                executor_js::studio_button_js("click", &labels, false),
                executor_js::studio_button_js("rect", &labels, false),
                executor_js::studio_go_content_verify_js(),
                false,
                1000,
            ));
            head
        }
        "verify_loop" => {
            head.push(eff_verify_loop(
                executor_js::studio_go_content_verify_js(),
                5,
                1000,
            ));
            head
        }
        _ => {
            head.push(eff_fail(&format!(
                "program studio: transisi tidak dikenal '{}'",
                next
            )));
            head
        }
    }
}

/// Masuk langkah berdasarkan state (dipanggil timer / rute tanpa jeda).
/// `event` dipakai langkah yang butuh URL live (go_content,
/// verify_upload_check).
fn studio_enter(state: &mut Value, event: &Value) -> Vec<Value> {
    match get_s(state, "step").as_str() {
        "dashboard" => vec![eff_eval(
            "dashboard_ready",
            executor_js::studio_dashboard_ready_js(),
        )],
        "videos" => vec![eff_eval("videos", executor_js::studio_videos_js())],
        "upload_diagnose" => vec![eff_eval(
            "upload_diagnose",
            executor_js::studio_upload_diagnose_js(),
        )],
        "wait_dialog" => vec![eff_eval(
            "wait_dialog",
            executor_js::studio_wait_dialog_js(&get_s(state, "file_name")),
        )],
        "fill_title" => vec![eff_eval(
            "fill_title",
            executor_js::studio_fill_js("title", &get_s(state, "title")),
        )],
        "fill_description" => vec![eff_eval(
            "fill_description",
            executor_js::studio_fill_js("description", &get_s(state, "description")),
        )],
        "pick_audience" => vec![eff_eval(
            "pick_audience",
            executor_js::studio_radio_js(
                &studio_labels(&[
                    "no, it's not made for kids",
                    "tidak, video ini tidak dibuat untuk anak-anak",
                ]),
                true,
            ),
        )],
        "processing" => vec![eff_eval(
            "processing",
            executor_js::studio_processing_js(),
        )],
        "next_enabled" => vec![eff_eval(
            "next_enabled",
            executor_js::studio_next_enabled_js(),
        )],
        "visibility" => {
            let scheduled = get_s(state, "schedule") != "now";
            let labels = if scheduled {
                studio_labels(&["schedule", "jadwalkan"])
            } else {
                studio_labels(&["public", "publik"])
            };
            vec![
                eff_status(
                    "running",
                    if scheduled {
                        "memilih jadwal tayang"
                    } else {
                        "memilih visibilitas Public"
                    },
                ),
                eff_eval("visibility", executor_js::studio_radio_js(&labels, true)),
            ]
        }
        "fill_schedule" => studio_enter_schedule(state),
        "click_publish" => {
            let scheduled = get_s(state, "schedule") != "now";
            let labels = if scheduled {
                studio_labels(&["schedule", "jadwalkan"])
            } else {
                studio_labels(&["publish", "publikasikan"])
            };
            vec![
                eff_status(
                    "running",
                    if scheduled {
                        "menjadwalkan video"
                    } else {
                        "menerbitkan video"
                    },
                ),
                eff_click_verify(
                    executor_js::studio_button_js("click", &labels, true),
                    executor_js::studio_button_js("rect", &labels, true),
                    executor_js::studio_click_publish_verify_js(),
                    true,
                    1000,
                ),
            ]
        }
        "go_content" => studio_enter_go_content(state, event),
        "verify_upload_check" => studio_enter_verify_check(state, event),
        _ => vec![eff_fail(&format!(
            "program studio: masuk langkah tidak dikenal '{}'",
            get_s(state, "step")
        ))],
    }
}

/// Masuk Content: sudah di /videos -> lanjut sesuai `go_then`;
/// belum -> klik href anchor.
fn studio_enter_go_content(state: &mut Value, event: &Value) -> Vec<Value> {
    if get_s(event, "url").contains("/videos") {
        return studio_after_go_content(state, event);
    }
    vec![eff_eval(
        "go_content_href",
        executor_js::studio_go_content_href_js(),
    )]
}

/// Sesudah sampai di Content (cermin `onOk` `runStudioGoContent`).
fn studio_after_go_content(state: &mut Value, event: &Value) -> Vec<Value> {
    if get_s(state, "go_then") == "verify_check" {
        set_step(state, "verify_upload_check");
        set_phase(state, "");
        studio_enter_verify_check(state, event)
    } else {
        set_step(state, "videos");
        set_phase(state, "");
        set_tries(state, 5);
        vec![eff_eval("videos", executor_js::studio_videos_js())]
    }
}

/// Masuk verifikasi upload: cek halaman dulu (cermin
/// `runStudioVerifyUploadCheck` + `studio_verify_check_page`).
fn studio_enter_verify_check(state: &mut Value, event: &Value) -> Vec<Value> {
    let tries = get_i(state, "tries", 0);
    let packed = orchestrator::studio_verify_check_page(
        get_s(event, "url").contains("/videos"),
        tries,
    );
    let (next, _, _, _, _, _, _) = parse_packed(&packed);
    if next == "continue" {
        vec![eff_eval(
            "verify_check",
            executor_js::studio_verify_upload_check_js(),
        )]
    } else {
        studio_route(state, &packed, event, "")
    }
}

/// Masuk isi jadwal: urai "YYYY-MM-DD HH:MM" dulu; gagal -> fail
/// (cermin `runStudioFillSchedule`: err -> `failStudio`).
fn studio_enter_schedule(state: &mut Value) -> Vec<Value> {
    let schedule = get_s(state, "schedule");
    match executor::parse_schedule(&schedule) {
        Err(msg) => vec![eff_fail(&msg)],
        Ok((date_part, time_part)) => {
            let date_text =
                executor::schedule_date_text(&date_part, &get_s(state, "ui_lang"));
            let dp: Vec<&str> = date_part.split('-').collect();
            set_s(state, "date_part", &date_part);
            set_s(state, "time_part", &time_part);
            set_s(state, "date_text", &date_text);
            set_i(
                state,
                "day",
                dp.get(2).and_then(|x| x.parse().ok()).unwrap_or(0),
            );
            set_i(
                state,
                "month",
                dp.get(1).and_then(|x| x.parse().ok()).unwrap_or(0),
            );
            set_phase(state, "schedule_date");
            vec![
                eff_status("running", &format!("mengisi tanggal + jam tayang ({})", schedule)),
                eff_eval(
                    "schedule_date",
                    executor_js::studio_fill_js("date", &date_text),
                ),
            ]
        }
    }
}

/// Timer: langkah yang menunggu (`wait`) masuk lagi lewat
/// `studio_enter`; langkah lain tidak pernah menunggu.
fn studio_timer(state: &mut Value, event: &Value) -> Vec<Value> {
    match get_s(state, "step").as_str() {
        "dashboard" | "videos" | "upload_diagnose" | "wait_dialog" | "processing"
        | "next_enabled" | "verify_upload_check" => studio_enter(state, event),
        _ => vec![eff_fail(&format!(
            "program studio: timer di langkah '{}' (tidak menunggu)",
            get_s(state, "step")
        ))],
    }
}

/// Mulai rantai bukti gagal (cermin `failStudioWithEvidence` +
/// `failStudioCreateMenu` + `diag_dump_fail`): probe dulu bila
/// kind == "create", diag dulu bila kind == "dialog", evidence diag
/// dulu untuk yang lain; lalu dump; lalu fail. `reason` dipakai kind
/// "create" (jejak `studioClickThenVerify`).
fn studio_evidence(state: &mut Value, kind: &str, reason: &str) -> Vec<Value> {
    set_s(state, "ev_kind", kind);
    set_s(state, "ev_reason", reason);
    match kind {
        "create" => {
            set_phase(state, "ev_probe");
            vec![eff_eval(
                "create_probe",
                executor_js::studio_create_probe_js(&studio_labels(&["create", "buat"])),
            )]
        }
        "dialog" => {
            set_phase(state, "ev_diag");
            vec![eff_eval(
                "evidence_diag",
                executor_js::studio_wait_dialog_diag_js(),
            )]
        }
        _ => {
            set_phase(state, "ev_diag");
            vec![eff_eval(
                "evidence_diag",
                executor_js::studio_evidence_diag_js(),
            )]
        }
    }
}

/// Lanjut rantai bukti sesudah satu eval (phase "ev_probe" /
/// "ev_diag" / "ev_dump"); kembalikan fail akhir atau eval berikut.
fn studio_evidence_next(state: &mut Value, r: &str) -> Vec<Value> {
    let phase = get_s(state, "phase");
    let kind = get_s(state, "ev_kind");
    if phase == "ev_probe" {
        let p: Vec<&str> = r.split('|').collect();
        let at = |i: usize| p.get(i).copied().unwrap_or("?");
        set_s(
            state,
            "ev_probe",
            &format!(
                "Create: ditemukan={} terlihat={} tag={} rect={} dalamViewport={} menu={}",
                at(0),
                at(1),
                at(2),
                at(3),
                at(4),
                at(5)
            ),
        );
        set_phase(state, "ev_diag");
        return vec![eff_eval(
            "evidence_diag",
            executor_js::studio_evidence_diag_js(),
        )];
    }
    if phase == "ev_diag" {
        // dump_create tidak pakai evidence diag: hasil eval ini
        // SUDAH dump-nya (cermin `dump_fail_create`).
        if kind == "dump_create" {
            return vec![eff_fail(&format!(
                "tombol Create tidak ketemu di Studio ({})",
                take_chars(r, 300)
            ))];
        }
        let take = if kind == "dialog" { 400 } else { 300 };
        set_s(state, "ev_diag", &take_chars(r, take));
        set_phase(state, "ev_dump");
        return vec![eff_eval(
            "evidence_dump",
            executor_js::studio_dump_js(),
        )];
    }
    // phase == "ev_dump": susun teks gagal akhir.
    let diag = get_s(state, "ev_diag");
    let dump = take_chars(r, 300);
    let text = match kind.as_str() {
        "inter_notfound" => format!(
            "interstitial Studio tidak bisa disingkirkan — elemen 'CONTINUE TO STUDIO' tidak ketemu (teks halaman: {}; {})",
            diag, dump
        ),
        "inter_still" => format!(
            "interstitial Studio masih ada sesudah klik 'CONTINUE TO STUDIO' (teks halaman: {}; {})",
            diag, dump
        ),
        "select" => format!(
            "tombol 'Select files' tidak ketemu di dialog upload (teks halaman: {}; {})",
            diag, dump
        ),
        "no_chooser" => format!(
            "file tidak tersaji ke chooser sesudah klik 'Select files' (teks halaman: {}; {})",
            diag, dump
        ),
        "create" => format!(
            "menu Create tidak kebuka sesudah klik tombol Create ({}) ({}) (teks halaman: {}; {})",
            get_s(state, "ev_reason"),
            get_s(state, "ev_probe"),
            diag,
            dump
        ),
        _ => format!(
            "dialog upload tidak kebuka sesudah file dipilih (chooser tersaji: {}; {}; {})",
            if get_s(state, "ev_chooser") == "1" {
                "ya"
            } else {
                "tidak"
            },
            diag,
            dump
        ),
    };
    vec![eff_fail(&text)]
}

/// Rute verifikasi akhir upload (cermin `runStudioVerifyUpload` +
/// `studio_verify_upload_route`): lewat URL langsung, klik nav, atau
/// cek langsung.
fn studio_verify_upload_entry(state: &mut Value, event: &Value) -> Vec<Value> {
    let channel_id = get_s(state, "channel_id");
    let url = get_s(event, "url");
    let content_url = if channel_id.is_empty() {
        String::new()
    } else {
        format!(
            "https://studio.youtube.com/channel/{}/videos",
            channel_id
        )
    };
    let packed = orchestrator::studio_verify_upload_route(
        !channel_id.is_empty(),
        !content_url.is_empty() && url == content_url,
        url.contains("/videos"),
    );
    let (next, _, _, delay, _, _, _) = parse_packed(&packed);
    match next.as_str() {
        "load_content_url" => {
            set_step(state, "verify_upload_check");
            set_phase(state, "");
            vec![eff_load_url(&content_url), eff_wait(delay.max(100))]
        }
        "go_content" => {
            set_step(state, "go_content");
            set_phase(state, "");
            set_s(state, "go_then", "verify_check");
            studio_enter_go_content(state, event)
        }
        _ => {
            set_step(state, "verify_upload_check");
            set_phase(state, "");
            studio_enter_verify_check(state, event)
        }
    }
}

fn studio_handle_eval(state: &mut Value, r: &str, event: &Value) -> Vec<Value> {
    // Rantai bukti mendahului langkah (phase ev_*).
    let phase = get_s(state, "phase");
    if phase == "ev_probe" || phase == "ev_diag" || phase == "ev_dump" {
        return studio_evidence_next(state, r);
    }
    match get_s(state, "step").as_str() {
        "interstitial" => match r {
            "clean" => studio_dispatch(state, event),
            "notfound" => studio_evidence(state, "inter_notfound", ""),
            _ => {
                set_phase(state, "inter_verify");
                vec![eff_verify_loop(
                    executor_js::studio_dashboard_appeared_js(),
                    10,
                    1000,
                )]
            }
        },
        "dashboard" => {
            // Langkah ini eval DUA probe: ready ("dashboard_ready")
            // lalu isi ("dashboard") — dibedakan phase.
            if phase == "dashboard_read" {
                match executor::parse_studio_dashboard(r) {
                    None => vec![eff_fail(
                        "dasbor tidak bisa diurai (hasil JS tidak lengkap)",
                    )],
                    Some(d) => {
                        let all_empty = jsonx::is_blank_java(&d.channel)
                            && jsonx::is_blank_java(&d.subscribers)
                            && jsonx::is_blank_java(&d.views28d)
                            && jsonx::is_blank_java(&d.watch_hours28d)
                            && d.top.is_empty();
                        let top: Vec<Value> = d
                            .top
                            .iter()
                            .map(|(t, v)| json!({"title": t, "views": v}))
                            .collect();
                        set_s(
                            state,
                            "data_json",
                            &json!({
                                "channel": d.channel,
                                "subscribers": d.subscribers,
                                "views28d": d.views28d,
                                "watchHours28d": d.watch_hours28d,
                                "topVideos": top
                            })
                            .to_string(),
                        );
                        let packed = orchestrator::studio_dashboard_parsed(
                            all_empty,
                            get_b(state, "empty_retried", false),
                            &d.channel,
                            &d.subscribers,
                            d.top.len() as i64,
                        );
                        studio_route(state, &packed, event, "")
                    }
                }
            } else {
                let packed = orchestrator::studio_dashboard_ready(
                    r == "1",
                    get_i(state, "tries", 0),
                );
                let (next, _, _, _, _, _, _) = parse_packed(&packed);
                if next == "continue" {
                    set_phase(state, "dashboard_read");
                    vec![eff_eval("dashboard", executor_js::studio_dashboard_js())]
                } else {
                    studio_route(state, &packed, event, "")
                }
            }
        }
        "go_content" => {
            let packed = orchestrator::studio_go_content_href(r == "1");
            studio_route(state, &packed, event, "")
        }
        "videos" => {
            if r.is_empty() {
                let packed = orchestrator::studio_videos_blank(get_i(state, "tries", 0));
                studio_route(state, &packed, event, "")
            } else {
                let videos = executor::parse_studio_videos(r);
                set_s(
                    state,
                    "data_json",
                    &executor::studio_videos_json(&videos),
                );
                let packed =
                    orchestrator::studio_videos_done(videos.len() as i64);
                studio_route(state, &packed, event, "")
            }
        }
        "upload_diagnose" => {
            let (decision, lang) =
                executor::studio_upload_diagnose_decision(r, get_i(state, "tries", 0));
            set_s(state, "ui_lang", &lang);
            let packed = orchestrator::studio_upload_diagnose(
                &decision,
                get_i(state, "tries", 0),
            );
            studio_route(state, &packed, event, "")
        }
        "wait_dialog" => {
            let chooser_served = get_b(event, "chooser_served", false);
            let decision = executor::studio_wait_dialog_decision(
                r,
                chooser_served,
                get_b(state, "select_clicked", false),
                get_i(state, "tries", 0),
            );
            let file_seen = r.split('|').nth(1) == Some("1");
            let packed = orchestrator::studio_wait_dialog(
                decision,
                file_seen,
                chooser_served,
                get_i(state, "tries", 0),
            );
            let ev_kind = if decision == "fail_no_chooser" {
                "no_chooser"
            } else {
                ""
            };
            studio_route(state, &packed, event, ev_kind)
        }
        "click_select_files" => {
            let parts: Vec<&str> = r.split('|').collect();
            let rx = parts.first().and_then(|x| x.parse::<f64>().ok());
            let ry = parts.get(1).and_then(|x| x.parse::<f64>().ok());
            let valid = r != "0" && !r.is_empty() && rx.is_some() && ry.is_some();
            let scale = get_f(event, "scale", 1.0);
            let tx = (rx.unwrap_or(0.0) * scale) as i64;
            let ty = (ry.unwrap_or(0.0) * scale) as i64;
            set_f(state, "tap_x", (rx.unwrap_or(0.0) * scale));
            set_f(state, "tap_y", (ry.unwrap_or(0.0) * scale));
            let packed =
                orchestrator::studio_select_files(valid, tx, ty);
            let ev_kind = if valid { "" } else { "select" };
            studio_route(state, &packed, event, ev_kind)
        }
        "fill_title" => {
            let parts: Vec<&str> = r.split('|').collect();
            let len = parts.first().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
            let head = parts.get(1).copied().unwrap_or("");
            let title = get_s(state, "title");
            let has_desc = !jsonx::kotlin_trim(&get_s(state, "description")).is_empty();
            let packed = orchestrator::studio_fill_title(
                len > 0 && head.starts_with(&title),
                has_desc,
                &take_chars(head, 60),
            );
            studio_route(state, &packed, event, "")
        }
        "fill_description" => {
            let parts: Vec<&str> = r.split('|').collect();
            let len = parts.first().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
            let head = parts.get(1).copied().unwrap_or("");
            let desc = get_s(state, "description");
            let head40: String = desc.chars().take(40).collect();
            let packed = orchestrator::studio_fill_description(
                len > 0 && head.starts_with(&head40),
                &take_chars(head, 60),
            );
            studio_route(state, &packed, event, "")
        }
        "pick_audience" => {
            let part0 = r.split('|').next().unwrap_or("");
            let packed = orchestrator::studio_pick_audience(part0);
            studio_route(state, &packed, event, "")
        }
        "processing" => {
            let (decision, pct) =
                executor::studio_processing_decision(r, get_i(state, "tries", 0));
            let packed = orchestrator::studio_processing(
                &decision,
                &pct,
                get_i(state, "tries", 0),
            );
            studio_route(state, &packed, event, "")
        }
        "next_enabled" => {
            let decision = executor::studio_next_enabled_decision(r, get_i(state, "tries", 0));
            let packed = orchestrator::studio_next_enabled(
                decision,
                &get_s(state, "next_step"),
                get_i(state, "tries", 0),
            );
            studio_route(state, &packed, event, "")
        }
        "visibility" => {
            let part0 = r.split('|').next().unwrap_or("");
            let scheduled = get_s(state, "schedule") != "now";
            let packed = orchestrator::studio_visibility(part0, scheduled);
            studio_route(state, &packed, event, "")
        }
        "fill_schedule" => match phase.as_str() {
            "schedule_time" => {
                let parts: Vec<&str> = r.split('|').collect();
                let time_val = parts.get(1).copied().unwrap_or("");
                let packed = orchestrator::studio_schedule_time(
                    time_val,
                    &get_s(state, "time_part"),
                    &get_s(state, "ui_lang"),
                );
                let (next, _, _, _, _, _, _) = parse_packed(&packed);
                if next == "time12" {
                    let (time12, hm) = match executor::schedule_time_12h(&get_s(
                        state, "time_part",
                    )) {
                        Some(t12) => {
                            let hm = t12.split(' ').next().unwrap_or("").to_string();
                            (t12, hm)
                        }
                        None => (String::new(), String::new()),
                    };
                    set_s(state, "time12", &time12);
                    set_s(state, "hm", &hm);
                    set_phase(state, "schedule_time12");
                    vec![eff_eval(
                        "schedule_time12",
                        executor_js::studio_fill_js("time", &time12),
                    )]
                } else {
                    studio_route(state, &packed, event, "")
                }
            }
            "schedule_time12" => {
                let parts: Vec<&str> = r.split('|').collect();
                let time_val3 = parts.get(1).copied().unwrap_or("");
                let packed = orchestrator::studio_schedule_time12(
                    time_val3,
                    &get_s(state, "time12"),
                    &get_s(state, "hm"),
                );
                studio_route(state, &packed, event, "")
            }
            _ => {
                // phase "schedule_date": verifikasi baca-balik tanggal.
                let parts: Vec<&str> = r.split('|').collect();
                let len = parts.first().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
                let date_val = parts.get(1).copied().unwrap_or("");
                let date_ok = executor::schedule_date_ok(
                    date_val,
                    get_i(state, "day", 0),
                    get_i(state, "month", 0),
                    &get_s(state, "date_text"),
                );
                let packed = orchestrator::studio_schedule_date(
                    len > 0 && date_ok,
                    date_val,
                );
                let (next, _, _, _, _, _, _) = parse_packed(&packed);
                if next == "continue" {
                    set_phase(state, "schedule_time");
                    vec![eff_eval(
                        "schedule_time",
                        executor_js::studio_fill_js("time", &get_s(state, "time_part")),
                    )]
                } else {
                    studio_route(state, &packed, event, "")
                }
            }
        },
        "verify_upload_check" => {
            let title = get_s(state, "title");
            let found_id = executor::find_video_id(r, &title);
            let scheduled = get_s(state, "schedule") != "now";
            let schedule = get_s(state, "schedule");
            if let Some(id) = &found_id {
                let mut data = json!({
                    "title": title,
                    "videoId": id,
                    "videoUrl": format!("https://www.youtube.com/watch?v={}", id),
                    "visibility": if scheduled { "scheduled" } else { "public" }
                });
                if scheduled {
                    data["scheduledAt"] = json!(schedule);
                }
                set_s(state, "data_json", &data.to_string());
            }
            let packed = orchestrator::studio_verify_upload_check(
                found_id.is_some(),
                get_i(state, "tries", 0),
                scheduled,
                &title,
            );
            studio_route(state, &packed, event, "")
        }
        _ => vec![eff_fail(&format!(
            "program studio: eval di langkah '{}' (tidak ada probe)",
            get_s(state, "step")
        ))],
    }
}

fn studio_handle_verify(state: &mut Value, ok: bool, event: &Value) -> Vec<Value> {
    match get_s(state, "step").as_str() {
        "interstitial" => {
            if ok {
                studio_dispatch(state, event)
            } else {
                studio_evidence(state, "inter_still", "")
            }
        }
        "go_content" => {
            if ok {
                studio_after_go_content(state, event)
            } else {
                set_step(state, "go_content_label");
                set_phase(state, "");
                let labels = studio_labels(&["content", "konten"]);
                vec![eff_click_verify(
                    executor_js::studio_button_js("click", &labels, false),
                    executor_js::studio_button_js("rect", &labels, false),
                    executor_js::studio_go_content_verify_js(),
                    false,
                    1000,
                )]
            }
        }
        _ => vec![eff_fail(&format!(
            "program studio: verify di langkah '{}' (tidak menunggu verifikasi)",
            get_s(state, "step")
        ))],
    }
}

fn studio_handle_click_verify(
    state: &mut Value,
    ok: bool,
    reason: &str,
    event: &Value,
) -> Vec<Value> {
    match get_s(state, "step").as_str() {
        "create_menu" => {
            if ok {
                set_step(state, "click_upload_menu");
                set_phase(state, "");
                let labels = studio_labels(&[
                    "upload videos",
                    "upload video",
                    "unggah video",
                ]);
                vec![eff_click_verify(
                    executor_js::studio_button_js("click", &labels, false),
                    executor_js::studio_button_js("rect", &labels, false),
                    executor_js::studio_upload_menu_gone_js(),
                    false,
                    1000,
                )]
            } else {
                studio_evidence(state, "create", reason)
            }
        }
        "click_upload_menu" => {
            if ok {
                set_step(state, "wait_dialog");
                set_phase(state, "");
                set_tries(state, 30);
                vec![eff_eval(
                    "wait_dialog",
                    executor_js::studio_wait_dialog_js(&get_s(state, "file_name")),
                )]
            } else {
                vec![eff_fail(
                    "menu 'Upload videos' tidak ketemu sesudah menu Create kebuka",
                )]
            }
        }
        "go_content_label" => {
            if ok {
                studio_after_go_content(state, event)
            } else {
                vec![eff_fail("menu Content tidak ketemu di dasbor Studio")]
            }
        }
        "click_next" => {
            if !ok {
                return vec![eff_fail(&format!(
                    "tombol Next tidak membawa ke langkah {}",
                    get_s(state, "next_step")
                ))];
            }
            let step = get_s(state, "next_step");
            let after = orchestrator::studio_next_after_click(&step);
            let status = eff_status("running", &format!("masuk langkah {}", step));
            match after.as_str() {
                "checks" => {
                    set_step(state, "next_enabled");
                    set_phase(state, "");
                    set_s(state, "next_step", "checks");
                    set_tries(state, 90);
                    vec![status, eff_eval("next_enabled", executor_js::studio_next_enabled_js())]
                }
                "visibility" => {
                    set_step(state, "next_enabled");
                    set_phase(state, "");
                    set_s(state, "next_step", "visibility");
                    set_tries(state, 15);
                    vec![status, eff_eval("next_enabled", executor_js::studio_next_enabled_js())]
                }
                _ => {
                    // after == "visibility_run": jalankan visibility
                    // (Public bila "now", Schedule bila terjadwal —
                    // cermin `runStudioVisibility`).
                    set_step(state, "visibility");
                    set_phase(state, "");
                    let mut effs = vec![status];
                    effs.extend(studio_enter(state, event));
                    effs
                }
            }
        }
        "click_publish" => {
            if !ok {
                let scheduled = get_s(state, "schedule") != "now";
                return vec![eff_fail(&format!(
                    "tombol {} tidak menyelesaikan upload",
                    if scheduled { "Schedule" } else { "Publish" }
                ))];
            }
            set_step(state, "verify_upload");
            set_phase(state, "");
            set_tries(state, 6);
            let mut head = vec![eff_status(
                "running",
                "video terkirim — memverifikasi di daftar Content",
            )];
            head.extend(studio_verify_upload_entry(state, event));
            head
        }
        _ => vec![eff_fail(&format!(
            "program studio: click_verify di langkah '{}' (tidak menunggu klik)",
            get_s(state, "step")
        ))],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(v: Value) -> String {
        serde_json::to_string(&v).unwrap()
    }

    fn base() -> Value {
        json!({
            "step": "start", "tries": 5, "occ": 0, "turns": 0,
            "files": [], "text": "halo claude",
            "project": "", "project_done": false,
            "menu_after_button": false
        })
    }

    fn ev_start() -> String {
        json!({"ev": "start", "chooser_served": false}).to_string()
    }

    fn ev_eval(r: &str) -> String {
        json!({"ev": "eval", "r": r, "chooser_served": false}).to_string()
    }

    fn ev_timer(served: bool) -> String {
        json!({"ev": "timer", "chooser_served": served}).to_string()
    }

    /// Jalankan program sampai terminal (fail/done) dengan hasil eval
    /// dari `probes`: map langkah -> hasil. Kembalikan (efek terakhir,
    /// state akhir). `timers`: berapa kali event timer disuntik tiap
    /// `wait` (default: jalankan timer sekali per wait).
    fn run(mut st: String, probes: &[(&str, &str)]) -> (Value, Value) {
        let mut ev = ev_start();
        let mut last = json!(null);
        for _ in 0..60 {
            let out_s = prompt_next(&st, &ev);
            let out_v: Value = serde_json::from_str(&out_s).unwrap();
            st = serde_json::to_string(&out_v["state"]).unwrap();
            let effs = out_v["effects"].as_array().unwrap().clone();
            last = json!(effs);
            // Cari efek terminal / eval / wait.
            let mut next_ev: Option<String> = None;
            for e in &effs {
                match e["k"].as_str().unwrap_or("") {
                    "fail" | "done" => return (json!(effs), out_v["state"].clone()),
                    "eval" => {
                        let id = e["id"].as_str().unwrap_or("");
                        let r = probes
                            .iter()
                            .find(|(k, _)| *k == id)
                            .map(|(_, v)| *v)
                            .unwrap_or("");
                        next_ev = Some(ev_eval(r));
                    }
                    "wait" => {
                        next_ev = Some(ev_timer(false));
                    }
                    _ => {}
                }
            }
            match next_ev {
                Some(e) => ev = e,
                None => return (json!(effs), out_v["state"].clone()),
            }
        }
        (last, serde_json::from_str(&st).unwrap())
    }

    #[test]
    fn happy_path_no_files() {
        let probes = [
            ("diagnose", "1|1|Send"),
            ("fill", "ok|"),
            ("fill_verify", "1|ok"),
            ("send", "1|0|0"),
            ("verify_send", "1|ok"),
        ];
        let (effs, _st) = run(state(base()), &probes);
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "done");
        assert_eq!(last["s"], "sent");
        assert_eq!(last["t"], "terkirim - Claude sedang menjawab");
    }

    #[test]
    fn happy_path_project_and_files() {
        let mut s = base();
        s["project"] = json!("SSR CONTENT STUDIO");
        s["files"] = json!(["a.png", "b.png"]);
        let probes = [
            ("project", "open"),
            ("pick_project", "SSR CONTENT STUDIO"),
            ("wait_project_url", "https://claude.ai/project/abc"),
            ("diagnose", "1|1|Send"),
            ("attach_menu", "100|200|button|Upload from device"),
            // wait_chooser: timer tanpa served -> poll; timer kedua
            // served -> tunggu 3 dtk -> check_attached.
            ("check_attached", "a.png,b.png"),
            ("fill", "ok|"),
            ("fill_verify", "1|ok"),
            ("send", "1|2|1"),
            ("verify_send", "1|ok"),
        ];
        // Jalankan manual karena wait_chooser butuh timer served.
        let mut st = state(s);
        let mut ev = ev_start();
        let mut done = false;
        let mut served_sent = false;
        for _ in 0..60 {
            let out_s = prompt_next(&st, &ev);
            let out_v: Value = serde_json::from_str(&out_s).unwrap();
            st = serde_json::to_string(&out_v["state"]).unwrap();
            let effs = out_v["effects"].as_array().unwrap().clone();
            let mut next: Option<String> = None;
            for e in &effs {
                match e["k"].as_str().unwrap_or("") {
                    "done" => {
                        assert_eq!(e["t"], "terkirim - Claude sedang menjawab");
                        done = true;
                    }
                    "fail" => panic!("fail tak terduga: {}", e["t"]),
                    "eval" => {
                        let id = e["id"].as_str().unwrap_or("");
                        let r = probes
                            .iter()
                            .find(|(k, _)| *k == id)
                            .map(|(_, v)| *v)
                            .unwrap_or("");
                        next = Some(ev_eval(r));
                    }
                    "wait" => {
                        // Timer pertama di wait_chooser: belum served;
                        // timer kedua: served.
                        let step = out_v["state"]["step"].as_str().unwrap_or("");
                        if step == "wait_chooser" && !served_sent {
                            next = Some(ev_timer(false));
                        } else if step == "wait_chooser" {
                            next = Some(ev_timer(true));
                        } else {
                            next = Some(ev_timer(false));
                        }
                        if step == "wait_chooser" {
                            served_sent = true;
                        }
                    }
                    _ => {}
                }
            }
            if done {
                break;
            }
            ev = match next {
                Some(e) => e,
                None => break,
            };
        }
        assert!(done, "program tidak sampai done");
    }

    #[test]
    fn attach_button_fallback_then_wait_chooser() {
        let mut s = base();
        s["files"] = json!(["a.png"]);
        let probes = [
            ("diagnose", "1|1|Send"),
            ("attach_menu", ""), // menu tidak ketemu -> tombol attach
            ("attach_button", "300|400|Attach"),
            ("attach_menu", ""), // sesudah tombol: menu tetap tidak ada
            ("check_attached", "a.png"),
            ("fill", "ok|"),
            ("fill_verify", "1|ok"),
            ("send", "1|0|0"),
            ("verify_send", "1|ok"),
        ];
        // Timer di wait_chooser langsung served.
        let mut st = state(s);
        let mut ev = ev_start();
        let mut done = false;
        for _ in 0..60 {
            let out_s = prompt_next(&st, &ev);
            let out_v: Value = serde_json::from_str(&out_s).unwrap();
            st = serde_json::to_string(&out_v["state"]).unwrap();
            let effs = out_v["effects"].as_array().unwrap().clone();
            let mut next: Option<String> = None;
            for e in &effs {
                match e["k"].as_str().unwrap_or("") {
                    "done" => done = true,
                    "fail" => panic!("fail tak terduga: {}", e["t"]),
                    "eval" => {
                        let id = e["id"].as_str().unwrap_or("");
                        let r = probes
                            .iter()
                            .find(|(k, _)| *k == id)
                            .map(|(_, v)| *v)
                            .unwrap_or("");
                        next = Some(ev_eval(r));
                    }
                    "wait" => {
                        let step = out_v["state"]["step"].as_str().unwrap_or("");
                        next = Some(ev_timer(step == "wait_chooser"));
                    }
                    _ => {}
                }
            }
            if done {
                break;
            }
            ev = match next {
                Some(e) => e,
                None => break,
            };
        }
        assert!(done, "program tidak sampai done");
    }

    #[test]
    fn failures() {
        // Sidebar tidak ketemu.
        let mut s = base();
        s["project"] = json!("P");
        let out_s = prompt_next(&state(s.clone()), &ev_start());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let st2 = serde_json::to_string(&out_v["state"]).unwrap();
        let out_s = prompt_next(&st2, &ev_eval("0"));
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let last = out_v["effects"].as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "fail");
        assert!(last["t"].as_str().unwrap().contains("tombol sidebar"));

        // Project tidak ketemu.
        let out_s = prompt_next(&state(s), &ev_start());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let st2 = serde_json::to_string(&out_v["state"]).unwrap();
        let out_s = prompt_next(&st2, &ev_eval("open"));
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let st2 = serde_json::to_string(&out_v["state"]).unwrap();
        let out_s = prompt_next(&st2, &ev_eval(""));
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let last = out_v["effects"].as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "fail");
        assert!(last["t"].as_str().unwrap().contains("tidak ketemu di sidebar"));

        // Kolom chat tidak ketemu (tries habis -> fail, bukan retry).
        let out_s = prompt_next(&state(base()), &ev_start());
        let mut out_v: Value = serde_json::from_str(&out_s).unwrap();
        out_v["state"]["tries"] = json!(1);
        let st2 = serde_json::to_string(&out_v["state"]).unwrap();
        let out_s = prompt_next(&st2, &ev_eval("0|0|"));
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let last = out_v["effects"].as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "fail");
        assert!(last["t"].as_str().unwrap().contains("kolom chat"));

        // Isi kolom berisi teks lain.
        let probes = [("diagnose", "1|1|Send"), ("fill", "0|other|teks lama")];
        let (effs, _) = run(state(base()), &probes);
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "fail");
        assert!(last["t"].as_str().unwrap().contains("teks lain"));
    }

    #[test]
    fn verify_send_retries_then_ok() {
        let probes = [
            ("diagnose", "1|1|Send"),
            ("fill", "ok|"),
            ("fill_verify", "1|ok"),
            ("send", "1|0|0"),
            // verify_send: 4x belum terverifikasi (retry), lalu ok.
            ("verify_send", "1|ok"),
        ];
        // Retry dihitung program dari tries; hasil eval yang sama
        // "0|..." akan retry sampai tries habis — jadi uji dengan
        // hasil retry dulu lewat pemanggilan langsung.
        let mut st = state(base());
        let mut ev = ev_start();
        // Maju sampai verify_send.
        for _ in 0..20 {
            let out_s = prompt_next(&st, &ev);
            let out_v: Value = serde_json::from_str(&out_s).unwrap();
            st = serde_json::to_string(&out_v["state"]).unwrap();
            let effs = out_v["effects"].as_array().unwrap().clone();
            let mut next: Option<String> = None;
            for e in &effs {
                match e["k"].as_str().unwrap_or("") {
                    "eval" => {
                        let id = e["id"].as_str().unwrap_or("");
                        let r = probes
                            .iter()
                            .find(|(k, _)| *k == id)
                            .map(|(_, v)| *v)
                            .unwrap_or("");
                        next = Some(ev_eval(r));
                    }
                    "wait" => next = Some(ev_timer(false)),
                    "done" => return,
                    "fail" => panic!("fail tak terduga: {}", e["t"]),
                    _ => {}
                }
            }
            ev = match next {
                Some(e) => e,
                None => break,
            };
            if out_v["state"]["step"].as_str() == Some("verify_send") {
                break;
            }
        }
        // Di verify_send, tries=5: 4x retry ("0|"), lalu ok.
        for i in 0..4 {
            let out_s = prompt_next(&st, &ev_eval("0|"));
            let out_v: Value = serde_json::from_str(&out_s).unwrap();
            st = serde_json::to_string(&out_v["state"]).unwrap();
            let effs = out_v["effects"].as_array().unwrap();
            assert_eq!(effs.last().unwrap()["k"], "wait", "retry ke-{} harus wait", i);
            let out_s = prompt_next(&st, &ev_timer(false));
            let out_v: Value = serde_json::from_str(&out_s).unwrap();
            st = serde_json::to_string(&out_v["state"]).unwrap();
            assert_eq!(out_v["effects"].as_array().unwrap().last().unwrap()["k"], "eval");
        }
        let out_s = prompt_next(&st, &ev_eval("1|ok"));
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let last = out_v["effects"].as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "done");
    }

    // ---------- tes TTS ----------

    fn tts_base() -> Value {
        json!({
            "step": "start", "phase": "", "tries": 5, "attempt": 1,
            "cycles": 0, "active_model": "", "create_attempts": 0,
            "editor_found": false,
            "voice": "Very bright, high-pitched, cheerful Indonesian male voice, fast-paced, energetic, punchy, crisp, lively, natural Indonesian accent, speed 1.4x",
            "model": "Gemini 3.8 Flash Lite TTS",
            "script": "Halo, ini naskah VO percobaan.",
            "speaker": "Sadaltager", "suffix": "aistudio",
            "probe": "", "picked": "", "focus": "",
            "files_before": [], "download_info": "",
            "download_candidates": "", "download_retried": false,
            "direct_record_started": false, "style_attempt": 0,
            "adapter_step": "", "adapter_attempts": 0,
            "tap_x": 0, "tap_y": 0
        })
    }

    fn tts_event(ev: &str) -> Value {
        json!({"ev": ev, "files_now": [], "fallback_active": false,
               "gate_verdict": "", "gate_detail": "", "tap_info": "",
               "blob_error": ""})
    }

    fn tts_event_files(ev: &str, files: &[(String, bool, i64)]) -> Value {
        let mut e = tts_event(ev);
        let arr: Vec<Value> = files
            .iter()
            .map(|(n, f, l)| json!({"n": n, "f": if *f { 1 } else { 0 }, "l": l}))
            .collect();
        e["files_now"] = json!(arr);
        e
    }

    /// Jalankan program TTS sampai terminal (fail/done/dump).
    /// `probes`: eval-id -> hasil (probe adapter: "adapter_probe:<step>").
    /// `files_queue`: isi `files_now` tiap tick timer di `wait_file`.
    fn tts_run(
        mut st: String,
        probes: &[(&str, &str)],
        mut files_queue: Vec<Vec<(String, bool, i64)>>,
    ) -> (Value, Value) {
        let mut ev = serde_json::to_string(&tts_event("start")).unwrap();
        let mut last = json!(null);
        for _ in 0..150 {
            let out_s = tts_next(&st, &ev);
            let out_v: Value = serde_json::from_str(&out_s).unwrap();
            st = serde_json::to_string(&out_v["state"]).unwrap();
            let effs = out_v["effects"].as_array().unwrap().clone();
            last = json!(effs);
            let mut next_ev: Option<String> = None;
            for e in &effs {
                match e["k"].as_str().unwrap_or("") {
                    "fail" | "done" | "dump" => {
                        return (json!(effs), out_v["state"].clone());
                    }
                    "eval" => {
                        let id = e["id"].as_str().unwrap_or("");
                        let key = if id == "adapter_probe" {
                            format!(
                                "adapter_probe:{}",
                                out_v["state"]["adapter_step"].as_str().unwrap_or("")
                            )
                        } else {
                            // Probe per percobaan Style ("id#attempt")
                            // didahulukan atas probe polos.
                            let attempt_key = format!(
                                "{}#{}",
                                id,
                                out_v["state"]["attempt"].as_i64().unwrap_or(1)
                            );
                            if probes.iter().any(|(k, _)| *k == attempt_key) {
                                attempt_key
                            } else {
                                id.to_string()
                            }
                        };
                        let r = probes
                            .iter()
                            .find(|(k, _)| *k == key)
                            .map(|(_, v)| *v)
                            .unwrap_or("");
                        let mut e2 = tts_event("eval");
                        e2["r"] = json!(r);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    "wait" => {
                        let step = out_v["state"]["step"].as_str().unwrap_or("");
                        let files = if step == "wait_file" && !files_queue.is_empty() {
                            files_queue.remove(0)
                        } else {
                            Vec::new()
                        };
                        next_ev = Some(
                            serde_json::to_string(&tts_event_files("timer", &files)).unwrap(),
                        );
                    }
                    "type_ime" | "type_keys" | "type_live_ime" => {
                        let mut e2 = tts_event("typed");
                        e2["ok"] = json!(true);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    "close_sheet" => {
                        let mut e2 = tts_event("sheet");
                        e2["closed"] = json!(true);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    _ => {}
                }
            }
            match next_ev {
                Some(e) => ev = e,
                None => {
                    // Daftar tanpa efek async (jangan diam): timer.
                    ev = serde_json::to_string(&tts_event("timer")).unwrap();
                }
            }
        }
        (last, serde_json::from_str(&st).unwrap())
    }

    const DIAG_EDITOR: &str =
        "1|1|0|Gemini 3.8 Flash Lite TTS|1|0|Describe the voice style|Send|/generate-speech|0";
    const STYLE_V1_OK: &str =
        "Very bright, high-pitched, cheerful Indonesian male voice";
    const STYLE_V2_OK: &str =
        "Very bright, high-pitched, cheerful Indonesian male voice, fast-paced";

    fn tts_happy_probes() -> Vec<(&'static str, &'static str)> {
        vec![
            ("diagnose", DIAG_EDITOR),
            ("style_label", "Style"),
            ("style_button", "btn"),
            ("style_field", "1"),
            ("fill1", "150"),
            ("style_verify1", STYLE_V1_OK),
            ("style_close", "1"),
            ("style_verify2", STYLE_V2_OK),
            ("speaker", "1"),
            ("pick_speaker", "Sadaltager"),
            ("script", "120"),
            ("run", "1"),
            ("wait_done", "1|1"),
            ("download_rect", "100|200|1|Download audio@100,200|1"),
        ]
    }

    fn tts_happy_files() -> Vec<Vec<(String, bool, i64)>> {
        vec![
            vec![],
            vec![],
            vec![(
                "Generated Audio Jan 1, 2026 - 1_00PM.wav".to_string(),
                true,
                12345,
            )],
        ]
    }

    #[test]
    fn tts_happy_path() {
        let (effs, _st) = tts_run(state(tts_base()), &tts_happy_probes(), tts_happy_files());
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "done");
        assert_eq!(last["s"], "done");
        assert!(
            last["t"].as_str().unwrap().contains("VO tersimpan: Generated Audio Jan 1, 2026 - 1_00PM.wav (12345 byte)"),
            "teks done: {}",
            last["t"]
        );
        assert!(
            last["t"].as_str().unwrap().contains("Style percobaan 1"),
            "teks done: {}",
            last["t"]
        );
    }

    #[test]
    fn tts_adapter_path() {
        // Diagnose: tries habis + Run settings terlihat -> model_flow
        // -> adapter panel (ketuk 2x) -> close -> create_dialog ->
        // lanjut ekor happy path.
        let _diag0 = "0|0|0||0|0|||/generate-speech|1";
        // Probe panel kedua (sesudah retry) = kebuka + model lite.
        let mut s: Value = tts_base();
        s["tries"] = json!(1);
        let mut st = state(s);
        let mut ev = serde_json::to_string(&tts_event("start")).unwrap();
        let mut panel_probes = 0;
        let mut wait_file_ticks = 0;
        let mut done = false;
        let happy = tts_happy_probes();
        for _ in 0..150 {
            let out_s = tts_next(&st, &ev);
            let out_v: Value = serde_json::from_str(&out_s).unwrap();
            st = serde_json::to_string(&out_v["state"]).unwrap();
            let effs = out_v["effects"].as_array().unwrap().clone();
            let mut next_ev: Option<String> = None;
            for e in &effs {
                match e["k"].as_str().unwrap_or("") {
                    "done" => {
                        assert!(e["t"]
                            .as_str()
                            .unwrap()
                            .contains("VO tersimpan:"));
                        done = true;
                    }
                    "fail" | "dump" => panic!("terminal tak terduga: {:?}", e),
                    "eval" => {
                        let id = e["id"].as_str().unwrap_or("");
                        let r = if id == "adapter_probe" {
                            panel_probes += 1;
                            if panel_probes == 1 {
                                "closed"
                            } else {
                                "open|gemini-3.8-flash-lite-tts"
                            }
                        } else if id == "create_dialog" {
                            "500|600|Create new dialog|1"
                        } else if id == "diagnose"
                            && out_v["state"]["cycles"].as_i64().unwrap_or(0) == 0
                            && panel_probes == 0
                        {
                            "0|0|0||0|0|||/generate-speech|1"
                        } else {
                            happy
                                .iter()
                                .find(|(k, _)| *k == id)
                                .map(|(_, v)| *v)
                                .unwrap_or("")
                        };
                        let mut e2 = tts_event("eval");
                        e2["r"] = json!(r);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    "wait" => {
                        let step = out_v["state"]["step"].as_str().unwrap_or("");
                        let mut files: Vec<(String, bool, i64)> = Vec::new();
                        if step == "wait_file" {
                            // Tick ke-3 di wait_file: file segar muncul.
                            wait_file_ticks += 1;
                            if wait_file_ticks >= 3 {
                                files.push((
                                    "Generated Audio Jan 1, 2026 - 1_00PM.wav".to_string(),
                                    true,
                                    12345,
                                ));
                            }
                        }
                        next_ev = Some(
                            serde_json::to_string(&tts_event_files("timer", &files)).unwrap(),
                        );
                    }
                    "type_ime" | "type_keys" | "type_live_ime" => {
                        let mut e2 = tts_event("typed");
                        e2["ok"] = json!(true);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    "close_sheet" => {
                        let mut e2 = tts_event("sheet");
                        e2["closed"] = json!(true);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    _ => {}
                }
            }
            if done {
                break;
            }
            ev = match next_ev {
                Some(e) => e,
                None => serde_json::to_string(&tts_event("timer")).unwrap(),
            };
        }
        assert!(done, "jalur adapter tidak sampai done");
    }

    #[test]
    fn tts_style_retry_attempt2() {
        // Verifikasi 1 gagal di percobaan 1 -> retry -> percobaan 2
        // (ketik IME) -> verifikasi lolos -> ekor happy path.
        let mut probes = tts_happy_probes();
        // Verifikasi per percobaan ("id#attempt"): #1 gagal, #2 lolos.
        for p in probes.iter_mut() {
            if p.0 == "style_verify1" {
                p.1 = "teks lain";
            }
        }
        probes.push(("style_verify1#1", "teks lain"));
        probes.push(("style_verify1#2", STYLE_V1_OK));
        probes.push(("style_verify2#2", STYLE_V2_OK));
        probes.push(("style_menu_state", "field|active=TEXTAREA|Describe the voice style"));
        probes.push(("fill_click", "focus"));
        let (effs, _st) = tts_run(state(tts_base()), &probes, tts_happy_files());
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "done");
        assert!(
            last["t"].as_str().unwrap().contains("Style percobaan 2"),
            "teks done: {}",
            last["t"]
        );
    }

    #[test]
    fn tts_menu_reopen() {
        // Menu Style ketutup saat retry -> klik buka lagi -> cek ulang
        // -> kolom ketemu -> isi (percobaan 2).
        let mut s = tts_base();
        s["step"] = json!("menu_open");
        s["phase"] = json!("check");
        s["attempt"] = json!(2);
        // Langkah manual: eval state -> menu_reopen.
        let mut ev = tts_event("eval");
        ev["r"] = json!("nofield|active=BUTTON|x");
        let out_s = tts_next(&state(s), &serde_json::to_string(&ev).unwrap());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let effs = out_v["effects"].as_array().unwrap();
        assert_eq!(effs.last().unwrap()["k"], "eval");
        assert_eq!(effs.last().unwrap()["id"], "style_menu_reopen");
        // Klik reopen -> tunggu 1 dtk.
        let st2 = serde_json::to_string(&out_v["state"]).unwrap();
        let mut ev = tts_event("eval");
        ev["r"] = json!("1");
        let out_s = tts_next(&st2, &serde_json::to_string(&ev).unwrap());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        assert_eq!(out_v["effects"].as_array().unwrap().last().unwrap()["k"], "wait");
        // Timer -> cek ulang.
        let st2 = serde_json::to_string(&out_v["state"]).unwrap();
        let out_s = tts_next(&st2, &serde_json::to_string(&tts_event("timer")).unwrap());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        assert_eq!(out_v["effects"].as_array().unwrap().last().unwrap()["id"], "style_menu_state");
        // Cek ulang: kolom ada -> langsung wait_style_field.
        let st2 = serde_json::to_string(&out_v["state"]).unwrap();
        let mut ev = tts_event("eval");
        ev["r"] = json!("field|active=TEXTAREA|x");
        let out_s = tts_next(&st2, &serde_json::to_string(&ev).unwrap());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        assert_eq!(out_v["state"]["step"], "wait_style_field");
        assert_eq!(out_v["effects"].as_array().unwrap().last().unwrap()["id"], "style_field");
    }

    #[test]
    fn tts_failures() {
        // /docs -> load_home + cycles naik (tries diset 1 SESUDAH
        // start, karena start mereset tries ke 5).
        let mut s = tts_base();
        let out_s = tts_next(&state(s), &serde_json::to_string(&tts_event("start")).unwrap());
        let mut out_v: Value = serde_json::from_str(&out_s).unwrap();
        out_v["state"]["tries"] = json!(1);
        let st2 = serde_json::to_string(&out_v["state"]).unwrap();
        let mut ev = tts_event("eval");
        ev["r"] = json!("0|0|0||0|0|||/docs|0");
        let out_s = tts_next(&st2, &serde_json::to_string(&ev).unwrap());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let effs = out_v["effects"].as_array().unwrap();
        assert!(effs.iter().any(|e| e["k"] == "load_home"), "harus load_home: {:?}", effs);
        assert_eq!(out_v["state"]["cycles"], 1);
        assert_eq!(out_v["state"]["step"], "diagnose");

        // Tombol Run settings tidak ketemu -> dump inventory.
        let mut ev = tts_event("eval");
        ev["r"] = json!("0");
        let mut s = tts_base();
        s["step"] = json!("model_flow");
        let out_s = tts_next(&state(s), &serde_json::to_string(&ev).unwrap());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let last = out_v["effects"].as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "dump");
        assert_eq!(last["kind"], "inventory");
        assert!(last["arg"].as_str().unwrap().contains("Run settings"));

        // Kartu model tidak ketemu -> dump inventory.
        let mut s = tts_base();
        s["step"] = json!("pick_model_card");
        let mut ev = tts_event("eval");
        ev["r"] = json!("0");
        let out_s = tts_next(&state(s), &serde_json::to_string(&ev).unwrap());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let last = out_v["effects"].as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "dump");
        assert!(last["arg"].as_str().unwrap().contains("kartu model"));

        // VO tidak selesai (tries habis) -> fail.
        let mut s = tts_base();
        s["step"] = json!("wait_done");
        s["tries"] = json!(0);
        let mut ev = tts_event("eval");
        ev["r"] = json!("0|0");
        let out_s = tts_next(&state(s), &serde_json::to_string(&ev).unwrap());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let last = out_v["effects"].as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "fail");
        assert!(last["t"].as_str().unwrap().contains("tidak selesai dalam 10 menit"));

        // File tidak muncul (tries habis + sudah tap ulang + sudah
        // rekam langsung) -> fail.
        let mut s = tts_base();
        s["step"] = json!("wait_file");
        s["tries"] = json!(0);
        s["direct_record_started"] = json!(true);
        s["download_retried"] = json!(true);
        s["download_info"] = json!("tombol unduh ditap beneran (1 dari 1, titik=100x200)");
        let out_s = tts_next(&state(s), &serde_json::to_string(&tts_event("timer")).unwrap());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let last = out_v["effects"].as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "fail");
        assert!(last["t"].as_str().unwrap().contains("tidak muncul di folder aistudio"));

        // Create dialog 3x -> dump.
        let mut s = tts_base();
        s["step"] = json!("create_dialog");
        s["phase"] = json!("enter");
        s["create_attempts"] = json!(3);
        let out_s = tts_next(&state(s), &serde_json::to_string(&tts_event("timer")).unwrap());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let last = out_v["effects"].as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "dump");
        assert!(last["arg"].as_str().unwrap().contains("3x"));

        // wait_file tries<=3 + belum rekam -> direct_record.
        let mut s = tts_base();
        s["step"] = json!("wait_file");
        s["tries"] = json!(3);
        let out_s = tts_next(&state(s), &serde_json::to_string(&tts_event("timer")).unwrap());
        let out_v: Value = serde_json::from_str(&out_s).unwrap();
        let effs = out_v["effects"].as_array().unwrap();
        assert!(effs.iter().any(|e| e["k"] == "direct_record"), "harus direct_record: {:?}", effs);
        assert_eq!(out_v["state"]["direct_record_started"], true);
        assert_eq!(out_v["state"]["tries"], 2);
    }

    #[test]
    fn tts_protocol_invariants() {
        // Tiap keluaran: efek async (eval/wait/type_*/close_sheet)
        // paling banyak satu + hanya di posisi terakhir; fail/done/
        // dump hanya terakhir.
        let mut st = state(tts_base());
        let probes = tts_happy_probes();
        let mut files_queue = tts_happy_files();
        let mut ev = serde_json::to_string(&tts_event("start")).unwrap();
        for _ in 0..150 {
            let out_s = tts_next(&st, &ev);
            let out_v: Value = serde_json::from_str(&out_s).unwrap();
            st = serde_json::to_string(&out_v["state"]).unwrap();
            let effs = out_v["effects"].as_array().unwrap().clone();
            let n = effs.len();
            let mut asyncs = 0;
            for (i, e) in effs.iter().enumerate() {
                let k = e["k"].as_str().unwrap_or("");
                let is_async = matches!(
                    k,
                    "eval" | "wait" | "type_ime" | "type_keys" | "type_live_ime" | "close_sheet"
                );
                let is_terminal = matches!(k, "fail" | "done" | "dump");
                if is_async {
                    asyncs += 1;
                }
                if (is_async || is_terminal) && i != n - 1 {
                    panic!("efek {} bukan terakhir: {:?}", k, effs);
                }
            }
            assert!(asyncs <= 1, "lebih dari satu efek async: {:?}", effs);
            let mut next_ev: Option<String> = None;
            let mut terminal = false;
            for e in &effs {
                match e["k"].as_str().unwrap_or("") {
                    "fail" | "done" | "dump" => terminal = true,
                    "eval" => {
                        let id = e["id"].as_str().unwrap_or("");
                        let key = if id == "adapter_probe" {
                            format!(
                                "adapter_probe:{}",
                                out_v["state"]["adapter_step"].as_str().unwrap_or("")
                            )
                        } else {
                            id.to_string()
                        };
                        let r = probes
                            .iter()
                            .find(|(k, _)| *k == key)
                            .map(|(_, v)| *v)
                            .unwrap_or("");
                        let mut e2 = tts_event("eval");
                        e2["r"] = json!(r);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    "wait" => {
                        let step = out_v["state"]["step"].as_str().unwrap_or("");
                        let files = if step == "wait_file" && !files_queue.is_empty() {
                            files_queue.remove(0)
                        } else {
                            Vec::new()
                        };
                        next_ev = Some(
                            serde_json::to_string(&tts_event_files("timer", &files)).unwrap(),
                        );
                    }
                    "type_ime" | "type_keys" | "type_live_ime" => {
                        let mut e2 = tts_event("typed");
                        e2["ok"] = json!(true);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    "close_sheet" => {
                        let mut e2 = tts_event("sheet");
                        e2["closed"] = json!(true);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    _ => {}
                }
            }
            if terminal {
                break;
            }
            ev = match next_ev {
                Some(e) => e,
                None => serde_json::to_string(&tts_event("timer")).unwrap(),
            };
        }
    }

    #[test]
    fn protocol_invariants() {
        // Tiap keluaran: wait/eval/fail/done hanya di posisi terakhir,
        // paling banyak satu eval per daftar.
        let mut s = base();
        s["project"] = json!("P");
        s["files"] = json!(["a.png"]);
        let probes = [
            ("project", "1"),
            ("pick_project", "P"),
            ("wait_project_url", "https://claude.ai/project/x"),
            ("diagnose", "1|1|Send"),
            ("attach_menu", "10|20|button|Upload"),
            ("check_attached", "a.png"),
            ("fill", "ok|"),
            ("fill_verify", "1|ok"),
            ("send", "1|0|0"),
            ("verify_send", "1|ok"),
        ];
        let mut st = state(s);
        let mut ev = ev_start();
        for _ in 0..60 {
            let out_s = prompt_next(&st, &ev);
            let out_v: Value = serde_json::from_str(&out_s).unwrap();
            st = serde_json::to_string(&out_v["state"]).unwrap();
            let effs = out_v["effects"].as_array().unwrap().clone();
            let n = effs.len();
            let mut evals = 0;
            for (i, e) in effs.iter().enumerate() {
                let k = e["k"].as_str().unwrap_or("");
                if k == "eval" {
                    evals += 1;
                }
                if (k == "wait" || k == "eval" || k == "fail" || k == "done") && i != n - 1 {
                    panic!("efek {} bukan terakhir di langkah {:?}", k, effs);
                }
            }
            assert!(evals <= 1, "lebih dari satu eval: {:?}", effs);
            let mut next: Option<String> = None;
            let mut terminal = false;
            for e in &effs {
                match e["k"].as_str().unwrap_or("") {
                    "fail" | "done" => terminal = true,
                    "eval" => {
                        let id = e["id"].as_str().unwrap_or("");
                        let r = probes
                            .iter()
                            .find(|(k, _)| *k == id)
                            .map(|(_, v)| *v)
                            .unwrap_or("");
                        next = Some(ev_eval(r));
                    }
                    "wait" => next = Some(ev_timer(true)),
                    _ => {}
                }
            }
            if terminal {
                break;
            }
            ev = match next {
                Some(e) => e,
                None => break,
            };
        }
    }

    // ---------- tes program studio ----------

    fn studio_base(action: &str) -> Value {
        json!({
            "step": "start", "phase": "", "tries": 0,
            "action": action,
            "title": "Judul Test", "description": "Deskripsi test",
            "schedule": "now", "file_name": "video.mp4",
            "host": "studio.youtube.com",
            "url": "https://studio.youtube.com/",
            "ui_lang": "en", "channel_id": "", "video_id": "",
            "empty_retried": false, "select_clicked": false,
            "tap_x": 0.0, "tap_y": 0.0,
            "next_step": "", "go_then": "", "data_json": "",
            "diag": "", "dump": "", "ev_kind": "", "ev_reason": "",
            "ev_probe": "", "ev_chooser": "",
            "date_part": "", "time_part": "", "date_text": "",
            "time12": "", "hm": "", "day": 0, "month": 0
        })
    }

    fn studio_ev(kind: &str, url: &str, chooser_served: bool) -> String {
        json!({"ev": kind, "url": url, "scale": 2.0,
               "chooser_served": chooser_served})
        .to_string()
    }

    /// Jalankan `studio_next` sampai terminal. `probes`: id eval ->
    /// hasil (suffiks "#n" untuk pemakaian ke-n id yang sama).
    /// `verify_ok` / `click_ok`: (langkah, ok[, alasan]) untuk efek
    /// `verify_loop` / `click_verify` (default ok=true).
    fn studio_run(
        mut st: String,
        first_ev: &str,
        probes: &[(&str, &str)],
        url: &str,
        chooser_served: bool,
        verify_ok: &[(&str, bool)],
        click_ok: &[(&str, bool, &str)],
    ) -> (Value, Value) {
        let mut ev = studio_ev(first_ev, url, chooser_served);
        let mut last = json!(null);
        let mut seen: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for _ in 0..150 {
            let out_s = studio_next(&st, &ev);
            let out_v: Value = serde_json::from_str(&out_s).unwrap();
            st = serde_json::to_string(&out_v["state"]).unwrap();
            let effs = out_v["effects"].as_array().unwrap().clone();
            last = json!(effs);
            let step = out_v["state"]["step"].as_str().unwrap_or("").to_string();
            let mut next_ev: Option<String> = None;
            for e in &effs {
                match e["k"].as_str().unwrap_or("") {
                    "fail" | "done" => {
                        return (json!(effs), out_v["state"].clone());
                    }
                    "eval" => {
                        let id = e["id"].as_str().unwrap_or("");
                        let n = {
                            let c = seen.entry(id.to_string()).or_insert(0);
                            *c += 1;
                            *c
                        };
                        let keyed = format!("{}#{}", id, n);
                        let r = probes
                            .iter()
                            .find(|(k, _)| *k == keyed)
                            .or_else(|| probes.iter().find(|(k, _)| *k == id))
                            .map(|(_, v)| *v)
                            .unwrap_or("");
                        let mut e2: Value =
                            serde_json::from_str(&studio_ev("eval", url, chooser_served))
                                .unwrap();
                        e2["r"] = json!(r);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    "wait" => {
                        next_ev = Some(studio_ev("timer", url, chooser_served));
                    }
                    "verify_loop" => {
                        let ok = verify_ok
                            .iter()
                            .find(|(s, _)| *s == step)
                            .map(|(_, o)| *o)
                            .unwrap_or(true);
                        let mut e2: Value =
                            serde_json::from_str(&studio_ev("verify", url, chooser_served))
                                .unwrap();
                        e2["ok"] = json!(ok);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    "click_verify" => {
                        let (ok, reason) = click_ok
                            .iter()
                            .find(|(s, _, _)| *s == step)
                            .map(|(_, o, r)| (*o, *r))
                            .unwrap_or((true, ""));
                        let mut e2: Value = serde_json::from_str(&studio_ev(
                            "click_verify",
                            url,
                            chooser_served,
                        ))
                        .unwrap();
                        e2["ok"] = json!(ok);
                        e2["reason"] = json!(reason);
                        next_ev = Some(serde_json::to_string(&e2).unwrap());
                    }
                    _ => {}
                }
            }
            match next_ev {
                Some(e) => ev = e,
                None => ev = studio_ev("timer", url, chooser_served),
            }
        }
        (last, serde_json::from_str(&st).unwrap())
    }

    #[test]
    fn studio_dashboard_happy() {
        let probes = [
            ("interstitial", "clean"),
            ("dashboard_ready", "1"),
            ("dashboard", "DInfokan§68§66.6K§324.2§Video A^100"),
        ];
        let (effs, st) = studio_run(
            state(studio_base("dashboard")),
            "start",
            &probes,
            "https://studio.youtube.com/",
            false,
            &[],
            &[],
        );
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "done");
        assert!(last["t"].as_str().unwrap().contains("DInfokan"));
        let data: Value =
            serde_json::from_str(last["data"].as_str().unwrap()).unwrap();
        assert_eq!(data["channel"], "DInfokan");
        assert_eq!(data["subscribers"], "68");
        assert_eq!(data["topVideos"][0]["title"], "Video A");
        assert_eq!(last["clear"], "studio");
        assert_eq!(st["step"], "dashboard");
    }

    #[test]
    fn studio_dashboard_empty_retry_then_done() {
        let probes = [
            ("interstitial", "clean"),
            ("dashboard_ready", "1"),
            ("dashboard", "§§§§"),
            ("dashboard#2", "§§§§"),
        ];
        let (effs, st) = studio_run(
            state(studio_base("dashboard")),
            "start",
            &probes,
            "https://studio.youtube.com/",
            false,
            &[],
            &[],
        );
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "done");
        assert!(last["t"]
            .as_str()
            .unwrap()
            .starts_with("dasbor dibaca KOSONG"));
        assert_eq!(st["empty_retried"], true);
    }

    #[test]
    fn studio_videos_happy_via_href() {
        let probes = [
            ("interstitial", "clean"),
            ("go_content_href", "1"),
            ("videos", "Judul^/video/abc/edit^Public^Nov 22, 2026^100"),
        ];
        let (effs, _st) = studio_run(
            state(studio_base("videos")),
            "start",
            &probes,
            "https://studio.youtube.com/",
            false,
            &[],
            &[],
        );
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "done");
        assert_eq!(last["t"], "daftar Content dibaca: 1 video");
        let data: Value =
            serde_json::from_str(last["data"].as_str().unwrap()).unwrap();
        assert_eq!(data["videos"][0]["title"], "Judul");
        assert_eq!(data["videos"][0]["url"], "/video/abc/edit");
    }

    #[test]
    fn studio_upload_happy_now() {
        let url = "https://studio.youtube.com/channel/UC7rrm3SXErKOFaafDUwPddw/videos";
        let probes = [
            ("interstitial", "clean"),
            ("upload_diagnose", "1|1|en"),
            ("wait_dialog", "1|1|1|1"),
            ("fill_title", "10|Judul Test"),
            ("fill_description", "20|Deskripsi test"),
            ("pick_audience", "1|no, it's not made for kids"),
            ("processing", "1|100"),
            ("next_enabled", "1"),
            ("visibility", "1|public"),
            ("verify_check", "Judul Test^abc123"),
        ];
        let (effs, st) = studio_run(
            state(studio_base("upload")),
            "start",
            &probes,
            url,
            true,
            &[],
            &[],
        );
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "done");
        assert_eq!(last["t"], "video diterbitkan: Judul Test");
        let data: Value =
            serde_json::from_str(last["data"].as_str().unwrap()).unwrap();
        assert_eq!(data["videoId"], "abc123");
        assert_eq!(
            data["videoUrl"],
            "https://www.youtube.com/watch?v=abc123"
        );
        assert_eq!(data["visibility"], "public");
        assert_eq!(last["clear"], "studio_upload");
        assert_eq!(st["channel_id"], "UC7rrm3SXErKOFaafDUwPddw");
    }

    #[test]
    fn studio_upload_scheduled_full_path() {
        // Jalur terjadwal penuh: visibility Schedule -> isi tanggal
        // + jam -> tombol Schedule (bukan Publish).
        let url = "https://studio.youtube.com/channel/UC7rrm3SXErKOFaafDUwPddw/videos";
        let mut s = studio_base("upload");
        s["schedule"] = json!("2026-12-20 14:30");
        let probes = [
            ("interstitial", "clean"),
            ("upload_diagnose", "1|1|en"),
            ("wait_dialog", "1|1|1|1"),
            ("fill_title", "10|Judul Test"),
            ("fill_description", "20|Deskripsi test"),
            ("pick_audience", "1|no, it's not made for kids"),
            ("processing", "1|100"),
            ("next_enabled", "1"),
            ("visibility", "1|schedule"),
            ("schedule_date", "10|12/20/2026"),
            ("schedule_time", "5|14:30"),
            ("verify_check", "Judul Test^abc123"),
        ];
        let (effs, st) = studio_run(
            state(s),
            "start",
            &probes,
            url,
            true,
            &[],
            &[],
        );
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "done");
        assert_eq!(last["t"], "video dijadwalkan: Judul Test");
        let data: Value =
            serde_json::from_str(last["data"].as_str().unwrap()).unwrap();
        assert_eq!(data["visibility"], "scheduled");
        assert_eq!(data["scheduledAt"], "2026-12-20 14:30");
        assert_eq!(st["ui_lang"], "en");
    }

    #[test]
    fn studio_failures() {
        // Host bukan Studio.
        let mut s = studio_base("dashboard");
        s["host"] = json!("www.youtube.com");
        s["url"] = json!("https://www.youtube.com/");
        let (effs, _) = studio_run(state(s), "start", &[], "https://www.youtube.com/", false, &[], &[]);
        assert_eq!(effs.as_array().unwrap().last().unwrap()["k"], "fail");
        assert!(effs.as_array().unwrap().last().unwrap()["t"]
            .as_str()
            .unwrap()
            .contains("bukan halaman YouTube Studio"));

        // Interstitial tidak bisa disingkirkan -> rantai bukti.
        let probes = [
            ("interstitial", "notfound"),
            ("evidence_diag", "teks halaman interstitial"),
            ("evidence_dump", "tombol: Continue"),
        ];
        let (effs, _) = studio_run(
            state(studio_base("dashboard")),
            "start",
            &probes,
            "https://studio.youtube.com/",
            false,
            &[],
            &[],
        );
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "fail");
        assert!(last["t"].as_str().unwrap().contains("CONTINUE TO STUDIO"));
        assert!(last["t"].as_str().unwrap().contains("teks halaman:"));

        // Diagnose: belum login.
        let probes = [("interstitial", "clean"), ("upload_diagnose", "0|0|en")];
        let (effs, _) = studio_run(
            state(studio_base("upload")),
            "start",
            &probes,
            "https://studio.youtube.com/",
            false,
            &[],
            &[],
        );
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "fail");
        assert!(last["t"].as_str().unwrap().contains("belum login"));

        // Klik Create gagal -> rantai probe + bukti.
        let probes = [
            ("interstitial", "clean"),
            ("upload_diagnose", "1|1|en"),
            ("create_probe", "1|1|BUTTON|10,20,100,50|1|0"),
            ("evidence_diag", "teks halaman"),
            ("evidence_dump", "tombol: Create"),
        ];
        let (effs, _) = studio_run(
            state(studio_base("upload")),
            "start",
            &probes,
            "https://studio.youtube.com/",
            false,
            &[],
            &[(
                "create_menu",
                false,
                "noclick (tombol tidak ketemu / tidak ada kandidat terlihat)",
            )],
        );
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "fail");
        let t = last["t"].as_str().unwrap();
        assert!(t.contains("menu Create tidak kebuka"));
        assert!(t.contains("ditemukan=1"));
        assert!(t.contains("noclick"));

        // Tunggu dialog: anggaran habis, dialog tidak kebuka.
        let mut s = studio_base("upload");
        s["step"] = json!("wait_dialog");
        s["tries"] = json!(1);
        let probes = [
            ("wait_dialog", "0|0|0|0"),
            ("evidence_diag", "diag dialog"),
            ("evidence_dump", "tombol: Upload"),
        ];
        let (effs, _) = studio_run(
            state(s),
            "timer",
            &probes,
            "https://studio.youtube.com/",
            false,
            &[],
            &[],
        );
        let last = effs.as_array().unwrap().last().unwrap();
        assert_eq!(last["k"], "fail");
        assert!(last["t"]
            .as_str()
            .unwrap()
            .contains("dialog upload tidak kebuka"));
    }

    #[test]
    fn studio_protocol_invariants() {
        // Efek async (eval/wait/verify_loop/click_verify/fail/done)
        // hanya boleh jadi efek TERAKHIR dalam satu daftar, dan
        // paling banyak satu per daftar; paling banyak satu eval.
        for (action, probes, url, served) in [
            (
                "dashboard",
                vec![
                    ("interstitial", "clean"),
                    ("dashboard_ready", "1"),
                    ("dashboard", "DInfokan§68§66.6K§324.2§Video A^100"),
                ],
                "https://studio.youtube.com/",
                false,
            ),
            (
                "upload",
                vec![
                    ("interstitial", "clean"),
                    ("upload_diagnose", "1|1|en"),
                    ("wait_dialog", "1|1|1|1"),
                    ("fill_title", "10|Judul Test"),
                    ("fill_description", "20|Deskripsi test"),
                    ("pick_audience", "1|no, it's not made for kids"),
                    ("processing", "1|100"),
                    ("next_enabled", "1"),
                    ("visibility", "1|public"),
                    ("verify_check", "Judul Test^abc123"),
                ],
                "https://studio.youtube.com/channel/UC7rrm3SXErKOFaafDUwPddw/videos",
                true,
            ),
        ] {
            let (effs, _) = studio_run(
                state(studio_base(action)),
                "start",
                &probes,
                url,
                served,
                &[],
                &[],
            );
            // Jalankan ulang dengan pelacak: periksa tiap daftar.
            let mut st = state(studio_base(action));
            let mut ev = studio_ev("start", url, served);
            let mut seen: std::collections::HashMap<String, usize> =
                std::collections::HashMap::new();
            for _ in 0..150 {
                let out_s = studio_next(&st, &ev);
                let out_v: Value = serde_json::from_str(&out_s).unwrap();
                st = serde_json::to_string(&out_v["state"]).unwrap();
                let effs = out_v["effects"].as_array().unwrap().clone();
                let step = out_v["state"]["step"].as_str().unwrap_or("").to_string();
                let mut asyncs = 0;
                let mut evals = 0;
                for (i, e) in effs.iter().enumerate() {
                    let k = e["k"].as_str().unwrap_or("");
                    let is_async = matches!(
                        k,
                        "eval" | "wait" | "verify_loop" | "click_verify" | "fail" | "done"
                    );
                    if is_async {
                        asyncs += 1;
                        assert_eq!(
                            i,
                            effs.len() - 1,
                            "efek async '{}' bukan terakhir di langkah {}: {:?}",
                            k, step, effs
                        );
                    }
                    if k == "eval" {
                        evals += 1;
                    }
                }
                assert!(asyncs <= 1, "lebih dari satu async di {}: {:?}", step, effs);
                assert!(evals <= 1, "lebih dari satu eval di {}: {:?}", step, effs);
                if effs.iter().any(|e| {
                    matches!(e["k"].as_str().unwrap_or(""), "fail" | "done")
                }) {
                    break;
                }
                // Lanjut seperti runner.
                let mut next_ev: Option<String> = None;
                for e in &effs {
                    match e["k"].as_str().unwrap_or("") {
                        "eval" => {
                            let id = e["id"].as_str().unwrap_or("");
                            let n = {
                                let c = seen.entry(id.to_string()).or_insert(0);
                                *c += 1;
                                *c
                            };
                            let keyed = format!("{}#{}", id, n);
                            let r = probes
                                .iter()
                                .find(|(k, _)| *k == keyed)
                                .or_else(|| probes.iter().find(|(k, _)| *k == id))
                                .map(|(_, v)| *v)
                                .unwrap_or("");
                            let mut e2: Value = serde_json::from_str(&studio_ev(
                                "eval", url, served,
                            ))
                            .unwrap();
                            e2["r"] = json!(r);
                            next_ev = Some(serde_json::to_string(&e2).unwrap());
                        }
                        "wait" => next_ev = Some(studio_ev("timer", url, served)),
                        "verify_loop" => {
                            let mut e2: Value = serde_json::from_str(&studio_ev(
                                "verify", url, served,
                            ))
                            .unwrap();
                            e2["ok"] = json!(true);
                            next_ev = Some(serde_json::to_string(&e2).unwrap());
                        }
                        "click_verify" => {
                            let mut e2: Value = serde_json::from_str(&studio_ev(
                                "click_verify", url, served,
                            ))
                            .unwrap();
                            e2["ok"] = json!(true);
                            e2["reason"] = json!("");
                            next_ev = Some(serde_json::to_string(&e2).unwrap());
                        }
                        _ => {}
                    }
                }
                ev = match next_ev {
                    Some(e) => e,
                    None => break,
                };
            }
            let _ = effs;
        }
    }
}
