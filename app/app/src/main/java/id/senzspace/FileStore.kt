package id.senzspace

import android.content.Context
import android.provider.DocumentsContract
import java.io.File
import org.json.JSONArray

// File Manager S1 (PRD F7): folder kerja per Space + Inbox Bersama + Arsip.
// Lokasi: app-specific external files dir (Android/data/.../files/SenzSpace)
// — masih "di dalam app" (D5), bukan folder publik; ekspor ke Download
// publik (D5) adalah slice berikutnya. DownloadManager menulis ke sini
// (tidak bisa ke filesDir internal — itu proses lain).
// Isi file HANYA dibaca/dipindah/dihapus oleh app; tidak ada sesi/secret
// yang disimpan di sini (cookie tetap di WebView data dir masing-masing).
object FileStore {
    const val ROOT = "SenzSpace"
    const val LIVE = "_live"

    data class Folder(val key: String, val name: String, val color: String)

    val FOLDERS = listOf(
        Folder("space1", "Claude 1", "#5B5BD6"),
        Folder("space2", "Claude 2", "#0EA5A5"),
        Folder("space3", "Claude 3", "#E07A5F"),
        Folder("space4", "Claude 4", "#E5B567"),
        Folder("space5", "Claude 5", "#7BC47F"),
        Folder("space6", "Claude 6", "#D66BA5"),
        Folder("aistudio", "AI Studio", "#38BDF8"),
        Folder("space8", "Space 8", "#A78BFA"),
        Folder("space9", "Space 9", "#22D3EE"),
        Folder("space10", "Space 10", "#FB7185"),
        Folder("_inbox", "_Inbox-Bersama", "#8A94A6"),
        Folder("_arsip", "_Arsip-Episode", "#8A94A6"),
        Folder("_log-crash", "_Log-Crash", "#8A94A6"),
        // Log diagnosis unduh blob (v0.1.15) — alasan gagal per unduhan.
        Folder("_log-blob", "_Log-Blob", "#8A94A6"),
        // v0.1.85 (audit CODE-05): log audit permintaan API
        // (_log-api/api.log) — satu baris per permintaan.
        Folder("_log-api", "_Log-Api", "#8A94A6"),
        // Thumbnail live Multi Live — kelihatan di File Manager supaya
        // bisa dicek langsung bila tile Beranda abu-abu (debug).
        Folder(LIVE, "_Live (thumbnail)", "#8A94A6")
    )

    fun folderByKey(key: String): Folder? = FOLDERS.find { it.key == key }

    // ---------- Delegasi Rust (fase 2) ----------
    // Tiap fungsi publik mencoba Rust dulu; bila native gagal
    // (Throwable apa pun) jatuh ke implementasi Kotlin lama
    // (legacy*, verbatim) — app tidak pernah mati karena Rust.
    // Aturan file (nama aman, kanonis di bawah root, nama unik)
    // sumber kebenarannya di rust/profile-core/src/file_store.rs.

    fun resolveUnderRoot(ctx: Context, vararg parts: String): File? {
        try {
            val partsJson = JSONArray(parts.toList()).toString()
            val p = RustBridge.nativeFsResolveUnderRoot(
                rootDir(ctx).absolutePath, partsJson
            ) ?: return legacyResolveUnderRoot(ctx, *parts)
            return File(p)
        } catch (_: Throwable) {
        }
        return legacyResolveUnderRoot(ctx, *parts)
    }

    fun isUnderRoot(ctx: Context, file: File): Boolean {
        return try {
            RustBridge.nativeFsIsUnderRoot(
                rootDir(ctx).absolutePath, file.absolutePath
            )
        } catch (_: Throwable) {
            legacyIsUnderRoot(ctx, file)
        }
    }

    fun folderDir(ctx: Context, key: String): File {
        return try {
            val p = RustBridge.nativeFsFolderDir(rootDir(ctx).absolutePath, key)
            File(p)
        } catch (_: Throwable) {
            legacyFolderDir(ctx, key)
        }
    }

    fun ensure(ctx: Context) {
        try {
            RustBridge.nativeFsEnsure(rootDir(ctx).absolutePath)
            return
        } catch (_: Throwable) {
        }
        legacyEnsure(ctx)
    }

