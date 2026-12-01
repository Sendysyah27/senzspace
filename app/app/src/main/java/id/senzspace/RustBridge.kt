package id.senzspace

/**
 * Jembatan JNI ke Rust core (senzspace-core) — fase 0 rewrite Rust.
 *
 * Native method diimplementasikan di rust/senzspace-core/src/lib.rs.
 * `loadLibrary` gagal (mis. build tanpa cargo-ndk) -> UnsatisfiedLinkError
 * saat object pertama diakses; pemanggil WAJIB menangkap Throwable dan
 * lanjut normal — Rust core fase 0 tidak boleh mematikan app.
 * Lihat rust/senzspace-core/src/lib.rs untuk sumber kebenaran.
 */
object RustBridge {
    init {
        System.loadLibrary("senzspace_core")
    }

    /** Versi core Rust, mis. "senzspace-core 0.1.0". */
    @JvmStatic
    external fun nativeCoreVersion(): String

    /** Jumlah Space di registry preset Rust (7: Claude 1-6 + AI Studio). */
    @JvmStatic
    external fun nativeRegistryCount(): Int
}
