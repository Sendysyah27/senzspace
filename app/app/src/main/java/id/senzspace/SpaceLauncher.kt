package id.senzspace

import android.content.Context
import android.content.Intent

// Peluncur Space yang dipakai Beranda DAN server API (v0.1.36).
// Satu tempat membangun Intent buka Space — supaya perilaku dari
// tombol Beranda dan dari API identik: REORDER_TO_FRONT (pakai
// instance Space yang sudah jalan, jangan bikin WebView kedua).
object SpaceLauncher {
    fun intentFor(
        ctx: Context,
        entry: SpaceRegistry.SpaceEntry,
        clearData: Boolean = false,
        splitWith: Int? = null,
        newTask: Boolean = false,
        promptText: String? = null,
        promptFiles: List<String>? = null,
        promptUrl: String? = null,
        promptProject: String? = null,
        ttsScript: String? = null,
        ttsVoice: String? = null,
        ttsModel: String? = null,
        ttsUrl: String? = null,
        ttsSpeaker: String? = null,
        ttsRecordFile: String? = null,
        navigateUrl: String? = null,
        studioAction: String? = null,
        studioFile: String? = null,
        studioTitle: String? = null,
        studioDescription: String? = null,
        studioSchedule: String? = null
    ): Intent {
        return Intent(ctx, SpaceRegistry.activityForSlot(entry.slot)).apply {
            if (!applyRustPlan(
                    entry, clearData, splitWith, newTask,
                    promptText, promptFiles, promptUrl, promptProject,
                    ttsScript, ttsVoice, ttsModel, ttsUrl, ttsSpeaker,
                    ttsRecordFile, navigateUrl,
                    studioAction, studioFile, studioTitle,
                    studioDescription, studioSchedule
                )
            ) {
                legacyExtras(
                    entry, clearData, splitWith, newTask,
                    promptText, promptFiles, promptUrl, promptProject,
                    ttsScript, ttsVoice, ttsModel, ttsUrl, ttsSpeaker,
                    ttsRecordFile, navigateUrl,
                    studioAction, studioFile, studioTitle,
                    studioDescription, studioSchedule
                )
            }
        }
    }