    fun listFiles(ctx: Context, key: String): List<File> {
        try {
            val json = RustBridge.nativeFsListFiles(rootDir(ctx).absolutePath, key)
            val dir = folderDir(ctx, key)
            val arr = JSONArray(json)
            val out = ArrayList<File>(arr.length())
            for (i in 0 until arr.length()) {
                out.add(File(dir, arr.getJSONObject(i).getString("name")))
            }
            return out
        } catch (_: Throwable) {
        }
        return legacyListFiles(ctx, key)
    }

    fun listEntries(dir: File): List<File> {
        try {
            val json = RustBridge.nativeFsListEntries(dir.absolutePath)
            val arr = JSONArray(json)
            val out = ArrayList<File>(arr.length())
            for (i in 0 until arr.length()) {
                out.add(File(dir, arr.getJSONObject(i).getString("name")))
            }
            return out
        } catch (_: Throwable) {
        }
        return legacyListEntries(dir)
    }

    fun liveThumbFile(ctx: Context, suffix: String): File {
        return try {
            File(RustBridge.nativeFsLiveThumbFile(rootDir(ctx).absolutePath, suffix))
        } catch (_: Throwable) {
            legacyLiveThumbFile(ctx, suffix)
        }
    }

    fun liveStatusFile(ctx: Context, suffix: String): File {
        return try {
            File(RustBridge.nativeFsLiveStatusFile(rootDir(ctx).absolutePath, suffix))
        } catch (_: Throwable) {
            legacyLiveStatusFile(ctx, suffix)
        }
    }

    fun snapStuckFile(ctx: Context, suffix: String): File {
        return try {
            File(RustBridge.nativeFsSnapStuckFile(rootDir(ctx).absolutePath, suffix))
        } catch (_: Throwable) {
            legacySnapStuckFile(ctx, suffix)
        }
    }

    fun isSafeFileName(name: String): Boolean {
        return try {
            RustBridge.nativeFsIsSafeFileName(name)
        } catch (_: Throwable) {
            legacyIsSafeFileName(name)
        }
    }

    fun sanitizeFileName(name: String): String {
        return try {
            RustBridge.nativeFsSanitizeFileName(name)
        } catch (_: Throwable) {
            legacySanitizeFileName(name)
        }
    }

    fun uniqueFile(dir: File, name: String): File {
        try {
            val p = RustBridge.nativeFsUniqueFile(dir.absolutePath, name)
            if (p != null) return File(p)
        } catch (_: Throwable) {
        }
        // null dari Rust = nama tidak valid -> legacy melempar
        // IllegalArgumentException seperti dulu.
        return legacyUniqueFile(dir, name)
    }

    fun copy(ctx: Context, file: File, destKey: String): File? {
        try {
            val p = RustBridge.nativeFsCopy(
                rootDir(ctx).absolutePath, file.absolutePath, destKey
            )
            if (p != null) return File(p)
        } catch (_: Throwable) {
        }
        return legacyCopy(ctx, file, destKey)
    }

    fun rename(ctx: Context, file: File, newName: String): File? {
        try {
            val p = RustBridge.nativeFsRename(
                rootDir(ctx).absolutePath, file.absolutePath, newName
            )
            if (p != null) return File(p)
        } catch (_: Throwable) {
        }
        return legacyRename(ctx, file, newName)
    }

    fun newFolder(ctx: Context, parent: File, name: String): File? {
        try {
            val p = RustBridge.nativeFsNewFolder(
                rootDir(ctx).absolutePath, parent.absolutePath, name
            )
            if (p != null) return File(p)
        } catch (_: Throwable) {
        }
        return legacyNewFolder(ctx, parent, name)
    }

    fun totalBytesRecursive(dir: File): Long {
        return try {
            RustBridge.nativeFsTotalBytesRecursive(dir.absolutePath)
        } catch (_: Throwable) {
            legacyTotalBytesRecursive(dir)
        }
    }

    fun mimeType(file: File): String {
        return try {
            RustBridge.nativeFsMimeType(file.name)
        } catch (_: Throwable) {
            legacyMimeType(file)
        }
    }

    fun count(ctx: Context, key: String): Int {
        return try {
            RustBridge.nativeFsCount(rootDir(ctx).absolutePath, key)
        } catch (_: Throwable) {
            legacyCount(ctx, key)
        }
    }

    fun totalBytes(ctx: Context, key: String): Long {
        return try {
            RustBridge.nativeFsTotalBytes(rootDir(ctx).absolutePath, key)
        } catch (_: Throwable) {
            legacyTotalBytes(ctx, key)
        }
    }

