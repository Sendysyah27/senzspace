//! senzspace-core — jembatan JNI fase 0 rewrite Rust.
//!
//! Crate ini membungkus `profile-core` (sumber kebenaran aturan Space:
//! maks 10, preset 7) dan mengeksposnya ke Kotlin lewat JNI.
//!
//! Fase 0 = aditif saja: dua native method minimal yang membuktikan
//! logika Rust benar-benar kepanggil dari Kotlin, tanpa ubah perilaku:
//! - `RustBridge.nativeCoreVersion()` -> "senzspace-core 0.1.0"
//! - `RustBridge.nativeRegistryCount()` -> jumlah Space registry preset (7)
//!
//! Penamaan JNI mengikuti kelas Kotlin `id.senzspace.RustBridge`
//! (method `@JvmStatic`, jadi argumen kedua JNI adalah `jclass`).
//! Sesi login TIDAK disimpan di sini — sesi hidup di WebView Android
//! per Space, sama seperti sebelumnya.

use jni::objects::JClass;
use jni::sys::{jint, jstring};
use jni::JNIEnv;
use profile_core::Registry;

/// Versi core Rust (sumber kebenaran versi jembatan JNI).
pub const CORE_VERSION: &str = "senzspace-core 0.1.0";

/// Versi core sebagai string.
pub fn core_version() -> &'static str {
    CORE_VERSION
}

/// Jumlah Space di registry preset (7: Claude 1-6 + AI Studio).
pub fn registry_count() -> usize {
    Registry::new().count()
}

/// JNI: `RustBridge.nativeCoreVersion()` — kembalikan string versi core.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeCoreVersion(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    match env.new_string(core_version()) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// JNI: `RustBridge.nativeRegistryCount()` — jumlah Space registry preset.
#[no_mangle]
pub extern "system" fn Java_id_senzspace_RustBridge_nativeRegistryCount(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    registry_count() as jint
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
        assert_eq!(Registry::new().spaces()[6].name, "AI Studio");
    }

    #[test]
    fn registry_count_sama_dengan_len_spaces() {
        let r = Registry::new();
        assert_eq!(registry_count(), r.spaces().len());
        assert_eq!(registry_count(), Registry::new().count());
    }
}
