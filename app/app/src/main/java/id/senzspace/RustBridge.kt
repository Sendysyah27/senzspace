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

    /**
     * Registry efektif dari JSON tersimpan (`raw` null = belum ada simpanan).
     * Balik "changed=0|1\n<json>"; null hanya bila argumen bukan string.
     */
    @JvmStatic
    external fun nativeRegistryLoad(raw: String?): String

    /** Tambah Space dengan ikon. Balik "<slot>\n<json>", null bila penuh. */
    @JvmStatic
    external fun nativeRegistryAddWithIcon(
        json: String, name: String, color: String, url: String, icon: String
    ): String?

    /** Rename Space di slot. Balik "changed=0|1\n<json>". */
    @JvmStatic
    external fun nativeRegistryRename(json: String, slot: Int, newName: String): String

    /** Ganti/hapus ikon Space. Balik "changed=0|1\n<json>". */
    @JvmStatic
    external fun nativeRegistrySetIcon(json: String, slot: Int, icon: String): String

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

    /** Terkunci bila nowMs < lockoutUntil. */
    @JvmStatic
    external fun nativeLockIsLockedOut(nowMs: Long, lockoutUntil: Long): Boolean

    /** Sisa lockout dalam ms (negatif bila sudah lewat). */
    @JvmStatic
    external fun nativeLockoutRemainingMs(nowMs: Long, lockoutUntil: Long): Long

    // ---- Fase 2: FileStore (profile-core file_store) ----
    // Semua fungsi mengembalikan path sebagai string absolut / JSON.
    // null = operasi gagal / tidak valid (pemanggil pakai default aman).

    /** JSON array folder yang ditampilkan [{key,name,color}]:
     *  Space terdaftar (suffixesJson = JSON array suffix registry)
     *  + folder bersama. */
    @JvmStatic
    external fun nativeFsFolders(suffixesJson: String): String

    /** Path absolut folder kerja per kunci (kunci tidak valid -> ".../invalid-key"). */
    @JvmStatic
    external fun nativeFsFolderDir(root: String, key: String): String

    /** Buat folder Space terdaftar + bersama bila belum ada. */
    @JvmStatic
    external fun nativeFsEnsure(root: String, suffixesJson: String)

    /** JSON array FileMeta [{name,dir,size,modified}] — file saja, terbaru dulu. */
    @JvmStatic
    external fun nativeFsListFiles(root: String, key: String): String

    /** JSON array FileMeta — folder dulu (A-Z), lalu file terbaru dulu. */
    @JvmStatic
    external fun nativeFsListEntries(dir: String): String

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

    // ---- Fase 2: ApiServer transport (profile-core api_http) ----

    /** Batas body (byte): POST /upload 100 MB, POST lain 1 MB, selain itu 0. */
    @JvmStatic
    external fun nativeApiBodyCap(method: String, path: String): Long

    /** Cek Bearer constant-time (token TIDAK PERNAH berubah skemanya). */
    @JvmStatic
    external fun nativeApiCheckAuth(authHeader: String?, token: String): Boolean

    /** Parse query -> JSON object {"k":"v"}; null bila '%' rusak (Kotlin: 500). */
    @JvmStatic
    external fun nativeApiParseQuery(query: String): String?

    /** Envelope sukses kontrak HTTP v1 (Fase A): `{"ok":true,"v":1,"data":<dataJson>}`. */
    @JvmStatic
    external fun nativeApiEnvelopeOk(dataJson: String): String

    /** Envelope gagal kontrak HTTP v1 (Fase A): kode mesin + hint dari (kode HTTP, pesan). */
    @JvmStatic
    external fun nativeApiErrorEnvelope(httpStatus: Int, message: String): String

    /** Head respons HTTP (status line + Content-Type + Content-Length + Connection: close). */
    @JvmStatic
    external fun nativeApiResponseHead(status: Int, contentType: String, bodyLen: Long): String

    /** "METHOD\nTARGET" atau null bila request line < 2 bagian (400 "bad request"). */
    @JvmStatic
    external fun nativeApiParseRequestLine(line: String): String?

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
    // {"ok":false,"parse_fail":true} (JSON lenient -> fallback validasi).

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

    /** Balasan /open — packed "<status>\n<body>" (200 tampil / 202 needs_tap).
     *  v0.1.88: `background` (tugas diminta visible:false, Space hangat)
     *  -> 200 visible:false + note background, tanpa needs_tap. */
    @JvmStatic
    external fun nativeApiOpenResponse(name: String, slot: Int, visible: Boolean, overlay: Boolean, background: Boolean): String

    /** Balasan /navigate — packed (200 / 202). v0.1.88: `background` -> 200 visible:false + note. */
    @JvmStatic
    external fun nativeApiNavigateResponse(name: String, slot: Int, url: String, visible: Boolean, overlay: Boolean, background: Boolean): String

    /** Balasan 202 /prompt dan /tts (filesJson null untuk /tts) — packed.
     *  v0.1.88: `background` -> 202 visible:false + note, tanpa needs_tap. */
    @JvmStatic
    external fun nativeApiQueuedResponse(name: String, slot: Int, visible: Boolean, overlay: Boolean, filesJson: String?, background: Boolean): String

    /** Balasan 202 /tts-record — packed. v0.1.88: `background` -> 202 visible:false + note. */
    @JvmStatic
    external fun nativeApiTtsRecordResponse(slot: Int, file: String, visible: Boolean, overlay: Boolean, background: Boolean): String

    /** Balasan 202 /studio — packed. v0.1.88: `background` -> 202 visible:false + note. */
    @JvmStatic
    external fun nativeApiStudioResponse(name: String, slot: Int, action: String, visible: Boolean, overlay: Boolean, background: Boolean): String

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

    /** Nama file status watchPickup per jenis tugas. */
    @JvmStatic
    external fun nativeApiWatchPickupFile(kind: String, suffix: String): String

    /** Alasan gagal-jujur watchPickup (verbatim Kotlin). */
    @JvmStatic
    external fun nativeApiWatchPickupReason(overlay: Boolean): String

    /** Alasan gagal-jujur watchPickup jalur background (v0.1.88). */
    @JvmStatic
    external fun nativeApiWatchPickupReasonBg(): String

    /** Alasan Space mati untuk tugas visible:false (v0.1.88). */
    @JvmStatic
    external fun nativeApiSpaceColdReason(): String

    /** Space hangat = proses hidup + detak live < 30 dtk (v0.1.88). */
    @JvmStatic
    external fun nativeApiSpaceIsWarm(processAlive: Boolean, lastAliveMs: Long, nowMs: Long): Boolean

    /** WatchPickup gagal bila status masih "queued" dengan timestamp yang sama. */
    @JvmStatic
    external fun nativeApiWatchPickupShouldFail(status: String, updated: Long, queuedAt: Long): Boolean

    /** Satu baris log audit "<epoch-ms> <method> <path> <status> <port>\n". */
    @JvmStatic
    external fun nativeApiLogLine(nowMs: Long, method: String, path: String, status: Int, remotePort: Long): String

    /** Retensi log audit: file > 1 MB dihapus lalu mulai baru. */
    @JvmStatic
    external fun nativeApiLogShouldRotate(fileLen: Long): Boolean

    // ---- Fase 3: guard anti-kill + watchdog (profile-core guard) ----
    // Format JSON di batas JNI (lihat rust/profile-core/src/guard.rs):
    // - proses: `[{"name":"<pkg>:<suffix>","importance":100}]`.
    // - nama proses: `["<pkg>:<suffix>", ...]`.
    // - service: `[{"class_name":"...","foreground":true}]`.
    // - registry: JSON array entri slot_registry (lihat `loadJson`).
    // - antrean revive: `[1, 2]`; watermark: `{"<suffix>": <shed_ms>}`.
    // Fungsi String mengembalikan null bila argumen wajib bukan string
    // (pemanggil WAJIB pakai default aman); JSON isi yang gagal di-parse
    // diperlakukan sebagai kosong (seperti `?: emptyList` di Kotlin).

    /** Probe `ApiService.isAppVisible` (daftar proses null -> Kotlin kembalikan true tanpa memanggil ini). */
    @JvmStatic
    external fun nativeGuardIsAppVisible(procsJson: String, packageName: String): Boolean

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

    // ---- Fase 4: eksekutor prompt/TTS/Studio (profile-core executor + executor_js) ----
    // Builder JS mengembalikan String penuh; null dari JNI (argumen bukan
    // string) jadi NPE di batas -> pemanggil WAJIB catch Throwable -> pakai default aman.
    // Parser Option mengembalikan null yang bermakna (field
    // kurang / tidak ketemu) — pemanggil menangani seperti Kotlin lama.
    // Format packed: pasangan "<a>\n<b>"; PromptSend "<code>|<occ>|<turns>";
    // TtsDiagnose JSON; parse_schedule "ok|<date>|<time>" / "err|<pesan>";
    // record_gate "<verdict>|<detail>"; blob_diag_update JSON in/out.

    /** JS snapshot halaman (11 field dipisah §). */
    @JvmStatic
    external fun nativeExecutorPageSnapshotJs(): String

    /** JS dump inventaris halaman TTS (detail gagal). */
    @JvmStatic
    external fun nativeExecutorTtsDumpInventory(): String

    /** JS klik tombol Style. */
    @JvmStatic
    external fun nativeExecutorTtsClickStyle(probe: String): String

    /** JS rect kotak Style (tap beneran). */
    @JvmStatic
    external fun nativeExecutorTtsStyleFieldRect(): String

    /** JS state kotak Style (ada/fokus). */
    @JvmStatic
    external fun nativeExecutorTtsStyleFieldState(): String

    /** JS tutup sheet Speaker. */
    @JvmStatic
    external fun nativeExecutorTtsCloseSpeakerSheet(): String

    /** JS rekam langsung /tts-record (gate durasi 0,5 dtk di dalam). */
    @JvmStatic
    external fun nativeExecutorDirectRecord(fileName: String): String

    /** Core + trap (skrip injeksi blob). */
    @JvmStatic
    external fun nativeExecutorBlobInjectScript(): String

    /** JS unduh blob + fallback rekam ulang audio. */
    @JvmStatic
    external fun nativeExecutorDownloadBlob(url: String): String

    /** JS unduh http(s) via WebView + jembatan SenzHttp (template statis). */
    @JvmStatic
    external fun nativeExecutorDownloadHttp(): String

    /** Lapis kedua gate rekam v0.1.86 §7 — "<verdict>|<detail>". */
    @JvmStatic
    external fun nativeExecutorRecordGate(capturedSec: Double, durationSec: Double, chunks: Long, bytes: Long, verdict: String): String

    /** Pesan gagal onBlobRecordFail dari kode alasan JS. */
    @JvmStatic
    external fun nativeExecutorRecordFailMessage(reason: String): String

    /** Durasi detik dari JS (rusak -> 60). */
    @JvmStatic
    external fun nativeExecutorParseFallbackDuration(s: String): Long

    /** Tenggat tunggu file blob: min(300000, (durasi+30)*1000) ms. */
    @JvmStatic
    external fun nativeExecutorFallbackWaitMs(durationSec: Long): Long

    /** Perbaiki ekstensi file unduhan dari isi byte. */
    @JvmStatic
    external fun nativeExecutorFixExtension(name: String, bytes: ByteArray): String

    /** JSON api-page dari hasil snapshot; null bila field < 11. */
    @JvmStatic
    external fun nativeExecutorParsePageSnapshot(raw: String): String?

    /** Perbarui keadaan diag blob — JSON in, JSON out. */
    @JvmStatic
    external fun nativeExecutorBlobDiagUpdate(stateJson: String, info: String): String

    /** KeyEvent per karakter; -1 bila tidak didukung. */
    @JvmStatic
    external fun nativeExecutorKeyCodeFor(ch: String): Int

    /** "Generated Audio <MMMM d, yyyy - h:mma>" locale US. */
    @JvmStatic
    external fun nativeExecutorTtsDirectRecordFileName(millis: Long, tzOffsetMin: Long): String
    // ---- Fase 6: logika/state UI (profile-core ui_nav/ui_lock/ui_files/ui_settings/ui_launcher) ----
    // Pemakaian: panggil dari Kotlin tipis, tangkap Throwable -> pakai default aman.
    // Format packed di batas JNI mengikuti fungsi Rust masing-masing (lihat lib.rs).

    // ui_nav: Beranda + BrowserActivity.

    /** Teks status chip lengkap — "teks\nkode" (Limit/Beku/Aktif/Belum login). */
    @JvmStatic
    external fun nativeUiNavStatusText(limit: String?, frozen: Boolean, loggedIn: Boolean): String

    /** Keputusan satu tile live — "fresh|process_alive|pixel_stale|status\nsub". */
    @JvmStatic
    external fun nativeUiNavTileDecision(limit: String?, frozen: Boolean, loggedIn: Boolean, hasLive: Boolean, liveAliveMs: Long, liveDomMs: Long, livePixelsMs: Long, nowMs: Long, thumbModMs: Long, site: String, fileCount: Long): String

    /** Subtitle Beranda — "N Space • M live • K login". */
    @JvmStatic
    external fun nativeUiNavDashboardSubtitle(total: Long, live: Long, loggedIn: Long): String

    /** Interval live dijepit ke 1000..10000 ms (default 2000). */
    @JvmStatic
    external fun nativeUiNavCoerceInterval(rawMs: Long): Long

    /** Boleh tulis _live/<suffix>-status.txt? (throttle 5 dtk). */
    @JvmStatic
    external fun nativeUiNavLiveStatusMayWrite(nowMs: Long, lastWriteMs: Long): Boolean

    /** Boleh tulis status.json? (throttle 10 dtk + konten berubah). */
    @JvmStatic
    external fun nativeUiNavStatusJsonMayWrite(nowMs: Long, lastWriteMs: Long, lastJson: String?, newJson: String): Boolean

    /** Bangun isi status.json Beranda dari Space yang dipack. */
    @JvmStatic
    external fun nativeUiNavBuildStatusJson(spacesPacked: String, nowMs: Long): String

    /** Boleh tangkap thumbnail live? (beku / interval adaptif / ukuran WebView). */
    @JvmStatic
    external fun nativeUiNavThumbGate(frozen: Boolean, generating: Boolean, nowMs: Long, lastDomMs: Long, lastCaptureMs: Long, width: Long, height: Long, contentHeight: Long): Boolean

    /** Pengaman clear: expected null/"" atau sama dengan actual. */
    @JvmStatic
    external fun nativeUiNavClearGuard(expected: String?, actual: String): Boolean

    /** Pool tujuan pindah Space — slot dipisah koma (login dulu bila >=2). */
    @JvmStatic
    external fun nativeUiNavSwitchPool(spacesPacked: String, selfSlot: Long): String

    /** Gerbang unduh blob — "ok" | "invalid_name" | "too_many". */
    @JvmStatic
    external fun nativeUiNavDownloadBlobGate(fileName: String, count: Long): String

    /** Ukuran unduh blob <= 100 MB? */
    @JvmStatic
    external fun nativeUiNavDownloadBlobSizeOk(bytesLen: Long): Boolean

    /** Nama dari Content-Disposition aman? */
    @JvmStatic
    external fun nativeUiNavDownloadMetaGate(cdName: String): Boolean

    /** Nama Space tidak kosong sesudah trim Kotlin? */
    @JvmStatic
    external fun nativeUiNavNameValid(name: String): Boolean

    // ui_lock: layar kunci PIN.

    /** Judul + subjudul langkah PIN — "judul\nsubjudul". */
    @JvmStatic
    external fun nativeUiLockStepText(mode: String, step: Int): String

    /** Titik-titik PIN — "●  ●  ○  ○". */
    @JvmStatic
    external fun nativeUiLockDotsText(len: Int): String

    /** Satu tombol keypad — "entered_baru|complete(0|1)". */
    @JvmStatic
    external fun nativeUiLockKeypadStep(entered: String, key: String): String

    /** Keputusan sesudah PIN lengkap — "aksi|step|error|toast". */
    @JvmStatic
    external fun nativeUiLockPinComplete(mode: String, step: Int, entered: String, firstPin: String, verifyOk: Boolean, failN: Int, failLockout: Boolean): String

    /** Teks hitung mundur lockout — "Jeda N detik — coba lagi nanti". */
    @JvmStatic
    external fun nativeUiLockTickText(remainingMs: Long): String

    /** Tombol biometrik tampil? (hanya verify + tersedia). */
    @JvmStatic
    external fun nativeUiLockBiometricVisible(mode: String, available: Boolean): Boolean

    /** Biometrik auto-tampil? (verify + tersedia + tidak lockout). */
    @JvmStatic
    external fun nativeUiLockBiometricAuto(mode: String, available: Boolean, lockedOut: Boolean): Boolean

    // ui_files: File Manager + File Viewer + tambah Space.

    /** Label mode urut — "Nama"/"Terbaru"/"Terlama"/"Terbesar"/"Jenis". */
    @JvmStatic
    external fun nativeUiFilesSortLabel(mode: String): String

    /** Menu urut — "kunci|label" per baris. */
    @JvmStatic
    external fun nativeUiFilesSortMenu(): String

    /** Menu entri file/folder — label per baris. */
    @JvmStatic
    external fun nativeUiFilesEntryMenu(isFolder: Boolean, ext: String): String

    /** Urutan tampil entri — indeks dipisah koma (folder dulu + sort stabil). */
    @JvmStatic
    external fun nativeUiFilesVisibleOrder(entriesPacked: String, showHidden: Boolean, query: String, sortMode: String): String

    /** Breadcrumb — "Semua folder" / "File Manager › a › b". */
    @JvmStatic
    external fun nativeUiFilesBreadcrumb(namesPacked: String): String

    /** Tombol tempel tampil? (clipboard berisi + di dalam folder). */
    @JvmStatic
    external fun nativeUiFilesPasteVisible(clipboardCount: Long, inFolder: Boolean): Boolean

    /** Bilah aksi pilihan — "tampil(0|1)|teks". */
    @JvmStatic
    external fun nativeUiFilesActionBar(count: Long): String

    /** Aksi tombol kembali — "clear" | "up" | "back". */
    @JvmStatic
    external fun nativeUiFilesBackAction(selected: Long, depth: Long): String

    /** Balik pilihan — nama dipisah baris. */
    @JvmStatic
    external fun nativeUiFilesInvertSelection(visiblePacked: String, selectedPacked: String): String

    /** Folder sensitif tingkat atas (_log-* / _live di root)? */
    @JvmStatic
    external fun nativeUiFilesSensitiveTop(root: String, file: String): Boolean

    /** Cek bagikan — "err_folder" | "err_log" | "ok_single" | "ok_multi". */
    @JvmStatic
    external fun nativeUiFilesShareCheck(itemsPacked: String): String

    /** Ada item sensitif di ekspor ZIP? */
    @JvmStatic
    external fun nativeUiFilesExportHasSensitive(itemsPacked: String): Boolean

    /** Ukuran file <= 100 MB untuk picker? */
    @JvmStatic
    external fun nativeUiFilesPickSizeOk(size: Long): Boolean

    /** Toast salin/potong clipboard. */
    @JvmStatic
    external fun nativeUiFilesClipboardToast(count: Long, cut: Boolean): String

    /** Judul dialog hapus — "Hapus N item?". */
    @JvmStatic
    external fun nativeUiFilesDeleteTitle(count: Long): String

    /** Judul dialog pindah — "Pindah N item ke…". */
    @JvmStatic
    external fun nativeUiFilesMoveTitle(count: Long): String

    /** Judul dialog folder baru — "Buat folder di \"...\"". */
    @JvmStatic
    external fun nativeUiFilesNewFolderTitle(dir: String): String

    /** Jenis penampil — "image" | "text" | "video" | "unsupported". */
    @JvmStatic
    external fun nativeUiFilesViewerKind(ext: String): String

    /** Faktor sampling gambar (gandakan selagi sisi > 2048). */
    @JvmStatic
    external fun nativeUiFilesImageSample(maxSide: Long): Long

    /** Teks terlalu besar (> 512 KB)? */
    @JvmStatic
    external fun nativeUiFilesTextTooBig(len: Long): Boolean

    /** Pesan file teks terlalu besar. */
    @JvmStatic
    external fun nativeUiFilesTextBigMessage(sizeText: String): String

    /** Isi dialog Detail file. */
    @JvmStatic
    external fun nativeUiFilesDetailsText(name: String, isDir: Boolean, mime: String, sizeText: String, totalText: String, files: Long, folders: Long, dateText: String, rel: String): String

    /** Validasi tambah Space — "ok|url" | "err|pesan". */
    @JvmStatic
    external fun nativeUiFilesAddSpaceValidate(name: String, selectedSite: String, customUrl: String): String

    // ui_settings: Pengaturan.

    /** Label interval — "2 detik" / "5 detik" / "10 detik". */
    @JvmStatic
    external fun nativeUiSettingsIntervalLabel(ms: Long): String

    /** Opsi interval dialog — "label|nilai" per baris. */
    @JvmStatic
    external fun nativeUiSettingsIntervalOptions(): String

    /** Indeks opsi interval yang tercentang (0..2). */
    @JvmStatic
    external fun nativeUiSettingsIntervalChecked(currentMs: Long): Int

    /** Toast saklar guard. */
    @JvmStatic
    external fun nativeUiSettingsGuardToast(checked: Boolean): String

    /** Keputusan refresh tampilan Pengaturan — "ganti_pin_tampil|guard_nyala|label_interval|teks_baterai|warna_baterai|api_nyala|hidden_nyala". */
    @JvmStatic
    external fun nativeUiSettingsRefreshDecision(lockEnabled: Boolean, guardEnabled: Boolean, intervalMs: Long, batteryIgnored: Boolean, apiEnabled: Boolean, showHidden: Boolean): String

    // ui_launcher: peluncur + dialog pilih Space.

    /** Rencana Intent peluncur — "flags|extra,extra,...". */
    @JvmStatic
    external fun nativeUiLauncherPlan(presentBits: Int): String

    /** Status Space di dialog pilih — "teks|warna". */
    @JvmStatic
    external fun nativeUiLauncherPickerStatus(limit: String?, frozen: Boolean, loggedIn: Boolean): String

    /** Space sedang live? (thumb <60 dtk + tidak beku). */
    @JvmStatic
    external fun nativeUiLauncherPickerIsLive(frozen: Boolean, thumbAgeMs: Long): Boolean

    /** Slot live saja (fallback daftar penuh bila kosong) — slot dipisah koma. */
    @JvmStatic
    external fun nativeUiLauncherPickerLiveOnly(spacesPacked: String, excludeSuffix: String, livePacked: String): String

    /** URL tampil (buang skema https:// lalu http://). */
    @JvmStatic
    external fun nativeUiLauncherDisplayUrl(url: String): String

    // ---- Fase 9: program eksekutor (profile-core effects) ----

    // Fase 9: satu langkah program prompt (effects::prompt_next).
    @JvmStatic
    external fun nativeProgramPromptNext(state: String, event: String): String

    // Fase 9: satu langkah program TTS (effects::tts_next).
    @JvmStatic
    external fun nativeProgramTtsNext(state: String, event: String): String

    // Fase 9: satu langkah program Studio (effects::studio_next).
    @JvmStatic
    external fun nativeProgramStudioNext(state: String, event: String): String

    // ---- Fase 7: api_dispatch ----
    @JvmStatic
    external fun nativeApiDispatchRouteId(method: String, path: String): String

    @JvmStatic
    external fun nativeApiDispatchDownloadHead(mime: String, disposition: String, size: Long): String

    @JvmStatic
    external fun nativeApiDispatchDownloadDisposition(ascii_name: String, encoded_name: String): String

    @JvmStatic
    external fun nativeApiDispatchDownloadFilenameAscii(safe_name: String): String

    @JvmStatic
    external fun nativeApiDispatchDownloadFilenameEncoded(safe_name: String): String

    // ---- Fase 7: bridge ----
    @JvmStatic
    external fun nativeBridgeIsTrapHost(host: String): Boolean

    @JvmStatic
    external fun nativeBridgeOriginAllowed(current_url: String, home_url: String): Boolean

    @JvmStatic
    external fun nativeBridgePopupHostAllowed(url: String, home_url: String): Boolean

    @JvmStatic
    external fun nativeBridgeNonceValid(nonce: String, expected: String): Boolean

    @JvmStatic
    external fun nativeBridgeTtsWatchdogState(pending: Boolean, running: Boolean, fired: Boolean, fallback_deadline_ms: Long, now_ms: Long, start_ms: Long, editor_found: Boolean): String

    @JvmStatic
    external fun nativeBridgeTtsWatchdogTimeoutText(editor_found: Boolean, url: String): String

    @JvmStatic
    external fun nativeBridgeStatusJson(status: String, detail: String, now_ms: Long): String

    @JvmStatic
    external fun nativeBridgeStudioStatusJson(status: String, detail: String, now_ms: Long, action: String, data_json: String?): String

    @JvmStatic
    external fun nativeBridgeStudioConsumeValidate(action: String, file_name: String?, file_exists: Boolean, title: String?): String

    @JvmStatic
    external fun nativeBridgeParseLiveStatus(text: String): String

    @JvmStatic
    external fun nativeBridgeGuardRevivePlan(decision_json: String): String

    @JvmStatic
    external fun nativeBridgeGuardParseFgs(json: String, suffix_csv: String): String

    @JvmStatic
    external fun nativeBridgeGuardConsumeResult(packed: String): String

    @JvmStatic
    external fun nativeBridgeGuardRestoreResult(packed: String): String

    @JvmStatic
    external fun nativeBridgeSnapshotPageJson(snap_json: String, space_name: String, now_ms: Long): String

    // ---- Fase 8: logika murni BrowserActivity / ApiServer /
    // FileManagerActivity / SpaceRegistry / LockActivity ----
    @JvmStatic
    external fun nativeBrowserCleanJs(js: String): String?

    @JvmStatic
    external fun nativeBrowserSnapshotGenerating(text: String): Boolean

    @JvmStatic
    external fun nativeBrowserTtsRecordStatusJson(status: String, detail: String, updatedMs: Long, file: String, bytes: Long): String?

    @JvmStatic
    external fun nativeBrowserParseSwitchPool(plan: String, slotsCsv: String): String?

    @JvmStatic
    external fun nativeBrowserTtsRecordSaveDecision(verdict: String, gateDetail: String, destName: String, destLen: Long): String?

    @JvmStatic
    external fun nativeFmZipCreate(filesJson: String, destPath: String): String?

    @JvmStatic
    external fun nativeFmUnzip(zipPath: String, destDir: String, destExisted: Boolean): String?

    @JvmStatic
    external fun nativeFmPaste(itemsJson: String, destDir: String, cut: Boolean): Long

    @JvmStatic
    external fun nativeApiShedFallbackJson(state: String, slot: Int): String?

    @JvmStatic
    external fun nativeApiQueuedFallbackJson(name: String, slot: Int, visible: Boolean, overlay: Boolean, keyRecording: Boolean, visibleNote: String, extraInner: String, background: Boolean): String?

    @JvmStatic
    external fun nativeApiLaunchFallbackJson(name: String, slot: Int, visible: Boolean, overlay: Boolean, key: String, url: String, hiddenNote: String, background: Boolean): String?

    @JvmStatic
    external fun nativeApiPageAgeFields(updatedMs: Long, nowMs: Long): String?

    @JvmStatic
    external fun nativeRegistryActivitySimpleName(slot: Int): String?

    @JvmStatic
    external fun nativeRegistryCleanupSlotFiles(dataDir: String, filesDir: String, suffix: String): Long

    @JvmStatic
    external fun nativeLockPinInputsDecision(mode: String, step: Int, verifyOk: Boolean, failures: Int, lockedOut: Boolean): String?
}