    fun move(ctx: Context, file: File, destKey: String): File? {
        try {
            val p = RustBridge.nativeFsMove(
                rootDir(ctx).absolutePath, file.absolutePath, destKey
            )
            if (p != null) return File(p)
        } catch (_: Throwable) {
        }
        return legacyMove(ctx, file, destKey)
    }

    fun delete(ctx: Context, file: File): Boolean {
        return try {
            RustBridge.nativeFsDelete(rootDir(ctx).absolutePath, file.absolutePath)
        } catch (_: Throwable) {
            legacyDelete(ctx, file)
        }
    }

    fun formatSize(bytes: Long): String {
        return try {
            // "%.1f".format legacy memakai locale default; pemisah
            // desimal diambil dari locale yang sama.
            val sep = java.text.DecimalFormatSymbols.getInstance()
                .decimalSeparator.toString()
            RustBridge.nativeFsFormatSize(bytes, sep)
        } catch (_: Throwable) {
            legacyFormatSize(bytes)
        }
    }

    fun formatDate(millis: Long): String {
        return try {
            // SimpleDateFormat legacy memakai zona waktu perangkat.
            val tzMin = (java.util.TimeZone.getDefault().getOffset(millis) / 60000).toLong()
            RustBridge.nativeFsFormatDate(millis, tzMin)
        } catch (_: Throwable) {
            legacyFormatDate(millis)
        }
    }

    fun iconResFor(file: File): Int {
        return try {
            when (RustBridge.nativeFsIconCategory(file.name)) {
                "image" -> R.drawable.ic_fm_image
                "video" -> R.drawable.ic_fm_video
                "audio" -> R.drawable.ic_fm_audio
                "archive" -> R.drawable.ic_fm_archive
                "code" -> R.drawable.ic_fm_code
                else -> R.drawable.ic_fm_file
            }
        } catch (_: Throwable) {
            legacyIconResFor(file)
        }
    }

    fun isPreviewable(file: File): Boolean {
        return try {
            RustBridge.nativeFsIsPreviewable(file.name)
        } catch (_: Throwable) {
            legacyIsPreviewable(file)
        }
    }

    fun rootDir(ctx: Context): File {
        return ctx.getExternalFilesDir(ROOT)
            ?: File(ctx.filesDir, ROOT)
    }

    /** Folder thumbnail live Multi Live (S1): tiap proses :spaceN menulis
     *  tangkapan layar WebView-nya ke sini tiap 5 detik
     *  (<suffix>.png); Dashboard (proses utama) hanya MEMBACA file ini
     *  untuk tile grid — tidak ada sesi/secret di sini, cuma gambar. */
    fun liveDir(ctx: Context): File = File(rootDir(ctx), LIVE)

    private fun legacyLiveThumbFile(ctx: Context, suffix: String): File =
        File(liveDir(ctx), "$suffix.jpg")

    /** Status live per Space (v0.1.35): satu baris "alive|dom|pixels"
     *  (epoch-ms) — ditulis proses :spaceN, dibaca Beranda (proses utama).
     *  alive = detak terakhir proses; dom = perubahan DOM terakhir
     *  (Claude mengetik / timer jalan); pixels = terakhir kali gambar
     *  thumbnail BERUBAH. Isinya cuma angka — tanpa sesi/secret. */
    private fun legacyLiveStatusFile(ctx: Context, suffix: String): File =
        File(liveDir(ctx), "$suffix-status.txt")

    /** Penanda snapshot macet (v0.1.68, OPT-15): berisi epoch-ms
     *  terakhir latch snapshot direset paksa karena callback
     *  evaluateJavascript tidak menyala dalam 10 dtk (renderer hang).
     *  File terpisah (bukan kolom ke-4 status live) supaya parser
     *  Beranda yang mensyaratkan tepat 3 kolom tidak rusak. Dibaca
     *  ApiServer untuk field `snapshot_stuck_ms` di /spaces. */
    private fun legacySnapStuckFile(ctx: Context, suffix: String): File =
        File(liveDir(ctx), "$suffix-snapstuck.txt")

    /** v0.1.75 (audit #13): SATU gerbang path — canonicalize, wajib
     *  di bawah rootDir. Kembalikan null bila keluar root. */
    private fun legacyResolveUnderRoot(ctx: Context, vararg parts: String): File? {
        val root = try {
            rootDir(ctx).canonicalFile
        } catch (_: Exception) {
            return null
        }
        var cur = root
        for (part in parts) {
            if (part.isEmpty()) continue
            cur = File(cur, part)
        }
        val canon = try {
            cur.canonicalFile
        } catch (_: Exception) {
            return null
        }
        val rootPath = root.path + File.separator
        if (canon.path != root.path && !canon.path.startsWith(rootPath)) return null
        return canon
    }

