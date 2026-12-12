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
        Folder("space11", "Space 11", "#5B5BD6"),
        Folder("space12", "Space 12", "#0EA5A5"),
        Folder("space13", "Space 13", "#E07A5F"),
        Folder("space14", "Space 14", "#E5B567"),
        Folder("space15", "Space 15", "#7BC47F"),
        Folder("space16", "Space 16", "#D66BA5"),
        Folder("space17", "Space 17", "#38BDF8"),
        Folder("space18", "Space 18", "#A78BFA"),
        Folder("space19", "Space 19", "#22D3EE"),
        Folder("space20", "Space 20", "#FB7185"),
        Folder("space21", "Space 21", "#5B5BD6"),
        Folder("space22", "Space 22", "#0EA5A5"),
        Folder("space23", "Space 23", "#E07A5F"),
        Folder("space24", "Space 24", "#E5B567"),
        Folder("space25", "Space 25", "#7BC47F"),
        Folder("space26", "Space 26", "#D66BA5"),
        Folder("space27", "Space 27", "#38BDF8"),
        Folder("space28", "Space 28", "#A78BFA"),
        Folder("space29", "Space 29", "#22D3EE"),
        Folder("space30", "Space 30", "#FB7185"),
        Folder("_inbox", "_Inbox-Bersama", "#8E8E93"),
        Folder("_arsip", "_Arsip-Episode", "#8E8E93"),
        Folder("_log-crash", "_Log-Crash", "#8E8E93"),
        // Log diagnosis unduh blob (v0.1.15) — alasan gagal per unduhan.
        Folder("_log-blob", "_Log-Blob", "#8E8E93"),
        // v0.1.85 (audit CODE-05): log audit permintaan API
        // (_log-api/api.log) — satu baris per permintaan.
        Folder("_log-api", "_Log-Api", "#8E8E93"),
        // Thumbnail live Multi Live — kelihatan di File Manager supaya
        // bisa dicek langsung bila tile Beranda abu-abu (debug).
        Folder(LIVE, "_Live (thumbnail)", "#8E8E93")
    )



    // ---------- Delegasi Rust (fase 2) ----------
    // Tiap fungsi publik mencoba Rust dulu; bila native gagal
    // (Throwable apa pun) pakai default aman (Fase 5) — app tidak
    // pernah mati karena Rust.
    // Aturan file (nama aman, kanonis di bawah root, nama unik)
    // sumber kebenarannya di rust/profile-core/src/file_store.rs.

    fun resolveUnderRoot(ctx: Context, vararg parts: String): File? {
        try {
            val partsJson = JSONArray(parts.toList()).toString()
            val p = RustBridge.nativeFsResolveUnderRoot(
                rootDir(ctx).absolutePath, partsJson
            ) ?: return null
            return File(p)
        } catch (_: Throwable) {
        }
        return null
    }



    fun folderDir(ctx: Context, key: String): File {
        return try {
            val p = RustBridge.nativeFsFolderDir(rootDir(ctx).absolutePath, key)
            File(p)
        } catch (_: Throwable) {
            resolveUnderRoot(ctx, key) ?: File(rootDir(ctx), "invalid-key")
        }
    }

    /** Suffix Space terdaftar (registry = sumber kebenaran tampilan). */
    private fun registeredSuffixes(ctx: Context): List<String> =
        SpaceRegistry.load(ctx).map { SpaceRegistry.suffixForSlot(it.slot) }

    /** Folder yang ditampilkan: Space terdaftar + folder bersama
     *  (kunci `_…`). Space belum dibuat/dihapus tidak ditampilkan.
     *  Nama folder Space mengikuti nama di registry. Filter
     *  diputuskan Rust (file_store::visible_folders); fallback
     *  filter yang sama atas FOLDERS bila native gagal. */
    fun visibleFolders(ctx: Context): List<Folder> =
        visibleFolders(ctx, SpaceRegistry.load(ctx))

    /** Sama seperti visibleFolders(ctx) tetapi registry sudah dibaca
     *  pemanggil — daftar folder FM membaca registry sekali saja. */
    fun visibleFolders(
        ctx: Context,
        entries: List<SpaceRegistry.SpaceEntry>
    ): List<Folder> {
        val suffixes = entries.map { SpaceRegistry.suffixForSlot(it.slot) }
        val nameBySuffix = entries.associate {
            SpaceRegistry.suffixForSlot(it.slot) to it.name
        }
        val base = try {
            val json = RustBridge.nativeFsFolders(JSONArray(suffixes).toString())
            val arr = JSONArray(json)
            List(arr.length()) { i ->
                val o = arr.getJSONObject(i)
                Folder(o.getString("key"), o.getString("name"), o.getString("color"))
            }
        } catch (_: Throwable) {
            FOLDERS.filter { it.key.startsWith("_") || it.key in suffixes }
        }
        return base.map { f ->
            nameBySuffix[f.key]?.let { f.copy(name = it) } ?: f
        }
    }

    fun ensure(ctx: Context) {
        try {
            RustBridge.nativeFsEnsure(
                rootDir(ctx).absolutePath,
                JSONArray(registeredSuffixes(ctx)).toString()
            )
            return
        } catch (_: Throwable) {
        }
        // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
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
        return emptyList()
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
        return emptyList()
    }

    fun liveThumbFile(ctx: Context, suffix: String): File {
        return try {
            File(RustBridge.nativeFsLiveThumbFile(rootDir(ctx).absolutePath, suffix))
        } catch (_: Throwable) {
            File(liveDir(ctx), "$suffix.jpg")
        }
    }

    fun liveStatusFile(ctx: Context, suffix: String): File {
        return try {
            File(RustBridge.nativeFsLiveStatusFile(rootDir(ctx).absolutePath, suffix))
        } catch (_: Throwable) {
            File(liveDir(ctx), "$suffix-status.txt")
        }
    }

    fun snapStuckFile(ctx: Context, suffix: String): File {
        return try {
            File(RustBridge.nativeFsSnapStuckFile(rootDir(ctx).absolutePath, suffix))
        } catch (_: Throwable) {
            File(liveDir(ctx), "$suffix-snapstuck.txt")
        }
    }

    fun isSafeFileName(name: String): Boolean {
        return try {
            RustBridge.nativeFsIsSafeFileName(name)
        } catch (_: Throwable) {
            false
        }
    }

    fun sanitizeFileName(name: String): String {
        return try {
            RustBridge.nativeFsSanitizeFileName(name)
        } catch (_: Throwable) {
            "file"
        }
    }

    fun uniqueFile(dir: File, name: String): File {
        try {
            val p = RustBridge.nativeFsUniqueFile(dir.absolutePath, name)
            if (p != null) return File(p)
        } catch (_: Throwable) {
        }
        // null dari Rust = nama tidak valid -> lempar
        // IllegalArgumentException seperti dulu.
        throw IllegalArgumentException("nama file tidak valid: $name")
    }

    fun copy(ctx: Context, file: File, destKey: String): File? {
        try {
            val p = RustBridge.nativeFsCopy(
                rootDir(ctx).absolutePath, file.absolutePath, destKey
            )
            if (p != null) return File(p)
        } catch (_: Throwable) {
        }
        return null
    }

    fun rename(ctx: Context, file: File, newName: String): File? {
        try {
            val p = RustBridge.nativeFsRename(
                rootDir(ctx).absolutePath, file.absolutePath, newName
            )
            if (p != null) return File(p)
        } catch (_: Throwable) {
        }
        // Fase 5: fallback dihapus — rename gagal (aman: file asli utuh, tidak ada rename setengah jalan).
        return null
    }

    fun newFolder(ctx: Context, parent: File, name: String): File? {
        try {
            val p = RustBridge.nativeFsNewFolder(
                rootDir(ctx).absolutePath, parent.absolutePath, name
            )
            if (p != null) return File(p)
        } catch (_: Throwable) {
        }
        return null
    }

    fun totalBytesRecursive(dir: File): Long {
        return try {
            RustBridge.nativeFsTotalBytesRecursive(dir.absolutePath)
        } catch (_: Throwable) {
            0L
        }
    }

    fun mimeType(file: File): String {
        return try {
            RustBridge.nativeFsMimeType(file.name)
        } catch (_: Throwable) {
            "application/octet-stream"
        }
    }

    fun count(ctx: Context, key: String): Int {
        return try {
            RustBridge.nativeFsCount(rootDir(ctx).absolutePath, key)
        } catch (_: Throwable) {
            0
        }
    }

    fun totalBytes(ctx: Context, key: String): Long {
        return try {
            RustBridge.nativeFsTotalBytes(rootDir(ctx).absolutePath, key)
        } catch (_: Throwable) {
            0L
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
        return null
    }

    fun delete(ctx: Context, file: File): Boolean {
        return try {
            RustBridge.nativeFsDelete(rootDir(ctx).absolutePath, file.absolutePath)
        } catch (_: Throwable) {
            false
        }
    }

    fun formatSize(bytes: Long): String {
        return try {
            // "%.1f".format memakai locale default; pemisah
            // desimal diambil dari locale yang sama.
            val sep = java.text.DecimalFormatSymbols.getInstance()
                .decimalSeparator.toString()
            RustBridge.nativeFsFormatSize(bytes, sep)
        } catch (_: Throwable) {
            ""
        }
    }

    fun formatDate(millis: Long): String {
        return try {
            // SimpleDateFormat memakai zona waktu perangkat.
            val tzMin = (java.util.TimeZone.getDefault().getOffset(millis) / 60000).toLong()
            RustBridge.nativeFsFormatDate(millis, tzMin)
        } catch (_: Throwable) {
            ""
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
            0
        }
    }

    fun isPreviewable(file: File): Boolean {
        return try {
            RustBridge.nativeFsIsPreviewable(file.name)
        } catch (_: Throwable) {
            false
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


    

    
}
