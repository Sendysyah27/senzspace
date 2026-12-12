//! senzspace-core — jembatan JNI fase 0 + fase 1 rewrite Rust.
//!
//! Crate ini membungkus `profile-core` (sumber kebenaran aturan Space:
//! maks 30, preset 7) dan mengeksposnya ke Kotlin lewat JNI.
//!
//! Fase 0 = aditif saja: dua native method minimal yang membuktikan
//! logika Rust benar-benar kepanggil dari Kotlin, tanpa ubah perilaku:
//! - `RustBridge.nativeCoreVersion()` -> "senzspace-core 0.1.0"
//! - `RustBridge.nativeRegistryCount()` -> jumlah Space registry preset (7)
//!
//! Fase 1 = port logika murni SpaceRegistry / SpaceStatus / LockStore ke
//! Rust; Kotlin jadi delegasi tipis dengan fallback ke implementasi
//! Kotlin lama bila native gagal. Penyimpanan TETAP di Kotlin/Android
//! (SharedPreferences + filesDir) — Rust hanya menerima/mengembalikan
//! string/angka, tidak menyentuh API Android. Format packed di batas
//! JNI (terdokumentasi di tiap fungsi):
//! - load/rename: `"changed=0|1\n<json>"` (baris pertama flag simpan).
//! - add: `"<slot>\n<json>"`, atau null bila sudah 10 Space.
//! - recordFailure: `"<n>|<lockout 0|1>|<lockoutUntil>|<attemptsStored>"`.
//!
//! Penamaan JNI mengikuti kelas Kotlin `id.senzspace.RustBridge`
//! (method `@JvmStatic`, jadi argumen kedua JNI adalah `jclass`).
//! Sesi login TIDAK disimpan di sini — sesi hidup di WebView Android
//! per Space, sama seperti sebelumnya.

use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint, jlong, jstring};
use jni::JNIEnv;
use profile_core::{lock, slot_registry, space_status};
use std::path::Path;

/// Versi core Rust (sumber kebenaran versi jembatan JNI).
pub const CORE_VERSION: &str = "senzspace-core 0.1.0";

/// Versi core sebagai string.
pub fn core_version() -> &'static str {
    CORE_VERSION
}

/// Jumlah Space di registry preset (7: Claude 1-6 + AI Studio).
pub fn registry_count() -> usize {
    profile_core::Registry::new().count()
}

/// Ambil String Rust dari jstring Java; `None` bila null / gagal baca.
fn get_string(env: &mut JNIEnv, s: &JString) -> Option<String> {
    if s.as_raw().is_null() {
        return None;
    }
    env.get_string(s).ok().map(String::from)
}

/// Buat jstring Java dari &str; null bila gagal.
fn new_jstring(env: &mut JNIEnv, s: &str) -> jstring {
    match env.new_string(s) {
        Ok(j) => j.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Format packed load/rename: `"changed=0|1\n<json>"`.
fn pack_changed(changed: bool, json: &str) -> String {
    format!("changed={}\n{}", if changed { 1 } else { 0 }, json)
}

/// Format packed add: `"<slot>\n<json>"`.
fn pack_add(slot: i32, json: &str) -> String {
    format!("{}\n{}", slot, json)
}

/// Format packed recordFailure:
/// `"<n>|<lockout 0|1>|<lockoutUntil>|<attemptsStored>"`.
fn pack_failure(o: lock::FailureOutcome) -> String {
    format!(
        "{}|{}|{}|{}",
        o.attempts_returned,
        if o.lockout { 1 } else { 0 },
        o.lockout_until_ms,
        o.attempts_stored
    )
}

/// JNI: `RustBridge.nativeCoreVersion()` — kembalikan string versi core.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeCoreVersion(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    new_jstring(&mut env, core_version())
}

/// JNI: `RustBridge.nativeRegistryCount()` — jumlah Space registry preset.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistryCount(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    registry_count() as jint
}

/// JNI: `RustBridge.nativeRegistrySeedJson()` — JSON seed registry.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistrySeedJson(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    new_jstring(&mut env, &slot_registry::seed_json())
}

/// JNI: `RustBridge.nativeRegistryLoad(raw)` — registry efektif dari JSON
/// tersimpan (`raw` null = belum ada simpanan). Balik packed
/// `"changed=0|1\n<json>"`; null bila `raw` bukan string valid.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistryLoad(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
) -> jstring {
    let raw_opt = if raw.as_raw().is_null() {
        None
    } else {
        match get_string(&mut env, &raw) {
            Some(s) => Some(s),
            None => return std::ptr::null_mut(),
        }
    };
    let (json, changed) = slot_registry::load_effective(raw_opt.as_deref());
    new_jstring(&mut env, &pack_changed(changed, &json))
}

/// JNI: `RustBridge.nativeRegistryAdd(json, name, color, url)` — tambah
/// Space di slot kosong pertama. Balik packed `"<slot>\n<json>"`, atau
/// null bila sudah 10 Space.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistryAdd(
    mut env: JNIEnv,
    _class: JClass,
    json: JString,
    name: JString,
    color: JString,
    url: JString,
) -> jstring {
    let (Some(json), Some(name), Some(color), Some(url)) = (
        get_string(&mut env, &json),
        get_string(&mut env, &name),
        get_string(&mut env, &color),
        get_string(&mut env, &url),
    ) else {
        return std::ptr::null_mut();
    };
    match slot_registry::add_entry(&json, &name, &color, &url) {
        Some((slot, new_json)) => new_jstring(&mut env, &pack_add(slot, &new_json)),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeRegistryAddWithIcon(json, name, color, url,
/// icon)` — tambah Space dengan ikon kustomisasi. Balik packed
/// `"<slot>\n<json>"`, atau null bila penuh.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistryAddWithIcon(
    mut env: JNIEnv,
    _class: JClass,
    json: JString,
    name: JString,
    color: JString,
    url: JString,
    icon: JString,
) -> jstring {
    let (Some(json), Some(name), Some(color), Some(url), Some(icon)) = (
        get_string(&mut env, &json),
        get_string(&mut env, &name),
        get_string(&mut env, &color),
        get_string(&mut env, &url),
        get_string(&mut env, &icon),
    ) else {
        return std::ptr::null_mut();
    };
    match slot_registry::add_entry_with_icon(&json, &name, &color, &url, &icon) {
        Some((slot, new_json)) => new_jstring(&mut env, &pack_add(slot, &new_json)),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeRegistryRename(json, slot, newName)` — balik
/// packed `"changed=0|1\n<json>"` (`changed=0` bila slot tidak ada).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistryRename(
    mut env: JNIEnv,
    _class: JClass,
    json: JString,
    slot: jint,
    new_name: JString,
) -> jstring {
    let (Some(json), Some(new_name)) =
        (get_string(&mut env, &json), get_string(&mut env, &new_name))
    else {
        return std::ptr::null_mut();
    };
    let (new_json, changed) = slot_registry::rename_entry(&json, slot, &new_name);
    new_jstring(&mut env, &pack_changed(changed, &new_json))
}

/// JNI: `RustBridge.nativeRegistrySetIcon(json, slot, icon)` — balik
/// packed `"changed=0|1\n<json>"` (`changed=0` bila slot tidak ada).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistrySetIcon(
    mut env: JNIEnv,
    _class: JClass,
    json: JString,
    slot: jint,
    icon: JString,
) -> jstring {
    let (Some(json), Some(icon)) = (get_string(&mut env, &json), get_string(&mut env, &icon))
    else {
        return std::ptr::null_mut();
    };
    let (new_json, changed) = slot_registry::set_icon_entry(&json, slot, &icon);
    new_jstring(&mut env, &pack_changed(changed, &new_json))
}

/// JNI: `RustBridge.nativeRegistryRemove(json, slot)` — balik JSON baru.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistryRemove(
    mut env: JNIEnv,
    _class: JClass,
    json: JString,
    slot: jint,
) -> jstring {
    let Some(json) = get_string(&mut env, &json) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &slot_registry::remove_entry(&json, slot))
}

/// JNI: `RustBridge.nativeRegistryFindBySuffix(json, suffix)` — balik
/// JSON satu entri, atau null bila tidak ada.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistryFindBySuffix(
    mut env: JNIEnv,
    _class: JClass,
    json: JString,
    suffix: JString,
) -> jstring {
    let (Some(json), Some(suffix)) = (get_string(&mut env, &json), get_string(&mut env, &suffix))
    else {
        return std::ptr::null_mut();
    };
    match slot_registry::find_by_suffix(&json, &suffix) {
        Some(entry) => {
            let entry_json = serde_json::to_string(&entry).unwrap_or_else(|_| "null".to_string());
            new_jstring(&mut env, &entry_json)
        }
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeSuffixForSlot(slot)` — "aistudio" / "space<N>".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeSuffixForSlot(
    mut env: JNIEnv,
    _class: JClass,
    slot: jint,
) -> jstring {
    new_jstring(&mut env, &slot_registry::suffix_for_slot(slot))
}

/// JNI: `RustBridge.nativeStatusReadLogin(filesDir, suffix)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeStatusReadLogin(
    mut env: JNIEnv,
    _class: JClass,
    files_dir: JString,
    suffix: JString,
) -> jboolean {
    let (Some(files_dir), Some(suffix)) = (
        get_string(&mut env, &files_dir),
        get_string(&mut env, &suffix),
    ) else {
        return 0;
    };
    space_status::read_login(Path::new(&files_dir), &suffix) as jboolean
}

/// JNI: `RustBridge.nativeStatusReadLimit(filesDir, suffix)` — jam reset /
/// "LIMIT" / null.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeStatusReadLimit(
    mut env: JNIEnv,
    _class: JClass,
    files_dir: JString,
    suffix: JString,
) -> jstring {
    let (Some(files_dir), Some(suffix)) = (
        get_string(&mut env, &files_dir),
        get_string(&mut env, &suffix),
    ) else {
        return std::ptr::null_mut();
    };
    match space_status::read_limit(Path::new(&files_dir), &suffix) {
        Some(v) => new_jstring(&mut env, &v),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeStatusWriteLimit(filesDir, suffix, reset)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeStatusWriteLimit(
    mut env: JNIEnv,
    _class: JClass,
    files_dir: JString,
    suffix: JString,
    reset: JString,
) {
    let (Some(files_dir), Some(suffix), Some(reset)) = (
        get_string(&mut env, &files_dir),
        get_string(&mut env, &suffix),
        get_string(&mut env, &reset),
    ) else {
        return;
    };
    space_status::write_limit(Path::new(&files_dir), &suffix, &reset);
}

/// JNI: `RustBridge.nativeStatusClearLimit(filesDir, suffix)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeStatusClearLimit(
    mut env: JNIEnv,
    _class: JClass,
    files_dir: JString,
    suffix: JString,
) {
    let (Some(files_dir), Some(suffix)) = (
        get_string(&mut env, &files_dir),
        get_string(&mut env, &suffix),
    ) else {
        return;
    };
    space_status::clear_limit(Path::new(&files_dir), &suffix);
}

/// JNI: `RustBridge.nativeLockHash(pin, salt)` — SHA-256 hex `salt:pin`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeLockHash(
    mut env: JNIEnv,
    _class: JClass,
    pin: JString,
    salt: JString,
) -> jstring {
    let (Some(pin), Some(salt)) = (get_string(&mut env, &pin), get_string(&mut env, &salt)) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &lock::hash_pin(&pin, &salt))
}

/// JNI: `RustBridge.nativeLockVerifyPin(pin, salt, storedHash)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeLockVerifyPin(
    mut env: JNIEnv,
    _class: JClass,
    pin: JString,
    salt: JString,
    stored_hash: JString,
) -> jboolean {
    let (Some(pin), Some(salt), Some(stored_hash)) = (
        get_string(&mut env, &pin),
        get_string(&mut env, &salt),
        get_string(&mut env, &stored_hash),
    ) else {
        return 0;
    };
    lock::verify_pin(&pin, &salt, &stored_hash) as jboolean
}

/// JNI: `RustBridge.nativeLockRecordFailure(attempts, nowMs)` — balik
/// packed `"<n>|<lockout 0|1>|<lockoutUntil>|<attemptsStored>"`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeLockRecordFailure(
    mut env: JNIEnv,
    _class: JClass,
    attempts: jint,
    now_ms: jlong,
) -> jstring {
    let outcome = lock::record_failure(attempts, now_ms);
    new_jstring(&mut env, &pack_failure(outcome))
}

/// JNI: `RustBridge.nativeLockAttemptsLeft(attempts)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeLockAttemptsLeft(
    _env: JNIEnv,
    _class: JClass,
    attempts: jint,
) -> jint {
    lock::attempts_left(attempts)
}

/// JNI: `RustBridge.nativeLockIsLockedOut(nowMs, lockoutUntil)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeLockIsLockedOut(
    _env: JNIEnv,
    _class: JClass,
    now_ms: jlong,
    lockout_until: jlong,
) -> jboolean {
    lock::is_locked_out(now_ms, lockout_until) as jboolean
}

/// JNI: `RustBridge.nativeLockoutRemainingMs(nowMs, lockoutUntil)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeLockoutRemainingMs(
    _env: JNIEnv,
    _class: JClass,
    now_ms: jlong,
    lockout_until: jlong,
) -> jlong {
    lock::lockout_remaining_ms(now_ms, lockout_until)
}

// ================= FASE 2: FileStore + ApiServer =================
//
// Pola yang sama dengan fase 1: Kotlin jadi delegasi tipis — tiap fungsi
// publik FileStore/ApiServer mencoba native dulu, lalu jatuh ke
// implementasi Kotlin lama (`legacy*`) bila native gagal (Throwable /
// null). Rust tidak menyentuh API Android: path diterima sebagai string,
// JSON dikembalikan sebagai string.
// Format packed:
// - ApiResponse -> `"<status>\n<body>"` (lihat `pack_response`).
// - Validator -> envelope JSON `{"ok":true,...}` /
//   `{"ok":false,"code":N,"message":"..."}` /
//   `{"ok":false,"parse_fail":true}` (fallback legacy).
// - Daftar file -> JSON array `[{"name","dir","size","modified"}]`.
// - Auth rate state -> JSON `{"failures":[...],"blocked_until":N}`.

use profile_core::{api_http, api_routes, file_store, guard};

/// Format packed ApiResponse: `"<status>\n<body>"`.
fn pack_response(r: api_routes::ApiResponse) -> String {
    format!("{}\n{}", r.status, r.body)
}

/// Ambil String dari jstring yang boleh null; None bila null / gagal.
fn get_string_nullable(env: &mut JNIEnv, s: &JString) -> Option<String> {
    if s.as_raw().is_null() {
        None
    } else {
        get_string(env, s)
    }
}

/// Parse JSON array suffix terdaftar dari Kotlin; gagal -> kosong
/// (hanya folder bersama yang tampil/dibuat — aman).
fn parse_suffixes(json: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(json).unwrap_or_default()
}

/// JNI: `RustBridge.nativeFsFolders(suffixesJson)` — JSON array folder
/// yang ditampilkan (Space terdaftar + bersama).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsFolders(
    mut env: JNIEnv,
    _class: JClass,
    suffixes_json: JString,
) -> jstring {
    let suffixes = get_string(&mut env, &suffixes_json)
        .map(|s| parse_suffixes(&s))
        .unwrap_or_default();
    let folders = file_store::visible_folders(&suffixes);
    let json = serde_json::to_string(&folders).unwrap_or_else(|_| "[]".to_string());
    new_jstring(&mut env, &json)
}

/// JNI: `RustBridge.nativeFsFolderDir(root, key)` — path folder kerja.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsFolderDir(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    key: JString,
) -> jstring {
    let (Some(root), Some(key)) = (get_string(&mut env, &root), get_string(&mut env, &key)) else {
        return std::ptr::null_mut();
    };
    let p = file_store::folder_dir(Path::new(&root), &key);
    new_jstring(&mut env, &p.to_string_lossy())
}

/// JNI: `RustBridge.nativeFsEnsure(root, suffixesJson)` — buat folder
/// Space terdaftar + bersama saja.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsEnsure(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    suffixes_json: JString,
) {
    let Some(root) = get_string(&mut env, &root) else {
        return;
    };
    let suffixes = get_string(&mut env, &suffixes_json)
        .map(|s| parse_suffixes(&s))
        .unwrap_or_default();
    file_store::ensure_visible(Path::new(&root), &suffixes);
}

/// JNI: `RustBridge.nativeFsListFiles(root, key)` — JSON array FileMeta
/// (file saja, terbaru dulu).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsListFiles(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    key: JString,
) -> jstring {
    let (Some(root), Some(key)) = (get_string(&mut env, &root), get_string(&mut env, &key)) else {
        return std::ptr::null_mut();
    };
    let list = file_store::list_files(Path::new(&root), &key);
    let json = serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string());
    new_jstring(&mut env, &json)
}

/// JNI: `RustBridge.nativeFsListEntries(dir)` — JSON array FileMeta
/// (folder dulu A-Z, lalu file terbaru dulu).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsListEntries(
    mut env: JNIEnv,
    _class: JClass,
    dir: JString,
) -> jstring {
    let Some(dir) = get_string(&mut env, &dir) else {
        return std::ptr::null_mut();
    };
    let list = file_store::list_entries(Path::new(&dir));
    let json = serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string());
    new_jstring(&mut env, &json)
}

/// JNI: `RustBridge.nativeFsNewestFile(root, key)` — JSON object FileMeta
/// atau null bila tidak ada file.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsNewestFile(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    key: JString,
) -> jstring {
    let (Some(root), Some(key)) = (get_string(&mut env, &root), get_string(&mut env, &key)) else {
        return std::ptr::null_mut();
    };
    match file_store::newest_file(Path::new(&root), &key) {
        Some(f) => {
            let json = serde_json::to_string(&f).unwrap_or_else(|_| "null".to_string());
            new_jstring(&mut env, &json)
        }
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeFsIsSafeFileName(name)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsIsSafeFileName(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
) -> jboolean {
    let Some(name) = get_string(&mut env, &name) else {
        return 0;
    };
    file_store::is_safe_file_name(&name) as jboolean
}

/// JNI: `RustBridge.nativeFsSanitizeFileName(name)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsSanitizeFileName(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
) -> jstring {
    let Some(name) = get_string(&mut env, &name) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &file_store::sanitize_file_name(&name))
}

/// JNI: `RustBridge.nativeFsUniqueFile(dir, name)` — path unik atau null
/// bila nama tidak valid (Kotlin fallback melempar seperti legacy).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsUniqueFile(
    mut env: JNIEnv,
    _class: JClass,
    dir: JString,
    name: JString,
) -> jstring {
    let (Some(dir), Some(name)) = (get_string(&mut env, &dir), get_string(&mut env, &name)) else {
        return std::ptr::null_mut();
    };
    match file_store::unique_file(Path::new(&dir), &name) {
        Ok(p) => new_jstring(&mut env, &p.to_string_lossy()),
        Err(_) => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeFsCopy(root, file, destKey)` — path hasil atau null.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsCopy(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    file: JString,
    dest_key: JString,
) -> jstring {
    let (Some(root), Some(file), Some(dest_key)) = (
        get_string(&mut env, &root),
        get_string(&mut env, &file),
        get_string(&mut env, &dest_key),
    ) else {
        return std::ptr::null_mut();
    };
    match file_store::copy_file(Path::new(&root), Path::new(&file), &dest_key) {
        Some(p) => new_jstring(&mut env, &p.to_string_lossy()),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeFsMove(root, file, destKey)` — path hasil atau null.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsMove(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    file: JString,
    dest_key: JString,
) -> jstring {
    let (Some(root), Some(file), Some(dest_key)) = (
        get_string(&mut env, &root),
        get_string(&mut env, &file),
        get_string(&mut env, &dest_key),
    ) else {
        return std::ptr::null_mut();
    };
    match file_store::move_file(Path::new(&root), Path::new(&file), &dest_key) {
        Some(p) => new_jstring(&mut env, &p.to_string_lossy()),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeFsRename(root, file, newName)` — path hasil atau null.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsRename(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    file: JString,
    new_name: JString,
) -> jstring {
    let (Some(root), Some(file), Some(new_name)) = (
        get_string(&mut env, &root),
        get_string(&mut env, &file),
        get_string(&mut env, &new_name),
    ) else {
        return std::ptr::null_mut();
    };
    match file_store::rename_file(Path::new(&root), Path::new(&file), &new_name) {
        Some(p) => new_jstring(&mut env, &p.to_string_lossy()),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeFsNewFolder(root, parent, name)` — path hasil atau null.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsNewFolder(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    parent: JString,
    name: JString,
) -> jstring {
    let (Some(root), Some(parent), Some(name)) = (
        get_string(&mut env, &root),
        get_string(&mut env, &parent),
        get_string(&mut env, &name),
    ) else {
        return std::ptr::null_mut();
    };
    match file_store::new_folder(Path::new(&root), Path::new(&parent), &name) {
        Some(p) => new_jstring(&mut env, &p.to_string_lossy()),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeFsDelete(root, file)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsDelete(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    file: JString,
) -> jboolean {
    let (Some(root), Some(file)) = (get_string(&mut env, &root), get_string(&mut env, &file))
    else {
        return 0;
    };
    file_store::delete_file(Path::new(&root), Path::new(&file)) as jboolean
}

/// JNI: `RustBridge.nativeFsCount(root, key)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsCount(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    key: JString,
) -> jint {
    let (Some(root), Some(key)) = (get_string(&mut env, &root), get_string(&mut env, &key)) else {
        return 0;
    };
    file_store::count(Path::new(&root), &key) as jint
}

/// JNI: `RustBridge.nativeFsTotalBytes(root, key)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsTotalBytes(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    key: JString,
) -> jlong {
    let (Some(root), Some(key)) = (get_string(&mut env, &root), get_string(&mut env, &key)) else {
        return 0;
    };
    file_store::total_bytes(Path::new(&root), &key) as jlong
}

/// JNI: `RustBridge.nativeFsTotalBytesRecursive(dir)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsTotalBytesRecursive(
    mut env: JNIEnv,
    _class: JClass,
    dir: JString,
) -> jlong {
    let Some(dir) = get_string(&mut env, &dir) else {
        return 0;
    };
    file_store::total_bytes_recursive(Path::new(&dir)) as jlong
}

/// JNI: `RustBridge.nativeFsMimeType(fileName)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsMimeType(
    mut env: JNIEnv,
    _class: JClass,
    file_name: JString,
) -> jstring {
    let Some(file_name) = get_string(&mut env, &file_name) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &file_store::mime_type(&file_name))
}

/// JNI: `RustBridge.nativeFsFormatSize(bytes, decimalSep)` — decimalSep
/// satu karakter ("." bila kosong).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsFormatSize(
    mut env: JNIEnv,
    _class: JClass,
    bytes: jlong,
    decimal_sep: JString,
) -> jstring {
    let sep = get_string(&mut env, &decimal_sep)
        .and_then(|s| s.chars().next())
        .unwrap_or('.');
    new_jstring(&mut env, &file_store::format_size(bytes, sep))
}