    /** File HARUS di bawah rootDir (canonical). */
    private fun legacyIsUnderRoot(ctx: Context, file: File): Boolean {
        val root = try {
            rootDir(ctx).canonicalFile
        } catch (_: Exception) {
            return false
        }
        val canon = try {
            file.canonicalFile
        } catch (_: Exception) {
            return false
        }
        val rootPath = root.path + File.separator
        return canon.path == root.path || canon.path.startsWith(rootPath)
    }

    private fun legacyFolderDir(ctx: Context, key: String): File {
        // Kunci tidak valid (mis. "../") tidak pernah keluar dari
        // root — jatuh ke sentinel di bawah root, bukan ke luar.
        return resolveUnderRoot(ctx, key) ?: File(rootDir(ctx), "invalid-key")
    }

    /** Buat semua folder bila belum ada (dipanggil saat app dibuka). */
    private fun legacyEnsure(ctx: Context) {
        for (f in FOLDERS) {
            folderDir(ctx, f.key).mkdirs()
        }
        liveDir(ctx).mkdirs()
    }

    private fun legacyListFiles(ctx: Context, key: String): List<File> {
        val dir = folderDir(ctx, key)
        if (!dir.exists()) return emptyList()
        return dir.listFiles()?.filter { it.isFile }
            ?.sortedByDescending { it.lastModified() } ?: emptyList()
    }

    /** Entri satu folder (subfolder dulu, lalu file) untuk File Manager
     *  native v2: folder bisa dibuka (drill-down), file bisa dibuka /
     *  dibagikan / dipindah / disalin / diganti nama. */
    private fun legacyListEntries(dir: File): List<File> {
        if (!dir.exists()) return emptyList()
        val all = dir.listFiles() ?: return emptyList()
        val folders = all.filter { it.isDirectory }.sortedBy { it.name.lowercase() }
        val files = all.filter { it.isFile }.sortedByDescending { it.lastModified() }
        return folders + files
    }

    /** v0.1.85 (audit CODE-01 + CODE-07): nama file aman dipakai
     *  sebagai SATU nama file di dalam satu folder — tanpa pemisah
     *  path, tanpa "..", tanpa NUL/CR/LF/quote, bukan absolut, bukan
     *  "." atau "..". Dipakai semua gerbang yang menerima nama file
     *  dari luar (POST /upload, jembatan unduh blob). */
    private fun legacyIsSafeFileName(name: String): Boolean {
        if (name.isBlank()) return false
        if (name == "." || name == "..") return false
        if (name.contains("..")) return false
        if (name.contains('/') || name.contains('\\')) return false
        if (name.contains('\u0000') || name.contains('\r') ||
            name.contains('\n') || name.contains('"')
        ) return false
        if (name.startsWith("/")) return false
        return true
    }

    /** v0.1.85 (audit CODE-07): nama file yang aman ditaruh di header
     *  Content-Disposition — karakter yang bisa memutus header (CR/LF/
     *  quote) diganti "_". BUKAN untuk menerima nama traversal: nama
     *  traversal DITOLAK di gerbang (isSafeFileName), bukan disanitasi
     *  diam-diam. */
    private fun legacySanitizeFileName(name: String): String {
        var s = name.map { c ->
            if (c == '/' || c == '\\' || c == '\u0000' || c == '\r' ||
                c == '\n' || c == '"'
            ) '_' else c
        }.joinToString("")
        while (".." in s) s = s.replace("..", "__")
        s = s.trim()
        if (s.isEmpty() || s == "." || s == "..") return "file"
        return s
    }

