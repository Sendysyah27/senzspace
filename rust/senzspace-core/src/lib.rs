//! senzspace-core — jembatan JNI fase 0 + fase 1 rewrite Rust.
//!
//! Crate ini membungkus `profile-core` (sumber kebenaran aturan Space:
//! maks 10, preset 7) dan mengeksposnya ke Kotlin lewat JNI.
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