/// JNI: `RustBridge.nativeFsFormatDate(millis, tzOffsetMin)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsFormatDate(
    mut env: JNIEnv,
    _class: JClass,
    millis: jlong,
    tz_offset_min: jlong,
) -> jstring {
    new_jstring(&mut env, &file_store::format_date(millis, tz_offset_min))
}

/// JNI: `RustBridge.nativeFsIconCategory(fileName)` — "image"/"video"/
/// "audio"/"archive"/"code"/"file" (Kotlin memetakan ke R.drawable).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsIconCategory(
    mut env: JNIEnv,
    _class: JClass,
    file_name: JString,
) -> jstring {
    let Some(file_name) = get_string(&mut env, &file_name) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, file_store::icon_category(&file_name))
}

/// JNI: `RustBridge.nativeFsIsPreviewable(fileName)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsIsPreviewable(
    mut env: JNIEnv,
    _class: JClass,
    file_name: JString,
) -> jboolean {
    let Some(file_name) = get_string(&mut env, &file_name) else {
        return 0;
    };
    file_store::is_previewable(&file_name) as jboolean
}

/// JNI: `RustBridge.nativeFsLiveThumbFile(root, suffix)` — path thumbnail.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsLiveThumbFile(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    suffix: JString,
) -> jstring {
    let (Some(root), Some(suffix)) = (get_string(&mut env, &root), get_string(&mut env, &suffix))
    else {
        return std::ptr::null_mut();
    };
    let p = file_store::live_thumb_file(Path::new(&root), &suffix);
    new_jstring(&mut env, &p.to_string_lossy())
}

/// JNI: `RustBridge.nativeFsLiveStatusFile(root, suffix)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsLiveStatusFile(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    suffix: JString,
) -> jstring {
    let (Some(root), Some(suffix)) = (get_string(&mut env, &root), get_string(&mut env, &suffix))
    else {
        return std::ptr::null_mut();
    };
    let p = file_store::live_status_file(Path::new(&root), &suffix);
    new_jstring(&mut env, &p.to_string_lossy())
}

/// JNI: `RustBridge.nativeFsSnapStuckFile(root, suffix)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsSnapStuckFile(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    suffix: JString,
) -> jstring {
    let (Some(root), Some(suffix)) = (get_string(&mut env, &root), get_string(&mut env, &suffix))
    else {
        return std::ptr::null_mut();
    };
    let p = file_store::snap_stuck_file(Path::new(&root), &suffix);
    new_jstring(&mut env, &p.to_string_lossy())
}

/// JNI: `RustBridge.nativeFsResolveFile(root, space, rel, mustBeDir)` —
/// path hasil atau null (di luar root / tidak ada / bukan folder).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsResolveFile(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    space: JString,
    rel: JString,
    must_be_dir: jboolean,
) -> jstring {
    let (Some(root), Some(space), Some(rel)) = (
        get_string(&mut env, &root),
        get_string(&mut env, &space),
        get_string(&mut env, &rel),
    ) else {
        return std::ptr::null_mut();
    };
    match api_routes::resolve_file(Path::new(&root), &space, &rel, must_be_dir != 0) {
        Some(p) => new_jstring(&mut env, &p.to_string_lossy()),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeFsResolveUnderRoot(root, partsJson)` — path
/// kanonis di bawah root, atau null bila keluar root / gagal. partsJson
/// = JSON array string ["a","b"].
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsResolveUnderRoot(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    parts_json: JString,
) -> jstring {
    let (Some(root), Some(parts_json)) = (
        get_string(&mut env, &root),
        get_string(&mut env, &parts_json),
    ) else {
        return std::ptr::null_mut();
    };
    let parts: Vec<String> = serde_json::from_str(&parts_json).unwrap_or_default();
    let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
    match file_store::resolve_under_root(Path::new(&root), &refs) {
        Some(p) => new_jstring(&mut env, &p.to_string_lossy()),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeFsIsUnderRoot(root, file)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFsIsUnderRoot(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    file: JString,
) -> jboolean {
    let (Some(root), Some(file)) = (get_string(&mut env, &root), get_string(&mut env, &file))
    else {
        return 0;
    };
    file_store::is_under_root(Path::new(&root), Path::new(&file)) as jboolean
}

// ---------- ApiServer: transport ----------

/// JNI: `RustBridge.nativeApiRouteKind(method, rawUrl)` — path rute yang
/// cocok ("/prompt", ...) atau "" bila tidak dikenal / method salah
/// (Kotlin: 404 "rute tidak dikenal").
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiRouteKind(
    mut env: JNIEnv,
    _class: JClass,
    method: JString,
    raw_url: JString,
) -> jstring {
    let (Some(method), Some(raw_url)) = (
        get_string(&mut env, &method),
        get_string(&mut env, &raw_url),
    ) else {
        return std::ptr::null_mut();
    };
    let m = api_http::Method::parse(&method.to_ascii_uppercase());
    match api_http::route_kind(m, &raw_url) {
        api_http::RouteMatch::Found(r) => new_jstring(&mut env, r.path()),
        api_http::RouteMatch::NotFound => new_jstring(&mut env, ""),
    }
}

/// JNI: `RustBridge.nativeApiBodyCap(method, path)` — batas body byte.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiBodyCap(
    mut env: JNIEnv,
    _class: JClass,
    method: JString,
    path: JString,
) -> jlong {
    let (Some(method), Some(path)) = (get_string(&mut env, &method), get_string(&mut env, &path))
    else {
        return 0;
    };
    api_http::body_cap_for(api_http::Method::parse(&method.to_ascii_uppercase()), &path)
}

/// JNI: `RustBridge.nativeApiCheckAuth(authHeader, token)` — header boleh null.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiCheckAuth(
    mut env: JNIEnv,
    _class: JClass,
    auth_header: JString,
    token: JString,
) -> jboolean {
    let header = get_string_nullable(&mut env, &auth_header);
    let Some(token) = get_string(&mut env, &token) else {
        return 0;
    };
    api_http::check_auth(header.as_deref(), &token) as jboolean
}

/// JNI: `RustBridge.nativeApiParseQuery(query)` — JSON object
/// {"k":"v"} (duplikat: yang terakhir menang, seperti map Kotlin),
/// atau null bila '%' rusak (Kotlin: 500 "internal error").
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiParseQuery(
    mut env: JNIEnv,
    _class: JClass,
    query: JString,
) -> jstring {
    let Some(query) = get_string(&mut env, &query) else {
        return std::ptr::null_mut();
    };
    match api_http::parse_query(&query) {
        Ok(pairs) => {
            let mut obj = serde_json::Map::new();
            for (k, v) in pairs {
                obj.insert(k, serde_json::Value::String(v));
            }
            let json = serde_json::to_string(&serde_json::Value::Object(obj))
                .unwrap_or_else(|_| "{}".to_string());
            new_jstring(&mut env, &json)
        }
        Err(_) => std::ptr::null_mut(),
    }
}

/// Pasangan kunci-nilai dari JSON object {"k":"v"} (untuk query_int).
fn pairs_from_json(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(s) {
        for (k, v) in map {
            if let serde_json::Value::String(v) = v {
                out.push((k, v));
            }
        }
    }
    out
}

/// JNI: `RustBridge.nativeApiQueryInt(queryJson, key, default)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiQueryInt(
    mut env: JNIEnv,
    _class: JClass,
    query_json: JString,
    key: JString,
    default: jint,
) -> jint {
    let (Some(query_json), Some(key)) = (
        get_string(&mut env, &query_json),
        get_string(&mut env, &key),
    ) else {
        return default;
    };
    let pairs = pairs_from_json(&query_json);
    api_http::query_int(&pairs, &key, default)
}

/// JNI: `RustBridge.nativeApiErrJson(message)` — `{"error":"..."}`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiErrJson(
    mut env: JNIEnv,
    _class: JClass,
    message: JString,
) -> jstring {
    let Some(message) = get_string(&mut env, &message) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &api_http::err_json(&message))
}

/// JNI: `RustBridge.nativeApiEnvelopeOk(dataJson)` — envelope sukses
/// kontrak HTTP v1 (Fase A): `{"ok":true,"v":1,"data":<dataJson>}`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiEnvelopeOk(
    mut env: JNIEnv,
    _class: JClass,
    data_json: JString,
) -> jstring {
    let Some(data_json) = get_string(&mut env, &data_json) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &api_routes::envelope_ok(&data_json))
}

/// JNI: `RustBridge.nativeApiErrorEnvelope(httpStatus, message)` —
/// envelope gagal kontrak HTTP v1 (Fase A): kode mesin + hint
/// dipetakan dari (kode HTTP, pesan lama) di `api_routes::error_envelope`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiErrorEnvelope(
    mut env: JNIEnv,
    _class: JClass,
    http_status: jint,
    message: JString,
) -> jstring {
    let Some(message) = get_string(&mut env, &message) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &api_routes::error_envelope(http_status, &message))
}

/// JNI: `RustBridge.nativeApiResponseHead(status, contentType, bodyLen)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiResponseHead(
    mut env: JNIEnv,
    _class: JClass,
    status: jint,
    content_type: JString,
    body_len: jlong,
) -> jstring {
    let Some(content_type) = get_string(&mut env, &content_type) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_http::response_head(status, &content_type, body_len as usize),
    )
}

/// JNI: `RustBridge.nativeApiDownloadDisposition(fileName)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiDownloadDisposition(
    mut env: JNIEnv,
    _class: JClass,
    file_name: JString,
) -> jstring {
    let Some(file_name) = get_string(&mut env, &file_name) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &api_http::download_disposition(&file_name))
}

/// JNI: `RustBridge.nativeApiParseRequestLine(line)` — "METHOD\nTARGET"
/// atau null bila < 2 bagian (400 "bad request").
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiParseRequestLine(
    mut env: JNIEnv,
    _class: JClass,
    line: JString,
) -> jstring {
    let Some(line) = get_string(&mut env, &line) else {
        return std::ptr::null_mut();
    };
    match api_http::parse_request_line(&line) {
        Some((m, t)) => new_jstring(&mut env, &format!("{}\n{}", m, t)),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeApiParseHeaderLine(line)` — "key\nvalue" atau
/// null bila tidak ada ':' di posisi > 0.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiParseHeaderLine(
    mut env: JNIEnv,
    _class: JClass,
    line: JString,
) -> jstring {
    let Some(line) = get_string(&mut env, &line) else {
        return std::ptr::null_mut();
    };
    match api_http::parse_header_line(&line) {
        Some((k, v)) => new_jstring(&mut env, &format!("{}\n{}", k, v)),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeApiIsChunked(transferEncoding)` — nilai header
/// boleh null (false).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiIsChunked(
    mut env: JNIEnv,
    _class: JClass,
    transfer_encoding: JString,
) -> jboolean {
    let value = get_string_nullable(&mut env, &transfer_encoding).unwrap_or_default();
    value.to_ascii_lowercase().contains("chunked") as jboolean
}

/// JNI: `RustBridge.nativeApiContentLength(headerValue)` — nilai header
/// boleh null (0); tidak bisa di-parse -> 0; negatif diteruskan.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiContentLength(
    mut env: JNIEnv,
    _class: JClass,
    header_value: JString,
) -> jint {
    let value = get_string_nullable(&mut env, &header_value);
    match value {
        Some(v) => v.parse::<i32>().unwrap_or(0),
        None => 0,
    }
}

/// JNI: `RustBridge.nativeApiAuthRecord(stateJson, nowMs, ok)` — satu
/// panggilan mencakup `isAuthRateLimited` + `recordFailedAuth`:
/// balik `"outcome|stateJson"`; outcome = "allowed" | "blocked" |
/// "just_blocked" | "failed:N". stateJson rusak -> default (kosong).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiAuthRecord(
    mut env: JNIEnv,
    _class: JClass,
    state_json: JString,
    now_ms: jlong,
    ok: jboolean,
) -> jstring {
    let state_json = get_string(&mut env, &state_json).unwrap_or_default();
    let mut state: api_http::AuthRateState = serde_json::from_str(&state_json).unwrap_or_default();
    let outcome = state.record(now_ms, ok != 0);
    let outcome_s = match outcome {
        api_http::AuthOutcome::Allowed => "allowed".to_string(),
        api_http::AuthOutcome::Blocked => "blocked".to_string(),
        api_http::AuthOutcome::JustBlocked => "just_blocked".to_string(),
        api_http::AuthOutcome::Failed(n) => format!("failed:{}", n),
    };
    let new_state = serde_json::to_string(&state).unwrap_or_else(|_| "{}".to_string());
    new_jstring(&mut env, &format!("{}|{}", outcome_s, new_state))
}

// ---------- ApiServer: validator ----------

/// JNI: `RustBridge.nativeApiValidateOpen(body, registryJson)` — envelope.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidateOpen(
    mut env: JNIEnv,
    _class: JClass,
    body: JString,
    registry_json: JString,
) -> jstring {
    let (Some(body), Some(registry_json)) = (
        get_string(&mut env, &body),
        get_string(&mut env, &registry_json),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &api_routes::validate_open(&body, &registry_json))
}

/// JNI: `RustBridge.nativeApiValidateGuard(body, registryJson)` — envelope.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidateGuard(
    mut env: JNIEnv,
    _class: JClass,
    body: JString,
    registry_json: JString,
) -> jstring {
    let (Some(body), Some(registry_json)) = (
        get_string(&mut env, &body),
        get_string(&mut env, &registry_json),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &api_routes::validate_guard(&body, &registry_json))
}

/// JNI: `RustBridge.nativeApiShedTargetState(live, foreground, markerMs, nowMs)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiShedTargetState(
    mut env: JNIEnv,
    _class: JClass,
    live: jboolean,
    foreground: jboolean,
    marker_ms: jlong,
    now_ms: jlong,
) -> jstring {
    let state = api_routes::shed_target_state(live != 0, foreground != 0, marker_ms, now_ms);
    new_jstring(&mut env, state)
}

/// JNI: `RustBridge.nativeApiGuardShedResponse(state, slot)` — packed ApiResponse.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiGuardShedResponse(
    mut env: JNIEnv,
    _class: JClass,
    state: JString,
    slot: jint,
) -> jstring {
    let Some(state) = get_string(&mut env, &state) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &pack_response(api_routes::guard_shed_response(&state, slot)),
    )
}

/// JNI: `RustBridge.nativeApiValidateUploadQuery(folder, name)` — envelope
/// {"ok":true,"folder":...,"name":...} atau {"ok":false,"code":400,...}.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidateUploadQuery(
    mut env: JNIEnv,
    _class: JClass,
    folder: JString,
    name: JString,
) -> jstring {
    let (Some(folder), Some(name)) = (get_string(&mut env, &folder), get_string(&mut env, &name))
    else {
        return std::ptr::null_mut();
    };
    let envelope = match api_routes::validate_upload_query(&folder, &name) {
        Ok((f, n)) => serde_json::json!({"ok": true, "folder": f, "name": n}).to_string(),
        Err(r) => api_routes::fail_envelope(r.status, &extract_error_message(&r.body)),
    };
    new_jstring(&mut env, &envelope)
}

/// Ambil "message" dari body `{"error":"..."}` untuk envelope gagal.
fn extract_error_message(err_body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(err_body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "error".to_string())
}

/// JNI: `RustBridge.nativeApiUploadSuccessJson(name, folder, size)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiUploadSuccessJson(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    folder: JString,
    size: jlong,
) -> jstring {
    let (Some(name), Some(folder)) = (get_string(&mut env, &name), get_string(&mut env, &folder))
    else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_routes::upload_success_json(&name, &folder, size),
    )
}

/// JNI: `RustBridge.nativeApiValidateStage(body)` — envelope.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidateStage(
    mut env: JNIEnv,
    _class: JClass,
    body: JString,
) -> jstring {
    let Some(body) = get_string(&mut env, &body) else {
        return std::ptr::null_mut();
    };
    let envelope = match api_routes::validate_stage(&body) {
        Ok((space, path, move_)) => {
            serde_json::json!({"ok": true, "space": space, "path": path, "move": move_}).to_string()
        }
        Err(e) => e,
    };
    new_jstring(&mut env, &envelope)
}

/// JNI: `RustBridge.nativeApiStageExecute(root, space, path, move)` — packed.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiStageExecute(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    space: JString,
    path: JString,
    move_: jboolean,
) -> jstring {
    let (Some(root), Some(space), Some(path)) = (
        get_string(&mut env, &root),
        get_string(&mut env, &space),
        get_string(&mut env, &path),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &pack_response(api_routes::stage_execute(
            Path::new(&root),
            &space,
            &path,
            move_ != 0,
        )),
    )
}

/// JNI: `RustBridge.nativeApiValidateDelete(body)` — envelope.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidateDelete(
    mut env: JNIEnv,
    _class: JClass,
    body: JString,
) -> jstring {
    let Some(body) = get_string(&mut env, &body) else {
        return std::ptr::null_mut();
    };
    let envelope = match api_routes::validate_delete(&body) {
        Ok((space, path)) => {
            serde_json::json!({"ok": true, "space": space, "path": path}).to_string()
        }
        Err(e) => e,
    };
    new_jstring(&mut env, &envelope)
}

/// JNI: `RustBridge.nativeApiDeleteExecute(root, space, path)` — packed.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiDeleteExecute(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    space: JString,
    path: JString,
) -> jstring {
    let (Some(root), Some(space), Some(path)) = (
        get_string(&mut env, &root),
        get_string(&mut env, &space),
        get_string(&mut env, &path),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &pack_response(api_routes::delete_execute(Path::new(&root), &space, &path)),
    )
}

/// JNI: `RustBridge.nativeApiValidatePrompt(body, registryJson, root)` — envelope.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidatePrompt(
    mut env: JNIEnv,
    _class: JClass,
    body: JString,
    registry_json: JString,
    root: JString,
) -> jstring {
    let (Some(body), Some(registry_json), Some(root)) = (
        get_string(&mut env, &body),
        get_string(&mut env, &registry_json),
        get_string(&mut env, &root),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_routes::validate_prompt(&body, &registry_json, Path::new(&root)),
    )
}

/// JNI: `RustBridge.nativeApiValidateTts(body, registryJson)` — envelope.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidateTts(
    mut env: JNIEnv,
    _class: JClass,
    body: JString,
    registry_json: JString,
) -> jstring {
    let (Some(body), Some(registry_json)) = (
        get_string(&mut env, &body),
        get_string(&mut env, &registry_json),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &api_routes::validate_tts(&body, &registry_json))
}

/// JNI: `RustBridge.nativeApiValidateTtsRecord(body, registryJson, nowMs)` — envelope.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidateTtsRecord(
    mut env: JNIEnv,
    _class: JClass,
    body: JString,
    registry_json: JString,
    now_ms: jlong,
) -> jstring {
    let (Some(body), Some(registry_json)) = (
        get_string(&mut env, &body),
        get_string(&mut env, &registry_json),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_routes::validate_tts_record(&body, &registry_json, now_ms),
    )
}

/// JNI: `RustBridge.nativeApiValidateStudio(body, registryJson, root)` — envelope.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidateStudio(
    mut env: JNIEnv,
    _class: JClass,
    body: JString,
    registry_json: JString,
    root: JString,
) -> jstring {
    let (Some(body), Some(registry_json), Some(root)) = (
        get_string(&mut env, &body),
        get_string(&mut env, &registry_json),
        get_string(&mut env, &root),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_routes::validate_studio(&body, &registry_json, Path::new(&root)),
    )
}

/// JNI: `RustBridge.nativeApiValidateNavigate(body, registryJson)` — envelope.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidateNavigate(
    mut env: JNIEnv,
    _class: JClass,
    body: JString,
    registry_json: JString,
) -> jstring {
    let (Some(body), Some(registry_json)) = (
        get_string(&mut env, &body),
        get_string(&mut env, &registry_json),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_routes::validate_navigate(&body, &registry_json),
    )
}

/// JNI: `RustBridge.nativeApiValidateFreeze(body, registryJson)` — envelope.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidateFreeze(
    mut env: JNIEnv,
    _class: JClass,
    body: JString,
    registry_json: JString,
) -> jstring {
    let (Some(body), Some(registry_json)) = (
        get_string(&mut env, &body),
        get_string(&mut env, &registry_json),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_routes::validate_freeze(&body, &registry_json),
    )
}

// ---------- ApiServer: balasan + GET ----------

/// JNI: `RustBridge.nativeApiOpenResponse(name, slot, visible, overlay, background)` — packed.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiOpenResponse(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    slot: jint,
    visible: jboolean,
    overlay: jboolean,
    background: jboolean,
) -> jstring {
    let Some(name) = get_string(&mut env, &name) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &pack_response(api_routes::open_response(
            &name,
            slot,
            visible != 0,
            overlay != 0,
            background != 0,
        )),
    )
}