    /** Nama file yang belum dipakai di folder (bentrok → tambah (1), (2)).
     *  v0.1.85 (audit CODE-01, sink): nama TIDAK AMAN (isSafeFileName)
     *  DITOLAK dengan IllegalArgumentException — JANGAN PERNAH
     *  disanitasi diam-diam jadi nama lain; dan file hasil WAJIB
     *  kanonis di dalam dir (penahanan terhadap dir symlink). Semua
     *  pemanggil sudah memvalidasi nama di gerbang atau menangkap
     *  exception ini (simpan gagal jujur). */
    private fun legacyUniqueFile(dir: File, name: String): File {
        if (!isSafeFileName(name)) {
            throw IllegalArgumentException("nama file tidak valid: $name")
        }
        val dirCanon = try {
            dir.canonicalFile
        } catch (_: Exception) {
            dir
        }
        var dest = File(dirCanon, name)
        val destCanon = try {
            dest.canonicalFile
        } catch (_: Exception) {
            dest
        }
        if (destCanon.parentFile != dirCanon) {
            throw IllegalArgumentException("nama file keluar dari folder: $name")
        }
        if (!dest.exists()) return dest
        val base = dest.nameWithoutExtension
        val ext = dest.extension.let { if (it.isEmpty()) "" else ".$it" }
        var i = 1
        while (dest.exists()) {
            dest = File(dirCanon, "$base ($i)$ext")
            i++
        }
        return dest
    }

    /** Salin file ke folder tujuan (nama bentrok → tambah (1), (2), dst). */
    private fun legacyCopy(ctx: Context, file: File, destKey: String): File? {
        if (!isUnderRoot(ctx, file)) return null
        val destDir = folderDir(ctx, destKey)
        destDir.mkdirs()
        var dest = File(destDir, file.name)
        if (dest.exists()) {
            val base = file.nameWithoutExtension
            val ext = file.extension.let { if (it.isEmpty()) "" else ".$it" }
            var i = 1
            while (dest.exists()) {
                dest = File(destDir, "$base ($i)$ext")
                i++
            }
        }
        return try {
            if (file.isDirectory) file.copyRecursively(dest) else file.copyTo(dest, overwrite = false)
            dest
        } catch (e: Exception) {
            null
        }
    }

    /** Ganti nama file di tempat (nama bentrok → tambah (1), (2), dst). */
    private fun legacyRename(ctx: Context, file: File, newName: String): File? {
        if (!isUnderRoot(ctx, file)) return null
        val clean = newName.trim()
        if (clean.isEmpty() || clean.contains("/") || clean.contains("\\")) return null
        var dest = File(file.parentFile, clean)
        if (dest.exists() && dest != file) {
            val base = dest.nameWithoutExtension
            val ext = dest.extension.let { if (it.isEmpty()) "" else ".$it" }
            var i = 1
            while (dest.exists()) {
                dest = File(file.parentFile, "$base ($i)$ext")
                i++
            }
        }
        return if (file.renameTo(dest)) dest else null
    }

    /** Buat subfolder di dalam folder kerja (mis. per episode di _Arsip). */
    private fun legacyNewFolder(ctx: Context, parent: File, name: String): File? {
        if (!isUnderRoot(ctx, parent)) return null
        val clean = name.trim()
        if (clean.isEmpty() || clean.contains("/") || clean.contains("\\")) return null
        val dir = File(parent, clean)
        if (dir.exists()) return null
        return if (dir.mkdirs()) dir else null
    }

    /** Total ukuran semua file di bawah satu folder (rekursif, untuk
     *  info penyimpanan di Pengaturan). */
    private fun legacyTotalBytesRecursive(dir: File): Long {
        if (!dir.exists()) return 0L
        var total = 0L
        dir.walkTopDown().forEach { if (it.isFile) total += it.length() }
        return total
    }

    private fun legacyMimeType(file: File): String {
        return android.webkit.MimeTypeMap.getSingleton()
            .getMimeTypeFromExtension(file.extension.lowercase())
            ?: "application/octet-stream"
    }

    private fun legacyCount(ctx: Context, key: String): Int = listFiles(ctx, key).size

    private fun legacyTotalBytes(ctx: Context, key: String): Long =
        listFiles(ctx, key).sumOf { it.length() }

    /** Pindah file ke folder tujuan. Nama bentrok → tambah (1), (2), dst. */
    private fun legacyMove(ctx: Context, file: File, destKey: String): File? {
        if (!isUnderRoot(ctx, file)) return null
        val destDir = folderDir(ctx, destKey)
        destDir.mkdirs()
        var dest = File(destDir, file.name)
        if (dest.exists()) {
            val base = file.nameWithoutExtension
            val ext = file.extension.let { if (it.isEmpty()) "" else ".$it" }
            var i = 1
            while (dest.exists()) {
                dest = File(destDir, "$base ($i)$ext")
                i++
            }
        }
        return if (file.renameTo(dest)) dest else null
    }

