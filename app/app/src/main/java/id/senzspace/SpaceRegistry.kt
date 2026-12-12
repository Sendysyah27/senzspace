package id.senzspace

import android.content.Context
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

// Registry Space (S1 CRUD, D1–D2): daftar Space tersimpan, maks 30.
// Slot 1-30 = proses + direktori data WebView tetap (space1..space6,
// aistudio untuk slot 7, space8..space30). Nama/warna/URL bisa diubah;
// preset 9 (Claude 1-6 + AI Studio + YT Studio slot 9-10, sejak
// v0.1.58) juga boleh diubah/dihapus permanen (D2) — load TIDAK
// pernah re-seed preset yang sudah dihapus.
// Disimpan sebagai JSON di SharedPreferences — BUKAN sesi/secret, hanya
// nama + warna + URL. Aturan maks 30 (D1): sumber kebenaran adalah Rust
// profile-core (slot_registry); fungsi publik di sini mendelegasikan ke
// RustBridge; bila native gagal (loadLibrary gagal /
// UnsatisfiedLinkError / exception apa pun) pakai default aman
// (Fase 5) — app TIDAK BOLEH mati karena Rust.
object SpaceRegistry {
    private const val PREFS = "senzspace_registry"
    private const val KEY_SPACES = "spaces_json"
    const val MAX_SPACES = 30

    data class SpaceEntry(
        val slot: Int,
        val name: String,
        val color: String,
        val url: String,
        val preset: Boolean,
        val icon: String = ""
    )

    // 10 pertama urutan lama (warna Space lama tidak berubah);
    // 8 tambahan v0.1.94 untuk picker yang lebih kaya.
    val PALETTE = listOf(
        "#5B5BD6", "#0EA5A5", "#E07A5F", "#E5B567", "#7BC47F",
        "#D66BA5", "#38BDF8", "#A78BFA", "#22D3EE", "#FB7185",
        "#F97316", "#84CC16", "#14B8A6", "#3B82F6", "#8B5CF6",
        "#EC4899", "#78716C", "#1C1C1E"
    )

    fun suffixForSlot(slot: Int): String {
        return try {
            RustBridge.nativeSuffixForSlot(slot)
        } catch (t: Throwable) {
            if (slot == 7) "aistudio" else "space$slot"
        }
    }

    fun activityForSlot(slot: Int): Class<*> {
        // Fase 8: nama kelas diputuskan Rust (slot_registry), fallback
        // pemetaan hitung yang sama (pola suffixForSlot fase 1).
        val simple = try {
            RustBridge.nativeRegistryActivitySimpleName(slot)
        } catch (t: Throwable) { null } ?: when (slot) {
            7 -> "AiStudioActivity"
            in 1..30 -> "Space${slot}Activity"
            else -> "Space10Activity"
        }
        return Class.forName("id.senzspace.$simple")
    }

    // v0.1.58: preset YT Studio slot 9-10.
    // Warna = 2 warna PALETTE pertama yang belum terpakai (slot 1-7 pakai
    // 7 warna pertama; slot 8 Transkrip menduplikasi #E5B567 milik slot 4).
    // Aturan Space (maks 30, preset) sumber kebenarannya Rust profile-core;
    // entri ini cermin di shell, sama seperti preset lain di seed().
    private val YT_STUDIO_ENTRIES = listOf(
        SpaceEntry(9, "YT Studio", "#A78BFA", "https://studio.youtube.com", true),
        SpaceEntry(10, "YT Studio 2", "#22D3EE", "https://studio.youtube.com", true)
    )

    private fun seed(): List<SpaceEntry> = listOf(
        SpaceEntry(1, "Claude 1", "#5B5BD6", "https://claude.ai", true),
        SpaceEntry(2, "Claude 2", "#0EA5A5", "https://claude.ai", true),
        SpaceEntry(3, "Claude 3", "#E07A5F", "https://claude.ai", true),
        SpaceEntry(4, "Claude 4", "#E5B567", "https://claude.ai", true),
        SpaceEntry(5, "Claude 5", "#7BC47F", "https://claude.ai", true),
        SpaceEntry(6, "Claude 6", "#D66BA5", "https://claude.ai", true),
        SpaceEntry(7, "AI Studio", "#38BDF8", "https://aistudio.google.com", true)
    ) + YT_STUDIO_ENTRIES

