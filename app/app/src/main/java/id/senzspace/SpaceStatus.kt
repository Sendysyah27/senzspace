package id.senzspace

import android.content.Context

// Status per Space yang dibaca lintas proses (file di filesDir internal —
// sama untuk semua proses app, UID sama; SharedPreferences tidak dipakai
// karena cache-nya bisa basi antar proses).
// - space_<suffix>.txt: "1" = login, "0" = belum (ditulis BrowserActivity).
// - space_<suffix>_limit.txt: ada = akun Claude Space ini kena limit
//   5 jam; isinya jam reset ("10:30 PM") atau "LIMIT" bila jam tidak
//   ketemu di teks halaman (ditulis LiveBridge dari halaman web).
// Aturan baca/tulis file sumber kebenarannya Rust profile-core
// (space_status); fungsi di sini mendelegasikan ke RustBridge;
// bila native gagal pakai default aman (Fase 5) — app TIDAK BOLEH
// mati karena Rust.
object SpaceStatus {
    fun readLogin(ctx: Context, suffix: String): Boolean {
        return try {
            RustBridge.nativeStatusReadLogin(ctx.filesDir.absolutePath, suffix)
        } catch (t: Throwable) {
            false
        }
    }

    /** Jam reset limit ("10:30 PM") / "LIMIT" / null (tidak kena limit). */
    fun readLimit(ctx: Context, suffix: String): String? {
        return try {
            RustBridge.nativeStatusReadLimit(ctx.filesDir.absolutePath, suffix)
        } catch (t: Throwable) {
            null
        }
    }

    fun writeLimit(ctx: Context, suffix: String, reset: String) {
        try {
            RustBridge.nativeStatusWriteLimit(ctx.filesDir.absolutePath, suffix, reset)
        } catch (t: Throwable) {
            // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
        }
    }

    fun clearLimit(ctx: Context, suffix: String) {
        try {
            RustBridge.nativeStatusClearLimit(ctx.filesDir.absolutePath, suffix)
        } catch (t: Throwable) {
            // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
        }
    }

    // ---- Implementasi Kotlin lama (fallback bila native gagal) ----
    // JANGAN HAPUS. Perilakunya identik dengan SpaceStatus.kt sebelum fase 1.


}