/// JNI: `RustBridge.nativeApiNavigateResponse(name, slot, url, visible, overlay, background)` — packed.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiNavigateResponse(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    slot: jint,
    url: JString,
    visible: jboolean,
    overlay: jboolean,
    background: jboolean,
) -> jstring {
    let (Some(name), Some(url)) = (get_string(&mut env, &name), get_string(&mut env, &url)) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &pack_response(api_routes::navigate_response(
            &name,
            slot,
            &url,
            visible != 0,
            overlay != 0,
            background != 0,
        )),
    )
}

/// JNI: `RustBridge.nativeApiQueuedResponse(name, slot, visible, overlay, filesJson, background)` —
/// packed 202. filesJson: JSON array string atau null (rute /tts).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiQueuedResponse(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    slot: jint,
    visible: jboolean,
    overlay: jboolean,
    files_json: JString,
    background: jboolean,
) -> jstring {
    let Some(name) = get_string(&mut env, &name) else {
        return std::ptr::null_mut();
    };
    let files: Option<Vec<String>> =
        get_string_nullable(&mut env, &files_json).and_then(|s| serde_json::from_str(&s).ok());
    new_jstring(
        &mut env,
        &pack_response(api_routes::queued_response(
            &name,
            slot,
            visible != 0,
            overlay != 0,
            files.as_deref(),
            background != 0,
        )),
    )
}

/// JNI: `RustBridge.nativeApiTtsRecordResponse(slot, file, visible, overlay, background)` — packed 202.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiTtsRecordResponse(
    mut env: JNIEnv,
    _class: JClass,
    slot: jint,
    file: JString,
    visible: jboolean,
    overlay: jboolean,
    background: jboolean,
) -> jstring {
    let Some(file) = get_string(&mut env, &file) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &pack_response(api_routes::tts_record_response(
            slot,
            &file,
            visible != 0,
            overlay != 0,
            background != 0,
        )),
    )
}

/// JNI: `RustBridge.nativeApiStudioResponse(name, slot, action, visible, overlay, background)` — packed 202.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiStudioResponse(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    slot: jint,
    action: JString,
    visible: jboolean,
    overlay: jboolean,
    background: jboolean,
) -> jstring {
    let (Some(name), Some(action)) = (get_string(&mut env, &name), get_string(&mut env, &action))
    else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &pack_response(api_routes::studio_response(
            &name,
            slot,
            &action,
            visible != 0,
            overlay != 0,
            background != 0,
        )),
    )
}

/// JNI: `RustBridge.nativeApiFreezeResponse(slot, frozen)` — JSON body (200).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiFreezeResponse(
    mut env: JNIEnv,
    _class: JClass,
    slot: jint,
    frozen: jboolean,
) -> jstring {
    new_jstring(
        &mut env,
        &pack_response(api_routes::freeze_response(slot, frozen != 0)),
    )
}

/// JNI: `RustBridge.nativeApiPingJson(version, build)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiPingJson(
    mut env: JNIEnv,
    _class: JClass,
    version: JString,
    build: jlong,
) -> jstring {
    let Some(version) = get_string(&mut env, &version) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &api_routes::ping_json(&version, build))
}

/// JNI: `RustBridge.nativeApiGuardFieldsJson(guardStateJson, heartbeatMs, memAvailMb, memLow, nowMs)` —
/// guardStateJson boleh null.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiGuardFieldsJson(
    mut env: JNIEnv,
    _class: JClass,
    guard_state_json: JString,
    heartbeat_ms: jlong,
    mem_avail_mb: jlong,
    mem_low: jboolean,
    now_ms: jlong,
) -> jstring {
    let guard_state = get_string_nullable(&mut env, &guard_state_json);
    let v = api_routes::guard_fields_json(
        guard_state.as_deref(),
        heartbeat_ms,
        mem_avail_mb,
        mem_low != 0,
        now_ms,
    );
    new_jstring(&mut env, &v.to_string())
}

/// JNI: `RustBridge.nativeApiGuardJson(guardFieldsJson, fgsJson)` — fgsJson boleh null.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiGuardJson(
    mut env: JNIEnv,
    _class: JClass,
    guard_fields_json: JString,
    fgs_json: JString,
) -> jstring {
    let (Some(guard_fields_json), fgs_json) = (
        get_string(&mut env, &guard_fields_json),
        get_string_nullable(&mut env, &fgs_json),
    ) else {
        return std::ptr::null_mut();
    };
    let fields: serde_json::Value = match serde_json::from_str(&guard_fields_json) {
        Ok(v) => v,
        Err(_) => return std::ptr::null_mut(),
    };
    new_jstring(
        &mut env,
        &api_routes::guard_json(fields, fgs_json.as_deref()),
    )
}

/// JNI: `RustBridge.nativeApiStatusJson(version, build, overlay, liveIntervalMs, guardFieldsJson, spacesJson)` —
/// null bila salah satu JSON tidak bisa di-parse (fallback legacy).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiStatusJson(
    mut env: JNIEnv,
    _class: JClass,
    version: JString,
    build: jlong,
    overlay: jboolean,
    live_interval_ms: jlong,
    guard_fields_json: JString,
    spaces_json: JString,
) -> jstring {
    let (Some(version), Some(guard_fields_json), Some(spaces_json)) = (
        get_string(&mut env, &version),
        get_string(&mut env, &guard_fields_json),
        get_string(&mut env, &spaces_json),
    ) else {
        return std::ptr::null_mut();
    };
    let (Ok(fields), Ok(spaces)) = (
        serde_json::from_str::<serde_json::Value>(&guard_fields_json),
        serde_json::from_str::<serde_json::Value>(&spaces_json),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_routes::status_json(
            &version,
            build,
            overlay != 0,
            live_interval_ms,
            fields,
            spaces,
        ),
    )
}

/// JNI: `RustBridge.nativeApiSpacesJson(root, filesDir, registryJson, procsCsv, fgsJson, frozenCsv, nowMs)` —
/// fgsJson boleh null.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiSpacesJson(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    files_dir: JString,
    registry_json: JString,
    procs_csv: JString,
    fgs_json: JString,
    frozen_csv: JString,
    now_ms: jlong,
) -> jstring {
    let (Some(root), Some(files_dir), Some(registry_json), Some(procs_csv), Some(frozen_csv)) = (
        get_string(&mut env, &root),
        get_string(&mut env, &files_dir),
        get_string(&mut env, &registry_json),
        get_string(&mut env, &procs_csv),
        get_string(&mut env, &frozen_csv),
    ) else {
        return std::ptr::null_mut();
    };
    let fgs_json = get_string_nullable(&mut env, &fgs_json);
    let v = api_routes::spaces_json(
        Path::new(&root),
        Path::new(&files_dir),
        &registry_json,
        &procs_csv,
        fgs_json.as_deref(),
        &frozen_csv,
        now_ms,
    );
    new_jstring(&mut env, &v.to_string())
}

/// JNI: `RustBridge.nativeApiPageEnrich(content, nowMs)` — packed; content
/// boleh null (file tidak ada -> {"status":"none"}).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiPageEnrich(
    mut env: JNIEnv,
    _class: JClass,
    content: JString,
    now_ms: jlong,
) -> jstring {
    let content = get_string_nullable(&mut env, &content);
    new_jstring(
        &mut env,
        &pack_response(api_routes::page_enrich(content.as_deref(), now_ms)),
    )
}

/// JNI: `RustBridge.nativeApiStatusFileRead(content)` — packed; content
/// boleh null (file tidak ada -> {"status":"none"}).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiStatusFileRead(
    mut env: JNIEnv,
    _class: JClass,
    content: JString,
) -> jstring {
    let content = get_string_nullable(&mut env, &content);
    new_jstring(
        &mut env,
        &pack_response(api_routes::status_file_read(content.as_deref())),
    )
}

/// JNI: `RustBridge.nativeApiStatusFileNew(status, detail, updatedMs, file)` —
/// file boleh null (tts-record mengisinya).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiStatusFileNew(
    mut env: JNIEnv,
    _class: JClass,
    status: JString,
    detail: JString,
    updated_ms: jlong,
    file: JString,
) -> jstring {
    let (Some(status), Some(detail)) =
        (get_string(&mut env, &status), get_string(&mut env, &detail))
    else {
        return std::ptr::null_mut();
    };
    let file = get_string_nullable(&mut env, &file);
    new_jstring(
        &mut env,
        &api_routes::status_file_new(&status, &detail, updated_ms, file.as_deref()),
    )
}

/// JNI: `RustBridge.nativeApiFilesResponse(root, space, rel)` — packed.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiFilesResponse(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    space: JString,
    rel: JString,
) -> jstring {
    let (Some(root), Some(space), Some(rel)) = (
        get_string(&mut env, &root),
        get_string(&mut env, &space),
        get_string(&mut env, &rel),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &pack_response(api_routes::files_response(Path::new(&root), &space, &rel)),
    )
}

/// JNI: `RustBridge.nativeApiDownloadHead(root, space, rel)` — envelope
/// {"ok":true,"path":...,"size":...,"mime":...,"disposition":...} atau
/// {"ok":false,"code":404,"message":"file tidak ketemu"}.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiDownloadHead(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    space: JString,
    rel: JString,
) -> jstring {
    let (Some(root), Some(space), Some(rel)) = (
        get_string(&mut env, &root),
        get_string(&mut env, &space),
        get_string(&mut env, &rel),
    ) else {
        return std::ptr::null_mut();
    };
    let envelope = match api_routes::download_head(Path::new(&root), &space, &rel) {
        Ok(h) => serde_json::json!({
            "ok": true,
            "path": h.path.to_string_lossy(),
            "size": h.size,
            "mime": h.mime,
            "disposition": h.disposition,
        })
        .to_string(),
        Err(r) => api_routes::fail_envelope(r.status, &extract_error_message(&r.body)),
    };
    new_jstring(&mut env, &envelope)
}

/// JNI: `RustBridge.nativeApiThumbPath(root, suffix)` — path atau null.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiThumbPath(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    suffix: JString,
) -> jstring {
    let (Some(root), Some(suffix)) = (get_string(&mut env, &root), get_string(&mut env, &suffix))
    else {
        return std::ptr::null_mut();
    };
    match api_routes::thumb_path(Path::new(&root), &suffix) {
        Some(p) => new_jstring(&mut env, &p.to_string_lossy()),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeApiSanitizeRecordFileName(raw, slot, nowMs)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiSanitizeRecordFileName(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
    slot: jint,
    now_ms: jlong,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_routes::sanitize_record_file_name(&raw, slot, now_ms),
    )
}

/// JNI: `RustBridge.nativeApiWatchPickupFile(kind, suffix)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiWatchPickupFile(
    mut env: JNIEnv,
    _class: JClass,
    kind: JString,
    suffix: JString,
) -> jstring {
    let (Some(kind), Some(suffix)) = (get_string(&mut env, &kind), get_string(&mut env, &suffix))
    else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &api_routes::watch_pickup_file(&kind, &suffix))
}

/// JNI: `RustBridge.nativeApiWatchPickupReason(overlay)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiWatchPickupReason(
    mut env: JNIEnv,
    _class: JClass,
    overlay: jboolean,
) -> jstring {
    new_jstring(&mut env, api_routes::watch_pickup_reason(overlay != 0))
}

/// JNI: `RustBridge.nativeApiWatchPickupShouldFail(status, updated, queuedAt)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiWatchPickupShouldFail(
    mut env: JNIEnv,
    _class: JClass,
    status: JString,
    updated: jlong,
    queued_at: jlong,
) -> jboolean {
    let Some(status) = get_string(&mut env, &status) else {
        return 0;
    };
    api_routes::watch_pickup_should_fail(&status, updated, queued_at) as jboolean
}

/// JNI: `RustBridge.nativeApiSpaceColdReason()` — alasan Space mati
/// untuk tugas `visible:false` (v0.1.88).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiSpaceColdReason(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    new_jstring(&mut env, api_routes::space_cold_reason())
}

/// JNI: `RustBridge.nativeApiWatchPickupReasonBg()` — alasan
/// gagal-jujur watchPickup jalur background (v0.1.88).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiWatchPickupReasonBg(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    new_jstring(&mut env, api_routes::watch_pickup_reason_bg())
}

/// JNI: `RustBridge.nativeApiSpaceIsWarm(processAlive, lastAliveMs, nowMs)` (v0.1.88).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiSpaceIsWarm(
    _env: JNIEnv,
    _class: JClass,
    process_alive: jboolean,
    last_alive_ms: jlong,
    now_ms: jlong,
) -> jboolean {
    api_routes::space_is_warm(process_alive != 0, last_alive_ms, now_ms) as jboolean
}

/// JNI: `RustBridge.nativeApiLogLine(nowMs, method, path, status, remotePort)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiLogLine(
    mut env: JNIEnv,
    _class: JClass,
    now_ms: jlong,
    method: JString,
    path: JString,
    status: jint,
    remote_port: jlong,
) -> jstring {
    let (Some(method), Some(path)) = (get_string(&mut env, &method), get_string(&mut env, &path))
    else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_routes::api_log_line(now_ms, &method, &path, status, remote_port),
    )
}

/// JNI: `RustBridge.nativeApiLogShouldRotate(fileLen)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiLogShouldRotate(
    _env: JNIEnv,
    _class: JClass,
    file_len: jlong,
) -> jboolean {
    api_routes::api_log_should_rotate(file_len as u64) as jboolean
}

/// JNI: `RustBridge.nativeApiValidSchedule(schedule)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiValidSchedule(
    mut env: JNIEnv,
    _class: JClass,
    schedule: JString,
) -> jboolean {
    let Some(schedule) = get_string(&mut env, &schedule) else {
        return 0;
    };
    api_routes::valid_schedule(&schedule) as jboolean
}

// ---- Fase 3: guard anti-kill + watchdog (profile-core guard) ----
// Format JSON di batas JNI (lihat guard.rs):
// - proses: `[{"name":"<pkg>:<suffix>","importance":100}]`.
// - nama proses: `["<pkg>:<suffix>", ...]`.
// - service: `[{"class_name":"...","foreground":true}]`.
// - registry: JSON array entri slot_registry (lihat `loadJson`).
// - antrean revive: `[1, 2]`; watermark: `{"<suffix>": <shed_ms>}`.
// Fungsi yang mengembalikan String mengembalikan null bila argumen
// wajib bukan string (fallback legacy di Kotlin); JSON isi yang
// gagal di-parse diperlakukan sebagai kosong (seperti `?: emptyList`
// di Kotlin) — lihat guard.rs per fungsi.

/// JNI: `RustBridge.nativeGuardIsAppVisible(procsJson, packageName)` —
/// probe `ApiService.isAppVisible` (daftar proses null -> Kotlin
/// kembalikan true tanpa memanggil ini).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardIsAppVisible(
    mut env: JNIEnv,
    _class: JClass,
    procs_json: JString,
    package_name: JString,
) -> jboolean {
    let (Some(procs_json), Some(package_name)) = (
        get_string(&mut env, &procs_json),
        get_string(&mut env, &package_name),
    ) else {
        return 0;
    };
    let procs = guard::parse_procs(&procs_json);
    guard::is_app_visible(&procs, &package_name) as jboolean
}

/// JNI: `RustBridge.nativeGuardLiveSpaceSuffixes(processNamesJson, packageName)` —
/// JSON array suffix Space yang prosesnya hidup (terurut, tanpa duplikat).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardLiveSpaceSuffixes(
    mut env: JNIEnv,
    _class: JClass,
    process_names_json: JString,
    package_name: JString,
) -> jstring {
    let (Some(process_names_json), Some(package_name)) = (
        get_string(&mut env, &process_names_json),
        get_string(&mut env, &package_name),
    ) else {
        return std::ptr::null_mut();
    };
    let names = guard::parse_process_names(&process_names_json);
    let out = guard::live_space_suffixes(&names, &package_name);
    new_jstring(
        &mut env,
        &serde_json::to_string(&out).unwrap_or_else(|_| "[]".to_string()),
    )
}

/// JNI: `RustBridge.nativeGuardPromoteAll(visible, apiEnabled, guardOn, processNamesJson, packageName, registryJson)` —
/// keputusan `GuardPromoter.promoteAll` sebagai JSON
/// `{"promote_api":bool,"promote_guard":bool,"keepalive":[{"suffix","name"}],"clear_flag":bool}`.
/// null bila argumen wajib bukan string.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardPromoteAll(
    mut env: JNIEnv,
    _class: JClass,
    visible: jboolean,
    api_enabled: jboolean,
    guard_on: jboolean,
    process_names_json: JString,
    package_name: JString,
    registry_json: JString,
) -> jstring {
    let (Some(process_names_json), Some(package_name), Some(registry_json)) = (
        get_string(&mut env, &process_names_json),
        get_string(&mut env, &package_name),
        get_string(&mut env, &registry_json),
    ) else {
        return std::ptr::null_mut();
    };
    let names = guard::parse_process_names(&process_names_json);
    let registry = guard::parse_registry(&registry_json);
    let d = guard::promote_all_decision(
        visible != 0,
        api_enabled != 0,
        guard_on != 0,
        &names,
        &package_name,
        &registry,
    );
    let keepalive: Vec<serde_json::Value> = d
        .keepalive
        .iter()
        .map(|(suffix, name)| serde_json::json!({"suffix": suffix, "name": name}))
        .collect();
    new_jstring(
        &mut env,
        &serde_json::json!({
            "promote_api": d.promote_api,
            "promote_guard": d.promote_guard,
            "keepalive": keepalive,
            "clear_flag": d.clear_flag,
        })
        .to_string(),
    )
}

/// JNI: `RustBridge.nativeGuardPickShed(availMb, lowMemory, procsJson, packageName, registryJson, filesDir, rootDir)` —
/// slot korban shed, atau -1 bila RAM aman / tidak ada yang bisa di-shed.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardPickShed(
    mut env: JNIEnv,
    _class: JClass,
    avail_mb: jlong,
    low_memory: jboolean,
    procs_json: JString,
    package_name: JString,
    registry_json: JString,
    files_dir: JString,
    root_dir: JString,
) -> jint {
    let (
        Some(procs_json),
        Some(package_name),
        Some(registry_json),
        Some(files_dir),
        Some(root_dir),
    ) = (
        get_string(&mut env, &procs_json),
        get_string(&mut env, &package_name),
        get_string(&mut env, &registry_json),
        get_string(&mut env, &files_dir),
        get_string(&mut env, &root_dir),
    )
    else {
        return -1;
    };
    let procs = guard::parse_procs(&procs_json);
    let registry = guard::parse_registry(&registry_json);
    guard::pick_shed_victim(
        &guard::MemState {
            avail_mb,
            low_memory: low_memory != 0,
        },
        &procs,
        &package_name,
        &registry,
        Path::new(&files_dir),
        Path::new(&root_dir),
    )
}

/// JNI: `RustBridge.nativeGuardRevive(apiAlive, lowMemory, availMb, procsJson, packageName, registryJson, filesDir, reviveQueueJson)` —
/// keputusan `reviveDeadSpaces` sebagai JSON
/// `{"queue":[slot],"revive":[slot],"held":null|"api-dead"|"ram"|"foreign"}`.
/// null bila argumen wajib bukan string.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardRevive(
    mut env: JNIEnv,
    _class: JClass,
    api_alive: jboolean,
    low_memory: jboolean,
    avail_mb: jlong,
    procs_json: JString,
    package_name: JString,
    registry_json: JString,
    files_dir: JString,
    revive_queue_json: JString,
) -> jstring {
    let (
        Some(procs_json),
        Some(package_name),
        Some(registry_json),
        Some(files_dir),
        Some(revive_queue_json),
    ) = (
        get_string(&mut env, &procs_json),
        get_string(&mut env, &package_name),
        get_string(&mut env, &registry_json),
        get_string(&mut env, &files_dir),
        get_string(&mut env, &revive_queue_json),
    )
    else {
        return std::ptr::null_mut();
    };
    let procs = guard::parse_procs(&procs_json);
    let registry = guard::parse_registry(&registry_json);
    let queue = guard::parse_revive_queue(&revive_queue_json);
    let d = guard::revive_decision(
        api_alive != 0,
        &guard::MemState {
            avail_mb,
            low_memory: low_memory != 0,
        },
        &procs,
        &package_name,
        &registry,
        Path::new(&files_dir),
        &queue,
    );
    new_jstring(
        &mut env,
        &serde_json::json!({
            "queue": d.queue,
            "revive": d.revive,
            "held": d.held,
        })
        .to_string(),
    )
}

/// JNI: `RustBridge.nativeGuardForegroundServiceMap(servicesJson)` —
/// objek JSON suffix -> bool (`WatchdogGuardService.foregroundServiceMap`).
/// null bila argumen bukan string.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardForegroundServiceMap(
    mut env: JNIEnv,
    _class: JClass,
    services_json: JString,
) -> jstring {
    let Some(services_json) = get_string(&mut env, &services_json) else {
        return std::ptr::null_mut();
    };
    let services = guard::parse_services(&services_json);
    let m = guard::foreground_service_map(&services);
    new_jstring(&mut env, &m.to_string())
}

