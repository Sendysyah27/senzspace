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

    // ---- Fase 2: FileStore (profile-core file_store) ----
    // Semua fungsi mengembalikan path sebagai string absolut / JSON.
    // null = operasi gagal / tidak valid (pemanggil jatuh ke legacy).

    /** JSON array folder kerja [{key,name,color}] (16 entri). */
    @JvmStatic
    external fun nativeFsFolders(): String

    /** Path absolut folder kerja per kunci (kunci tidak valid -> ".../invalid-key"). */
    @JvmStatic
    external fun nativeFsFolderDir(root: String, key: String): String

    /** Buat semua folder kerja bila belum ada. */
    @JvmStatic
    external fun nativeFsEnsure(root: String)

    /** JSON array FileMeta [{name,dir,size,modified}] — file saja, terbaru dulu. */
    @JvmStatic
    external fun nativeFsListFiles(root: String, key: String): String

    /** JSON array FileMeta — folder dulu (A-Z), lalu file terbaru dulu. */
    @JvmStatic
    external fun nativeFsListEntries(dir: String): String

    /** JSON object FileMeta file terbaru, atau null bila tidak ada file. */
    @JvmStatic
    external fun nativeFsNewestFile(root: String, key: String): String?

    /** Nama file aman sebagai SATU nama file (tanpa / \ .. CR LF " NUL). */
    @JvmStatic
    external fun nativeFsIsSafeFileName(name: String): Boolean

    /** Nama aman untuk header Content-Disposition. */
    @JvmStatic
    external fun nativeFsSanitizeFileName(name: String): String

    /** Path unik di folder (bentrok -> "nama (1).ext"); null bila nama tidak valid. */
    @JvmStatic
    external fun nativeFsUniqueFile(dir: String, name: String): String?

    /** Salin file/folder ke folder tujuan; null bila gagal / di luar root. */
    @JvmStatic
    external fun nativeFsCopy(root: String, file: String, destKey: String): String?

    /** Pindah file ke folder tujuan; null bila gagal / di luar root. */
    @JvmStatic
    external fun nativeFsMove(root: String, file: String, destKey: String): String?

    /** Ganti nama file di tempat; null bila gagal / di luar root. */
    @JvmStatic
    external fun nativeFsRename(root: String, file: String, newName: String): String?

    /** Buat subfolder; null bila gagal / sudah ada / di luar root. */
    @JvmStatic
    external fun nativeFsNewFolder(root: String, parent: String, name: String): String?

    /** Hapus file/folder beserta isinya (hanya di bawah root). */
    @JvmStatic
    external fun nativeFsDelete(root: String, file: String): Boolean

    /** Jumlah file di folder kerja. */
    @JvmStatic
    external fun nativeFsCount(root: String, key: String): Int

    /** Total ukuran file di folder kerja. */
    @JvmStatic
    external fun nativeFsTotalBytes(root: String, key: String): Long

    /** Total ukuran semua file di bawah satu folder (rekursif). */
    @JvmStatic
    external fun nativeFsTotalBytesRecursive(dir: String): Long

    /** MIME dari ekstensi (tidak dikenal -> "application/octet-stream"). */
    @JvmStatic
    external fun nativeFsMimeType(fileName: String): String

    /** "1,5 KB" / "2.0 MB" — decimalSep dari locale perangkat ("." / ","). */
    @JvmStatic
    external fun nativeFsFormatSize(bytes: Long, decimalSep: String): String

    /** "dd MMM HH:mm" locale id_ID; tzOffsetMin = offset zona waktu perangkat (menit). */
    @JvmStatic
    external fun nativeFsFormatDate(millis: Long, tzOffsetMin: Long): String

    /** Kategori ikon: "image"/"video"/"audio"/"archive"/"code"/"file". */
    @JvmStatic
    external fun nativeFsIconCategory(fileName: String): String

    /** Bisa dilihat di dalam app (gambar, teks, video). */
    @JvmStatic
    external fun nativeFsIsPreviewable(fileName: String): Boolean

    /** Path thumbnail live "_live/<suffix>.jpg". */
    @JvmStatic
    external fun nativeFsLiveThumbFile(root: String, suffix: String): String

    /** Path file status live "_live/<suffix>-status.txt". */
    @JvmStatic
    external fun nativeFsLiveStatusFile(root: String, suffix: String): String

    /** Path marker snapshot macet "_live/<suffix>-snapstuck.txt". */
    @JvmStatic
    external fun nativeFsSnapStuckFile(root: String, suffix: String): String

    /** resolveFile: path hasil atau null (di luar root / tidak ada / bukan folder). */
    @JvmStatic
    external fun nativeFsResolveFile(root: String, space: String, rel: String, mustBeDir: Boolean): String?

    /** Path kanonis di bawah root (partsJson = JSON array string); null bila keluar root. */
    @JvmStatic
    external fun nativeFsResolveUnderRoot(root: String, partsJson: String): String?

    /** File (canonical) di bawah root (canonical)? */
    @JvmStatic
    external fun nativeFsIsUnderRoot(root: String, file: String): Boolean

    // ---- Fase 2: ApiServer transport (profile-core api_http) ----

    /** Rute yang cocok untuk (method, rawUrl) atau "" (404 "rute tidak dikenal"). */
    @JvmStatic
    external fun nativeApiRouteKind(method: String, rawUrl: String): String

    /** Batas body (byte): POST /upload 100 MB, POST lain 1 MB, selain itu 0. */
    @JvmStatic
    external fun nativeApiBodyCap(method: String, path: String): Long

    /** Cek Bearer constant-time (token TIDAK PERNAH berubah skemanya). */
    @JvmStatic
    external fun nativeApiCheckAuth(authHeader: String?, token: String): Boolean

    /** Parse query -> JSON object {"k":"v"}; null bila '%' rusak (Kotlin: 500). */
    @JvmStatic
    external fun nativeApiParseQuery(query: String): String?

    /** params[key]?.toIntOrNull() ?: default (dari JSON object parseQuery). */
    @JvmStatic
    external fun nativeApiQueryInt(queryJson: String, key: String, default: Int): Int

    /** `{"error":"..."}`. */
    @JvmStatic
    external fun nativeApiErrJson(message: String): String

    /** Head respons HTTP (status line + Content-Type + Content-Length + Connection: close). */
    @JvmStatic
    external fun nativeApiResponseHead(status: Int, contentType: String, bodyLen: Long): String

    /** Nilai header Content-Disposition /download (filename ASCII + filename* RFC 5987). */
    @JvmStatic
    external fun nativeApiDownloadDisposition(fileName: String): String

    /** "METHOD\nTARGET" atau null bila request line < 2 bagian (400 "bad request"). */
    @JvmStatic
    external fun nativeApiParseRequestLine(line: String): String?

    /** "key\nvalue" (kunci lowercase) atau null bila tidak ada ':' di posisi > 0. */
    @JvmStatic
    external fun nativeApiParseHeaderLine(line: String): String?

    /** Transfer-Encoding mengandung "chunked"? (nilai header boleh null). */
    @JvmStatic
    external fun nativeApiIsChunked(transferEncoding: String?): Boolean

    /** Content-Length: tidak ada / tidak bisa di-parse -> 0; negatif diteruskan. */
    @JvmStatic
    external fun nativeApiContentLength(headerValue: String?): Int

    /**
     * Satu panggilan rate limit auth (isAuthRateLimited + recordFailedAuth):
     * balik "outcome|stateJson"; outcome = "allowed"|"blocked"|"just_blocked"|"failed:N".
     * stateJson = {"failures":[...],"blocked_until_ms":N} (disimpan Kotlin).
     */
    @JvmStatic
    external fun nativeApiAuthRecord(stateJson: String, nowMs: Long, ok: Boolean): String

    // ---- Fase 2: ApiServer validator (profile-core api_routes) ----
    // Envelope: {"ok":true,...} / {"ok":false,"code":N,"message":"..."} /
    // {"ok":false,"parse_fail":true} (JSON lenient -> fallback validasi legacy).

    /** POST /open: {"ok","slot","clearData","splitWith"}. */
    @JvmStatic
    external fun nativeApiValidateOpen(body: String, registryJson: String): String

    /** POST /guard: {"ok","slot","action"}. */
    @JvmStatic
    external fun nativeApiValidateGuard(body: String, registryJson: String): String

    /** Keadaan target shed: "dead"/"foreground"/"already-shed"/"background". */
    @JvmStatic
    external fun nativeApiShedTargetState(live: Boolean, foreground: Boolean, markerMs: Long, nowMs: Long): String

    /** Balasan POST /guard per keadaan target — packed "<status>\n<body>". */
    @JvmStatic
    external fun nativeApiGuardShedResponse(state: String, slot: Int): String

    /** Validasi query /upload — envelope {"ok","folder","name"}. */
    @JvmStatic
    external fun nativeApiValidateUploadQuery(folder: String, name: String): String

    /** {"uploaded":nama-final,"folder":...,"size":...}. */
    @JvmStatic
    external fun nativeApiUploadSuccessJson(name: String, folder: String, size: Long): String

    /** POST /stage: {"ok","space","path","move"}. */
    @JvmStatic
    external fun nativeApiValidateStage(body: String): String

    /** Eksekusi /stage penuh — packed "<status>\n<body>". */
    @JvmStatic
    external fun nativeApiStageExecute(root: String, space: String, path: String, move: Boolean): String

    /** POST /delete: {"ok","space","path"}. */
    @JvmStatic
    external fun nativeApiValidateDelete(body: String): String

    /** Eksekusi /delete penuh — packed "<status>\n<body>". */
    @JvmStatic
    external fun nativeApiDeleteExecute(root: String, space: String, path: String): String

    /** POST /prompt: {"ok","slot","text","url","project","files"}. */
    @JvmStatic
    external fun nativeApiValidatePrompt(body: String, registryJson: String, root: String): String

    /** POST /tts: {"ok","slot","script","voice","model","speaker","url"}. */
    @JvmStatic
    external fun nativeApiValidateTts(body: String, registryJson: String): String

    /** POST /tts-record: {"ok","slot","file"}. */
    @JvmStatic
    external fun nativeApiValidateTtsRecord(body: String, registryJson: String, nowMs: Long): String

    /** POST /studio: {"ok","slot","action","file","title","description","schedule"}. */
    @JvmStatic
    external fun nativeApiValidateStudio(body: String, registryJson: String, root: String): String

    /** POST /navigate: {"ok","slot","url"}. */
    @JvmStatic
    external fun nativeApiValidateNavigate(body: String, registryJson: String): String

    /** POST /freeze: {"ok","slot","frozen"}. */
    @JvmStatic
    external fun nativeApiValidateFreeze(body: String, registryJson: String): String

    // ---- Fase 2: ApiServer balasan + GET ----

    /** Balasan /open — packed "<status>\n<body>" (200 tampil / 202 needs_tap). */
    @JvmStatic
    external fun nativeApiOpenResponse(name: String, slot: Int, visible: Boolean, overlay: Boolean): String

    /** Balasan /navigate — packed (200 / 202). */
    @JvmStatic
    external fun nativeApiNavigateResponse(name: String, slot: Int, url: String, visible: Boolean, overlay: Boolean): String

    /** Balasan 202 /prompt dan /tts (filesJson null untuk /tts) — packed. */
    @JvmStatic
    external fun nativeApiQueuedResponse(name: String, slot: Int, visible: Boolean, overlay: Boolean, filesJson: String?): String

    /** Balasan 202 /tts-record — packed. */
    @JvmStatic
    external fun nativeApiTtsRecordResponse(slot: Int, file: String, visible: Boolean, overlay: Boolean): String

    /** Balasan 202 /studio — packed. */
    @JvmStatic
    external fun nativeApiStudioResponse(name: String, slot: Int, action: String, visible: Boolean, overlay: Boolean): String

    /** Balasan /freeze {"slot","frozen"} — packed (200). */
    @JvmStatic
    external fun nativeApiFreezeResponse(slot: Int, frozen: Boolean): String

    /** GET /ping {"ok","app","version","build"}. */
    @JvmStatic
    external fun nativeApiPingJson(version: String, build: Long): String

    /** Field guard /status + /guard (guardStateJson boleh null) — JSON object. */
    @JvmStatic
    external fun nativeApiGuardFieldsJson(guardStateJson: String?, heartbeatMs: Long, memAvailMb: Long, memLow: Boolean, nowMs: Long): String

    /** GET /guard: field guard + peta fgs (fgsJson boleh null) — JSON object. */
    @JvmStatic
    external fun nativeApiGuardJson(guardFieldsJson: String, fgsJson: String?): String

    /** GET /status lengkap — JSON object; null bila salah satu JSON tidak bisa di-parse. */
    @JvmStatic
    external fun nativeApiStatusJson(version: String, build: Long, overlay: Boolean, liveIntervalMs: Long, guardFieldsJson: String, spacesJson: String): String?

    /** GET /spaces — JSON array (fgsJson boleh null; procsCsv/frozenCsv pisah koma). */
    @JvmStatic
    external fun nativeApiSpacesJson(root: String, filesDir: String, registryJson: String, procsCsv: String, fgsJson: String?, frozenCsv: String, nowMs: Long): String

    /** GET /page: perkaya api-page JSON dengan ageSec + stale — packed (content boleh null). */
    @JvmStatic
    external fun nativeApiPageEnrich(content: String?, nowMs: Long): String

    /** Baca file status eksekutor — packed (content boleh null). */
    @JvmStatic
    external fun nativeApiStatusFileRead(content: String?): String

    /** JSON file status awal "queued" (file boleh null). */
    @JvmStatic
    external fun nativeApiStatusFileNew(status: String, detail: String, updatedMs: Long, file: String?): String

    /** GET /files {"entries":[...]} — packed. */
    @JvmStatic
    external fun nativeApiFilesResponse(root: String, space: String, rel: String): String

    /** GET /download: envelope {"ok","path","size","mime","disposition"} / gagal. */
    @JvmStatic
    external fun nativeApiDownloadHead(root: String, space: String, rel: String): String

    /** GET /thumb: path thumbnail atau null (suffix tidak dikenal / di luar _live / tidak ada). */
    @JvmStatic
    external fun nativeApiThumbPath(root: String, suffix: String): String?

    /** Sanitasi nama rekaman (.webm dipaksa; kosong -> "tts-record-<slot>-<epoch>.webm"). */
    @JvmStatic
    external fun nativeApiSanitizeRecordFileName(raw: String, slot: Int, nowMs: Long): String

    /** Nama file status watchPickup per jenis tugas. */
    @JvmStatic
    external fun nativeApiWatchPickupFile(kind: String, suffix: String): String

    /** Alasan gagal-jujur watchPickup (verbatim Kotlin). */
    @JvmStatic
    external fun nativeApiWatchPickupReason(overlay: Boolean): String

    /** WatchPickup gagal bila status masih "queued" dengan timestamp yang sama. */
    @JvmStatic
    external fun nativeApiWatchPickupShouldFail(status: String, updated: Long, queuedAt: Long): Boolean

    /** Satu baris log audit "<epoch-ms> <method> <path> <status> <port>\n". */
    @JvmStatic
    external fun nativeApiLogLine(nowMs: Long, method: String, path: String, status: Int, remotePort: Long): String

    /** Retensi log audit: file > 1 MB dihapus lalu mulai baru. */
    @JvmStatic
    external fun nativeApiLogShouldRotate(fileLen: Long): Boolean

    /** Schedule "now" atau cocok penuh ^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$? */
    @JvmStatic
    external fun nativeApiValidSchedule(schedule: String): Boolean

    // ---- Fase 3: guard anti-kill + watchdog (profile-core guard) ----
    // Format JSON di batas JNI (lihat rust/profile-core/src/guard.rs):
    // - proses: `[{"name":"<pkg>:<suffix>","importance":100}]`.
    // - nama proses: `["<pkg>:<suffix>", ...]`.
    // - service: `[{"class_name":"...","foreground":true}]`.
    // - registry: JSON array entri slot_registry (lihat `loadJson`).
    // - antrean revive: `[1, 2]`; watermark: `{"<suffix>": <shed_ms>}`.
    // Fungsi String mengembalikan null bila argumen wajib bukan string
    // (pemanggil WAJIB fallback legacy); JSON isi yang gagal di-parse
    // diperlakukan sebagai kosong (seperti `?: emptyList` di Kotlin).

    /** Probe `ApiService.isAppVisible` (daftar proses null -> Kotlin kembalikan true tanpa memanggil ini). */
    @JvmStatic
    external fun nativeGuardIsAppVisible(procsJson: String, packageName: String): Boolean

    /** JSON array suffix Space yang prosesnya hidup (terurut, tanpa duplikat). */
    @JvmStatic
    external fun nativeGuardLiveSpaceSuffixes(processNamesJson: String, packageName: String): String

    /**
     * Keputusan `GuardPromoter.promoteAll` sebagai JSON
     * `{"promote_api":bool,"promote_guard":bool,"keepalive":[{"suffix","name"}],"clear_flag":bool}`.
     * null bila argumen wajib bukan string.
     */
    @JvmStatic
    external fun nativeGuardPromoteAll(
        visible: Boolean,
        apiEnabled: Boolean,
        guardOn: Boolean,
        processNamesJson: String,
        packageName: String,
        registryJson: String
    ): String?

    /** Slot korban shed, atau -1 bila RAM aman / tidak ada yang bisa di-shed. */
    @JvmStatic
    external fun nativeGuardPickShed(
        availMb: Long,
        lowMemory: Boolean,
        procsJson: String,
        packageName: String,
        registryJson: String,
        filesDir: String,
        rootDir: String
    ): Int

    /**
     * Keputusan `reviveDeadSpaces` sebagai JSON
     * `{"queue":[slot],"revive":[slot],"held":null|"api-dead"|"ram"|"foreign"}`.
     * null bila argumen wajib bukan string.
     */
    @JvmStatic
    external fun nativeGuardRevive(
        apiAlive: Boolean,
        lowMemory: Boolean,
        availMb: Long,
        procsJson: String,
        packageName: String,
        registryJson: String,
        filesDir: String,
        reviveQueueJson: String
    ): String?

    /** Objek JSON suffix -> bool (`WatchdogGuardService.foregroundServiceMap`). null bila argumen bukan string. */
    @JvmStatic
    external fun nativeGuardForegroundServiceMap(servicesJson: String): String?

    /** Tulis heartbeat + guard-state.json atomik (tanpa nilai balik; semua error I/O ditelan diam). */
    @JvmStatic
    external fun nativeGuardWriteState(
        filesDir: String,
        nowMs: Long,
        shedCount: Int,
        lastShedMs: Long,
        shedConfirmedCount: Int,
        shedRefusedCount: Int,
        reviveQueueJson: String,
        reviveCount: Int,
        lastReviveMs: Long,
        lastConfirmedJson: String,
        fgsJson: String
    )

    /**
     * Penghitung dari guard-state.json sebagai JSON
     * `{"shed_count":N,"last_shed_ms":N,"shed_confirmed_count":N,"shed_refused_count":N,"revive_count":N,"last_revive_ms":N,"last_confirmed_shed_ms":{...}}`;
     * file tidak ada / rusak -> semua nol.
     */
    @JvmStatic
    external fun nativeGuardRestoreCounters(filesDir: String): String

    /**
     * Konsumsi marker shed sebagai JSON
     * `{"shed_delta":N,"last_shed_ms":N,"confirmed_delta":N,"refused_delta":N,"watermark":{...}}`.
     * null bila argumen wajib bukan string.
     */
    @JvmStatic
    external fun nativeGuardConsumeShedMarkers(filesDir: String, watermarkJson: String): String?

    /** JSON marker shed pending (`sendShedBroadcast`). */
    @JvmStatic
    external fun nativeGuardShedPendingJson(slot: Int, nowMs: Long): String

    /** JSON marker penolakan shed (`writeShedRefusedMarker`). */
    @JvmStatic
    external fun nativeGuardShedRefusedJson(slot: Int, nowMs: Long, reason: String): String

    /** ID notifikasi KeepAlive (1101..1110, lain 1100). */
    @JvmStatic
    external fun nativeGuardNotifIdForSuffix(suffix: String): Int

    /** Suffix dari nama kelas service; null bila tidak dikenal. */
    @JvmStatic
    external fun nativeGuardSuffixFromServiceClass(className: String): String?

    /** Slot dari suffix; -1 bila tidak dikenal. */
    @JvmStatic
    external fun nativeGuardSlotForSuffix(suffix: String): Int
}
