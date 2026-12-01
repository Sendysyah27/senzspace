package id.senzspace

import android.content.Context
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

// Registry Space (S1 CRUD, D1–D2): daftar Space tersimpan, maks 10.
// Slot 1-10 = proses + direktori data WebView tetap (space1..space6,
// aistudio untuk slot 7, space8..space10). Nama/warna/URL bisa diubah;
// preset 9 (Claude 1-6 + AI Studio + YT Studio slot 9-10, sejak
// v0.1.58) juga boleh diubah/dihapus
// (D2). Sejak v0.1.58 SEMUA 10 slot terisi — tambah Space baru butuh
// perubahan aturan D1 (maks 10), bukan sekadar tambah preset.
// Disimpan sebagai JSON di SharedPreferences — BUKAN sesi/secret, hanya
// nama + warna + URL. Aturan maks 10 (D1): sumber kebenaran adalah Rust
// profile-core (slot_registry); fungsi publik di sini mendelegasikan ke
// RustBridge, dengan fallback ke implementasi Kotlin lama (legacy*)
// bila native gagal (loadLibrary gagal / UnsatisfiedLinkError /
// exception apa pun) — app TIDAK BOLEH mati karena Rust.
object SpaceRegistry {
    private const val PREFS = "senzspace_registry"
    private const val KEY_SPACES = "spaces_json"
    const val MAX_SPACES = 10

    data class SpaceEntry(
        val slot: Int,
        val name: String,
        val color: String,
        val url: String,
        val preset: Boolean
    )

    val PALETTE = listOf(
        "#5B5BD6", "#0EA5A5", "#E07A5F", "#E5B567", "#7BC47F",
        "#D66BA5", "#38BDF8", "#A78BFA", "#22D3EE", "#FB7185"
    )

    fun suffixForSlot(slot: Int): String {
        return try {
            RustBridge.nativeSuffixForSlot(slot)
        } catch (t: Throwable) {
            if (slot == 7) "aistudio" else "space$slot"
        }
    }

    fun activityForSlot(slot: Int): Class<*> {
        return when (slot) {
            1 -> Space1Activity::class.java
            2 -> Space2Activity::class.java
            3 -> Space3Activity::class.java
            4 -> Space4Activity::class.java
            5 -> Space5Activity::class.java
            6 -> Space6Activity::class.java
            7 -> AiStudioActivity::class.java
            8 -> Space8Activity::class.java
            9 -> Space9Activity::class.java
            else -> Space10Activity::class.java
        }
    }

    // v0.1.58: preset YT Studio slot 9-10.
    // Warna = 2 warna PALETTE pertama yang belum terpakai (slot 1-7 pakai
    // 7 warna pertama; slot 8 Transkrip menduplikasi #E5B567 milik slot 4).
    // Aturan Space (maks 10, preset) sumber kebenarannya Rust profile-core;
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

    // ---- Bantuan penyimpanan + parse (dipakai jalur Rust dan legacy) ----

    private fun rawJson(ctx: Context): String? {
        return ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .getString(KEY_SPACES, null)
    }