    // ---- Bantuan penyimpanan + parse (dipakai jalur Rust) ----

    // Sumber utama file (v0.1.94): SharedPreferences MODE_PRIVATE
    // di-cache per proses, jadi proses Space yang sudah jalan tidak
    // melihat edit ikon/nama dari proses main. File dibaca segar
    // tiap load; prefs lama jadi fallback migrasi + mirror.
    private fun registryFile(ctx: Context): File =
        File(ctx.filesDir, "spaces_registry.json")

    private fun rawJson(ctx: Context): String? {
        try {
            val f = registryFile(ctx)
            if (f.isFile) {
                val text = f.readText()
                if (text.isNotBlank()) return text
            }
        } catch (t: Throwable) {
            // Jatuh ke prefs lama di bawah.
        }
        return ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .getString(KEY_SPACES, null)
    }

    private fun saveJson(ctx: Context, json: String) {
        try {
            val f = registryFile(ctx)
            val tmp = File(ctx.filesDir, "spaces_registry.json.tmp")
            tmp.writeText(json)
            if (!tmp.renameTo(f)) {
                f.writeText(json)
                tmp.delete()
            }
        } catch (t: Throwable) {
            // Mirror prefs di bawah tetap jalan.
        }
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putString(KEY_SPACES, json).apply()
    }

