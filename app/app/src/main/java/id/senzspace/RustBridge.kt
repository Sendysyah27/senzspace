package id.senzspace

/**
 * Jembatan JNI ke Rust core (senzspace-core) — fase 0 + fase 1 rewrite Rust.
 *
 * Native method diimplementasikan di rust/senzspace-core/src/lib.rs.
 * `loadLibrary` gagal (mis. build tanpa cargo-ndk) -> UnsatisfiedLinkError
 * saat object pertama diakses; pemanggil WAJIB menangkap Throwable dan
 * lanjut ke fallback Kotlin lama — Rust core tidak boleh mematikan app.
 * Lihat rust/senzspace-core/src/lib.rs untuk sumber kebenaran.
 *
 * Format packed di batas JNI (lihat lib.rs):
 * - load/rename: "changed=0|1\n<json>" (baris pertama flag simpan).
 * - add: "<slot>\n<json>", atau null bila sudah 10 Space.
 * - recordFailure: "<n>|<lockout 0|1>|<lockoutUntil>|<attemptsStored>".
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

    // ---- Fase 1: registry (profile-core slot_registry) ----

    /** JSON seed registry (9 entri: Claude 1-6 + AI Studio + YT 9-10). */
    @JvmStatic
    external fun nativeRegistrySeedJson(): String

    /**
     * Registry efektif dari JSON tersimpan (`raw` null = belum ada simpanan).
     * Balik "changed=0|1\n<json>"; null hanya bila argumen bukan string.
     */
    @JvmStatic
    external fun nativeRegistryLoad(raw: String?): String

    /** Tambah Space di slot kosong pertama. Balik "<slot>\n<json>", null bila penuh. */
    @JvmStatic
    external fun nativeRegistryAdd(json: String, name: String, color: String, url: String): String?

    /** Rename Space di slot. Balik "changed=0|1\n<json>". */
    @JvmStatic
    external fun nativeRegistryRename(json: String, slot: Int, newName: String): String

    /** Hapus Space di slot. Balik JSON baru. */
    @JvmStatic
    external fun nativeRegistryRemove(json: String, slot: Int): String

    /** Satu entri sebagai JSON, dicari dari suffix ("space<N>" / "aistudio"); null bila tidak ada. */
    @JvmStatic
    external fun nativeRegistryFindBySuffix(json: String, suffix: String): String?

    /** Suffix proses/direktori data WebView per slot: slot 7 = "aistudio", sisanya "space<N>". */
    @JvmStatic
    external fun nativeSuffixForSlot(slot: Int): String

    // ---- Fase 1: status Space (profile-core space_status) ----

    /** Baca space_<suffix>.txt ("1" = login); false bila gagal baca. */
    @JvmStatic
    external fun nativeStatusReadLogin(filesDir: String, suffix: String): Boolean

    /** Baca space_<suffix>_limit.txt: jam reset / "LIMIT" / null. */
    @JvmStatic
    external fun nativeStatusReadLimit(filesDir: String, suffix: String): String?

    /** Tulis file limit (reset kosong -> "LIMIT"). */
    @JvmStatic
    external fun nativeStatusWriteLimit(filesDir: String, suffix: String, reset: String)

    /** Hapus file limit. */
    @JvmStatic
    external fun nativeStatusClearLimit(filesDir: String, suffix: String)

    // ---- Fase 1: kunci app (profile-core lock) ----

    /** SHA-256 hex lowercase dari "$salt:$pin" (skema TIDAK BOLEH berubah — PIN lama). */
    @JvmStatic
    external fun nativeLockHash(pin: String, salt: String): String

    /** Benar bila hash PIN cocok dengan hash tersimpan. */
    @JvmStatic
    external fun nativeLockVerifyPin(pin: String, salt: String, storedHash: String): Boolean

    /** Catat satu percobaan gagal. Balik "<n>|<lockout 0|1>|<lockoutUntil>|<attemptsStored>". */
    @JvmStatic
    external fun nativeLockRecordFailure(attempts: Int, nowMs: Long): String

    /** Sisa percobaan (MAX_ATTEMPTS - attempts). */
    @JvmStatic
    external fun nativeLockAttemptsLeft(attempts: Int): Int

    /** Terkunci bila nowMs < lockoutUntil. */
    @JvmStatic
    external fun nativeLockIsLockedOut(nowMs: Long, lockoutUntil: Long): Boolean

    /** Sisa lockout dalam ms (negatif bila sudah lewat). */
    @JvmStatic
    external fun nativeLockoutRemainingMs(nowMs: Long, lockoutUntil: Long): Long
}