    private fun saveJson(ctx: Context, json: String) {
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
                    o.optBoolean("preset", false)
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
            o.optBoolean("preset", false)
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

    // ---- API publik (delegasi Rust + fallback legacy) ----

    fun load(ctx: Context): MutableList<SpaceEntry> {
        return try {
            parseEntries(loadJsonViaRust(ctx))
        } catch (t: Throwable) {
            legacyLoad(ctx)
        }
    }

    /** JSON registry efektif (untuk validator ApiServer Rust). */
    fun loadJson(ctx: Context): String {
        return try {
            loadJsonViaRust(ctx)
        } catch (t: Throwable) {
            serializeEntries(legacyLoad(ctx))
        }
    }

    fun save(ctx: Context, list: List<SpaceEntry>) {
        saveJson(ctx, serializeEntries(list))
    }

    fun findBySuffix(ctx: Context, suffix: String): SpaceEntry? {
        return try {
            val entryJson = RustBridge.nativeRegistryFindBySuffix(loadJsonViaRust(ctx), suffix)
                ?: return null
            parseEntry(entryJson)
        } catch (t: Throwable) {
            legacyFindBySuffix(ctx, suffix)
        }
    }

    /** Tambah Space di slot kosong pertama. Null bila sudah 10 Space. */
    fun add(ctx: Context, name: String, color: String, url: String): SpaceEntry? {
        return try {
            val json = loadJsonViaRust(ctx)
            val packed = RustBridge.nativeRegistryAdd(json, name, color, url) ?: return null
            val nl = packed.indexOf('\n')
            if (nl < 0) throw IllegalStateException("Rust add: packed buruk")
            val slot = packed.substring(0, nl).toInt()
            val newJson = packed.substring(nl + 1)
            // Validasi DULU sebelum menyimpan, supaya fallback legacy
            // tidak menambah entri kedua bila Rust sudah menyimpan.
            val entry = parseEntries(newJson).find { it.slot == slot }
                ?: throw IllegalStateException("Rust add: slot $slot hilang")
            saveJson(ctx, newJson)
            entry
        } catch (t: Throwable) {
            legacyAdd(ctx, name, color, url)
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
            legacyRename(ctx, slot, newName)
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
            legacyRemove(ctx, slot)
        }
    }

    /** Bersihkan file milik slot (best-effort): direktori data WebView +
     *  file login + marker limit. Dipakai jalur Rust dan legacy. */
    private fun cleanupSlotFiles(ctx: Context, slot: Int) {
        try {
            val suffix = suffixForSlot(slot)
            File(ctx.applicationInfo.dataDir, "app_webview_$suffix")
                .deleteRecursively()
            File(ctx.filesDir, "space_$suffix.txt").delete()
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

    private fun legacyLoad(ctx: Context): MutableList<SpaceEntry> {
        val raw = rawJson(ctx)
        if (raw == null) {
            val seeded = seed().toMutableList()
            save(ctx, seeded)
            return seeded
        }
        return try {
            val out = parseEntries(raw)
            // v0.1.58 migrasi satu-kali (idempotent): registry di HP yang
            // sudah ada TIDAK kenal slot 9/10 (seed lama cuma 7) — tambah
            // entri YT Studio HANYA bila slot itu kosong. JANGAN PERNAH
            // menimpa entri yang sudah ada (slot 8 Transkrip + slot 1-7
            // tidak disentuh). Simpan hanya bila ada yang ditambahkan.
            out.sortBy { it.slot }
            val used = out.map { it.slot }.toSet()
            val missing = YT_STUDIO_ENTRIES.filter { it.slot !in used }
            if (missing.isNotEmpty()) {
                out.addAll(missing)
                out.sortBy { it.slot }
                save(ctx, out)
            }
            out.toMutableList()
        } catch (e: Exception) {
            seed().toMutableList()
        }
    }

    private fun legacyFindBySuffix(ctx: Context, suffix: String): SpaceEntry? {
        return legacyLoad(ctx).find { suffixForSlot(it.slot) == suffix }
    }

    private fun legacyAdd(ctx: Context, name: String, color: String, url: String): SpaceEntry? {
        val list = legacyLoad(ctx)
        if (list.size >= MAX_SPACES) return null
        val used = list.map { it.slot }.toSet()
        val slot = (1..MAX_SPACES).firstOrNull { it !in used } ?: return null
        val entry = SpaceEntry(slot, name, color, url, false)
        list.add(entry)
        list.sortBy { it.slot }
        save(ctx, list)
        return entry
    }

    private fun legacyRename(ctx: Context, slot: Int, newName: String) {
        val list = legacyLoad(ctx)
        val i = list.indexOfFirst { it.slot == slot }
        if (i >= 0) {
            list[i] = list[i].copy(name = newName)
            save(ctx, list)
        }
    }

    private fun legacyRemove(ctx: Context, slot: Int) {
        val list = legacyLoad(ctx)
        list.removeAll { it.slot == slot }
        save(ctx, list)
        cleanupSlotFiles(ctx, slot)
    }
}