/// JNI: `RustBridge.nativeGuardWriteState(filesDir, nowMs, shedCount, lastShedMs, shedConfirmedCount, shedRefusedCount, reviveQueueJson, reviveCount, lastReviveMs, lastConfirmedJson, fgsJson)` —
/// tulis heartbeat + guard-state.json atomik (seperti
/// `WatchdogGuardService.writeGuardState`); tanpa nilai balik —
/// semua error I/O ditelan diam.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardWriteState(
    mut env: JNIEnv,
    _class: JClass,
    files_dir: JString,
    now_ms: jlong,
    shed_count: jint,
    last_shed_ms: jlong,
    shed_confirmed_count: jint,
    shed_refused_count: jint,
    revive_queue_json: JString,
    revive_count: jint,
    last_revive_ms: jlong,
    last_confirmed_json: JString,
    fgs_json: JString,
) {
    let (Some(files_dir), Some(revive_queue_json), Some(last_confirmed_json), Some(fgs_json)) = (
        get_string(&mut env, &files_dir),
        get_string(&mut env, &revive_queue_json),
        get_string(&mut env, &last_confirmed_json),
        get_string(&mut env, &fgs_json),
    ) else {
        return;
    };
    let counters = guard::GuardCounters {
        shed_count: shed_count as i64,
        last_shed_ms,
        shed_confirmed_count: shed_confirmed_count as i64,
        shed_refused_count: shed_refused_count as i64,
        revive_count: revive_count as i64,
        last_revive_ms,
        last_confirmed_shed_ms: guard::parse_watermark(&last_confirmed_json),
    };
    let queue = guard::parse_revive_queue(&revive_queue_json);
    guard::write_guard_state(
        Path::new(&files_dir),
        now_ms,
        &counters,
        &queue,
        Some(&fgs_json),
        Some(&last_confirmed_json),
    );
}

/// JNI: `RustBridge.nativeGuardRestoreCounters(filesDir)` — penghitung
/// dari guard-state.json sebagai JSON
/// `{"shed_count":N,"last_shed_ms":N,"shed_confirmed_count":N,"shed_refused_count":N,"revive_count":N,"last_revive_ms":N,"last_confirmed_shed_ms":{...}}`;
/// file tidak ada / rusak -> semua nol.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardRestoreCounters(
    mut env: JNIEnv,
    _class: JClass,
    files_dir: JString,
) -> jstring {
    let Some(files_dir) = get_string(&mut env, &files_dir) else {
        return std::ptr::null_mut();
    };
    let c = guard::restore_guard_counters(Path::new(&files_dir));
    new_jstring(
        &mut env,
        &serde_json::json!({
            "shed_count": c.shed_count,
            "last_shed_ms": c.last_shed_ms,
            "shed_confirmed_count": c.shed_confirmed_count,
            "shed_refused_count": c.shed_refused_count,
            "revive_count": c.revive_count,
            "last_revive_ms": c.last_revive_ms,
            "last_confirmed_shed_ms": c.last_confirmed_shed_ms,
        })
        .to_string(),
    )
}

/// JNI: `RustBridge.nativeGuardConsumeShedMarkers(filesDir, watermarkJson)` —
/// konsumsi marker shed sebagai JSON
/// `{"shed_delta":N,"last_shed_ms":N,"confirmed_delta":N,"refused_delta":N,"watermark":{...}}`.
/// null bila argumen wajib bukan string.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardConsumeShedMarkers(
    mut env: JNIEnv,
    _class: JClass,
    files_dir: JString,
    watermark_json: JString,
) -> jstring {
    let (Some(files_dir), Some(watermark_json)) = (
        get_string(&mut env, &files_dir),
        get_string(&mut env, &watermark_json),
    ) else {
        return std::ptr::null_mut();
    };
    let watermark = guard::parse_watermark(&watermark_json);
    let out = guard::consume_shed_markers(Path::new(&files_dir), &watermark);
    new_jstring(
        &mut env,
        &serde_json::json!({
            "shed_delta": out.shed_delta,
            "last_shed_ms": out.last_shed_ms,
            "confirmed_delta": out.confirmed_delta,
            "refused_delta": out.refused_delta,
            "watermark": out.watermark,
        })
        .to_string(),
    )
}

/// JNI: `RustBridge.nativeGuardShedPendingJson(slot, nowMs)` — JSON marker
/// shed pending (`sendShedBroadcast`).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardShedPendingJson(
    mut env: JNIEnv,
    _class: JClass,
    slot: jint,
    now_ms: jlong,
) -> jstring {
    new_jstring(&mut env, &guard::shed_pending_marker_json(slot, now_ms))
}

/// JNI: `RustBridge.nativeGuardShedRefusedJson(slot, nowMs, reason)` — JSON
/// marker penolakan shed (`writeShedRefusedMarker`).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardShedRefusedJson(
    mut env: JNIEnv,
    _class: JClass,
    slot: jint,
    now_ms: jlong,
    reason: JString,
) -> jstring {
    let Some(reason) = get_string(&mut env, &reason) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &guard::shed_refused_marker_json(slot, now_ms, &reason),
    )
}

/// JNI: `RustBridge.nativeGuardNotifIdForSuffix(suffix)` — ID notifikasi
/// KeepAlive (1101..1110, lain 1100).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardNotifIdForSuffix(
    mut env: JNIEnv,
    _class: JClass,
    suffix: JString,
) -> jint {
    let Some(suffix) = get_string(&mut env, &suffix) else {
        return 1100;
    };
    guard::notif_id_for_suffix(&suffix)
}

/// JNI: `RustBridge.nativeGuardSuffixFromServiceClass(className)` — suffix
/// dari nama kelas service; null bila tidak dikenal.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardSuffixFromServiceClass(
    mut env: JNIEnv,
    _class: JClass,
    class_name: JString,
) -> jstring {
    let Some(class_name) = get_string(&mut env, &class_name) else {
        return std::ptr::null_mut();
    };
    match guard::suffix_from_service_class(&class_name) {
        Some(s) => new_jstring(&mut env, &s),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeGuardSlotForSuffix(suffix)` — slot dari suffix;
/// -1 bila tidak dikenal.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeGuardSlotForSuffix(
    mut env: JNIEnv,
    _class: JClass,
    suffix: JString,
) -> jint {
    let Some(suffix) = get_string(&mut env, &suffix) else {
        return -1;
    };
    guard::slot_for_suffix(&suffix).unwrap_or(-1)
}

// ---- Fase 4: eksekutor prompt/TTS/Studio (profile-core executor + executor_js) ----
// Logika murni BrowserActivity.kt ke Rust; Kotlin jadi delegasi tipis
// dengan fallback ke implementasi Kotlin lama bila native gagal.
// Format packed di batas JNI (lihat executor.rs / executor_js.rs):
// - builder JS: String penuh, null bila argumen wajib bukan string
//   (Kotlin: NPE di batas -> catch Throwable -> legacy*).
// - pasangan (code, detail): "<code>\n<detail>".
// - PromptSend: "<code>|<occ>|<turns>".
// - TtsDiagnose: JSON {"decision","taCount","modelText","taLabels","urlPath"}.
// - parse_schedule: "ok|<date>|<time>" / "err|<pesan>".
// - record_gate: "<verdict>|<detail>".
// - blob_diag_update: JSON keadaan (masuk JSON, keluar JSON).
// - parse_page_snapshot / parse_studio_dashboard: JSON hasil, null bila
//   field kurang (Kotlin: abaikan / retry seperti sebelumnya).
// WebView, evaluasi JS, dispatchTouchEvent/tap, dan efek samping Android
// TETAP di Kotlin — Rust hanya memutuskan + membangun string.
use jni::objects::JByteArray;
use jni::sys::jdouble;
use profile_core::{executor, executor_js};

/// Ambil byte[] Java; null / gagal -> vec kosong.
fn get_bytes(env: &mut JNIEnv, arr: &JByteArray) -> Vec<u8> {
    if arr.as_raw().is_null() {
        return Vec::new();
    }
    env.convert_byte_array(arr).unwrap_or_default()
}

/// Format packed pasangan: `"<a>\n<b>"`.
fn pack_pair(a: &str, b: &str) -> String {
    format!("{}\n{}", a, b)
}

macro_rules! jni_str1 {
    ($name:ident, $arg:ident, $call:expr) => {
        #[no_mangle]
        pub extern "system" fn $name(mut env: JNIEnv, _class: JClass, $arg: JString) -> jstring {
            let Some($arg) = get_string(&mut env, &$arg) else {
                return std::ptr::null_mut();
            };
            new_jstring(&mut env, &$call)
        }
    };
}

macro_rules! jni_str0 {
    ($name:ident, $call:expr) => {
        #[no_mangle]
        pub extern "system" fn $name(mut env: JNIEnv, _class: JClass) -> jstring {
            new_jstring(&mut env, &$call)
        }
    };
}

// JNI: `RustBridge.nativeExecutorPageSnapshotJs()` — JS snapshot halaman.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorPageSnapshotJs,
    executor_js::page_snapshot_js()
);

// JNI: `RustBridge.nativeExecutorPromptProject(project)` — JS buka project.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorPromptProject,
    project,
    executor_js::prompt_project_js(&project)
);

// JNI: `RustBridge.nativeExecutorPromptPickProject(project)` — JS klik nama project.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorPromptPickProject,
    project,
    executor_js::prompt_pick_project_js(&project)
);

// JNI: `RustBridge.nativeExecutorPromptProjectUrl()` — JS baca URL project.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorPromptProjectUrl,
    executor_js::prompt_project_url_js()
);

// JNI: `RustBridge.nativeExecutorPromptDiagnose()` — JS diagnose composer.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorPromptDiagnose,
    executor_js::prompt_diagnose_js()
);

// JNI: `RustBridge.nativeExecutorPromptAttachMenuItem()` — JS item menu attach.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorPromptAttachMenuItem,
    executor_js::prompt_attach_menu_item_js()
);

// JNI: `RustBridge.nativeExecutorPromptAttachButton()` — JS tombol attach.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorPromptAttachButton,
    executor_js::prompt_attach_button_js()
);

// JNI: `RustBridge.nativeExecutorPromptCheckAttached(namesJson)` — JS cek chip lampiran.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorPromptCheckAttached,
    names_json,
    executor_js::prompt_check_attached_js(&names_json)
);

// JNI: `RustBridge.nativeExecutorPromptFill(text)` — JS isi kolom chat.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorPromptFill,
    text,
    executor_js::prompt_fill_js(&text)
);

// JNI: `RustBridge.nativeExecutorPromptFillVerify(text)` — JS verifikasi isi kolom.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorPromptFillVerify,
    text,
    executor_js::prompt_fill_verify_js(&text)
);

// JNI: `RustBridge.nativeExecutorPromptSend(text)` — JS klik Send + sidik jari.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorPromptSend,
    text,
    executor_js::prompt_send_js(&text)
);

/// JNI: `RustBridge.nativeExecutorPromptVerifySend(text, occBefore, turnsBefore)` — JS verifikasi kirim.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorPromptVerifySend(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
    occ_before: jlong,
    turns_before: jlong,
) -> jstring {
    let Some(text) = get_string(&mut env, &text) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &executor_js::prompt_verify_send_js(&text, occ_before, turns_before),
    )
}

// JNI: `RustBridge.nativeExecutorTtsDiagnose()` — JS diagnose halaman TTS.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsDiagnose,
    executor_js::tts_diagnose_js()
);

// JNI: `RustBridge.nativeExecutorTtsModelFlow()` — JS alur pilih model (Run settings).
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsModelFlow,
    executor_js::tts_model_flow_js()
);

// JNI: `RustBridge.nativeExecutorTtsPickModelCard(model)` — JS klik kartu model.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsPickModelCard,
    model,
    executor_js::tts_pick_model_card_js(&model)
);

// JNI: `RustBridge.nativeExecutorTtsPickModelEntry(model)` — JS klik entri model di menu.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsPickModelEntry,
    model,
    executor_js::tts_pick_model_entry_js(&model)
);

// JNI: `RustBridge.nativeExecutorTtsAutoOpenPanel()` — JS probe panel Run settings (v0.1.87).
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsAutoOpenPanel,
    executor_js::tts_auto_open_panel_js()
);

// JNI: `RustBridge.nativeExecutorTtsAutoOpenPicker()` — JS probe Model selection (v0.1.87).
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsAutoOpenPicker,
    executor_js::tts_auto_open_picker_js()
);

// JNI: `RustBridge.nativeExecutorTtsCreateDialog()` — JS klik "Create new dialog".
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsCreateDialog,
    executor_js::tts_create_dialog_js()
);

// JNI: `RustBridge.nativeExecutorTtsDumpInventory()` — JS dump inventaris halaman TTS.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsDumpInventory,
    executor_js::tts_dump_inventory_js()
);

// JNI: `RustBridge.nativeExecutorTtsDumpMenu()` — JS dump isi menu.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsDumpMenu,
    executor_js::tts_dump_menu_js()
);

// JNI: `RustBridge.nativeExecutorTtsClickStyle(probe)` — JS klik tombol Style.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsClickStyle,
    probe,
    executor_js::tts_click_style_js(&probe)
);

// JNI: `RustBridge.nativeExecutorTtsStyleButtonLabel(probe)` — JS baca label tombol Style.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsStyleButtonLabel,
    probe,
    executor_js::tts_style_button_label_js(&probe)
);

// JNI: `RustBridge.nativeExecutorTtsDumpButtons()` — JS dump label tombol.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsDumpButtons,
    executor_js::tts_dump_buttons_js()
);

// JNI: `RustBridge.nativeExecutorTtsStyleValue()` — JS baca nilai kolom Style.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsStyleValue,
    executor_js::tts_style_value_js()
);

// JNI: `RustBridge.nativeExecutorTtsStyleFieldFind()` — JS cari kolom Style.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsStyleFieldFind,
    executor_js::tts_style_field_find_js()
);

/// JNI: `RustBridge.nativeExecutorTtsFill(role, text)` — JS isi kolom TTS (voice/script).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorTtsFill(
    mut env: JNIEnv,
    _class: JClass,
    role: JString,
    text: JString,
) -> jstring {
    let (Some(role), Some(text)) = (get_string(&mut env, &role), get_string(&mut env, &text))
    else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &executor_js::tts_fill_js(&role, &text))
}

// JNI: `RustBridge.nativeExecutorTtsClickStyleField()` — JS klik kotak Style.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsClickStyleField,
    executor_js::tts_click_style_field_js()
);

// JNI: `RustBridge.nativeExecutorTtsStyleFieldRect()` — JS rect kotak Style.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsStyleFieldRect,
    executor_js::tts_style_field_rect_js()
);

// JNI: `RustBridge.nativeExecutorTtsStyleFieldState()` — JS state kotak Style.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsStyleFieldState,
    executor_js::tts_style_field_state_js()
);

// JNI: `RustBridge.nativeExecutorTtsDumpStyle()` — JS dump anatomi kolom Style.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsDumpStyle,
    executor_js::tts_dump_style_js()
);

// JNI: `RustBridge.nativeExecutorTtsCloseSpeakerSheet()` — JS tutup sheet Speaker.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsCloseSpeakerSheet,
    executor_js::tts_close_speaker_sheet_js()
);

// JNI: `RustBridge.nativeExecutorTtsDownloadButtonRect()` — JS rect tombol Download.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsDownloadButtonRect,
    executor_js::tts_download_button_rect_js()
);

// JNI: `RustBridge.nativeExecutorTtsSpeaker()` — JS baca speaker aktif.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsSpeaker,
    executor_js::tts_speaker_js()
);

// JNI: `RustBridge.nativeExecutorTtsPickSpeaker(name)` — JS pilih speaker.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsPickSpeaker,
    name,
    executor_js::tts_pick_speaker_js(&name)
);

// JNI: `RustBridge.nativeExecutorTtsRun()` — JS klik Run.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsRun,
    executor_js::tts_run_js()
);

// JNI: `RustBridge.nativeExecutorTtsDone()` — JS cek VO selesai (dl|ready).
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorTtsDone,
    executor_js::tts_done_js()
);

// JNI: `RustBridge.nativeExecutorDirectRecord(fileName)` — JS rekam langsung /tts-record.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorDirectRecord,
    file_name,
    executor_js::direct_record_js(&file_name)
);

/// JNI: `RustBridge.nativeExecutorStudioButton(mode, labelsJson, dialogScope)` — JS klik tombol Studio.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorStudioButton(
    mut env: JNIEnv,
    _class: JClass,
    mode: JString,
    labels_json: JString,
    dialog_scope: jboolean,
) -> jstring {
    let (Some(mode), Some(labels_json)) = (
        get_string(&mut env, &mode),
        get_string(&mut env, &labels_json),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &executor_js::studio_button_js(&mode, &labels_json, dialog_scope != 0),
    )
}

/// JNI: `RustBridge.nativeExecutorStudioRadio(labelsJson, dialogScope)` — JS klik radio Studio.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorStudioRadio(
    mut env: JNIEnv,
    _class: JClass,
    labels_json: JString,
    dialog_scope: jboolean,
) -> jstring {
    let Some(labels_json) = get_string(&mut env, &labels_json) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &executor_js::studio_radio_js(&labels_json, dialog_scope != 0),
    )
}

/// JNI: `RustBridge.nativeExecutorStudioFill(role, text)` — JS isi kolom Studio.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorStudioFill(
    mut env: JNIEnv,
    _class: JClass,
    role: JString,
    text: JString,
) -> jstring {
    let (Some(role), Some(text)) = (get_string(&mut env, &role), get_string(&mut env, &text))
    else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &executor_js::studio_fill_js(&role, &text))
}

// JNI: `RustBridge.nativeExecutorStudioDump()` — JS dump kontrol Studio.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioDump,
    executor_js::studio_dump_js()
);

// JNI: `RustBridge.nativeExecutorStudioDashboard()` — JS urai dasbor Studio.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioDashboard,
    executor_js::studio_dashboard_js()
);

// JNI: `RustBridge.nativeExecutorStudioDashboardReady()` — JS cek dasbor siap.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioDashboardReady,
    executor_js::studio_dashboard_ready_js()
);

// JNI: `RustBridge.nativeExecutorStudioInterstitial()` — JS probe interstitial Studio.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioInterstitial,
    executor_js::studio_interstitial_js()
);

// JNI: `RustBridge.nativeExecutorStudioDashboardAppeared()` — JS cek dasbor muncul.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioDashboardAppeared,
    executor_js::studio_dashboard_appeared_js()
);

// JNI: `RustBridge.nativeExecutorStudioCreateProbe(labelsJson)` — JS probe tombol Create.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioCreateProbe,
    labels_json,
    executor_js::studio_create_probe_js(&labels_json)
);

// JNI: `RustBridge.nativeExecutorStudioVideos()` — JS daftar Content Studio.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioVideos,
    executor_js::studio_videos_js()
);

// JNI: `RustBridge.nativeExecutorStudioUploadDiagnose()` — JS diagnose upload Studio.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioUploadDiagnose,
    executor_js::studio_upload_diagnose_js()
);

// JNI: `RustBridge.nativeExecutorStudioCreateMenuOpen()` — JS cek menu Create kebuka.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioCreateMenuOpen,
    executor_js::studio_create_menu_open_js()
);

// JNI: `RustBridge.nativeExecutorStudioUploadMenuGone()` — JS cek menu upload hilang.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioUploadMenuGone,
    executor_js::studio_upload_menu_gone_js()
);

// JNI: `RustBridge.nativeExecutorStudioGoContentHref()` — JS href menu Content.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioGoContentHref,
    executor_js::studio_go_content_href_js()
);

// JNI: `RustBridge.nativeExecutorStudioGoContentVerify()` — JS verifikasi halaman Content.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioGoContentVerify,
    executor_js::studio_go_content_verify_js()
);

// JNI: `RustBridge.nativeExecutorStudioSelectFiles(labelsJson)` — JS rect tombol Select files.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioSelectFiles,
    labels_json,
    executor_js::studio_select_files_js(&labels_json)
);

// JNI: `RustBridge.nativeExecutorStudioWaitDialog(fileName)` — JS tunggu dialog upload.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioWaitDialog,
    file_name,
    executor_js::studio_wait_dialog_js(&file_name)
);

// JNI: `RustBridge.nativeExecutorStudioWaitDialogDiag()` — JS diag dialog upload.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioWaitDialogDiag,
    executor_js::studio_wait_dialog_diag_js()
);

// JNI: `RustBridge.nativeExecutorStudioProcessing()` — JS progres pemrosesan video.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioProcessing,
    executor_js::studio_processing_js()
);

// JNI: `RustBridge.nativeExecutorStudioNextVerify(step)` — JS verifikasi langkah Next.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioNextVerify,
    step,
    executor_js::studio_next_verify_js(&step)
);

// JNI: `RustBridge.nativeExecutorStudioNextEnabled()` — JS cek tombol Next aktif.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioNextEnabled,
    executor_js::studio_next_enabled_js()
);

// JNI: `RustBridge.nativeExecutorStudioClickPublishVerify()` — JS verifikasi klik Publish.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioClickPublishVerify,
    executor_js::studio_click_publish_verify_js()
);

// JNI: `RustBridge.nativeExecutorStudioVerifyUploadCheck()` — JS verifikasi upload di Content.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioVerifyUploadCheck,
    executor_js::studio_verify_upload_check_js()
);

// JNI: `RustBridge.nativeExecutorStudioEvidenceDiag()` — JS diag bukti gagal Studio.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorStudioEvidenceDiag,
    executor_js::studio_evidence_diag_js()
);

// JNI: `RustBridge.nativeExecutorBlobCore()` — JS inti penangkap blob.
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorBlobCore,
    executor_js::blob_core_js()
);

// JNI: `RustBridge.nativeExecutorBlobTrap(core)` — JS perangkap iframe (CORE dikutip JSON).
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorBlobTrap,
    core,
    executor_js::blob_trap_js(&core)
);

// JNI: `RustBridge.nativeExecutorBlobInjectScript()` — core + trap (skrip injeksi blob).
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorBlobInjectScript,
    executor_js::blob_inject_script()
);

// JNI: `RustBridge.nativeExecutorDownloadBlob(url)` — JS unduh blob + fallback rekam.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorDownloadBlob,
    url,
    executor_js::download_blob_js(&url)
);

// JNI: `RustBridge.nativeExecutorDownloadHttp()` — JS unduh http(s) via
// WebView + jembatan SenzHttp (template statis, URL lewat __senzDlUrl).
jni_str0!(
    Java_id_senzspace_RustBridge_nativeExecutorDownloadHttp,
    executor_js::download_http_js()
);

// JNI: `RustBridge.nativeExecutorJsonQuote(s)` — kutip JSON ala org.json.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorJsonQuote,
    s,
    executor::json_quote(&s)
);

/// JNI: `RustBridge.nativeExecutorJsonStringArray(itemsJson)` — JSON array
/// string -> `["a","b"]` (org.json); null bila JSON tidak bisa di-parse.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorJsonStringArray(
    mut env: JNIEnv,
    _class: JClass,
    items_json: JString,
) -> jstring {
    let Some(items_json) = get_string(&mut env, &items_json) else {
        return std::ptr::null_mut();
    };
    let items: Vec<String> = match serde_json::from_str(&items_json) {
        Ok(v) => v,
        Err(_) => return std::ptr::null_mut(),
    };
    let refs: Vec<&str> = items.iter().map(|s| s.as_str()).collect();
    new_jstring(&mut env, &executor::json_string_array(&refs))
}

/// JNI: `RustBridge.nativeExecutorRecordGate(captured, duration, chunks, bytes, verdict)` —
/// lapis kedua gate rekam v0.1.86 §7. Balik "<verdict>|<detail>".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorRecordGate(
    mut env: JNIEnv,
    _class: JClass,
    captured_sec: jdouble,
    duration_sec: jdouble,
    chunks: jlong,
    bytes: jlong,
    verdict: JString,
) -> jstring {
    let Some(verdict) = get_string(&mut env, &verdict) else {
        return std::ptr::null_mut();
    };
    let g = executor::record_gate(captured_sec, duration_sec, chunks, bytes, &verdict);
    new_jstring(&mut env, &format!("{}|{}", g.effective_verdict, g.detail))
}

/// JNI: `RustBridge.nativeExecutorRecordGateOk(captured, duration, bytes, ended, wall)` —
/// gate `ok` onstop JS directRecordJs (durasi >= 0,5 dtk, v0.1.86 §7).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorRecordGateOk(
    _env: JNIEnv,
    _class: JClass,
    captured_sec: jdouble,
    duration_sec: jdouble,
    bytes: jlong,
    ended: jboolean,
    wall_sec: jdouble,
) -> jboolean {
    executor::record_gate_ok(captured_sec, duration_sec, bytes, ended != 0, wall_sec) as jboolean
}

// JNI: `RustBridge.nativeExecutorRecordFailMessage(reason)` — pesan gagal rekam.
jni_str1!(
    Java_id_senzspace_RustBridge_nativeExecutorRecordFailMessage,
    reason,
    executor::record_fail_message(&reason)
);

/// JNI: `RustBridge.nativeExecutorParseFallbackDuration(s)` — durasi detik (rusak -> 60).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorParseFallbackDuration(
    mut env: JNIEnv,
    _class: JClass,
    s: JString,
) -> jlong {
    let Some(s) = get_string(&mut env, &s) else {
        return 60;
    };
    executor::parse_fallback_duration(&s)
}

/// JNI: `RustBridge.nativeExecutorFallbackWaitMs(durationSec)` — tenggat tunggu file blob.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorFallbackWaitMs(
    _env: JNIEnv,
    _class: JClass,
    duration_sec: jlong,
) -> jlong {
    executor::fallback_wait_ms(duration_sec)
}

/// JNI: `RustBridge.nativeExecutorTtsWatchdogBudgetMs(editorFound)` — anggaran watchdog TTS.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorTtsWatchdogBudgetMs(
    _env: JNIEnv,
    _class: JClass,
    editor_found: jboolean,
) -> jlong {
    executor::tts_watchdog_budget_ms(editor_found != 0)
}

/// JNI: `RustBridge.nativeExecutorLooksLikeText(bytes)` — >= 95% byte printable.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorLooksLikeText(
    mut env: JNIEnv,
    _class: JClass,
    bytes: JByteArray,
) -> jboolean {
    let b = get_bytes(&mut env, &bytes);
    executor::looks_like_text(&b) as jboolean
}

/// JNI: `RustBridge.nativeExecutorSniffExtension(bytes)` — ekstensi dari magic bytes; null bila tidak dikenal.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorSniffExtension(
    mut env: JNIEnv,
    _class: JClass,
    bytes: JByteArray,
) -> jstring {
    let b = get_bytes(&mut env, &bytes);
    match executor::sniff_extension(&b) {
        Some(e) => new_jstring(&mut env, e),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeExecutorFixExtension(name, bytes)` — perbaiki ekstensi file unduhan.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorFixExtension(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    bytes: JByteArray,
) -> jstring {
    let Some(name) = get_string(&mut env, &name) else {
        return std::ptr::null_mut();
    };
    let b = get_bytes(&mut env, &bytes);
    new_jstring(&mut env, &executor::fix_extension(&name, &b))
}

/// JNI: `RustBridge.nativeExecutorParseSchedule(schedule)` — "ok|<date>|<time>" / "err|<pesan>".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorParseSchedule(
    mut env: JNIEnv,
    _class: JClass,
    schedule: JString,
) -> jstring {
    let Some(schedule) = get_string(&mut env, &schedule) else {
        return std::ptr::null_mut();
    };
    match executor::parse_schedule(&schedule) {
        Ok((date, time)) => new_jstring(&mut env, &format!("ok|{}|{}", date, time)),
        Err(e) => new_jstring(&mut env, &format!("err|{}", e)),
    }
}

/// JNI: `RustBridge.nativeExecutorScheduleDateText(datePart, uiLang)` — teks tanggal Studio.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorScheduleDateText(
    mut env: JNIEnv,
    _class: JClass,
    date_part: JString,
    ui_lang: JString,
) -> jstring {
    let (Some(date_part), Some(ui_lang)) = (
        get_string(&mut env, &date_part),
        get_string(&mut env, &ui_lang),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &executor::schedule_date_text(&date_part, &ui_lang),
    )
}