    /** Hapus file atau folder beserta isinya (rekursif untuk folder). */
    private fun legacyDelete(ctx: Context, file: File): Boolean {
        if (!isUnderRoot(ctx, file)) return false
        return if (file.isDirectory) file.deleteRecursively() else file.delete()
    }

    // ---------- Custom path ekspor (v0.1.31) ----------
    // Folder ekspor bisa dipilih pengguna (SAF): URI pohon dokumen
    // disimpan persisten di SharedPreferences "senzspace_ui".
    // Tanpa pilihan custom, ekspor tetap ke Download/SenzSpace.

    private const val PREFS_UI = "senzspace_ui"
    private const val KEY_EXPORT_URI = "export_tree_uri"
    private const val KEY_EXPORT_NAME = "export_tree_name"

    fun customExportUri(ctx: Context): android.net.Uri? {
        val s = ctx.getSharedPreferences(PREFS_UI, Context.MODE_PRIVATE)
            .getString(KEY_EXPORT_URI, null) ?: return null
        return android.net.Uri.parse(s)
    }

    fun customExportName(ctx: Context): String? =
        ctx.getSharedPreferences(PREFS_UI, Context.MODE_PRIVATE)
            .getString(KEY_EXPORT_NAME, null)

    fun setCustomExport(ctx: Context, uri: android.net.Uri, name: String) {
        ctx.getSharedPreferences(PREFS_UI, Context.MODE_PRIVATE).edit()
            .putString(KEY_EXPORT_URI, uri.toString())
            .putString(KEY_EXPORT_NAME, name)
            .apply()
    }

    fun clearCustomExport(ctx: Context) {
        ctx.getSharedPreferences(PREFS_UI, Context.MODE_PRIVATE).edit()
            .remove(KEY_EXPORT_URI)
            .remove(KEY_EXPORT_NAME)
            .apply()
    }

    /** Label lokasi ekspor yang dipakai di toast + Pengaturan. */
    fun exportLocationLabel(ctx: Context): String =
        customExportName(ctx) ?: "Download/SenzSpace"

    /** Ekspor file ke folder publik Download/SenzSpace (D5) — sadar dipilih
     *  pengguna per file; folder kerja utama tetap di dalam app.
     *  Android 10+: MediaStore (tanpa izin tulis). Di bawah itu: tulis
     *  langsung ke folder publik. Kembalikan nama file bila berhasil. */
    /** v0.1.31: bila folder ekspor custom dipilih, tulis ke pohon
     *  dokumen itu (SAF). Gagal → jatuh ke jalur lama (MediaStore).
     *  Kembalikan nama file bila berhasil, null bila gagal. */
    fun exportToDownloads(ctx: Context, file: File): String? {
        val treeUri = customExportUri(ctx)
        if (treeUri != null) {
            try {
                val cr = ctx.contentResolver
                val docUri = DocumentsContract.buildDocumentUriUsingTree(
                    treeUri,
                    DocumentsContract.getTreeDocumentId(treeUri)
                )
                // v0.1.85 (audit CODE-11): JANGAN PERNAH hapus file
                // pengguna bernama sama — pakai nama unik (pola
                // uniqueFile: "nama (1).ext") supaya file lama tetap
                // ada bila pembuatan salinan gagal sesudahnya.
                // (TOCTOU: nama bisa dibuat app lain di sela probe —
                // createDocument tetap membuat dokumen baru, bukan
                // menimpa; yang dijamin = file lama tidak dihapus.)
                var finalName = file.name
                if (findInTree(cr, docUri, finalName) != null) {
                    val base = file.nameWithoutExtension
                    val ext = file.extension.let { if (it.isEmpty()) "" else ".$it" }
                    var i = 1
                    while (findInTree(cr, docUri, "$base ($i)$ext") != null) i++
                    finalName = "$base ($i)$ext"
                }
                val newDoc = DocumentsContract.createDocument(
                    cr, docUri, mimeType(file), finalName
                ) ?: return exportToDownloadsLegacy(ctx, file)
                cr.openOutputStream(newDoc)?.use { out ->
                    file.inputStream().use { it.copyTo(out) }
                }
                return finalName
            } catch (e: Exception) {
                return exportToDownloadsLegacy(ctx, file)
            }
        }
        return exportToDownloadsLegacy(ctx, file)
    }