    private fun parseEntries(json: String): MutableList<SpaceEntry> {
        val arr = JSONArray(json)
        val out = mutableListOf<SpaceEntry>()
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            out.add(
                SpaceEntry(
                    o.getInt("slot"),
                    o.getString("name"),
                    o.getString("color"),
                    o.getString("url"),
                    o.optBoolean("preset", false),
                    o.optString("icon", "")
                )
            )
        }
        return out
    }

    private fun parseEntry(json: String): SpaceEntry {
        val o = JSONObject(json)
        return SpaceEntry(
            o.getInt("slot"),
            o.getString("name"),
            o.getString("color"),
            o.getString("url"),
            o.optBoolean("preset", false),
            o.optString("icon", "")
        )
    }

    private fun serializeEntries(list: List<SpaceEntry>): String {
        val arr = JSONArray()
        for (e in list) {
            arr.put(JSONObject().apply {
                put("slot", e.slot)
                put("name", e.name)
                put("color", e.color)
                put("url", e.url)
                put("preset", e.preset)
                if (e.icon.isNotEmpty()) put("icon", e.icon)
            })
        }
        return arr.toString()
    }

    // ---- Jalur Rust ----

    /** JSON registry efektif via Rust (migrasi + simpan bila changed=1). */
    private fun loadJsonViaRust(ctx: Context): String {
        val packed = RustBridge.nativeRegistryLoad(rawJson(ctx))
        val nl = packed.indexOf('\n')
        if (nl < 0 || !packed.startsWith("changed=")) {
            throw IllegalStateException("Rust load: packed buruk")
        }
        val changed = packed.substring("changed=".length, nl) == "1"
        val json = packed.substring(nl + 1)
        if (changed) saveJson(ctx, json)
        return json
    }

    /** Pecah packed "changed=0|1\n<json>" -> (json, changed). */
    private fun unpackChanged(packed: String): Pair<String, Boolean> {
        val nl = packed.indexOf('\n')
        if (nl < 0 || !packed.startsWith("changed=")) {
            throw IllegalStateException("Rust: packed buruk")
        }
        val changed = packed.substring("changed=".length, nl) == "1"
        return packed.substring(nl + 1) to changed
    }

    // ---- API publik (delegasi Rust) ----

    fun load(ctx: Context): MutableList<SpaceEntry> {
        return try {
            parseEntries(loadJsonViaRust(ctx))
        } catch (t: Throwable) {
            mutableListOf()
        }
    }

    /** JSON registry efektif (untuk validator ApiServer Rust). */
    fun loadJson(ctx: Context): String {
        return try {
            loadJsonViaRust(ctx)
        } catch (t: Throwable) {
            serializeEntries(mutableListOf())
        }
    }



    fun findBySuffix(ctx: Context, suffix: String): SpaceEntry? {
        return try {
            val entryJson = RustBridge.nativeRegistryFindBySuffix(loadJsonViaRust(ctx), suffix)
                ?: return null
            parseEntry(entryJson)
        } catch (t: Throwable) {
            null
        }
    }

    /** Tambah Space di slot kosong pertama. Null bila sudah 30 Space. */
    fun add(
        ctx: Context, name: String, color: String, url: String, icon: String = ""
    ): SpaceEntry? {
        return try {
            val json = loadJsonViaRust(ctx)
            val packed = RustBridge.nativeRegistryAddWithIcon(
                json, name, color, url, icon
            ) ?: return null
            val nl = packed.indexOf('\n')
            if (nl < 0) throw IllegalStateException("Rust add: packed buruk")
            val slot = packed.substring(0, nl).toInt()
            val newJson = packed.substring(nl + 1)
            // Validasi DULU sebelum menyimpan, supaya tidak menambah
            // entri kedua bila Rust sudah menyimpan.
            val entry = parseEntries(newJson).find { it.slot == slot }
                ?: throw IllegalStateException("Rust add: slot $slot hilang")
            saveJson(ctx, newJson)
            entry
        } catch (t: Throwable) {
            null
        }
    }

    fun rename(ctx: Context, slot: Int, newName: String) {
        try {
            val json = loadJsonViaRust(ctx)
            val (newJson, changed) = unpackChanged(
                RustBridge.nativeRegistryRename(json, slot, newName)
            )
            if (changed) saveJson(ctx, newJson)
        } catch (t: Throwable) {
            // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
        }
    }

    /** Ganti/hapus ikon kustomisasi Space ("" = titik warna + inisial). */
    fun setIcon(ctx: Context, slot: Int, icon: String) {
        try {
            val json = loadJsonViaRust(ctx)
            val (newJson, changed) = unpackChanged(
                RustBridge.nativeRegistrySetIcon(json, slot, icon)
            )
            if (changed) saveJson(ctx, newJson)
        } catch (t: Throwable) {
            // No-op aman bila native gagal, pola rename.
        }
    }

    /** Hapus Space. Sesi WebView slot itu ikut dibersihkan (direktori data
     *  WebView dihapus, best-effort) supaya Space baru di slot yang sama
     *  tidak mewarisi login Space yang dihapus. File unduhan TIDAK dihapus
     *  — tetap ada di File Manager. */
    fun remove(ctx: Context, slot: Int) {
        try {
            val json = loadJsonViaRust(ctx)
            val newJson = RustBridge.nativeRegistryRemove(json, slot)
            saveJson(ctx, newJson)
            cleanupSlotFiles(ctx, slot)
        } catch (t: Throwable) {
            // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
        }
    }

    /** Bersihkan file milik slot (best-effort): direktori data WebView +
     *  file login + marker limit. */
    private fun cleanupSlotFiles(ctx: Context, slot: Int) {
        try {
            val suffix = suffixForSlot(slot)
            // Fase 8: hapus file WebView + marker di Rust
            // (slot_registry::cleanup_slot_files, best-effort).
            RustBridge.nativeRegistryCleanupSlotFiles(ctx.applicationInfo.dataDir, ctx.filesDir.absolutePath, suffix)
            // v0.1.85 (audit CODE-12): hapus JUGA marker limit Space
            // ini — Space baru di slot yang sama tidak boleh mewarisi
            // limit akun yang sudah dihapus (/spaces melapor limit
            // untuk akun yang tidak pernah kena limit).
            SpaceStatus.clearLimit(ctx, suffix)
        } catch (e: Exception) {
            // Best-effort: hapus registry sudah cukup.
        }
    }

    // ---- Implementasi Kotlin lama (fallback bila native gagal) ----
    // JANGAN HAPUS — fallback ini yang menjaga app tetap jalan bila
    // .so Rust tidak ada / native melempar. Perilakunya identik dengan
    // SpaceRegistry.kt sebelum fase 1.


}