/// JNI: `RustBridge.nativeExecutorScheduleDateOk(dateVal, day, month, dateText)` — verifikasi baca-balik tanggal.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorScheduleDateOk(
    mut env: JNIEnv,
    _class: JClass,
    date_val: JString,
    day: jlong,
    month: jlong,
    date_text: JString,
) -> jboolean {
    let (Some(date_val), Some(date_text)) = (
        get_string(&mut env, &date_val),
        get_string(&mut env, &date_text),
    ) else {
        return 0;
    };
    executor::schedule_date_ok(&date_val, day, month, &date_text) as jboolean
}

/// JNI: `RustBridge.nativeExecutorScheduleTime12h(timePart)` — "HH:MM" -> "h:MM AM/PM"; null bila tidak bisa diurai.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorScheduleTime12h(
    mut env: JNIEnv,
    _class: JClass,
    time_part: JString,
) -> jstring {
    let Some(time_part) = get_string(&mut env, &time_part) else {
        return std::ptr::null_mut();
    };
    match executor::schedule_time_12h(&time_part) {
        Some(t) => new_jstring(&mut env, &t),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeExecutorExtractStudioChannelId(url)` — channel id dari URL dasbor; null bila tidak ada.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorExtractStudioChannelId(
    mut env: JNIEnv,
    _class: JClass,
    url: JString,
) -> jstring {
    let Some(url) = get_string(&mut env, &url) else {
        return std::ptr::null_mut();
    };
    match executor::extract_studio_channel_id(&url) {
        Some(id) => new_jstring(&mut env, &id),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeExecutorParsePageSnapshot(raw)` — JSON api-page; null bila field < 11.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorParsePageSnapshot(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    match executor::parse_page_snapshot(&raw) {
        Some(s) => new_jstring(&mut env, &executor::page_snapshot_json(&s)),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeExecutorParseStudioDashboard(raw)` — JSON data dasbor; null bila field < 5.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorParseStudioDashboard(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    match executor::parse_studio_dashboard(&raw) {
        Some(d) => new_jstring(&mut env, &executor::studio_dashboard_json(&d)),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeExecutorParseStudioVideos(raw)` — JSON {"videos":[...]}.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorParseStudioVideos(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    let videos = executor::parse_studio_videos(&raw);
    new_jstring(&mut env, &executor::studio_videos_json(&videos))
}

/// JNI: `RustBridge.nativeExecutorFindVideoId(rowsText, title)` — id video (cocok judul persis); null bila tidak ada.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorFindVideoId(
    mut env: JNIEnv,
    _class: JClass,
    rows_text: JString,
    title: JString,
) -> jstring {
    let (Some(rows_text), Some(title)) = (
        get_string(&mut env, &rows_text),
        get_string(&mut env, &title),
    ) else {
        return std::ptr::null_mut();
    };
    match executor::find_video_id(&rows_text, &title) {
        Some(id) => new_jstring(&mut env, &id),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeExecutorClassifyPromptFill(raw)` — "<code>\n<detail>".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorClassifyPromptFill(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    let (code, detail) = executor::classify_prompt_fill(&raw);
    new_jstring(&mut env, &pack_pair(&code, &detail))
}

/// JNI: `RustBridge.nativeExecutorClassifyPromptFillVerify(raw)` — "<code>\n<detail>".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorClassifyPromptFillVerify(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    let (code, detail) = executor::classify_prompt_fill_verify(&raw);
    new_jstring(&mut env, &pack_pair(&code, &detail))
}

/// JNI: `RustBridge.nativeExecutorClassifyPromptSend(raw)` — "<code>|<occ>|<turns>".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorClassifyPromptSend(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    let s = executor::classify_prompt_send(&raw);
    new_jstring(
        &mut env,
        &format!("{}|{}|{}", s.code, s.occ_before, s.turns_before),
    )
}

/// JNI: `RustBridge.nativeExecutorPromptVerifySendDecision(raw, triesLeft)` — ok/retry/fail_*.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorPromptVerifySendDecision(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
    tries_left: jlong,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        executor::prompt_verify_send_decision(&raw, tries_left),
    )
}

/// JNI: `RustBridge.nativeExecutorPromptDiagnoseDecision(raw, triesLeft)` — "<decision>\n<labels>".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorPromptDiagnoseDecision(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
    tries_left: jlong,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    let (decision, labels) = executor::prompt_diagnose_decision(&raw, tries_left);
    new_jstring(&mut env, &pack_pair(&decision, &labels))
}

/// JNI: `RustBridge.nativeExecutorTtsDiagnoseDecision(raw, triesLeft)` — JSON TtsDiagnose.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorTtsDiagnoseDecision(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
    tries_left: jlong,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    let d = executor::tts_diagnose_decision(&raw, tries_left);
    new_jstring(
        &mut env,
        &format!(
            "{{\"decision\":{},\"taCount\":{},\"modelText\":{},\"taLabels\":{},\"urlPath\":{}}}",
            executor::json_quote(&d.decision),
            d.ta_count,
            executor::json_quote(&d.model_text),
            executor::json_quote(&d.ta_labels),
            executor::json_quote(&d.url_path),
        ),
    )
}

/// JNI: `RustBridge.nativeExecutorStudioUploadDiagnoseDecision(raw, triesLeft)` — "<decision>\n<lang>".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorStudioUploadDiagnoseDecision(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
    tries_left: jlong,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    let (decision, lang) = executor::studio_upload_diagnose_decision(&raw, tries_left);
    new_jstring(&mut env, &pack_pair(&decision, &lang))
}

/// JNI: `RustBridge.nativeExecutorWaitTtsDoneDecision(raw, triesLeft)` — ready/retry/fail.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorWaitTtsDoneDecision(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
    tries_left: jlong,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, executor::wait_tts_done_decision(&raw, tries_left))
}

/// JNI: `RustBridge.nativeExecutorStudioNextEnabledDecision(raw, triesLeft)` — click/retry/fail_*.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorStudioNextEnabledDecision(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
    tries_left: jlong,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        executor::studio_next_enabled_decision(&raw, tries_left),
    )
}

/// JNI: `RustBridge.nativeExecutorStudioProcessingDecision(raw, triesLeft)` — "<decision>\n<pct>".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorStudioProcessingDecision(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
    tries_left: jlong,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    let (decision, pct) = executor::studio_processing_decision(&raw, tries_left);
    new_jstring(&mut env, &pack_pair(&decision, &pct))
}

/// JNI: `RustBridge.nativeExecutorStudioWaitDialogDecision(raw, chooserServed, selectClicked, triesLeft)` — tap_select/wait/fill_title/fail_*.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorStudioWaitDialogDecision(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
    chooser_served: jboolean,
    select_clicked: jboolean,
    tries_left: jlong,
) -> jstring {
    let Some(raw) = get_string(&mut env, &raw) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        executor::studio_wait_dialog_decision(
            &raw,
            chooser_served != 0,
            select_clicked != 0,
            tries_left,
        ),
    )
}

/// JNI: `RustBridge.nativeExecutorBlobDiagUpdate(stateJson, info)` — JSON keadaan diag blob baru.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorBlobDiagUpdate(
    mut env: JNIEnv,
    _class: JClass,
    state_json: JString,
    info: JString,
) -> jstring {
    let (Some(state_json), Some(info)) = (
        get_string(&mut env, &state_json),
        get_string(&mut env, &info),
    ) else {
        return std::ptr::null_mut();
    };
    let state = executor::blob_diag_parse(&state_json);
    let next = executor::blob_diag_update(&state, &info);
    new_jstring(&mut env, &executor::blob_diag_json(&next))
}

/// JNI: `RustBridge.nativeExecutorKeyCodeFor(ch)` — KeyEvent per karakter; -1 bila tidak didukung.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorKeyCodeFor(
    mut env: JNIEnv,
    _class: JClass,
    ch: JString,
) -> jint {
    let Some(ch) = get_string(&mut env, &ch) else {
        return -1;
    };
    match ch.chars().next() {
        Some(c) => executor::key_code_for(c),
        None => -1,
    }
}

/// JNI: `RustBridge.nativeExecutorTtsDirectRecordFileName(millis, tzOffsetMin)` — "Generated Audio <MMMM d, yyyy - h:mma>".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeExecutorTtsDirectRecordFileName(
    mut env: JNIEnv,
    _class: JClass,
    millis: jlong,
    tz_offset_min: jlong,
) -> jstring {
    new_jstring(
        &mut env,
        &executor::tts_direct_record_file_name(millis, tz_offset_min),
    )
}

// ---- Fase 6: logika/state UI (profile-core ui_nav/ui_lock/ui_files/ui_settings/ui_launcher) ----

use profile_core::{ui_files, ui_launcher, ui_lock, ui_nav, ui_settings};

/// String nullable dari JNI: null Java -> None; gagal baca -> None.
fn opt_jstring(env: &mut JNIEnv, s: &JString) -> Option<String> {
    if s.as_raw().is_null() {
        return None;
    }
    get_string(env, s)
}

/// String wajib dari JNI: null Java / gagal baca -> None (pemanggil
/// mengembalikan null ke Kotlin -> fallback `legacy*`).
fn req_jstring(env: &mut JNIEnv, s: &JString) -> Option<String> {
    if s.as_raw().is_null() {
        return None;
    }
    get_string(env, s)
}

/// Limit Space dari JNI: null ATAU "" -> None (Kotlin tidak pernah
/// mengirim "" — pemetaan defensif).
fn opt_limit(env: &mut JNIEnv, s: &JString) -> Option<String> {
    opt_jstring(env, s).filter(|v| !v.is_empty())
}

fn jbool(b: bool) -> jboolean {
    if b {
        1
    } else {
        0
    }
}

// ---- ui_nav: Beranda + BrowserActivity ----

/// JNI: `RustBridge.nativeUiNavStatusText(limit, frozen, loggedIn)` — "teks\nkode".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavStatusText(
    mut env: JNIEnv,
    _class: JClass,
    limit: JString,
    frozen: jboolean,
    logged_in: jboolean,
) -> jstring {
    let limit_opt = opt_limit(&mut env, &limit);
    let out = ui_nav::space_status_text_owned(limit_opt.as_deref(), frozen != 0, logged_in != 0);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeUiNavAgeText(ageSec)` — "baru saja" / "N dtk lalu" / "N mnt lalu".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavAgeText(
    mut env: JNIEnv,
    _class: JClass,
    age_sec: jlong,
) -> jstring {
    new_jstring(&mut env, &ui_nav::age_text(age_sec))
}

/// JNI: `RustBridge.nativeUiNavTileDecision(...)` — keputusan satu tile live.
/// `live` kosong bila `hasLive` false (tiga ms diabaikan).
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavTileDecision(
    mut env: JNIEnv,
    _class: JClass,
    limit: JString,
    frozen: jboolean,
    logged_in: jboolean,
    has_live: jboolean,
    live_alive_ms: jlong,
    live_dom_ms: jlong,
    live_pixels_ms: jlong,
    now_ms: jlong,
    thumb_mod_ms: jlong,
    site: JString,
    file_count: jlong,
) -> jstring {
    let limit_opt = opt_limit(&mut env, &limit);
    let site = match req_jstring(&mut env, &site) {
        Some(s) => s,
        None => return std::ptr::null_mut(),
    };
    let live = if has_live != 0 {
        Some((live_alive_ms, live_dom_ms, live_pixels_ms))
    } else {
        None
    };
    let out = ui_nav::tile_decision(
        limit_opt.as_deref(),
        frozen != 0,
        logged_in != 0,
        live,
        now_ms,
        thumb_mod_ms,
        &site,
        file_count,
    );
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeUiNavDashboardSubtitle(total, live, loggedIn)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavDashboardSubtitle(
    mut env: JNIEnv,
    _class: JClass,
    total: jlong,
    live: jlong,
    logged_in: jlong,
) -> jstring {
    new_jstring(
        &mut env,
        &ui_nav::dashboard_subtitle(total, live, logged_in),
    )
}

/// JNI: `RustBridge.nativeUiNavJsonEscape(s)` — escape minimal MainActivity.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavJsonEscape(
    mut env: JNIEnv,
    _class: JClass,
    s: JString,
) -> jstring {
    let s = match req_jstring(&mut env, &s) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, &ui_nav::json_escape_minimal(&s))
}

/// JNI: `RustBridge.nativeUiNavCoerceInterval(rawMs)` — clamp 1000..10000.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavCoerceInterval(
    _env: JNIEnv,
    _class: JClass,
    raw_ms: jlong,
) -> jlong {
    ui_nav::coerce_live_interval(raw_ms)
}

/// JNI: `RustBridge.nativeUiNavLiveStatusMayWrite(nowMs, lastWriteMs)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavLiveStatusMayWrite(
    _env: JNIEnv,
    _class: JClass,
    now_ms: jlong,
    last_write_ms: jlong,
) -> jboolean {
    jbool(ui_nav::live_status_may_write(now_ms, last_write_ms))
}

/// JNI: `RustBridge.nativeUiNavStatusJsonMayWrite(nowMs, lastWriteMs, lastJson, newJson)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavStatusJsonMayWrite(
    mut env: JNIEnv,
    _class: JClass,
    now_ms: jlong,
    last_write_ms: jlong,
    last_json: JString,
    new_json: JString,
) -> jboolean {
    let last = opt_jstring(&mut env, &last_json);
    let new = match req_jstring(&mut env, &new_json) {
        Some(v) => v,
        None => return 0,
    };
    jbool(ui_nav::status_json_may_write(
        now_ms,
        last_write_ms,
        last.as_deref(),
        &new,
    ))
}

/// JNI: `RustBridge.nativeUiNavBuildStatusJson(spacesPacked, nowMs)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavBuildStatusJson(
    mut env: JNIEnv,
    _class: JClass,
    spaces_packed: JString,
    now_ms: jlong,
) -> jstring {
    let packed = match req_jstring(&mut env, &spaces_packed) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, &ui_nav::build_status_json(&packed, now_ms))
}

/// JNI: `RustBridge.nativeUiNavThumbGate(...)` — gerbang tangkap thumbnail.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavThumbGate(
    _env: JNIEnv,
    _class: JClass,
    frozen: jboolean,
    generating: jboolean,
    now_ms: jlong,
    last_dom_ms: jlong,
    last_capture_ms: jlong,
    width: jlong,
    height: jlong,
    content_height: jlong,
) -> jboolean {
    jbool(ui_nav::thumb_capture_gate(
        frozen != 0,
        generating != 0,
        now_ms,
        last_dom_ms,
        last_capture_ms,
        width,
        height,
        content_height,
    ))
}

/// JNI: `RustBridge.nativeUiNavClearGuard(expected, actual)` — pengaman clear.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavClearGuard(
    mut env: JNIEnv,
    _class: JClass,
    expected: JString,
    actual: JString,
) -> jboolean {
    let expected_opt = opt_jstring(&mut env, &expected);
    let actual = match req_jstring(&mut env, &actual) {
        Some(v) => v,
        None => return 0,
    };
    jbool(ui_nav::clear_suffix_guard(
        expected_opt.as_deref(),
        &actual,
    ))
}

/// JNI: `RustBridge.nativeUiNavSwitchPool(spacesPacked, selfSlot)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavSwitchPool(
    mut env: JNIEnv,
    _class: JClass,
    spaces_packed: JString,
    self_slot: jlong,
) -> jstring {
    let packed = match req_jstring(&mut env, &spaces_packed) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, &ui_nav::switch_pool(&packed, self_slot))
}

/// JNI: `RustBridge.nativeUiNavDownloadBlobGate(fileName, count)` — "ok"|"invalid_name"|"too_many".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavDownloadBlobGate(
    mut env: JNIEnv,
    _class: JClass,
    file_name: JString,
    count: jlong,
) -> jstring {
    let name = match req_jstring(&mut env, &file_name) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, ui_nav::download_blob_gate(&name, count))
}