    /** Cari dokumen bernama `name` langsung di bawah folder `dirUri`. */
    private fun findInTree(
        cr: android.content.ContentResolver,
        dirUri: android.net.Uri,
        name: String
    ): android.net.Uri? {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(
            dirUri, DocumentsContract.getTreeDocumentId(dirUri)
        )
        cr.query(
            childrenUri,
            arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID),
            "${DocumentsContract.Document.COLUMN_DISPLAY_NAME}=?",
            arrayOf(name), null
        )?.use { c ->
            if (c.moveToFirst()) {
                val id = c.getString(0)
                return DocumentsContract.buildDocumentUriUsingTree(dirUri, id)
            }
        }
        return null
    }

    /** Jalur ekspor lama (MediaStore / direktori publik). */
    private fun exportToDownloadsLegacy(ctx: Context, file: File): String? {
        return try {
            if (android.os.Build.VERSION.SDK_INT >= 29) {
                val mime = android.webkit.MimeTypeMap.getSingleton()
                    .getMimeTypeFromExtension(file.extension.lowercase())
                    ?: "application/octet-stream"
                val values = android.content.ContentValues().apply {
                    put(android.provider.MediaStore.Downloads.DISPLAY_NAME, file.name)
                    put(android.provider.MediaStore.Downloads.MIME_TYPE, mime)
                    put(
                        android.provider.MediaStore.Downloads.RELATIVE_PATH,
                        "Download/SenzSpace"
                    )
                }
                val resolver = ctx.contentResolver
                val uri = resolver.insert(
                    android.provider.MediaStore.Downloads.EXTERNAL_CONTENT_URI,
                    values
                ) ?: return null
                resolver.openOutputStream(uri)?.use { out ->
                    file.inputStream().use { it.copyTo(out) }
                }
                file.name
            } else {
                val destDir = File(
                    android.os.Environment.getExternalStoragePublicDirectory(
                        android.os.Environment.DIRECTORY_DOWNLOADS
                    ),
                    "SenzSpace"
                )
                destDir.mkdirs()
                var dest = File(destDir, file.name)
                if (dest.exists()) {
                    val base = file.nameWithoutExtension
                    val ext = file.extension.let { if (it.isEmpty()) "" else ".$it" }
                    var i = 1
                    while (dest.exists()) {
                        dest = File(destDir, "$base ($i)$ext")
                        i++
                    }
                }
                file.copyTo(dest, overwrite = false)
                dest.name
            }
        } catch (e: Exception) {
            null
        }
    }

    private fun legacyFormatSize(bytes: Long): String {
        return when {
            bytes < 1024 -> "$bytes B"
            bytes < 1024 * 1024 -> "%.1f KB".format(bytes / 1024.0)
            bytes < 1024 * 1024 * 1024 -> "%.1f MB".format(bytes / (1024.0 * 1024.0))
            else -> "%.2f GB".format(bytes / (1024.0 * 1024.0 * 1024.0))
        }
    }

    private fun legacyFormatDate(millis: Long): String {
        val sdf = java.text.SimpleDateFormat("dd MMM HH:mm", java.util.Locale("id", "ID"))
        return sdf.format(java.util.Date(millis))
    }

    /** Ikon vektor minimalis per tipe file (ganti emoji, v0.1.13).
     *  Stroke putih di XML; warna akhir diatur tint di pemanggil. */
    private fun legacyIconResFor(file: File): Int {
        return when (file.extension.lowercase()) {
            "jpg", "jpeg", "png", "webp", "gif" -> R.drawable.ic_fm_image
            "mp4", "mov", "webm" -> R.drawable.ic_fm_video
            "mp3", "wav", "ogg", "m4a" -> R.drawable.ic_fm_audio
            "zip", "rar", "7z" -> R.drawable.ic_fm_archive
            "md", "txt", "srt", "json", "csv", "html", "htm" -> R.drawable.ic_fm_code
            else -> R.drawable.ic_fm_file
        }
    }

    /** Bisa dilihat di dalam app (Fungsi View, v0.1.13)? Gambar, teks,
     *  dan video bisa; audio/PDF/zip/dll dilempar ke app lain (Buka). */
    private fun legacyIsPreviewable(file: File): Boolean {
        return when (file.extension.lowercase()) {
            "jpg", "jpeg", "png", "webp", "gif",
            "md", "txt", "srt", "json", "csv", "html", "htm",
            "mp4", "mov", "webm" -> true
            else -> false
        }
    }
}