    /** Fase 6: rencana Intent dari Rust (ui_launcher::launcher_plan) —
     *  flags + urutan extra diputuskan Rust; Kotlin hanya menerapkan
     *  (putExtra tetap di sini — efek samping Android).
     *  Nilai bit mengikuti modul `present` di rust/profile-core/src/
     *  ui_launcher.rs (NEW_TASK 1, CLEAR_DATA 2, SPLIT_WITH 4,
     *  PROMPT_TEXT 8, PROMPT_FILES 16, PROMPT_URL 32, PROMPT_PROJECT 64,
     *  TTS_SCRIPT 128, TTS_VOICE 256, TTS_MODEL 512, TTS_URL 1024,
     *  TTS_SPEAKER 2048, TTS_RECORD_FILE 4096, NAVIGATE_URL 8192,
     *  STUDIO_ACTION 16384, STUDIO_FILE 32768, STUDIO_TITLE 65536,
     *  STUDIO_DESCRIPTION 131072, STUDIO_SCHEDULE 262144).
     *  Bila Rust gagal / rencana cacat, kembalikan false supaya
     *  pemanggil jatuh ke legacyExtras (putExtra idempotent — rencana
     *  yang setengah jalan tertimpa utuh oleh legacy). */
    private fun Intent.applyRustPlan(
        entry: SpaceRegistry.SpaceEntry,
        clearData: Boolean,
        splitWith: Int?,
        newTask: Boolean,
        promptText: String?,
        promptFiles: List<String>?,
        promptUrl: String?,
        promptProject: String?,
        ttsScript: String?,
        ttsVoice: String?,
        ttsModel: String?,
        ttsUrl: String?,
        ttsSpeaker: String?,
        ttsRecordFile: String?,
        navigateUrl: String?,
        studioAction: String?,
        studioFile: String?,
        studioTitle: String?,
        studioDescription: String?,
        studioSchedule: String?
    ): Boolean {
        return try {
            var bits = 0
            if (newTask) bits = bits or 1
            if (clearData) bits = bits or 2
            if (splitWith != null) bits = bits or 4
            if (promptText != null) {
                bits = bits or 8
                if (promptFiles != null) bits = bits or 16
                if (promptUrl != null) bits = bits or 32
                if (promptProject != null) bits = bits or 64
            }
            if (ttsScript != null) {
                bits = bits or 128
                if (ttsVoice != null) bits = bits or 256
                if (ttsModel != null) bits = bits or 512
                if (ttsUrl != null) bits = bits or 1024
                if (ttsSpeaker != null) bits = bits or 2048
            }
            if (ttsRecordFile != null) bits = bits or 4096
            if (navigateUrl != null) bits = bits or 8192
            if (studioAction != null) {
                bits = bits or 16384
                if (studioFile != null) bits = bits or 32768
                if (studioTitle != null) bits = bits or 65536
                if (studioDescription != null) bits = bits or 131072
                if (studioSchedule != null) bits = bits or 262144
            }
            val plan = RustBridge.nativeUiLauncherPlan(bits)
            val parts = plan.split("|", limit = 2)
            flags = parts[0].toInt()
            if (parts.size > 1) {
                for (key in parts[1].split(",")) {
                    if (key.isEmpty()) continue
                    when (key) {
                        "extra_clear_data" ->
                            putExtra(MainActivity.EXTRA_CLEAR_DATA, true)
                        "extra_clear_suffix" ->
                            putExtra(
                                MainActivity.EXTRA_CLEAR_SUFFIX,
                                SpaceRegistry.suffixForSlot(entry.slot)
                            )
                        "extra_split_with" ->
                            putExtra(MainActivity.EXTRA_SPLIT_WITH, splitWith!!)
                        "extra_api_prompt_text" ->
                            putExtra(MainActivity.EXTRA_API_PROMPT_TEXT, promptText!!)
                        "extra_api_prompt_files" ->
                            putStringArrayListExtra(
                                MainActivity.EXTRA_API_PROMPT_FILES,
                                ArrayList(promptFiles!!)
                            )
                        "extra_api_prompt_url" ->
                            putExtra(MainActivity.EXTRA_API_PROMPT_URL, promptUrl!!)
                        "extra_api_prompt_project" ->
                            putExtra(MainActivity.EXTRA_API_PROMPT_PROJECT, promptProject!!)
                        "extra_api_tts_script" ->
                            putExtra(MainActivity.EXTRA_API_TTS_SCRIPT, ttsScript!!)
                        "extra_api_tts_voice" ->
                            putExtra(MainActivity.EXTRA_API_TTS_VOICE, ttsVoice!!)
                        "extra_api_tts_model" ->
                            putExtra(MainActivity.EXTRA_API_TTS_MODEL, ttsModel!!)
                        "extra_api_tts_url" ->
                            putExtra(MainActivity.EXTRA_API_TTS_URL, ttsUrl!!)
                        "extra_api_tts_speaker" ->
                            putExtra(MainActivity.EXTRA_API_TTS_SPEAKER, ttsSpeaker!!)
                        "extra_api_tts_record_file" ->
                            putExtra(MainActivity.EXTRA_API_TTS_RECORD_FILE, ttsRecordFile!!)
                        "extra_api_navigate_url" ->
                            putExtra(MainActivity.EXTRA_API_NAVIGATE_URL, navigateUrl!!)
                        "extra_api_studio_action" ->
                            putExtra(MainActivity.EXTRA_API_STUDIO_ACTION, studioAction!!)
                        "extra_api_studio_file" ->
                            putExtra(MainActivity.EXTRA_API_STUDIO_FILE, studioFile!!)
                        "extra_api_studio_title" ->
                            putExtra(MainActivity.EXTRA_API_STUDIO_TITLE, studioTitle!!)
                        "extra_api_studio_description" ->
                            putExtra(MainActivity.EXTRA_API_STUDIO_DESCRIPTION, studioDescription!!)
                        "extra_api_studio_schedule" ->
                            putExtra(MainActivity.EXTRA_API_STUDIO_SCHEDULE, studioSchedule!!)
                        "extra_space_name" ->
                            putExtra(MainActivity.EXTRA_SPACE_NAME, entry.name)
                        "extra_space_color" ->
                            putExtra(MainActivity.EXTRA_SPACE_COLOR, entry.color)
                        "extra_url" ->
                            putExtra(MainActivity.EXTRA_URL, entry.url)
                        else -> throw IllegalStateException(
                            "kunci extra tak dikenal: $key"
                        )
                    }
                }
            }
            true
        } catch (t: Throwable) {
            false
        }
    }