/// JNI: `RustBridge.nativeUiNavDownloadBlobSizeOk(bytesLen)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavDownloadBlobSizeOk(
    _env: JNIEnv,
    _class: JClass,
    bytes_len: jlong,
) -> jboolean {
    jbool(ui_nav::download_blob_size_ok(bytes_len))
}

/// JNI: `RustBridge.nativeUiNavDownloadMetaGate(cdName)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavDownloadMetaGate(
    mut env: JNIEnv,
    _class: JClass,
    cd_name: JString,
) -> jboolean {
    let name = match req_jstring(&mut env, &cd_name) {
        Some(v) => v,
        None => return 0,
    };
    jbool(ui_nav::download_meta_gate(&name))
}

/// JNI: `RustBridge.nativeUiNavNameValid(name)` — nama tidak kosong sesudah trim.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiNavNameValid(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
) -> jboolean {
    let name = match req_jstring(&mut env, &name) {
        Some(v) => v,
        None => return 0,
    };
    jbool(ui_nav::name_valid(&name))
}

// ---- ui_lock: layar kunci PIN ----

/// JNI: `RustBridge.nativeUiLockStepText(mode, step)` — "judul\nsubjudul".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLockStepText(
    mut env: JNIEnv,
    _class: JClass,
    mode: JString,
    step: jint,
) -> jstring {
    let mode = match req_jstring(&mut env, &mode) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, &ui_lock::step_text(&mode, step))
}

/// JNI: `RustBridge.nativeUiLockDotsText(len)` — "●  ●  ○  ○".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLockDotsText(
    mut env: JNIEnv,
    _class: JClass,
    len: jint,
) -> jstring {
    new_jstring(&mut env, &ui_lock::dots_text(len.max(0) as usize))
}

/// JNI: `RustBridge.nativeUiLockKeypadStep(entered, key)` — "entered_baru|complete(0|1)".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLockKeypadStep(
    mut env: JNIEnv,
    _class: JClass,
    entered: JString,
    key: JString,
) -> jstring {
    let entered = match req_jstring(&mut env, &entered) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let key = match req_jstring(&mut env, &key) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let (next, done) = ui_lock::keypad_step(&entered, &key);
    new_jstring(&mut env, &format!("{}|{}", next, if done { 1 } else { 0 }))
}

/// JNI: `RustBridge.nativeUiLockPinComplete(...)` — "aksi|step|error|toast".
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLockPinComplete(
    mut env: JNIEnv,
    _class: JClass,
    mode: JString,
    step: jint,
    entered: JString,
    first_pin: JString,
    verify_ok: jboolean,
    fail_n: jint,
    fail_lockout: jboolean,
) -> jstring {
    let mode = match req_jstring(&mut env, &mode) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let entered = match req_jstring(&mut env, &entered) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let first_pin = match req_jstring(&mut env, &first_pin) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let out = ui_lock::pin_complete(
        &mode,
        step,
        &entered,
        &first_pin,
        verify_ok != 0,
        fail_n,
        fail_lockout != 0,
    );
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeUiLockTickText(remainingMs)` — "Jeda N detik — coba lagi nanti".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLockTickText(
    mut env: JNIEnv,
    _class: JClass,
    remaining_ms: jlong,
) -> jstring {
    new_jstring(&mut env, &ui_lock::lockout_tick_text(remaining_ms))
}

/// JNI: `RustBridge.nativeUiLockBiometricVisible(mode, available)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLockBiometricVisible(
    mut env: JNIEnv,
    _class: JClass,
    mode: JString,
    available: jboolean,
) -> jboolean {
    let mode = match req_jstring(&mut env, &mode) {
        Some(v) => v,
        None => return 0,
    };
    jbool(ui_lock::biometric_visible(&mode, available != 0))
}

/// JNI: `RustBridge.nativeUiLockBiometricAuto(mode, available, lockedOut)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLockBiometricAuto(
    mut env: JNIEnv,
    _class: JClass,
    mode: JString,
    available: jboolean,
    locked_out: jboolean,
) -> jboolean {
    let mode = match req_jstring(&mut env, &mode) {
        Some(v) => v,
        None => return 0,
    };
    jbool(ui_lock::biometric_auto(
        &mode,
        available != 0,
        locked_out != 0,
    ))
}

// ---- ui_files: File Manager + File Viewer + tambah Space ----

/// JNI: `RustBridge.nativeUiFilesSortLabel(mode)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesSortLabel(
    mut env: JNIEnv,
    _class: JClass,
    mode: JString,
) -> jstring {
    let mode = match req_jstring(&mut env, &mode) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, ui_files::sort_label(&mode))
}

/// JNI: `RustBridge.nativeUiFilesSortMenu()` — "kunci|label" per baris.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesSortMenu(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    new_jstring(&mut env, ui_files::sort_menu())
}

/// JNI: `RustBridge.nativeUiFilesEntryMenu(isFolder, ext)` — label per baris.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesEntryMenu(
    mut env: JNIEnv,
    _class: JClass,
    is_folder: jboolean,
    ext: JString,
) -> jstring {
    let ext = match req_jstring(&mut env, &ext) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, &ui_files::entry_menu(is_folder != 0, &ext))
}

/// JNI: `RustBridge.nativeUiFilesVisibleOrder(entriesPacked, showHidden, query, sortMode)` — indeks dipisah koma.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesVisibleOrder(
    mut env: JNIEnv,
    _class: JClass,
    entries_packed: JString,
    show_hidden: jboolean,
    query: JString,
    sort_mode: JString,
) -> jstring {
    let packed = match req_jstring(&mut env, &entries_packed) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let query = match req_jstring(&mut env, &query) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let sort_mode = match req_jstring(&mut env, &sort_mode) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(
        &mut env,
        &ui_files::visible_order(&packed, show_hidden != 0, &query, &sort_mode),
    )
}

/// JNI: `RustBridge.nativeUiFilesBreadcrumb(namesPacked)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesBreadcrumb(
    mut env: JNIEnv,
    _class: JClass,
    names_packed: JString,
) -> jstring {
    let packed = match req_jstring(&mut env, &names_packed) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, &ui_files::breadcrumb(&packed))
}

/// JNI: `RustBridge.nativeUiFilesPasteVisible(clipboardCount, inFolder)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesPasteVisible(
    _env: JNIEnv,
    _class: JClass,
    clipboard_count: jlong,
    in_folder: jboolean,
) -> jboolean {
    jbool(ui_files::paste_visible(clipboard_count, in_folder != 0))
}

/// JNI: `RustBridge.nativeUiFilesActionBar(count)` — "tampil(0|1)|teks".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesActionBar(
    mut env: JNIEnv,
    _class: JClass,
    count: jlong,
) -> jstring {
    new_jstring(&mut env, &ui_files::action_bar(count))
}

/// JNI: `RustBridge.nativeUiFilesBackAction(selected, depth)` — "clear"|"up"|"back".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesBackAction(
    mut env: JNIEnv,
    _class: JClass,
    selected: jlong,
    depth: jlong,
) -> jstring {
    new_jstring(&mut env, ui_files::back_action(selected, depth))
}

/// JNI: `RustBridge.nativeUiFilesInvertSelection(visiblePacked, selectedPacked)` — nama dipisah baris.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesInvertSelection(
    mut env: JNIEnv,
    _class: JClass,
    visible_packed: JString,
    selected_packed: JString,
) -> jstring {
    let visible = match req_jstring(&mut env, &visible_packed) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let selected = match req_jstring(&mut env, &selected_packed) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, &ui_files::invert_selection(&visible, &selected))
}

/// JNI: `RustBridge.nativeUiFilesSensitiveTop(root, file)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesSensitiveTop(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
    file: JString,
) -> jboolean {
    let root = match req_jstring(&mut env, &root) {
        Some(v) => v,
        None => return 0,
    };
    let file = match req_jstring(&mut env, &file) {
        Some(v) => v,
        None => return 0,
    };
    jbool(ui_files::sensitive_top(&root, &file))
}

/// JNI: `RustBridge.nativeUiFilesShareCheck(itemsPacked)` — "err_folder"|"err_log"|"ok_single"|"ok_multi".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesShareCheck(
    mut env: JNIEnv,
    _class: JClass,
    items_packed: JString,
) -> jstring {
    let packed = match req_jstring(&mut env, &items_packed) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, ui_files::share_check(&packed))
}

/// JNI: `RustBridge.nativeUiFilesExportHasSensitive(itemsPacked)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesExportHasSensitive(
    mut env: JNIEnv,
    _class: JClass,
    items_packed: JString,
) -> jboolean {
    let packed = match req_jstring(&mut env, &items_packed) {
        Some(v) => v,
        None => return 0,
    };
    jbool(ui_files::export_has_sensitive(&packed))
}

/// JNI: `RustBridge.nativeUiFilesPickSizeOk(size)` — <= 100 MB.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesPickSizeOk(
    _env: JNIEnv,
    _class: JClass,
    size: jlong,
) -> jboolean {
    jbool(ui_files::pick_size_ok(size))
}

/// JNI: `RustBridge.nativeUiFilesClipboardToast(count, cut)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesClipboardToast(
    mut env: JNIEnv,
    _class: JClass,
    count: jlong,
    cut: jboolean,
) -> jstring {
    new_jstring(
        &mut env,
        &ui_files::clipboard_toast(count, cut != 0),
    )
}

/// JNI: `RustBridge.nativeUiFilesDeleteTitle(count)` — "Hapus N item?".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesDeleteTitle(
    mut env: JNIEnv,
    _class: JClass,
    count: jlong,
) -> jstring {
    new_jstring(&mut env, &ui_files::delete_title(count))
}

/// JNI: `RustBridge.nativeUiFilesMoveTitle(count)` — "Pindah N item ke…".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesMoveTitle(
    mut env: JNIEnv,
    _class: JClass,
    count: jlong,
) -> jstring {
    new_jstring(&mut env, &ui_files::move_title(count))
}

/// JNI: `RustBridge.nativeUiFilesNewFolderTitle(dir)` — "Buat folder di \"...\"".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesNewFolderTitle(
    mut env: JNIEnv,
    _class: JClass,
    dir: JString,
) -> jstring {
    let dir = match req_jstring(&mut env, &dir) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, &ui_files::new_folder_title(&dir))
}

/// JNI: `RustBridge.nativeUiFilesViewerKind(ext)` — "image"|"text"|"video"|"unsupported".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesViewerKind(
    mut env: JNIEnv,
    _class: JClass,
    ext: JString,
) -> jstring {
    let ext = match req_jstring(&mut env, &ext) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, ui_files::viewer_kind(&ext))
}

/// JNI: `RustBridge.nativeUiFilesImageSample(maxSide)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesImageSample(
    _env: JNIEnv,
    _class: JClass,
    max_side: jlong,
) -> jlong {
    ui_files::image_sample(max_side)
}

/// JNI: `RustBridge.nativeUiFilesTextTooBig(len)` — > 512 KB.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesTextTooBig(
    _env: JNIEnv,
    _class: JClass,
    len: jlong,
) -> jboolean {
    jbool(ui_files::text_too_big(len))
}

/// JNI: `RustBridge.nativeUiFilesTextBigMessage(sizeText)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesTextBigMessage(
    mut env: JNIEnv,
    _class: JClass,
    size_text: JString,
) -> jstring {
    let size_text = match req_jstring(&mut env, &size_text) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, &ui_files::text_big_message(&size_text))
}

/// JNI: `RustBridge.nativeUiFilesDetailsText(...)` — isi dialog Detail.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesDetailsText(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    is_dir: jboolean,
    mime: JString,
    size_text: JString,
    total_text: JString,
    files: jlong,
    folders: jlong,
    date_text: JString,
    rel: JString,
) -> jstring {
    let name = match req_jstring(&mut env, &name) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let mime = match req_jstring(&mut env, &mime) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let size_text = match req_jstring(&mut env, &size_text) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let total_text = match req_jstring(&mut env, &total_text) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let date_text = match req_jstring(&mut env, &date_text) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let rel = match req_jstring(&mut env, &rel) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let out = ui_files::details_text(
        &name,
        is_dir != 0,
        &mime,
        &size_text,
        &total_text,
        files,
        folders,
        &date_text,
        &rel,
    );
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeUiFilesAddSpaceValidate(name, selectedSite, customUrl)` — "ok|url"|"err|pesan".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiFilesAddSpaceValidate(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    selected_site: JString,
    custom_url: JString,
) -> jstring {
    let name = match req_jstring(&mut env, &name) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let selected_site = match req_jstring(&mut env, &selected_site) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let custom_url = match req_jstring(&mut env, &custom_url) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(
        &mut env,
        &ui_files::add_space_validate(&name, &selected_site, &custom_url),
    )
}

// ---- ui_settings: Pengaturan ----

/// JNI: `RustBridge.nativeUiSettingsIntervalLabel(ms)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiSettingsIntervalLabel(
    mut env: JNIEnv,
    _class: JClass,
    ms: jlong,
) -> jstring {
    new_jstring(&mut env, ui_settings::interval_label(ms))
}

/// JNI: `RustBridge.nativeUiSettingsIntervalOptions()` — "label|nilai" per baris.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiSettingsIntervalOptions(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    new_jstring(&mut env, ui_settings::interval_options())
}

/// JNI: `RustBridge.nativeUiSettingsIntervalChecked(currentMs)` — indeks 0..2.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiSettingsIntervalChecked(
    _env: JNIEnv,
    _class: JClass,
    current_ms: jlong,
) -> jint {
    ui_settings::interval_checked(current_ms)
}

/// JNI: `RustBridge.nativeUiSettingsBatteryText(ignored)` — "teks|warna".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiSettingsBatteryText(
    mut env: JNIEnv,
    _class: JClass,
    ignored: jboolean,
) -> jstring {
    let (text, color) = ui_settings::battery_text(ignored != 0);
    new_jstring(&mut env, &format!("{}|{}", text, color))
}

/// JNI: `RustBridge.nativeUiSettingsGuardToast(checked)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiSettingsGuardToast(
    mut env: JNIEnv,
    _class: JClass,
    checked: jboolean,
) -> jstring {
    new_jstring(&mut env, ui_settings::guard_toast(checked != 0))
}

/// JNI: `RustBridge.nativeUiSettingsRefreshDecision(...)` — keputusan refresh tampilan.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiSettingsRefreshDecision(
    mut env: JNIEnv,
    _class: JClass,
    lock_enabled: jboolean,
    guard_enabled: jboolean,
    interval_ms: jlong,
    battery_ignored: jboolean,
    api_enabled: jboolean,
    show_hidden: jboolean,
) -> jstring {
    let out = ui_settings::refresh_decision(
        lock_enabled != 0,
        guard_enabled != 0,
        interval_ms,
        battery_ignored != 0,
        api_enabled != 0,
        show_hidden != 0,
    );
    new_jstring(&mut env, &out)
}

// ---- ui_launcher: peluncur + dialog pilih Space ----

/// JNI: `RustBridge.nativeUiLauncherPlan(presentBits)` — "flags|extra,extra,...".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLauncherPlan(
    mut env: JNIEnv,
    _class: JClass,
    present_bits: jint,
) -> jstring {
    new_jstring(
        &mut env,
        &ui_launcher::launcher_plan(present_bits as u32),
    )
}

/// JNI: `RustBridge.nativeUiLauncherPickerStatus(limit, frozen, loggedIn)` — "teks|warna".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLauncherPickerStatus(
    mut env: JNIEnv,
    _class: JClass,
    limit: JString,
    frozen: jboolean,
    logged_in: jboolean,
) -> jstring {
    let limit_opt = opt_limit(&mut env, &limit);
    let out = ui_launcher::picker_status(limit_opt.as_deref(), frozen != 0, logged_in != 0);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeUiLauncherPickerIsLive(frozen, thumbAgeMs)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLauncherPickerIsLive(
    _env: JNIEnv,
    _class: JClass,
    frozen: jboolean,
    thumb_age_ms: jlong,
) -> jboolean {
    jbool(ui_launcher::picker_is_live(frozen != 0, thumb_age_ms))
}

/// JNI: `RustBridge.nativeUiLauncherPickerLiveOnly(spacesPacked, excludeSuffix, livePacked)` — slot dipisah koma.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLauncherPickerLiveOnly(
    mut env: JNIEnv,
    _class: JClass,
    spaces_packed: JString,
    exclude_suffix: JString,
    live_packed: JString,
) -> jstring {
    let spaces = match req_jstring(&mut env, &spaces_packed) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let exclude = match req_jstring(&mut env, &exclude_suffix) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    let live = match req_jstring(&mut env, &live_packed) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(
        &mut env,
        &ui_launcher::picker_live_only(&spaces, &exclude, &live),
    )
}

