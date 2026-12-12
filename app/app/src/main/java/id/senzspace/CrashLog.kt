package id.senzspace

import android.content.Context
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

// Penangkap crash (temuan HP 20:35 WIB 16 Nov: FC masih muncul di build S1
// saat login akun 3-6, tanpa logcat yang bisa ditarik — adbd mati, rish mati).
// Handler ini menulis jejak crash ke folder _Log-Crash (File Manager) SEBELUM
// proses mati, supaya penyebab FC bisa dibaca + diekspor, bukan ditebak.
// Dipasang di tiap Activity utama (Main/Browser/File Manager) karena tiap
// proses (:space1..:space6, :aistudio, utama) punya handler sendiri.
object CrashLog {
    private const val FOLDER = "_log-crash"

    // Gerbang akhir v0.1.92: pasang SEKALI per proses. Dulu tiap
    // onCreate membungkus handler lama lagi — rantai handler menumpuk
    // (satu crash menulis N file) dan closure menangkap Activity
    // sehingga Activity terakhir bocor seumur proses.
    @Volatile private var installed = false

    fun install(ctx: Context) {
        if (installed) return
        installed = true
        val appCtx = ctx.applicationContext
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            try {
                val dir = File(FileStore.rootDir(appCtx), FOLDER)
                dir.mkdirs()
                // v0.1.85 (audit CODE-14): nama UNIK per crash —
                // milidetik + 8 heks acak — supaya dua crash dalam
                // detik yang sama tidak saling menimpa (dulu
                // "crash-yyyyMMdd-HHmmss.txt" + writeText menimpa).
                val stamp = SimpleDateFormat("yyyyMMdd-HHmmss-SSS", Locale.US).format(Date())
                val uniq = java.util.UUID.randomUUID().toString()
                    .replace("-", "").take(8)
                val file = File(dir, "crash-$stamp-$uniq.txt")
                val info = StringBuilder()
                info.append("SenzSpace ${BuildConfig.VERSION_NAME} (build ${BuildConfig.VERSION_CODE})\n")
                info.append("Waktu: $stamp\n")
                info.append("HP: ${android.os.Build.MANUFACTURER} ${android.os.Build.MODEL} ")
                info.append("Android ${android.os.Build.VERSION.RELEASE} (SDK ${android.os.Build.VERSION.SDK_INT})\n")
                info.append("Proses: ${android.os.Process.myPid()} / thread: ${thread.name}\n\n")
                info.append(android.util.Log.getStackTraceString(error))
                file.writeText(info.toString())
            } catch (ignored: Exception) {
                // Penangkap crash tidak boleh ikut crash.
            }
            previous?.uncaughtException(thread, error)
        }
    }
}