    /** Implementasi lama intentFor (verbatim, fase 6) — fallback bila
     *  Rust gagal. Jangan diubah; sumber kebenaran rencana Intent
     *  adalah Rust (ui_launcher::launcher_plan). */
    private fun Intent.legacyExtras(
        entry: SpaceRegistry.SpaceEntry,
        clearData: Boolean,
        splitWith: Int?,
        newTask: Boolean,
        promptText: String?,
        promptFiles: List<String>?,
        promptUrl: String?,
        promptProject: String?,
        ttsScript: String?,
        ttsVoice: String?,
        ttsModel: String?,
        ttsUrl: String?,
        ttsSpeaker: String?,
        ttsRecordFile: String?,
        navigateUrl: String?,
        studioAction: String?,
        studioFile: String?,
        studioTitle: String?,
        studioDescription: String?,
        studioSchedule: String?
    ) {
        flags = Intent.FLAG_ACTIVITY_REORDER_TO_FRONT or
            if (newTask) Intent.FLAG_ACTIVITY_NEW_TASK else 0
        if (clearData) {
            putExtra(MainActivity.EXTRA_CLEAR_DATA, true)
            putExtra(
                MainActivity.EXTRA_CLEAR_SUFFIX,
                SpaceRegistry.suffixForSlot(entry.slot)
            )
        }
        if (splitWith != null) putExtra(MainActivity.EXTRA_SPLIT_WITH, splitWith)
        // v0.1.38: payload prompt API - teks + file _inbox + URL.
        if (promptText != null) {
            putExtra(MainActivity.EXTRA_API_PROMPT_TEXT, promptText)
            if (promptFiles != null) {
                putStringArrayListExtra(
                    MainActivity.EXTRA_API_PROMPT_FILES,
                    ArrayList(promptFiles)
                )
            }
            if (promptUrl != null) {
                putExtra(MainActivity.EXTRA_API_PROMPT_URL, promptUrl)
            }
            if (promptProject != null) {
                putExtra(MainActivity.EXTRA_API_PROMPT_PROJECT, promptProject)
            }
        }
        // v0.1.39: payload TTS API.
        if (ttsScript != null) {
            putExtra(MainActivity.EXTRA_API_TTS_SCRIPT, ttsScript)
            if (ttsVoice != null) {
                putExtra(MainActivity.EXTRA_API_TTS_VOICE, ttsVoice)
            }
            if (ttsModel != null) {
                putExtra(MainActivity.EXTRA_API_TTS_MODEL, ttsModel)
            }
            if (ttsUrl != null) {
                putExtra(MainActivity.EXTRA_API_TTS_URL, ttsUrl)
            }
            if (ttsSpeaker != null) {
                putExtra(MainActivity.EXTRA_API_TTS_SPEAKER, ttsSpeaker)
            }
        }
        // v0.1.83: perintah rekam manual /tts-record (tanpa
        // payload TTS — boleh jalan walau tidak ada naskah).
        if (ttsRecordFile != null) {
            putExtra(MainActivity.EXTRA_API_TTS_RECORD_FILE, ttsRecordFile)
        }
        // v0.1.52: URL navigasi API (POST /navigate).
        if (navigateUrl != null) {
            putExtra(MainActivity.EXTRA_API_NAVIGATE_URL, navigateUrl)
        }
        // v0.1.60: payload eksekutor YouTube Studio (POST /studio).
        if (studioAction != null) {
            putExtra(MainActivity.EXTRA_API_STUDIO_ACTION, studioAction)
            if (studioFile != null) {
                putExtra(MainActivity.EXTRA_API_STUDIO_FILE, studioFile)
            }
            if (studioTitle != null) {
                putExtra(MainActivity.EXTRA_API_STUDIO_TITLE, studioTitle)
            }
            if (studioDescription != null) {
                putExtra(MainActivity.EXTRA_API_STUDIO_DESCRIPTION, studioDescription)
            }
            if (studioSchedule != null) {
                putExtra(MainActivity.EXTRA_API_STUDIO_SCHEDULE, studioSchedule)
            }
        }
        putExtra(MainActivity.EXTRA_SPACE_NAME, entry.name)
        putExtra(MainActivity.EXTRA_SPACE_COLOR, entry.color)
        putExtra(MainActivity.EXTRA_URL, entry.url)
    }

    /** Buka Space dari konteks non-Activity (misal ApiService):
     *  butuh NEW_TASK supaya ActivityManager mengizinkan. */
    fun open(
        ctx: Context,
        entry: SpaceRegistry.SpaceEntry,
        clearData: Boolean = false,
        splitWith: Int? = null,
        promptText: String? = null,
        promptFiles: List<String>? = null,
        promptUrl: String? = null,
        promptProject: String? = null,
        ttsScript: String? = null,
        ttsVoice: String? = null,
        ttsModel: String? = null,
        ttsUrl: String? = null,
        ttsSpeaker: String? = null,
        ttsRecordFile: String? = null,
        navigateUrl: String? = null,
        studioAction: String? = null,
        studioFile: String? = null,
        studioTitle: String? = null,
        studioDescription: String? = null,
        studioSchedule: String? = null
    ) {
        ctx.startActivity(
            intentFor(
                ctx, entry, clearData, splitWith, newTask = true,
                promptText = promptText, promptFiles = promptFiles,
                promptUrl = promptUrl, promptProject = promptProject,
                ttsScript = ttsScript, ttsVoice = ttsVoice,
                ttsModel = ttsModel, ttsUrl = ttsUrl,
                ttsSpeaker = ttsSpeaker, ttsRecordFile = ttsRecordFile,
                navigateUrl = navigateUrl,
                studioAction = studioAction, studioFile = studioFile,
                studioTitle = studioTitle,
                studioDescription = studioDescription,
                studioSchedule = studioSchedule
            )
        )
    }
}