/// JNI: `RustBridge.nativeUiLauncherDisplayUrl(url)` — buang skema.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeUiLauncherDisplayUrl(
    mut env: JNIEnv,
    _class: JClass,
    url: JString,
) -> jstring {
    let url = match req_jstring(&mut env, &url) {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    new_jstring(&mut env, ui_launcher::display_url(&url))
}

// ---- Fase 7: orchestrator / api_dispatch / bridge ----

use profile_core::{adapter, api_dispatch, bridge, effects, orchestrator};

// ---- orchestrator ----

/// JNI: `RustBridge.nativeOrchPromptDiagnose(decision, labels, has_files, tries_left)` — `orchestrator::prompt_diagnose`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchPromptDiagnose(
    mut env: JNIEnv,
    _class: JClass,
    decision: JString, labels: JString, has_files: jboolean, tries_left: jlong,
) -> jstring {
    let Some(decision) = get_string(&mut env, &decision) else {
        return std::ptr::null_mut();
    };
    let Some(labels) = get_string(&mut env, &labels) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::prompt_diagnose(&decision, &labels, has_files != 0, tries_left);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchPromptFill(code, detail)` — `orchestrator::prompt_fill`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchPromptFill(
    mut env: JNIEnv,
    _class: JClass,
    code: JString, detail: JString,
) -> jstring {
    let Some(code) = get_string(&mut env, &code) else {
        return std::ptr::null_mut();
    };
    let Some(detail) = get_string(&mut env, &detail) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::prompt_fill(&code, &detail);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchPromptFillVerify(code, detail)` — `orchestrator::prompt_fill_verify`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchPromptFillVerify(
    mut env: JNIEnv,
    _class: JClass,
    code: JString, detail: JString,
) -> jstring {
    let Some(code) = get_string(&mut env, &code) else {
        return std::ptr::null_mut();
    };
    let Some(detail) = get_string(&mut env, &detail) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::prompt_fill_verify(&code, &detail);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchPromptSend(code)` — `orchestrator::prompt_send`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchPromptSend(
    mut env: JNIEnv,
    _class: JClass,
    code: JString,
) -> jstring {
    let Some(code) = get_string(&mut env, &code) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::prompt_send(&code);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchPromptVerifySend(decision, tries_left)` — `orchestrator::prompt_verify_send`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchPromptVerifySend(
    mut env: JNIEnv,
    _class: JClass,
    decision: JString, tries_left: jlong,
) -> jstring {
    let Some(decision) = get_string(&mut env, &decision) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::prompt_verify_send(&decision, tries_left);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeProgramPromptNext(state_json, event_json)` —
/// satu langkah program prompt (`effects::prompt_next`); kembalikan
/// `{"state":{...},"effects":[...]}`. Null bila string masuk gagal dibaca.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeProgramPromptNext(
    mut env: JNIEnv,
    _class: JClass,
    state: JString, event: JString,
) -> jstring {
    let Some(state) = get_string(&mut env, &state) else {
        return std::ptr::null_mut();
    };
    let Some(event) = get_string(&mut env, &event) else {
        return std::ptr::null_mut();
    };
    let out = effects::prompt_next(&state, &event);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeProgramTtsNext(state_json, event_json)` —
/// satu langkah program TTS (`effects::tts_next`); kembalikan
/// `{"state":{...},"effects":[...]}`. Null bila string masuk gagal dibaca.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeProgramTtsNext(
    mut env: JNIEnv,
    _class: JClass,
    state: JString, event: JString,
) -> jstring {
    let Some(state) = get_string(&mut env, &state) else {
        return std::ptr::null_mut();
    };
    let Some(event) = get_string(&mut env, &event) else {
        return std::ptr::null_mut();
    };
    let out = effects::tts_next(&state, &event);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeProgramStudioNext(state_json, event_json)` —
/// satu langkah program Studio (`effects::studio_next`); kembalikan
/// `{"state":{...},"effects":[...]}`. Null bila string masuk gagal dibaca.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeProgramStudioNext(
    mut env: JNIEnv,
    _class: JClass,
    state: JString, event: JString,
) -> jstring {
    let Some(state) = get_string(&mut env, &state) else {
        return std::ptr::null_mut();
    };
    let Some(event) = get_string(&mut env, &event) else {
        return std::ptr::null_mut();
    };
    let out = effects::studio_next(&state, &event);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsDiagnose(decision, ta_labels, model_text, url_path, tries_left, cycles)` — `orchestrator::tts_diagnose`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsDiagnose(
    mut env: JNIEnv,
    _class: JClass,
    decision: JString, ta_labels: JString, model_text: JString, url_path: JString, tries_left: jlong, cycles: jlong,
) -> jstring {
    let Some(decision) = get_string(&mut env, &decision) else {
        return std::ptr::null_mut();
    };
    let Some(ta_labels) = get_string(&mut env, &ta_labels) else {
        return std::ptr::null_mut();
    };
    let Some(model_text) = get_string(&mut env, &model_text) else {
        return std::ptr::null_mut();
    };
    let Some(url_path) = get_string(&mut env, &url_path) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_diagnose(&decision, &ta_labels, &model_text, &url_path, tries_left, cycles);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsModelFlow(clean)` — `orchestrator::tts_model_flow`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsModelFlow(
    mut env: JNIEnv,
    _class: JClass,
    clean: JString,
) -> jstring {
    let Some(clean) = get_string(&mut env, &clean) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_model_flow(&clean);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsPickModelCard(picked)` — `orchestrator::tts_pick_model_card`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsPickModelCard(
    mut env: JNIEnv,
    _class: JClass,
    picked: JString,
) -> jstring {
    let Some(picked) = get_string(&mut env, &picked) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_pick_model_card(&picked);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsPickModelEntry(picked, want)` — `orchestrator::tts_pick_model_entry`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsPickModelEntry(
    mut env: JNIEnv,
    _class: JClass,
    picked: JString, want: JString,
) -> jstring {
    let Some(picked) = get_string(&mut env, &picked) else {
        return std::ptr::null_mut();
    };
    let Some(want) = get_string(&mut env, &want) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_pick_model_entry(&picked, &want);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsAutoOpenPanel(probe, attempts)` — `orchestrator::tts_auto_open_panel` (v0.1.87).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsAutoOpenPanel(
    mut env: JNIEnv,
    _class: JClass,
    probe: JString, attempts: jlong,
) -> jstring {
    let Some(probe) = get_string(&mut env, &probe) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_auto_open_panel(&probe, attempts);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsAutoOpenPicker(probe)` — `orchestrator::tts_auto_open_picker` (v0.1.87).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsAutoOpenPicker(
    mut env: JNIEnv,
    _class: JClass,
    probe: JString,
) -> jstring {
    let Some(probe) = get_string(&mut env, &probe) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_auto_open_picker(&probe);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsAutoOpenPick(probe)` — `orchestrator::tts_auto_open_pick` (v0.1.87).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsAutoOpenPick(
    mut env: JNIEnv,
    _class: JClass,
    probe: JString,
) -> jstring {
    let Some(probe) = get_string(&mut env, &probe) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_auto_open_pick(&probe);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeAdapterStep(adapterId, command, step)` —
/// definisi langkah adapter packed (Fase B) atau null bila adapter /
/// perintah / langkah tidak dikenal (Kotlin abort dump_inventory).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeAdapterStep(
    mut env: JNIEnv,
    _class: JClass,
    adapter_id: JString,
    command: JString,
    step: JString,
) -> jstring {
    let (Some(adapter_id), Some(command), Some(step)) = (
        get_string(&mut env, &adapter_id),
        get_string(&mut env, &command),
        get_string(&mut env, &step),
    ) else {
        return std::ptr::null_mut();
    };
    match adapter::adapter_step_packed(&adapter_id, &command, &step) {
        Some(packed) => new_jstring(&mut env, &packed),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeAdapterDecide(adapterId, command, step, probe, attempts)` —
/// teruskan hasil probe ke fungsi keputusan Rust adapter itu (Fase B);
/// balasan = transisi packed `next|arg|tries|delay|kind|flags|text`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeAdapterDecide(
    mut env: JNIEnv,
    _class: JClass,
    adapter_id: JString,
    command: JString,
    step: JString,
    probe: JString,
    attempts: jlong,
) -> jstring {
    let (Some(adapter_id), Some(command), Some(step), Some(probe)) = (
        get_string(&mut env, &adapter_id),
        get_string(&mut env, &command),
        get_string(&mut env, &step),
        get_string(&mut env, &probe),
    ) else {
        return std::ptr::null_mut();
    };
    let out = adapter::adapter_decide(&adapter_id, &command, &step, &probe, attempts);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsCreateDialog(valid, label, cx, cy, attempts)` — `orchestrator::tts_create_dialog`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsCreateDialog(
    mut env: JNIEnv,
    _class: JClass,
    valid: jboolean, label: JString, cx: jlong, cy: jlong, attempts: jlong,
) -> jstring {
    let Some(label) = get_string(&mut env, &label) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_create_dialog(valid != 0, &label, cx, cy, attempts);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsStyleLabel(label, probe)` — `orchestrator::tts_style_label`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsStyleLabel(
    mut env: JNIEnv,
    _class: JClass,
    label: JString, probe: JString,
) -> jstring {
    let Some(label) = get_string(&mut env, &label) else {
        return std::ptr::null_mut();
    };
    let Some(probe) = get_string(&mut env, &probe) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_style_label(&label, &probe);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsStyleButton(clean, tries_left)` — `orchestrator::tts_style_button`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsStyleButton(
    mut env: JNIEnv,
    _class: JClass,
    clean: JString, tries_left: jlong,
) -> jstring {
    let Some(clean) = get_string(&mut env, &clean) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_style_button(&clean, tries_left);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsStyleFieldFound(clean, tries_left, attempt)` — `orchestrator::tts_style_field_found`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsStyleFieldFound(
    mut env: JNIEnv,
    _class: JClass,
    clean: JString, tries_left: jlong, attempt: jlong,
) -> jstring {
    let Some(clean) = get_string(&mut env, &clean) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_style_field_found(&clean, tries_left, attempt);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsStyleFillLen(len, attempt)` — `orchestrator::tts_style_fill_len`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsStyleFillLen(
    mut env: JNIEnv,
    _class: JClass,
    len: jlong, attempt: jlong,
) -> jstring {
    let out = orchestrator::tts_style_fill_len(len, attempt);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsStyleVerify1(v1, probe)` — `orchestrator::tts_style_verify1`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsStyleVerify1(
    mut env: JNIEnv,
    _class: JClass,
    v1: JString, probe: JString,
) -> jstring {
    let Some(v1) = get_string(&mut env, &v1) else {
        return std::ptr::null_mut();
    };
    let Some(probe) = get_string(&mut env, &probe) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_style_verify1(&v1, &probe);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsStyleVerify2(label, probe, attempt)` — `orchestrator::tts_style_verify2`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsStyleVerify2(
    mut env: JNIEnv,
    _class: JClass,
    label: JString, probe: JString, attempt: jlong,
) -> jstring {
    let Some(label) = get_string(&mut env, &label) else {
        return std::ptr::null_mut();
    };
    let Some(probe) = get_string(&mut env, &probe) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_style_verify2(&label, &probe, attempt);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsStyleRetry(attempt)` — `orchestrator::tts_style_retry`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsStyleRetry(
    mut env: JNIEnv,
    _class: JClass,
    attempt: jlong,
) -> jstring {
    let out = orchestrator::tts_style_retry(attempt);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsStyleMenuOpen(state, attempt)` — `orchestrator::tts_style_menu_open`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsStyleMenuOpen(
    mut env: JNIEnv,
    _class: JClass,
    state: JString, attempt: jlong,
) -> jstring {
    let Some(state) = get_string(&mut env, &state) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_style_menu_open(&state, attempt);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsStyleMenuRecheck(state, attempt)` — `orchestrator::tts_style_menu_recheck`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsStyleMenuRecheck(
    mut env: JNIEnv,
    _class: JClass,
    state: JString, attempt: jlong,
) -> jstring {
    let Some(state) = get_string(&mut env, &state) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_style_menu_recheck(&state, attempt);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsSpeaker(clean)` — `orchestrator::tts_speaker`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsSpeaker(
    mut env: JNIEnv,
    _class: JClass,
    clean: JString,
) -> jstring {
    let Some(clean) = get_string(&mut env, &clean) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_speaker(&clean);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsPickSpeaker(picked, want)` — `orchestrator::tts_pick_speaker`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsPickSpeaker(
    mut env: JNIEnv,
    _class: JClass,
    picked: JString, want: JString,
) -> jstring {
    let Some(picked) = get_string(&mut env, &picked) else {
        return std::ptr::null_mut();
    };
    let Some(want) = get_string(&mut env, &want) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_pick_speaker(&picked, &want);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsScript(len)` — `orchestrator::tts_script`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsScript(
    mut env: JNIEnv,
    _class: JClass,
    len: jlong,
) -> jstring {
    let out = orchestrator::tts_script(len);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsRun(clean)` — `orchestrator::tts_run`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsRun(
    mut env: JNIEnv,
    _class: JClass,
    clean: JString,
) -> jstring {
    let Some(clean) = get_string(&mut env, &clean) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_run(&clean);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsWaitDone(decision, tries_left)` — `orchestrator::tts_wait_done`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsWaitDone(
    mut env: JNIEnv,
    _class: JClass,
    decision: JString, tries_left: jlong,
) -> jstring {
    let Some(decision) = get_string(&mut env, &decision) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_wait_done(&decision, tries_left);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsDownload(valid, count, cx, cy)` — `orchestrator::tts_download`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsDownload(
    mut env: JNIEnv,
    _class: JClass,
    valid: jboolean, count: jlong, cx: jlong, cy: jlong,
) -> jstring {
    let out = orchestrator::tts_download(valid != 0, count, cx, cy);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsFreshFile(before_json, now_json)` — `orchestrator::tts_fresh_file`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsFreshFile(
    mut env: JNIEnv,
    _class: JClass,
    before_json: JString, now_json: JString,
) -> jstring {
    let Some(before_json) = get_string(&mut env, &before_json) else {
        return std::ptr::null_mut();
    };
    let Some(now_json) = get_string(&mut env, &now_json) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_fresh_file(&before_json, &now_json);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsWaitFileGate(name, len, from_recorder, verdict, verdict_detail, style_attempt)` — `orchestrator::tts_wait_file_gate`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsWaitFileGate(
    mut env: JNIEnv,
    _class: JClass,
    name: JString, len: jlong, from_recorder: jboolean, verdict: JString, verdict_detail: JString, style_attempt: jlong,
) -> jstring {
    let Some(name) = get_string(&mut env, &name) else {
        return std::ptr::null_mut();
    };
    let Some(verdict) = get_string(&mut env, &verdict) else {
        return std::ptr::null_mut();
    };
    let Some(verdict_detail) = get_string(&mut env, &verdict_detail) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_wait_file_gate(&name, len, from_recorder != 0, &verdict, &verdict_detail, style_attempt);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchTtsWaitFileNofresh(tries_left, fallback_active, direct_started, download_retried, download_info, candidates, blob_error)` — `orchestrator::tts_wait_file_nofresh`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchTtsWaitFileNofresh(
    mut env: JNIEnv,
    _class: JClass,
    tries_left: jlong, fallback_active: jboolean, direct_started: jboolean, download_retried: jboolean, download_info: JString, candidates: JString, blob_error: JString,
) -> jstring {
    let Some(download_info) = get_string(&mut env, &download_info) else {
        return std::ptr::null_mut();
    };
    let Some(candidates) = get_string(&mut env, &candidates) else {
        return std::ptr::null_mut();
    };
    let Some(blob_error) = get_string(&mut env, &blob_error) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::tts_wait_file_nofresh(tries_left, fallback_active != 0, direct_started != 0, download_retried != 0, &download_info, &candidates, &blob_error);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioDashboardReady(ready, tries_left)` — `orchestrator::studio_dashboard_ready`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioDashboardReady(
    mut env: JNIEnv,
    _class: JClass,
    ready: jboolean, tries_left: jlong,
) -> jstring {
    let out = orchestrator::studio_dashboard_ready(ready != 0, tries_left);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioDashboardParsed(all_empty, empty_retried, channel, subs, top_n)` — `orchestrator::studio_dashboard_parsed`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioDashboardParsed(
    mut env: JNIEnv,
    _class: JClass,
    all_empty: jboolean, empty_retried: jboolean, channel: JString, subs: JString, top_n: jlong,
) -> jstring {
    let Some(channel) = get_string(&mut env, &channel) else {
        return std::ptr::null_mut();
    };
    let Some(subs) = get_string(&mut env, &subs) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_dashboard_parsed(all_empty != 0, empty_retried != 0, &channel, &subs, top_n);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioVideosBlank(tries_left)` — `orchestrator::studio_videos_blank`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioVideosBlank(
    mut env: JNIEnv,
    _class: JClass,
    tries_left: jlong,
) -> jstring {
    let out = orchestrator::studio_videos_blank(tries_left);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioVideosDone(n)` — `orchestrator::studio_videos_done`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioVideosDone(
    mut env: JNIEnv,
    _class: JClass,
    n: jlong,
) -> jstring {
    let out = orchestrator::studio_videos_done(n);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioUploadDiagnose(decision, tries_left)` — `orchestrator::studio_upload_diagnose`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioUploadDiagnose(
    mut env: JNIEnv,
    _class: JClass,
    decision: JString, tries_left: jlong,
) -> jstring {
    let Some(decision) = get_string(&mut env, &decision) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_upload_diagnose(&decision, tries_left);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioWaitDialog(decision, file_seen, chooser_served, tries_left)` — `orchestrator::studio_wait_dialog`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioWaitDialog(
    mut env: JNIEnv,
    _class: JClass,
    decision: JString, file_seen: jboolean, chooser_served: jboolean, tries_left: jlong,
) -> jstring {
    let Some(decision) = get_string(&mut env, &decision) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_wait_dialog(&decision, file_seen != 0, chooser_served != 0, tries_left);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioFillTitle(head_ok, has_desc, head60)` — `orchestrator::studio_fill_title`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioFillTitle(
    mut env: JNIEnv,
    _class: JClass,
    head_ok: jboolean, has_desc: jboolean, head60: JString,
) -> jstring {
    let Some(head60) = get_string(&mut env, &head60) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_fill_title(head_ok != 0, has_desc != 0, &head60);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioFillDescription(head_ok, head60)` — `orchestrator::studio_fill_description`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioFillDescription(
    mut env: JNIEnv,
    _class: JClass,
    head_ok: jboolean, head60: JString,
) -> jstring {
    let Some(head60) = get_string(&mut env, &head60) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_fill_description(head_ok != 0, &head60);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioPickAudience(part0)` — `orchestrator::studio_pick_audience`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioPickAudience(
    mut env: JNIEnv,
    _class: JClass,
    part0: JString,
) -> jstring {
    let Some(part0) = get_string(&mut env, &part0) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_pick_audience(&part0);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioProcessing(decision, pct, tries_left)` — `orchestrator::studio_processing`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioProcessing(
    mut env: JNIEnv,
    _class: JClass,
    decision: JString, pct: JString, tries_left: jlong,
) -> jstring {
    let Some(decision) = get_string(&mut env, &decision) else {
        return std::ptr::null_mut();
    };
    let Some(pct) = get_string(&mut env, &pct) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_processing(&decision, &pct, tries_left);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioNextEnabled(decision, step, tries_left)` — `orchestrator::studio_next_enabled`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioNextEnabled(
    mut env: JNIEnv,
    _class: JClass,
    decision: JString, step: JString, tries_left: jlong,
) -> jstring {
    let Some(decision) = get_string(&mut env, &decision) else {
        return std::ptr::null_mut();
    };
    let Some(step) = get_string(&mut env, &step) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_next_enabled(&decision, &step, tries_left);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioNextAfterClick(step)` — `orchestrator::studio_next_after_click`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioNextAfterClick(
    mut env: JNIEnv,
    _class: JClass,
    step: JString,
) -> jstring {
    let Some(step) = get_string(&mut env, &step) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_next_after_click(&step);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioVisibility(part0, scheduled)` — `orchestrator::studio_visibility`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioVisibility(
    mut env: JNIEnv,
    _class: JClass,
    part0: JString, scheduled: jboolean,
) -> jstring {
    let Some(part0) = get_string(&mut env, &part0) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_visibility(&part0, scheduled != 0);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioScheduleDate(head_ok, date_val)` — `orchestrator::studio_schedule_date`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioScheduleDate(
    mut env: JNIEnv,
    _class: JClass,
    head_ok: jboolean, date_val: JString,
) -> jstring {
    let Some(date_val) = get_string(&mut env, &date_val) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_schedule_date(head_ok != 0, &date_val);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioScheduleTime(time_val, time_part, lang)` — `orchestrator::studio_schedule_time`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioScheduleTime(
    mut env: JNIEnv,
    _class: JClass,
    time_val: JString, time_part: JString, lang: JString,
) -> jstring {
    let Some(time_val) = get_string(&mut env, &time_val) else {
        return std::ptr::null_mut();
    };
    let Some(time_part) = get_string(&mut env, &time_part) else {
        return std::ptr::null_mut();
    };
    let Some(lang) = get_string(&mut env, &lang) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_schedule_time(&time_val, &time_part, &lang);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioScheduleTime12(time_val3, time12, hm)` — `orchestrator::studio_schedule_time12`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioScheduleTime12(
    mut env: JNIEnv,
    _class: JClass,
    time_val3: JString, time12: JString, hm: JString,
) -> jstring {
    let Some(time_val3) = get_string(&mut env, &time_val3) else {
        return std::ptr::null_mut();
    };
    let Some(time12) = get_string(&mut env, &time12) else {
        return std::ptr::null_mut();
    };
    let Some(hm) = get_string(&mut env, &hm) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_schedule_time12(&time_val3, &time12, &hm);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioVerifyCheckPage(has_videos, tries_left)` — `orchestrator::studio_verify_check_page`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioVerifyCheckPage(
    mut env: JNIEnv,
    _class: JClass,
    has_videos: jboolean, tries_left: jlong,
) -> jstring {
    let out = orchestrator::studio_verify_check_page(has_videos != 0, tries_left);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioVerifyUploadCheck(found, tries_left, scheduled, title)` — `orchestrator::studio_verify_upload_check`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioVerifyUploadCheck(
    mut env: JNIEnv,
    _class: JClass,
    found: jboolean, tries_left: jlong, scheduled: jboolean, title: JString,
) -> jstring {
    let Some(title) = get_string(&mut env, &title) else {
        return std::ptr::null_mut();
    };
    let out = orchestrator::studio_verify_upload_check(found != 0, tries_left, scheduled != 0, &title);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioVerifyUploadRoute(has_channel, current_is_url, current_has_videos)` — `orchestrator::studio_verify_upload_route`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioVerifyUploadRoute(
    mut env: JNIEnv,
    _class: JClass,
    has_channel: jboolean, current_is_url: jboolean, current_has_videos: jboolean,
) -> jstring {
    let out = orchestrator::studio_verify_upload_route(has_channel != 0, current_is_url != 0, current_has_videos != 0);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioGoContentHref(ok)` — `orchestrator::studio_go_content_href`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioGoContentHref(
    mut env: JNIEnv,
    _class: JClass,
    ok: jboolean,
) -> jstring {
    let out = orchestrator::studio_go_content_href(ok != 0);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeOrchStudioSelectFiles(valid, tx, ty)` — `orchestrator::studio_select_files`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeOrchStudioSelectFiles(
    mut env: JNIEnv,
    _class: JClass,
    valid: jboolean, tx: jlong, ty: jlong,
) -> jstring {
    let out = orchestrator::studio_select_files(valid != 0, tx, ty);
    new_jstring(&mut env, &out)
}

// ---- api_dispatch ----

/// JNI: `RustBridge.nativeApiDispatchRouteId(method, path)` — `api_dispatch::route_id`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiDispatchRouteId(
    mut env: JNIEnv,
    _class: JClass,
    method: JString, path: JString,
) -> jstring {
    let Some(method) = get_string(&mut env, &method) else {
        return std::ptr::null_mut();
    };
    let Some(path) = get_string(&mut env, &path) else {
        return std::ptr::null_mut();
    };
    let out = api_dispatch::route_id(&method, &path);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeApiDispatchDownloadHead(mime, disposition, size)` — `api_dispatch::download_head`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiDispatchDownloadHead(
    mut env: JNIEnv,
    _class: JClass,
    mime: JString, disposition: JString, size: jlong,
) -> jstring {
    let Some(mime) = get_string(&mut env, &mime) else {
        return std::ptr::null_mut();
    };
    let Some(disposition) = get_string(&mut env, &disposition) else {
        return std::ptr::null_mut();
    };
    let out = api_dispatch::download_head(&mime, &disposition, size);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeApiDispatchDownloadDisposition(ascii_name, encoded_name)` — `api_dispatch::download_disposition`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiDispatchDownloadDisposition(
    mut env: JNIEnv,
    _class: JClass,
    ascii_name: JString, encoded_name: JString,
) -> jstring {
    let Some(ascii_name) = get_string(&mut env, &ascii_name) else {
        return std::ptr::null_mut();
    };
    let Some(encoded_name) = get_string(&mut env, &encoded_name) else {
        return std::ptr::null_mut();
    };
    let out = api_dispatch::download_disposition(&ascii_name, &encoded_name);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeApiDispatchDownloadFilenameAscii(safe_name)` — `api_dispatch::download_filename_ascii`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiDispatchDownloadFilenameAscii(
    mut env: JNIEnv,
    _class: JClass,
    safe_name: JString,
) -> jstring {
    let Some(safe_name) = get_string(&mut env, &safe_name) else {
        return std::ptr::null_mut();
    };
    let out = api_dispatch::download_filename_ascii(&safe_name);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeApiDispatchDownloadFilenameEncoded(safe_name)` — `api_dispatch::download_filename_encoded`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiDispatchDownloadFilenameEncoded(
    mut env: JNIEnv,
    _class: JClass,
    safe_name: JString,
) -> jstring {
    let Some(safe_name) = get_string(&mut env, &safe_name) else {
        return std::ptr::null_mut();
    };
    let out = api_dispatch::download_filename_encoded(&safe_name);
    new_jstring(&mut env, &out)
}

// ---- bridge ----

/// JNI: `RustBridge.nativeBridgeIsTrapHost(host)` — `bridge::is_trap_host`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeIsTrapHost(
    mut env: JNIEnv,
    _class: JClass,
    host: JString,
) -> jboolean {
    let Some(host) = get_string(&mut env, &host) else {
        return 0;
    };
    bridge::is_trap_host(&host) as jboolean
}

/// JNI: `RustBridge.nativeBridgeUrlHost(url)` — `bridge::url_host`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeUrlHost(
    mut env: JNIEnv,
    _class: JClass,
    url: JString,
) -> jstring {
    let Some(url) = get_string(&mut env, &url) else {
        return std::ptr::null_mut();
    };
    match bridge::url_host(&url) {
        Some(s) => new_jstring(&mut env, &s),
        None => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeBridgeOriginAllowed(current_url, home_url)` — `bridge::bridge_origin_allowed`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeOriginAllowed(
    mut env: JNIEnv,
    _class: JClass,
    current_url: JString, home_url: JString,
) -> jboolean {
    let Some(current_url) = get_string(&mut env, &current_url) else {
        return 0;
    };
    let Some(home_url) = get_string(&mut env, &home_url) else {
        return 0;
    };
    bridge::bridge_origin_allowed(&current_url, &home_url) as jboolean
}

/// JNI: `RustBridge.nativeBridgePopupHostAllowed(url, home_url)` — `bridge::popup_host_allowed`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgePopupHostAllowed(
    mut env: JNIEnv,
    _class: JClass,
    url: JString, home_url: JString,
) -> jboolean {
    let Some(url) = get_string(&mut env, &url) else {
        return 0;
    };
    let Some(home_url) = get_string(&mut env, &home_url) else {
        return 0;
    };
    bridge::popup_host_allowed(&url, &home_url) as jboolean
}

/// JNI: `RustBridge.nativeBridgeNonceValid(nonce, expected)` — `bridge::bridge_nonce_valid`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeNonceValid(
    mut env: JNIEnv,
    _class: JClass,
    nonce: JString, expected: JString,
) -> jboolean {
    let Some(nonce) = get_string(&mut env, &nonce) else {
        return 0;
    };
    let Some(expected) = get_string(&mut env, &expected) else {
        return 0;
    };
    bridge::bridge_nonce_valid(&nonce, &expected) as jboolean
}

/// JNI: `RustBridge.nativeBridgeTtsWatchdogState(pending, running, fired, fallback_deadline_ms, now_ms, start_ms, editor_found)` — `bridge::tts_watchdog_state`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeTtsWatchdogState(
    mut env: JNIEnv,
    _class: JClass,
    pending: jboolean, running: jboolean, fired: jboolean, fallback_deadline_ms: jlong, now_ms: jlong, start_ms: jlong, editor_found: jboolean,
) -> jstring {
    let out = bridge::tts_watchdog_state(pending != 0, running != 0, fired != 0, fallback_deadline_ms, now_ms, start_ms, editor_found != 0);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeTtsWatchdogTimeoutText(editor_found, url)` — `bridge::tts_watchdog_timeout_text`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeTtsWatchdogTimeoutText(
    mut env: JNIEnv,
    _class: JClass,
    editor_found: jboolean, url: JString,
) -> jstring {
    let Some(url) = get_string(&mut env, &url) else {
        return std::ptr::null_mut();
    };
    let out = bridge::tts_watchdog_timeout_text(editor_found != 0, &url);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeStatusJson(status, detail, now_ms)` — `bridge::status_json`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeStatusJson(
    mut env: JNIEnv,
    _class: JClass,
    status: JString, detail: JString, now_ms: jlong,
) -> jstring {
    let Some(status) = get_string(&mut env, &status) else {
        return std::ptr::null_mut();
    };
    let Some(detail) = get_string(&mut env, &detail) else {
        return std::ptr::null_mut();
    };
    let out = bridge::status_json(&status, &detail, now_ms);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeStudioStatusJson(status, detail, now_ms, action, data_json)` — `bridge::studio_status_json`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeStudioStatusJson(
    mut env: JNIEnv,
    _class: JClass,
    status: JString, detail: JString, now_ms: jlong, action: JString, data_json: JString,
) -> jstring {
    let Some(status) = get_string(&mut env, &status) else {
        return std::ptr::null_mut();
    };
    let Some(detail) = get_string(&mut env, &detail) else {
        return std::ptr::null_mut();
    };
    let Some(action) = get_string(&mut env, &action) else {
        return std::ptr::null_mut();
    };
    let data_json = get_string_nullable(&mut env, &data_json);
    let out = bridge::studio_status_json(&status, &detail, now_ms, &action, data_json.as_deref());
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeStudioConsumeValidate(action, file_name, file_exists, title)` — `bridge::studio_consume_validate`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeStudioConsumeValidate(
    mut env: JNIEnv,
    _class: JClass,
    action: JString, file_name: JString, file_exists: jboolean, title: JString,
) -> jstring {
    let Some(action) = get_string(&mut env, &action) else {
        return std::ptr::null_mut();
    };
    let file_name = get_string_nullable(&mut env, &file_name);
    let title = get_string_nullable(&mut env, &title);
    let out = bridge::studio_consume_validate(&action, file_name.as_deref(), file_exists != 0, title.as_deref());
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeStudioMaybeRun(host, action, running)` — `bridge::studio_maybe_run`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeStudioMaybeRun(
    mut env: JNIEnv,
    _class: JClass,
    host: JString, action: JString, running: jboolean,
) -> jstring {
    let host = get_string_nullable(&mut env, &host);
    let action = get_string_nullable(&mut env, &action);
    let out = bridge::studio_maybe_run(host.as_deref(), action.as_deref(), running != 0);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeParseLiveStatus(text)` — `bridge::parse_live_status`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeParseLiveStatus(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) -> jstring {
    let Some(text) = get_string(&mut env, &text) else {
        return std::ptr::null_mut();
    };
    let out = bridge::parse_live_status(&text);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeLiveSpaceSuffixes(package_name, names_json)` — `bridge::live_space_suffixes`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeLiveSpaceSuffixes(
    mut env: JNIEnv,
    _class: JClass,
    package_name: JString, names_json: JString,
) -> jstring {
    let Some(package_name) = get_string(&mut env, &package_name) else {
        return std::ptr::null_mut();
    };
    let Some(names_json) = get_string(&mut env, &names_json) else {
        return std::ptr::null_mut();
    };
    let out = bridge::live_space_suffixes(&package_name, &names_json);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeGuardRevivePlan(decision_json)` — `bridge::guard_revive_plan`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeGuardRevivePlan(
    mut env: JNIEnv,
    _class: JClass,
    decision_json: JString,
) -> jstring {
    let Some(decision_json) = get_string(&mut env, &decision_json) else {
        return std::ptr::null_mut();
    };
    let out = bridge::guard_revive_plan(&decision_json);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeGuardParseFgs(json, suffix_csv)` — `bridge::guard_parse_fgs`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeGuardParseFgs(
    mut env: JNIEnv,
    _class: JClass,
    json: JString, suffix_csv: JString,
) -> jstring {
    let Some(json) = get_string(&mut env, &json) else {
        return std::ptr::null_mut();
    };
    let Some(suffix_csv) = get_string(&mut env, &suffix_csv) else {
        return std::ptr::null_mut();
    };
    let out = bridge::guard_parse_fgs(&json, &suffix_csv);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeGuardConsumeResult(packed)` — `bridge::guard_consume_result`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeGuardConsumeResult(
    mut env: JNIEnv,
    _class: JClass,
    packed: JString,
) -> jstring {
    let Some(packed) = get_string(&mut env, &packed) else {
        return std::ptr::null_mut();
    };
    let out = bridge::guard_consume_result(&packed);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeGuardRestoreResult(packed)` — `bridge::guard_restore_result`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeGuardRestoreResult(
    mut env: JNIEnv,
    _class: JClass,
    packed: JString,
) -> jstring {
    let Some(packed) = get_string(&mut env, &packed) else {
        return std::ptr::null_mut();
    };
    let out = bridge::guard_restore_result(&packed);
    new_jstring(&mut env, &out)
}

/// JNI: `RustBridge.nativeBridgeGuardLastActivity(status_text, thumb_ms)` — `bridge::guard_last_activity`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeGuardLastActivity(
    mut env: JNIEnv,
    _class: JClass,
    status_text: JString, thumb_ms: jlong,
) -> jlong {
    let status_text = get_string_nullable(&mut env, &status_text);
    bridge::guard_last_activity(status_text.as_deref(), thumb_ms)
}

/// JNI: `RustBridge.nativeBridgeSnapshotPageJson(snap_json, space_name, now_ms)` — `bridge::snapshot_page_json`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBridgeSnapshotPageJson(
    mut env: JNIEnv,
    _class: JClass,
    snap_json: JString, space_name: JString, now_ms: jlong,
) -> jstring {
    let Some(snap_json) = get_string(&mut env, &snap_json) else {
        return std::ptr::null_mut();
    };
    let Some(space_name) = get_string(&mut env, &space_name) else {
        return std::ptr::null_mut();
    };
    let out = bridge::snapshot_page_json(&snap_json, &space_name, now_ms);
    new_jstring(&mut env, &out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versi_core_sesuai_nama_crate() {
        assert_eq!(core_version(), "senzspace-core 0.1.0");
    }

    #[test]
    fn registry_preset_tujuh_space() {
        // Membuktikan logika profile-core kepanggil dari crate ini:
        // preset D2 = 6 Claude + 1 AI Studio.
        assert_eq!(registry_count(), 7);
        assert_eq!(profile_core::Registry::new().spaces()[6].name, "AI Studio");
    }

    #[test]
    fn registry_count_sama_dengan_len_spaces() {
        let r = profile_core::Registry::new();
        assert_eq!(registry_count(), r.spaces().len());
        assert_eq!(registry_count(), profile_core::Registry::new().count());
    }

    #[test]
    fn pack_changed_format() {
        assert_eq!(pack_changed(true, "[1]"), "changed=1\n[1]");
        assert_eq!(pack_changed(false, "[]"), "changed=0\n[]");
    }

    #[test]
    fn pack_add_format() {
        assert_eq!(pack_add(8, "[{\"slot\":8}]"), "8\n[{\"slot\":8}]");
    }

    #[test]
    fn pack_failure_format() {
        let o = lock::record_failure(4, 1_000_000);
        assert_eq!(pack_failure(o), "5|1|1030000|0");
        let o = lock::record_failure(0, 1_000_000);
        assert_eq!(pack_failure(o), "1|0|0|1");
    }

    #[test]
    fn seed_json_rust_sama_dengan_seed_kotlin() {
        // Sembilan entri, slot 1-7 + 9-10, tanpa slot 8.
        let json = slot_registry::seed_json();
        let entries = slot_registry::parse_entries(&json).unwrap();
        assert_eq!(entries.len(), 9);
        assert_eq!(entries[6].name, "AI Studio");
        assert_eq!(entries[7].name, "YT Studio");
    }
}

// =====================================================================
// FASE 8 — JNI untuk logika murni BrowserActivity / ApiServer /
// FileManagerActivity / SpaceRegistry / LockActivity yang dipindah
// ke Rust (browser_logic, fm_logic, api_dispatch, slot_registry,
// lock). Pola sama seperti fase sebelumnya: Kotlin pegang objek
// Android, Rust hanya terima string/angka dan kembalikan string
// packed atau angka. `null` = argumen null / gagal baca string.
// =====================================================================

use profile_core::{browser_logic, fm_logic};

/// JNI: `RustBridge.nativeBrowserCleanJs(js)` — cermin `cleanJs`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBrowserCleanJs(
    mut env: JNIEnv,
    _class: JClass,
    js: JString,
) -> jstring {
    let Some(js) = get_string(&mut env, &js) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &browser_logic::clean_js(Some(&js)))
}

/// JNI: `RustBridge.nativeBrowserSnapshotGenerating(text)` — baca
/// flag `generating` dari isi file snapshot `/page`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBrowserSnapshotGenerating(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) -> jboolean {
    let Some(text) = get_string(&mut env, &text) else {
        return 0;
    };
    browser_logic::snapshot_generating(Some(&text)) as jboolean
}

/// JNI: `RustBridge.nativeBrowserApplyOrchFlags(flags)` — balik
/// packed `"k=v;k2=v2"` ("" bila tidak ada flag dikenali).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBrowserApplyOrchFlags(
    mut env: JNIEnv,
    _class: JClass,
    flags: JString,
) -> jstring {
    let Some(flags) = get_string(&mut env, &flags) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &browser_logic::apply_orch_flags(&flags))
}

/// JNI: `RustBridge.nativeBrowserTtsRecordStatusJson(status, detail,
/// updatedMs, file, bytes)` — JSON status rekam TTS (urutan kunci
/// persis Kotlin).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBrowserTtsRecordStatusJson(
    mut env: JNIEnv,
    _class: JClass,
    status: JString,
    detail: JString,
    updated_ms: jlong,
    file: JString,
    bytes: jlong,
) -> jstring {
    let (Some(status), Some(detail), Some(file)) = (
        get_string(&mut env, &status),
        get_string(&mut env, &detail),
        get_string(&mut env, &file),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &browser_logic::tts_record_status_json(&status, &detail, &file, bytes, updated_ms),
    )
}

/// JNI: `RustBridge.nativeBrowserStudioDashboardEmptyDataJson()`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBrowserStudioDashboardEmptyDataJson(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    new_jstring(&mut env, &browser_logic::studio_dashboard_empty_data_json())
}

/// JNI: `RustBridge.nativeBrowserStudioDashboardEmptyDetail(reason)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBrowserStudioDashboardEmptyDetail(
    mut env: JNIEnv,
    _class: JClass,
    reason: JString,
) -> jstring {
    let Some(reason) = get_string(&mut env, &reason) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &browser_logic::studio_dashboard_empty_detail(&reason))
}

/// JNI: `RustBridge.nativeBrowserStudioPublishLabels(scheduled)` —
/// balik string array JSON `["schedule","jadwalkan"]` atau
/// `["publish","publikasikan"]`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBrowserStudioPublishLabels(
    mut env: JNIEnv,
    _class: JClass,
    scheduled: jboolean,
) -> jstring {
    new_jstring(&mut env, &browser_logic::studio_publish_labels(scheduled != 0))
}

/// JNI: `RustBridge.nativeBrowserStudioPublishRunningText(scheduled)` —
/// "menjadwalkan video" / "menerbitkan video".
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBrowserStudioPublishRunningText(
    mut env: JNIEnv,
    _class: JClass,
    scheduled: jboolean,
) -> jstring {
    new_jstring(&mut env, browser_logic::studio_publish_running_text(scheduled != 0))
}

/// JNI: `RustBridge.nativeBrowserParseSwitchPool(plan, slotsCsv)` —
/// balik packed `"null"` / `"empty"` / `"ok|1,2,3"`, atau
/// `"err|<pesan>"` bila plan cacat (pemanggil Kotlin lempar
/// IllegalArgumentException). `slotsCsv` = slot yang dikenal,
/// dipisah `,`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBrowserParseSwitchPool(
    mut env: JNIEnv,
    _class: JClass,
    plan: JString,
    slots_csv: JString,
) -> jstring {
    let (Some(plan), Some(slots_csv)) = (
        get_string(&mut env, &plan),
        get_string(&mut env, &slots_csv),
    ) else {
        return std::ptr::null_mut();
    };
    match browser_logic::parse_switch_pool(&plan, &slots_csv) {
        Ok(packed) => new_jstring(&mut env, &packed),
        Err(e) => new_jstring(&mut env, &format!("err|{}", e)),
    }
}

/// JNI: `RustBridge.nativeBrowserTtsRecordSaveDecision(verdict,
/// gateDetail, destName, destLen)` — balik packed
/// `"status|detail|file|bytes"` (`"done|rekaman tersimpan: …"` atau
/// `"failed|<detail>|…"`).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeBrowserTtsRecordSaveDecision(
    mut env: JNIEnv,
    _class: JClass,
    verdict: JString,
    gate_detail: JString,
    dest_name: JString,
    dest_len: jlong,
) -> jstring {
    let (Some(verdict), Some(gate_detail), Some(dest_name)) = (
        get_string(&mut env, &verdict),
        get_string(&mut env, &gate_detail),
        get_string(&mut env, &dest_name),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &browser_logic::tts_record_save_decision(&verdict, &gate_detail, &dest_name, dest_len),
    )
}

/// JNI: `RustBridge.nativeFmZipCreate(filesJson, destPath)` — balik
/// `"ok|<nama file>"` atau `"err|<pesan>"`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFmZipCreate(
    mut env: JNIEnv,
    _class: JClass,
    files_json: JString,
    dest_path: JString,
) -> jstring {
    let (Some(files_json), Some(dest_path)) = (
        get_string(&mut env, &files_json),
        get_string(&mut env, &dest_path),
    ) else {
        return std::ptr::null_mut();
    };
    match fm_logic::zip_create(&files_json, &dest_path) {
        Ok(name) => new_jstring(&mut env, &format!("ok|{}", name)),
        Err(e) => new_jstring(&mut env, &format!("err|{}", e)),
    }
}

/// JNI: `RustBridge.nativeFmUnzip(zipPath, destDir, destExisted)` —
/// balik `"ok|<jumlah entri>"` atau `"err|<pesan>"`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFmUnzip(
    mut env: JNIEnv,
    _class: JClass,
    zip_path: JString,
    dest_dir: JString,
    dest_existed: jboolean,
) -> jstring {
    let (Some(zip_path), Some(dest_dir)) = (
        get_string(&mut env, &zip_path),
        get_string(&mut env, &dest_dir),
    ) else {
        return std::ptr::null_mut();
    };
    match fm_logic::unzip(&zip_path, &dest_dir, dest_existed != 0) {
        Ok(n) => new_jstring(&mut env, &format!("ok|{}", n)),
        Err(e) => new_jstring(&mut env, &format!("err|{}", e)),
    }
}

/// JNI: `RustBridge.nativeFmPaste(itemsJson, destDir, cut)` — jumlah
/// item yang berhasil ditempel.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeFmPaste(
    mut env: JNIEnv,
    _class: JClass,
    items_json: JString,
    dest_dir: JString,
    cut: jboolean,
) -> jlong {
    let (Some(items_json), Some(dest_dir)) = (
        get_string(&mut env, &items_json),
        get_string(&mut env, &dest_dir),
    ) else {
        return 0;
    };
    fm_logic::paste(&items_json, &dest_dir, cut != 0)
}

/// JNI: `RustBridge.nativeApiShedFallbackJson(state, slot)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiShedFallbackJson(
    mut env: JNIEnv,
    _class: JClass,
    state: JString,
    slot: jint,
) -> jstring {
    let Some(state) = get_string(&mut env, &state) else {
        return std::ptr::null_mut();
    };
    new_jstring(&mut env, &api_dispatch::shed_fallback_json(&state, slot as i64))
}

/// JNI: `RustBridge.nativeApiQueuedFallbackJson(name, slot, visible,
/// overlay, keyRecording, visibleNote, extraInner, background)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiQueuedFallbackJson(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    slot: jint,
    visible: jboolean,
    overlay: jboolean,
    key_recording: jboolean,
    visible_note: JString,
    extra_inner: JString,
    background: jboolean,
) -> jstring {
    let (Some(name), Some(visible_note), Some(extra_inner)) = (
        get_string(&mut env, &name),
        get_string(&mut env, &visible_note),
        get_string(&mut env, &extra_inner),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_dispatch::queued_fallback_json(
            &name,
            slot as i64,
            visible != 0,
            overlay != 0,
            key_recording != 0,
            &visible_note,
            &extra_inner,
            background != 0,
        ),
    )
}

/// JNI: `RustBridge.nativeApiLaunchFallbackJson(name, slot, visible,
/// overlay, key, url, hiddenNote, background)`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiLaunchFallbackJson(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    slot: jint,
    visible: jboolean,
    overlay: jboolean,
    key: JString,
    url: JString,
    hidden_note: JString,
    background: jboolean,
) -> jstring {
    let (Some(name), Some(key), Some(url), Some(hidden_note)) = (
        get_string(&mut env, &name),
        get_string(&mut env, &key),
        get_string(&mut env, &url),
        get_string(&mut env, &hidden_note),
    ) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &api_dispatch::launch_fallback_json(
            &name,
            slot as i64,
            visible != 0,
            overlay != 0,
            &key,
            &url,
            &hidden_note,
            background != 0,
        ),
    )
}

/// JNI: `RustBridge.nativeApiPageAgeFields(updatedMs, nowMs)` — balik
/// packed `"ageSec|stale"`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeApiPageAgeFields(
    mut env: JNIEnv,
    _class: JClass,
    updated_ms: jlong,
    now_ms: jlong,
) -> jstring {
    new_jstring(&mut env, &api_dispatch::page_age_fields(updated_ms, now_ms))
}

/// JNI: `RustBridge.nativeRegistryActivitySimpleName(slot)` — nama
/// kelas Activity sederhana untuk slot.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistryActivitySimpleName(
    mut env: JNIEnv,
    _class: JClass,
    slot: jint,
) -> jstring {
    new_jstring(&mut env, slot_registry::activity_simple_name(slot as i64))
}

/// JNI: `RustBridge.nativeRegistryCleanupSlotFiles(dataDir, filesDir,
/// suffix)` — jumlah path yang berhasil dihapus (0..=2).
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistryCleanupSlotFiles(
    mut env: JNIEnv,
    _class: JClass,
    data_dir: JString,
    files_dir: JString,
    suffix: JString,
) -> jlong {
    let (Some(data_dir), Some(files_dir), Some(suffix)) = (
        get_string(&mut env, &data_dir),
        get_string(&mut env, &files_dir),
        get_string(&mut env, &suffix),
    ) else {
        return 0;
    };
    slot_registry::cleanup_slot_files(Path::new(&data_dir), Path::new(&files_dir), &suffix)
}

/// JNI: `RustBridge.nativeLockPinInputsDecision(mode, step, verifyOk,
/// failures, lockedOut)` — balik packed `"ok|failures|locked"`.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeLockPinInputsDecision(
    mut env: JNIEnv,
    _class: JClass,
    mode: JString,
    step: jint,
    verify_ok: jboolean,
    failures: jint,
    locked_out: jboolean,
) -> jstring {
    let Some(mode) = get_string(&mut env, &mode) else {
        return std::ptr::null_mut();
    };
    new_jstring(
        &mut env,
        &lock::pin_inputs_decision(&mode, step as i64, verify_ok != 0, failures as i64, locked_out != 0),
    )
}
