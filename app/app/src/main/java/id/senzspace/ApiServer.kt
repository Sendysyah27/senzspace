package id.senzspace

import android.app.ActivityManager
import android.provider.Settings
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.core.app.NotificationCompat
import android.util.Log
import java.io.File
import java.io.InputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URLDecoder
import java.security.MessageDigest
import java.util.UUID
import java.util.concurrent.Executors
import org.json.JSONArray
import org.json.JSONObject

// Token API (v0.1.36): satu token acak per install, disimpan di
// SharedPreferences senzspace_ui (kunci api_token), bisa dilihat +
// dibuat ulang di Pengaturan. Token BUKAN sesi login Claude/AI Studio:
// token ini hanya mengizinkan pemanggilan API (via ADB forward) dari
// perangkat ini. Token dibaca dari perangkat via run-as (shared_prefs)
// — token TIDAK PERNAH ditulis di repo, chat, atau memori.
object ApiToken {
    private const val PREFS = "senzspace_ui"
    private const val KEY = "api_token"

    // v0.1.77: cermin token di file internal (filesDir — direktori data
    // yang sama untuk semua proses app, MODE_PRIVATE seperti
    // SharedPreferences). SharedPreferences di-cache PER PROSES:
    // proses :watchdog bisa memegang token basi sesudah token
    // di-regenerate di proses utama (pemuatan ulang prefs dari disk
    // tidak dijamin tiap baca). File dibaca ulang dari disk tiap
    // ping → token yang dibaca watchdog SELALU sama dengan yang dicek
    // ApiServer.check di proses utama. JANGAN MODE_MULTI_PROCESS
    // (deprecated, tidak andal).
    private const val TOKEN_FILE = "api-token"

    private fun tokenFile(ctx: Context): File =
        File(ctx.filesDir, TOKEN_FILE)

    // Tulis cermin file — atomik lewat tmp + rename supaya pembaca
    // lintas-proses tidak pernah membaca token terpotong. Best effort:
    // gagal tulis tidak menggagalkan token; prefs tetap sumber
    // kebenaran pembuatan.
    private fun writeTokenFile(ctx: Context, token: String) {
        try {
            val tmp = File(ctx.filesDir, "$TOKEN_FILE.tmp")
            tmp.writeText(token)
            if (!tmp.renameTo(tokenFile(ctx))) {
                tokenFile(ctx).writeText(token)
            }
        } catch (_: Exception) {
        }
    }

    fun isEnabled(ctx: Context): Boolean =
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .getBoolean("api_enabled", true)

    fun setEnabled(ctx: Context, on: Boolean) {
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean("api_enabled", on).apply()
    }

    fun getOrCreate(ctx: Context): String {
        val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val existing = prefs.getString(KEY, null)
        if (!existing.isNullOrEmpty()) {
            writeTokenFile(ctx, existing)
            return existing
        }
        val token = UUID.randomUUID().toString()
        prefs.edit().putString(KEY, token).apply()
        writeTokenFile(ctx, token)
        return token
    }

    fun regenerate(ctx: Context): String {
        val token = UUID.randomUUID().toString()
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putString(KEY, token).apply()
        writeTokenFile(ctx, token)
        return token
    }

    // v0.1.77: baca token untuk ping lintas-proses — TIDAK PERNAH
    // membuat token baru (pembuatan token di proses watchdog adalah
    // sumber 401 selamanya: token buatannya menimpa / berbeda dari
    // token proses utama). Urutan: file (selalu segar dari disk) →
    // prefs (fallback; sekalian pulihkan cermin file) → null bila
    // tidak ada di mana pun (pemanggil mencatat alasannya).
    fun readForPing(ctx: Context): String? {
        try {
            val f = tokenFile(ctx)
            if (f.isFile) {
                val t = f.readText().trim()
                if (t.isNotEmpty()) return t
            }
        } catch (_: Exception) {
        }
        val fromPrefs = try {
            ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .getString(KEY, null)
        } catch (_: Exception) {
            null
        }
        if (!fromPrefs.isNullOrEmpty()) writeTokenFile(ctx, fromPrefs)
        return fromPrefs
    }

    fun check(ctx: Context, authHeader: String?): Boolean {
        // Fase 2: banding constant-time di Rust (skema token TIDAK berubah).
        return try {
            val token = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .getString(KEY, null) ?: return false
            RustBridge.nativeApiCheckAuth(authHeader, token)
        } catch (_: Throwable) {
            false
        }
    }


}

// API kontrol lokal SenzSpace (v0.1.36). Server HTTP minimal, stdlib
// saja (ServerSocket, tanpa dependensi baru): bind 127.0.0.1:19335 —
// localhost SAJA, tidak di-bind ke 0.0.0.0, tanpa TLS (jalur loopback).
// Tiap rute wajib
// header "Authorization: Bearer <token>"; tanpa token -> 401.
// Rute: GET /ping, /status, /spaces, /files, /download, /thumb;
// POST /open, /freeze. Balasan JSON, kecuali /download + /thumb
// (byte mentah file). Dijalankan ApiService (foreground,
// START_STICKY) supaya tetap hidup walau Beranda ditutup; API baru
// aktif setelah app dibuka sekali (tidak ada BootReceiver di v1).
// Keamanan: token dicek per request; folder file dibatasi ke folder
// kerja SenzSpace (path traversal ditolak); tidak ada sesi/cookie
// yang pernah dikirim lewat API.
class ApiServer(private val ctx: Context) {
    companion object {
        const val PORT = 19335
        // v0.1.88: aksi broadcast tugas API background (visible:false)
        // + extra slot target — pola shed
        // (WatchdogGuardService.ACTION_SHED_SPACE): broadcast
        // eksplisit dalam paket, tidak ada receiver di manifest,
        // tidak ada aksi sistem. Receiver dinamis di BrowserActivity
        // hanya menerima bila slot cocok.
        const val ACTION_API_TASK = "id.senzspace.debug.action.API_TASK"
        const val EXTRA_API_TASK_SLOT = "extra_api_task_slot"
        // v0.1.39: format suara VO default.
        const val DEFAULT_VOICE = "Very bright, high-pitched, cheerful Indonesian male voice, fast-paced, energetic, punchy, crisp, lively, natural Indonesian accent, speed 1.4x"
        // v0.1.41: model TTS starred + voice (nama).
        const val DEFAULT_TTS_MODEL = "Gemini 3.8 Flash Lite TTS"
        const val DEFAULT_TTS_SPEAKER = "Sadaltager"
        private const val TAG = "SenzApi"
        private val FILE_KEYS = setOf(
            "space1", "space2", "space3", "space4", "space5", "space6",
            "aistudio", "space8", "space9", "space10",
            "space11", "space12", "space13", "space14", "space15", "space16", "space17", "space18", "space19", "space20", "space21", "space22", "space23", "space24", "space25", "space26", "space27", "space28", "space29", "space30",
            "_inbox", "_arsip", "_log-blob", "_log-crash", "_live",
            // v0.1.85 (audit CODE-05): log audit permintaan API.
            "_log-api"
        )
        // v0.1.75 (audit #4): batas body per-route, dicek SEBELUM
        // alokasi ByteArray — satu request tanpa token tidak bisa
        // OOM-kan proses utama. /upload tetap 100 MB (file VO/MP4);
        // route JSON lain 1 MB (prompt/TTS/Studio ≤ 50 rb karakter).
        private const val MAX_HEADER_LINE = 8192
        private const val MAX_HEADERS = 100
        private const val MAX_BODY_JSON = 1024 * 1024
        private const val MAX_BODY_UPLOAD = 100 * 1024 * 1024
        private const val MAX_IN_FLIGHT = 12
        private const val API_LOG_MAX_BYTES = 1024 * 1024L
    }

    private var serverSocket: ServerSocket? = null
    private val pool = Executors.newFixedThreadPool(4)

    // v0.1.85 (audit CODE-04/F-API-01): antrean terima TERBATAS —
    // 4 worker + 8 antrean = 12 permintaan dalam penerbangan; lebih
    // dari itu ditolak cepat 503 (lihat start()). Counter naik saat
    // accept, turun di finally eksekutor (bukan di handle()).
    private val inFlight = java.util.concurrent.atomic.AtomicInteger(0)

    // v0.1.85 (audit CODE-05): pembatas auth gagal — 10 kegagalan
    // dalam 60 dtk -> 429 selama 60 dtk. Auth BENAR tidak pernah
    // dibatasi (dicek dulu sebelum blokir, lihat handle()). Daftar
    // waktu kegagalan hanya dipegang di memori proses utama.
    private val failedAuthLock = Any()
    private val failedAuthTimes = ArrayDeque<Long>()
    private var authBlockedUntilMs = 0L

    // v0.1.85 (audit CODE-05): log audit — satu baris per permintaan
    // (method + path + status + epoch-ms + port remote klien, BUKAN
    // token). Method/path permintaan berjalan disimpan per thread
    // pool supaya send() (yang tahu status) bisa menulis barisnya.
    private val apiLogLock = Any()
    private val currentRequest = ThreadLocal<Pair<String, String>>()

    @Volatile
    private var running = false

    fun start() {
        if (running) return
        running = true
        Thread({
            try {
                val server = ServerSocket(
                    PORT, 8, InetAddress.getByName("127.0.0.1")
                )
                serverSocket = server
                Log.i(TAG, "API aktif di 127.0.0.1:$PORT")
                while (running) {
                    try {
                        val client = server.accept()
                        // v0.1.85 (audit CODE-04): antrean penuh ->
                        // tolak cepat 503, jangan antre tanpa batas.
                        // (Backlog kernel ServerSocket sudah 8; ini
                        // lapisan aplikasi di atasnya: 4 worker + 8.)
                        if (inFlight.get() >= MAX_IN_FLIGHT) {
                            try {
                                send(client, 503, "application/json", errJson(503, "server sibuk"))
                            } catch (_: Exception) {
                            }
                            try {
                                client.close()
                            } catch (_: Exception) {
                            }
                            continue
                        }
                        inFlight.incrementAndGet()
                        pool.execute {
                            try {
                                handle(client)
                            } finally {
                                inFlight.decrementAndGet()
                            }
                        }
                    } catch (e: Exception) {
                        if (running) Log.w(TAG, "accept gagal: ${e.message}")
                    }
                }
            } catch (e: Exception) {
                Log.e(TAG, "API gagal start: ${e.message}")
            }
        }, "senz-api-accept").apply { isDaemon = true }.start()
    }

    fun stop() {
        running = false
        try {
            serverSocket?.close()
        } catch (_: Exception) {
        }
        pool.shutdownNow()
    }

    // ---- HTTP minimal: baca header byte-per-byte dari stream mentah
    // (BufferedReader bisa menelan byte body ke buffernya sendiri).
    // v0.1.85 (audit CODE-04): tenggat kumulatif per permintaan —
    // readLine melempar SocketTimeoutException bila tenggat lewat
    // (klien yang menetes 1 byte tiap ~9 dtk tidak boleh memegang
    // worker selamanya; soTimeout 10 dtk hanya per-baca).
    private fun readLine(input: InputStream, deadlineMs: Long = Long.MAX_VALUE): String? {
        val bytes = mutableListOf<Byte>()
        while (true) {
            if (System.currentTimeMillis() > deadlineMs) {
                throw java.net.SocketTimeoutException("batas 30 dtk")
            }
            val b = input.read()
            if (b == -1) return if (bytes.isEmpty()) null else String(bytes.toByteArray(), Charsets.US_ASCII)
            if (b == '\n'.code) break
            if (b != '\r'.code) bytes.add(b.toByte())
            // v0.1.75 (audit #4): satu baris header dibatasi —
            // tanpa batas, satu baris tanpa newline menelan memori.
            if (bytes.size > MAX_HEADER_LINE) return null
        }
        return String(bytes.toByteArray(), Charsets.US_ASCII)
    }

    

    private fun handle(client: Socket) {
        // v0.1.85 (audit CODE-04): tenggat kumulatif 30 dtk per
        // permintaan — soTimeout 10 dtk hanya per-baca.
        // v0.1.86 (§5): tenggat 30 dtk ini HANYA untuk fase header
        // (request line + header); fase body memakai bodyDeadlineMs
        // (600 dtk /upload, 60 dtk route lain — lihat di bawah).
        val deadlineMs = System.currentTimeMillis() + 30_000L
        try {
            client.soTimeout = 10_000
            val input = client.getInputStream()
            val requestLine = readLine(input, deadlineMs) ?: return
            // Fase 2: parse request line di Rust (split(" ") + uppercase,
            // kosong dipertahankan — sama seperti Kotlin); gagal -> default aman.
            val method: String
            val rawTarget: String
            val parsedLine = rustOrNull { RustBridge.nativeApiParseRequestLine(requestLine) }
                ?.let {
                    val nl = it.indexOf('\n')
                    if (nl < 0) null else it.substring(0, nl) to it.substring(nl + 1)
                }
            if (parsedLine != null) {
                method = parsedLine.first
                rawTarget = parsedLine.second
            } else {
                val parts = requestLine.split(" ")
                if (parts.size < 2) {
                    send(client, 400, "application/json", errJson(400, "bad request"))
                    return
                }
                method = parts[0].uppercase()
                rawTarget = parts[1]
            }
            val qIdx = rawTarget.indexOf('?')
            val path = if (qIdx >= 0) rawTarget.substring(0, qIdx) else rawTarget
            currentRequest.set(method to path)
            val headers = mutableMapOf<String, String>()
            var headerCount = 0
            while (true) {
                val line = readLine(input, deadlineMs) ?: break
                if (line.isEmpty()) break
                headerCount++
                if (headerCount > MAX_HEADERS) {
                    send(client, 400, "application/json", errJson(400, "too many headers"))
                    return
                }
                val idx = line.indexOf(':')
                if (idx > 0) {
                    headers[line.substring(0, idx).trim().lowercase()] =
                        line.substring(idx + 1).trim()
                }
            }
            // v0.1.75 (audit #4): token DICEK DULU — sebelum body
            // dibaca. Tanpa token, server tidak mengalokasikan apa pun.
            // v0.1.85 (audit CODE-05) — MODEL KEPERCAYAAN token: API
            // ini hanya mendengarkan loopback (127.0.0.1:19335, tanpa
            // TLS karena tidak ada jaringan luar yang bisa mencapai).
            // Satu bearer statis per install adalah SATU-SATUNYA
            // gerbang; token tidak kedaluwarsa dan TIDAK diputar
            // diam-diam — rotasi hanya manual lewat Pengaturan
            // ("Buat token baru"), karena agen VM membaca token dari
            // cermin file dan tidak punya jalur bootstrap untuk
            // menemukan token yang diputar. Yang membatasi brute-force
            // adalah pembatas auth gagal (§6.1) + log audit (§6.2),
            // bukan rotasi. check() membandingkan constant-time.
            if (!ApiToken.check(ctx, headers["authorization"])) {
                // v0.1.85 (audit CODE-05): auth BENAR tidak pernah
                // dibatasi — cek token dulu; yang gagal saja kena
                // blokir 429 (10 gagal dalam 60 dtk -> blokir 60 dtk).
                if (isAuthRateLimited()) {
                    send(client, 429, "application/json", errJson(429, "terlalu banyak percobaan auth"))
                    return
                }
                recordFailedAuth()
                send(client, 401, "application/json", errJson(401, "unauthorized"))
                return
            }
            // v0.1.85 (audit F-API-04): chunked TIDAK didukung —
            // tolak eksplisit 400, jangan diam-diam dibaca sebagai
            // body kosong lalu 500 di rute JSON.
            val isChunked = try {
                RustBridge.nativeApiIsChunked(headers["transfer-encoding"])
            } catch (_: Throwable) {
                headers["transfer-encoding"]?.contains("chunked", ignoreCase = true) == true
            }
            if (isChunked) {
                send(client, 400, "application/json", errJson(400, "transfer-encoding chunked tidak didukung"))
                return
            }
            val query = if (qIdx >= 0) parseQuery(rawTarget.substring(qIdx + 1)) else emptyMap()
            // Batas body per-route — dicek SEBELUM alokasi.
            val contentLength = try {
                RustBridge.nativeApiContentLength(headers["content-length"])
            } catch (_: Throwable) {
                headers["content-length"]?.toIntOrNull() ?: 0
            }
            if (contentLength < 0) {
                send(client, 400, "application/json", errJson(400, "bad content-length"))
                return
            }
            if (contentLength > bodyCapFor(method, path)) {
                send(client, 413, "application/json", errJson(413, "body terlalu besar"))
                return
            }
            // v0.1.85 (audit CODE-03): /upload TIDAK lewat jalur
            // ByteArray+String di bawah — body di-streaming langsung
            // ke file tujuan (lihat handleUpload). Cabang ini harus
            // di sini, SEBELUM alokasi ByteArray.
            // v0.1.86 (§5): tenggat 30 dtk HANYA untuk fase header
            // (request line + header di atas). Sesudah header lengkap,
            // fase body dapat tenggat longgar: 600 dtk untuk /upload
            // (100 MB di ~0,4 MB/s ≈ 250 dtk + margin), 60 dtk untuk
            // route lain (JSON ≤ 1 MB). Per-read idle timeout 10 dtk
            // (soTimeout) tetap berlaku di kedua fase — klien yang
            // diam > 10 dtk tetap diputus, jadi stall tetap terbatas.
            val bodyDeadlineMs = System.currentTimeMillis() +
                if (method == "POST" && path == "/upload") 600_000L else 60_000L
            if (method == "POST" && path == "/upload") {
                handleUpload(client, query, input, contentLength, bodyDeadlineMs)
                return
            }
            val bodyBytes = try {
                ByteArray(contentLength)
            } catch (e: OutOfMemoryError) {
                Log.e(TAG, "handle: alokasi body gagal (OOM)")
                send(client, 500, "application/json", errJson(500, "internal error"))
                return
            }
            var read = 0
            while (read < contentLength) {
                if (System.currentTimeMillis() > bodyDeadlineMs) return
                val n = input.read(bodyBytes, read, contentLength - read)
                if (n == -1) break
                read += n
            }
            val body = String(bodyBytes, 0, read, Charsets.UTF_8)
            route(client, method, path, query, body)
        } catch (e: OutOfMemoryError) {
            Log.e(TAG, "handle OOM: ${e.message}")
            try {
                send(client, 500, "application/json", errJson(500, "internal error"))
            } catch (_: Exception) {
            }
        } catch (e: Exception) {
            Log.w(TAG, "handle gagal: ${e.message}")
            try {
                send(client, 500, "application/json", errJson(500, "internal error"))
            } catch (_: Exception) {
            }
        } finally {
            currentRequest.remove()
            try {
                client.close()
            } catch (_: Exception) {
            }
        }
    }

    // ---- v0.1.85 (audit CODE-05) — pembatas auth gagal + log audit ----

    

    

    

    // ---- v0.1.85 (audit CODE-03) — /upload streaming ----

    /** Streaming body /upload langsung ke file tujuan — TANPA
     *  ByteArray + String + copyOf (v0.1.83: 50 MB -> RSS +196 MB).
     *  Batas 100 MB ditegakkan SELAMA streaming (batal + 413, 0 byte
     *  tersisa bila batal). Nama + folder divalidasi SEBELUM satu
     *  byte body dibaca. Body pendek (EOF sebelum content-length)
     *  = 400 + file parsial dihapus. Tenggat body longgar v0.1.86
     *  (§5): 600 dtk untuk /upload — per-read idle timeout 10 dtk
     *  (soTimeout) tetap memutus klien yang diam. */
    private fun handleUpload(
        client: Socket,
        query: Map<String, String>,
        input: InputStream,
        contentLength: Int,
        bodyDeadlineMs: Long
    ) {
        // Fase 2: validasi folder + nama di Rust (SEBELUM satu byte body
        // dibaca, seperti dulu); gagal validasi -> kirim error; native
        // gagal -> kirim error di bawah.
        val folder: String
        val name: String
        val uploadEnv = parseValidation(rustOrNull {
            RustBridge.nativeApiValidateUploadQuery(
                query["folder"] ?: "_inbox", query["name"] ?: ""
            )
        })
        if (uploadEnv != null) {
            if (sendValidationError(client, uploadEnv)) return
            folder = uploadEnv.fields!!.optString("folder", "_inbox")
            name = uploadEnv.fields!!.optString("name", "")
        } else {
            // Fase 7: Rust tidak menjawab — 500 jujur, jangan
            // validasi ulang di Kotlin (aturan sudah di Rust).
            send(client, 500, "application/json", errJson(500, "internal error"))
            return
        }
        val dir = FileStore.folderDir(ctx, folder)
        dir.mkdirs()
        val dest = try {
            FileStore.uniqueFile(dir, name)
        } catch (e: IllegalArgumentException) {
            send(client, 400, "application/json", errJson(400, "nama file tidak valid"))
            return
        }
        val out = try {
            java.io.FileOutputStream(dest)
        } catch (e: Exception) {
            send(client, 500, "application/json", errJson(500, "internal error"))
            return
        }
        var written = 0L
        var ok = false
        var reason = ""
        try {
            val buf = ByteArray(64 * 1024)
            while (written < contentLength) {
                if (System.currentTimeMillis() > bodyDeadlineMs) return
                val want = minOf(buf.size.toLong(), contentLength - written).toInt()
                val n = input.read(buf, 0, want)
                if (n == -1) break
                written += n
                if (written > MAX_BODY_UPLOAD) {
                    reason = "file > 100MB"
                    break
                }
                out.write(buf, 0, n)
            }
            if (written > MAX_BODY_UPLOAD) {
                send(client, 413, "application/json", errJson(413, reason))
                return
            }
            if (written < contentLength) {
                send(client, 400, "application/json", errJson(400, "body tidak lengkap"))
                return
            }
            ok = true
        } catch (e: Exception) {
            Log.w(TAG, "handleUpload gagal: ${e.message}")
            try {
                send(client, 500, "application/json", errJson(500, "internal error"))
            } catch (_: Exception) {
            }
            return
        } finally {
            try {
                out.close()
            } catch (_: Exception) {
            }
            if (!ok) {
                try {
                    dest.delete()
                } catch (_: Exception) {
                }
            }
        }
        val successObj = rustOrNull {
            RustBridge.nativeApiUploadSuccessJson(dest.name, folder, written)
        }?.let { try { JSONObject(it) } catch (_: Throwable) { null } }
            ?: JSONObject().apply {
                put("uploaded", dest.name)
                put("folder", folder)
                put("size", written)
            }
        sendJson(client, 200, successObj)
    }

    // ---- v0.1.85 (audit F-API-02) — status target shed ----

    private fun send(client: Socket, code: Int, contentType: String, body: ByteArray) {
        // v0.1.85 (audit CODE-05): satu baris log audit per
        // balasan — method/path dari thread yang sama (tidak ada =
        // "-" untuk penolakan sebelum baris permintaan dibaca).
        val req = currentRequest.get()
        logApiRequest(req?.first ?: "-", req?.second ?: "-", code, client)
        val head = try {
            RustBridge.nativeApiResponseHead(code, contentType, body.size.toLong())
        } catch (_: Throwable) {
            val reason = when (code) { 200 -> "OK"; 400 -> "Bad Request"; 401 -> "Unauthorized"; 404 -> "Not Found"; 413 -> "Payload Too Large"; 429 -> "Too Many Requests"; 500 -> "Internal Server Error"; else -> "OK" }
            "HTTP/1.1 $code $reason\r\nContent-Type: $contentType\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n"
        }
        val out = client.getOutputStream()
        out.write(head.toByteArray(Charsets.US_ASCII))
        out.write(body)
        out.flush()
    }

    

    /** Fase A (OpenCLI) — SATU-SATUNYA corong balasan JSON: sukses
     *  dibungkus `{"ok":true,"v":1,"data":{...}}`, gagal (non-2xx
     *  dengan field "error") dibungkus
     *  `{"ok":false,"v":1,"error":{code,message,hint}}` (Rust:
     *  `api_routes::envelope_ok` / `error_envelope`). Isi "data" =
     *  objek lama apa adanya. /download + /thumb (biner) TIDAK lewat
     *  sini dan tidak dibungkus. Native gagal -> kirim mentah. */
    private fun sendJson(client: Socket, code: Int, obj: JSONObject) {
        val body = try {
            if (code in 200..299) {
                RustBridge.nativeApiEnvelopeOk(obj.toString())
            } else {
                val msg = obj.optString("error", "")
                if (msg.isNotEmpty()) RustBridge.nativeApiErrorEnvelope(code, msg)
                else RustBridge.nativeApiEnvelopeOk(obj.toString())
            }
        } catch (_: Throwable) {
            obj.toString()
        }
        send(client, code, "application/json", body.toByteArray(Charsets.UTF_8))
    }

    // ---------- Delegasi Rust (fase 2) ----------
    // Tiap fungsi mencoba Rust dulu; bila native gagal (Throwable
    // apa pun) pakai default aman (Fase 5)
    // — app tidak pernah mati karena Rust. Aturan API (routing,
    // validasi, format respons) sumber kebenarannya di
    // rust/profile-core/src/api_http.rs + api_routes.rs.

    /** Panggil native Rust; null bila native gagal (pemanggil pakai default aman). */
    private fun <T> rustOrNull(block: () -> T?): T? {
        return try {
            block()
        } catch (_: Throwable) {
            null
        }
    }

    /** JSON registry efektif untuk validator Rust. */
    private fun registryJson(): String = SpaceRegistry.loadJson(ctx)

    /** Root FileStore absolut. */
    private fun rootPath(): String = FileStore.rootDir(ctx).absolutePath

    /** Kirim balasan packed Rust ("<status>\n<body>"); false bila packed tidak valid. */
    private fun sendPackedJson(client: Socket, packed: String?): Boolean {
        if (packed == null) return false
        val nl = packed.indexOf('\n')
        if (nl < 0) return false
        val status = packed.substring(0, nl).toIntOrNull() ?: return false
        return try {
            sendJson(client, status, JSONObject(packed.substring(nl + 1)))
            true
        } catch (_: Throwable) {
            false
        }
    }

    /** Hasil validasi Rust (envelope): null = parse-fail / native gagal -> default aman. */
    private data class RustValidation(
        val ok: Boolean,
        val fields: JSONObject?,
        val code: Int = 0,
        val message: String = ""
    )

    private fun parseValidation(envelopeJson: String?): RustValidation? {
        if (envelopeJson == null) return null
        return try {
            val env = JSONObject(envelopeJson)
            if (env.optBoolean("parse_fail", false)) null
            else if (!env.optBoolean("ok", false)) RustValidation(
                false, null,
                env.optInt("code", 400), env.optString("message", "error")
            )
            else RustValidation(true, env)
        } catch (_: Throwable) {
            null
        }
    }

    /** Kirim error validasi Rust; true bila error terkirim (panggil return sesudahnya). */
    private fun sendValidationError(client: Socket, v: RustValidation?): Boolean {
        if (v == null || v.ok) return false
        sendJson(client, v.code, JSONObject().put("error", v.message))
        return true
    }

    private fun bodyCapFor(method: String, path: String): Int {
        return try {
            RustBridge.nativeApiBodyCap(method, path).toInt()
        } catch (_: Throwable) {
            // Fase 5: fallback dihapus — batas konservatif 1 MB
            // (aturan cap: api_http.rs; upload 100 MB hanya dari Rust).
            MAX_BODY_JSON
        }
    }

    private fun parseQuery(q: String): Map<String, String> {
        try {
            val json = RustBridge.nativeApiParseQuery(q)
            if (json != null) {
                val obj = JSONObject(json)
                val out = mutableMapOf<String, String>()
                val keys = obj.keys()
                while (keys.hasNext()) {
                    val k = keys.next()
                    out[k] = obj.optString(k, "")
                }
                return out
            }
            // null = '%' rusak -> Rust gagal (handle() -> 500)
        } catch (_: Throwable) {
        }
        return emptyMap()
    }

    /** Fase A (OpenCLI): error transport dibungkus envelope gagal
     *  kontrak v1 (Rust `api_routes::error_envelope`); native gagal
     *  -> bentuk lama `{"error":"..."}`. */
    private fun errJson(code: Int, msg: String): ByteArray {
        return try {
            RustBridge.nativeApiErrorEnvelope(code, msg).toByteArray(Charsets.UTF_8)
        } catch (_: Throwable) {
            ("{\"error\":\"" + msg.replace("\\", "\\\\").replace("\"", "\\\"") + "\"}").toByteArray(Charsets.UTF_8)
        }
    }

    /** Serialisasi state rate-limit (panggil dalam synchronized(failedAuthLock)). */
    private fun authRateStateJsonLocked(): String {
        return JSONObject().apply {
            put("failures", JSONArray(failedAuthTimes))
            put("blocked_until_ms", authBlockedUntilMs)
        }.toString()
    }

    /** Tulis balik state Rust ke field Kotlin (dalam lock). */
    private fun syncAuthRateStateLocked(stateJson: String) {
        val obj = JSONObject(stateJson)
        val arr = obj.optJSONArray("failures")
        failedAuthTimes.clear()
        if (arr != null) {
            for (i in 0 until arr.length()) failedAuthTimes.addLast(arr.optLong(i))
        }
        authBlockedUntilMs = obj.optLong("blocked_until_ms", 0L)
    }

    private fun isAuthRateLimited(): Boolean {
        synchronized(failedAuthLock) {
            return try {
                val packed = RustBridge.nativeApiAuthRecord(
                    authRateStateJsonLocked(), System.currentTimeMillis(), true
                )
                val bar = packed.indexOf('|')
                if (bar < 0) throw IllegalStateException("auth record buruk")
                when (packed.substring(0, bar)) {
                    "blocked" -> true
                    "allowed" -> false
                    else -> throw IllegalStateException("auth record buruk")
                }
            } catch (_: Throwable) {
                false
            }
        }
    }

    private fun recordFailedAuth() {
        synchronized(failedAuthLock) {
            try {
                val now = System.currentTimeMillis()
                val packed = RustBridge.nativeApiAuthRecord(
                    authRateStateJsonLocked(), now, false
                )
                val bar = packed.indexOf('|')
                if (bar < 0) throw IllegalStateException("auth record buruk")
                val outcome = packed.substring(0, bar)
                syncAuthRateStateLocked(packed.substring(bar + 1))
                if (outcome == "just_blocked") {
                    Log.w(TAG, "auth dibatasi 429 selama 60 dtk (10 gagal dalam 60 dtk)")
                }
                return
            } catch (_: Throwable) {
            }
            // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
        }
    }

    private fun logApiRequest(method: String, path: String, status: Int, client: Socket) {
        try {
            val dir = FileStore.folderDir(ctx, "_log-api")
            dir.mkdirs()
            val f = File(dir, "api.log")
            synchronized(apiLogLock) {
                if (RustBridge.nativeApiLogShouldRotate(f.length())) f.delete()
                val line = RustBridge.nativeApiLogLine(
                    System.currentTimeMillis(), method, path, status, client.port.toLong()
                )
                f.appendText(line)
            }
            return
        } catch (_: Throwable) {
        }
        // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
    }

    private fun shedTargetState(slot: Int, suffix: String): String {
        // Fase 2: pengumpulan input (ActivityManager + marker) tetap
        // Kotlin; KEPUTUSAN state-nya di Rust.
        return try {
            val prefix = "${ctx.packageName}:"
            val procs = try {
                (ctx.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager)
                    .runningAppProcesses ?: emptyList()
            } catch (_: Exception) {
                emptyList()
            }
            val live = procs.any { it.processName == "$prefix$suffix" }
            val foreground = procs.any {
                it.processName == "$prefix$suffix" &&
                    (it.importance == ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND ||
                        it.importance == ActivityManager.RunningAppProcessInfo.IMPORTANCE_VISIBLE)
            }
            val marker = try {
                val f = File(ctx.filesDir, "shed-$suffix.json")
                if (f.isFile) JSONObject(f.readText()).optLong("shed_ms", 0L) else 0L
            } catch (_: Exception) {
                0L
            }
            RustBridge.nativeApiShedTargetState(live, foreground, marker, System.currentTimeMillis())
        } catch (_: Throwable) {
            "already-shed"
        }
    }

    private fun resolveFile(space: String?, rel: String?, mustBeDir: Boolean): File? {
        return try {
            if (space == null) return null
            val p = RustBridge.nativeFsResolveFile(rootPath(), space, rel ?: "", mustBeDir)
                ?: return null
            File(p)
        } catch (_: Throwable) {
            null
        }
    }



    private fun watchPickupFileName(kind: String, suffix: String): String {
        return try {
            RustBridge.nativeApiWatchPickupFile(kind, suffix)
        } catch (_: Throwable) {
            ""
        }
    }


    private fun watchPickupReason(overlay: Boolean): String {
        return try {
            RustBridge.nativeApiWatchPickupReason(overlay)
        } catch (_: Throwable) {
            ""
        }
    }


    private fun watchPickupShouldFail(status: String, updated: Long, queuedAt: Long): Boolean {
        return try {
            RustBridge.nativeApiWatchPickupShouldFail(status, updated, queuedAt)
        } catch (_: Throwable) {
            status == "queued" && updated == queuedAt
        }
    }

    /** v0.1.88 (`visible:false`): Space hangat = proses hidup DAN
     *  detak live < 30 dtk (aturan API 35; keputusan ambang di Rust
     *  `api_routes::space_is_warm`, input dari /spaces yang sama).
     *  False bila data /spaces tidak bisa dibaca — gagal jujur,
     *  jangan luncurkan. */
    private fun isSpaceWarm(slot: Int): Boolean {
        val sp = spaceJsonList().firstOrNull { it.optInt("slot", -1) == slot } ?: return false
        return try {
            RustBridge.nativeApiSpaceIsWarm(
                sp.optBoolean("process_alive", false),
                sp.optLong("last_alive_ms", 0L),
                System.currentTimeMillis()
            )
        } catch (_: Throwable) {
            false
        }
    }

    /** v0.1.88: alasan Space mati untuk tugas background (Rust
     *  `api_routes::SPACE_COLD_REASON`); "" bila native gagal. */
    private fun spaceColdReason(): String {
        return try {
            RustBridge.nativeApiSpaceColdReason()
        } catch (_: Throwable) {
            ""
        }
    }

    /** v0.1.88: alasan gagal-jujur watchPickup jalur background
     *  (Rust `api_routes::watch_pickup_reason_bg`); "" bila
     *  native gagal. */
    private fun watchPickupReasonBg(): String {
        return try {
            RustBridge.nativeApiWatchPickupReasonBg()
        } catch (_: Throwable) {
            ""
        }
    }

    /** v0.1.88: kirim tugas API ke Space HANGAT tanpa ambil layar.
     *  Broadcast eksplisit dalam paket (setPackage) — pola yang sama
     *  dengan shed (WatchdogGuardService.ACTION_SHED_SPACE).
     *  Receiver dinamis di BrowserActivity hanya menerima bila slot
     *  cocok, lalu memanggil consumeApi* yang sama dengan
     *  onNewIntent — JANGAN duplikasi logika eksekutor. `fill`
     *  mengisi extra EXTRA_API_* yang sama dengan SpaceLauncher. */
    private fun sendApiTaskBroadcast(entry: SpaceRegistry.SpaceEntry, fill: Intent.() -> Unit) {
        try {
            val intent = Intent(ACTION_API_TASK).apply {
                setPackage(ctx.packageName)
                putExtra(EXTRA_API_TASK_SLOT, entry.slot)
                fill()
            }
            ctx.sendBroadcast(intent)
        } catch (e: Exception) {
            Log.w(TAG, "sendApiTaskBroadcast gagal: ${e.message}")
        }
    }

    /** JSON array /spaces dari Rust (input dikumpulkan Kotlin: proses hidup, fgs, beku). */
    private fun rustSpacesJsonString(): String {
        val registry = SpaceRegistry.loadJson(ctx)
        val procs = liveProcessNames()
            .map { it.removePrefix("id.senzspace.debug:") }
            .filter { it.isNotEmpty() }
            .joinToString(",")
        val fgs = readGuardState()?.optJSONObject("fgs")?.toString()
        val frozen = (1..30)
            .map { SpaceRegistry.suffixForSlot(it) }
            .filter { LiveFreeze.isFrozen(ctx, it) }
            .joinToString(",")
        return RustBridge.nativeApiSpacesJson(
            rootPath(), ctx.filesDir.absolutePath, registry, procs, fgs, frozen,
            System.currentTimeMillis()
        )
    }

    private fun spaceJsonList(): List<JSONObject> {
        return try {
            val arr = JSONArray(rustSpacesJsonString())
            (0 until arr.length()).map { arr.getJSONObject(it) }
        } catch (_: Throwable) {
            emptyList()
        }
    }

    /** JSON object field guard dari Rust (mem + guard-state.json + heartbeat). */
    private fun rustGuardFieldsJsonString(): String {
        val am = ctx.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val memInfo = ActivityManager.MemoryInfo()
        try {
            am.getMemoryInfo(memInfo)
        } catch (_: Exception) {
        }
        val guardState = readGuardState()?.toString()
        return RustBridge.nativeApiGuardFieldsJson(
            guardState, readGuardHeartbeatMs(), memInfo.availMem / (1024 * 1024),
            memInfo.lowMemory, System.currentTimeMillis()
        )
    }

    private fun statusJson(): JSONObject {
        return try {
            val interval = ctx.getSharedPreferences("senzspace_ui", Context.MODE_PRIVATE)
                .getLong("live_interval_ms", 2000L)
            val json = RustBridge.nativeApiStatusJson(
                BuildConfig.VERSION_NAME, BuildConfig.VERSION_CODE.toLong(),
                Settings.canDrawOverlays(ctx), interval,
                rustGuardFieldsJsonString(), rustSpacesJsonString()
            ) ?: throw IllegalStateException("Rust status: null")
            JSONObject(json)
        } catch (_: Throwable) {
            JSONObject()
        }
    }

    private fun guardJson(): JSONObject {
        return try {
            val fgs = readGuardState()?.optJSONObject("fgs")?.toString()
            JSONObject(RustBridge.nativeApiGuardJson(rustGuardFieldsJsonString(), fgs))
        } catch (_: Throwable) {
            JSONObject()
        }
    }

    private fun writePromptStatus(suffix: String, status: String, detail: String): Long =
        writeStatusFile("prompt", suffix, status, detail)


    private fun writeTtsStatus(suffix: String, status: String, detail: String): Long =
        writeStatusFile("tts", suffix, status, detail)


    private fun writeTtsRecordStatus(suffix: String, status: String, detail: String, file: String = ""): Long =
        writeStatusFile("ttsrecord", suffix, status, detail, file)


    private fun writeStudioStatus(suffix: String, status: String, detail: String, data: JSONObject? = null): Long =
        writeStatusFile("studio", suffix, status, detail, "", data)


    /** Fase 7: validasi + kirim 500/error — gabungan preamble yang
     *  diulang tiap cabang POST. Null = respons sudah dikirim
     *  (500 / error validasi); pemanggil `?: return`. */
    private fun validatedFields(client: Socket, packed: String?): JSONObject? {
        val v = parseValidation(packed)
        if (v == null) {
            sendJson(client, 500, JSONObject().put("error", "internal")) // Fase 5: fallback dihapus: route diganti 500 jujur (aman: klien tidak menggantung).
            return null
        }
        if (sendValidationError(client, v)) return null
        return v.fields
    }

    /** Fase 7: cari entri Space per slot; null = 404 sudah dikirim. */
    private fun entryOr404(client: Socket, slot: Int): SpaceRegistry.SpaceEntry? {
        val entry = SpaceRegistry.load(ctx).firstOrNull { it.slot == slot }
        if (entry == null) {
            sendJson(client, 404, JSONObject().put("error", "no Space on slot $slot"))
            return null
        }
        return entry
    }

    /** Fase 7: cabang baca file status (4 rute identik + /page dengan
     *  enrich). `readPacked` = pembaca packed Rust (status-file /
     *  page-enrich); `enrich` = tambahan field fallback /page. */
    private fun serveStatusFile(
        client: Socket, slot: Int, fileName: String,
        readPacked: (String?) -> String?,
        enrich: ((JSONObject) -> Unit)? = null
    ) {
        val entry = entryOr404(client, slot) ?: return
        val suffix = SpaceRegistry.suffixForSlot(slot)
        val f = java.io.File(ctx.filesDir, fileName.replace("{suffix}", suffix))
        if (sendPackedJson(client, readPacked(if (f.exists()) f.readText() else null))) return
        if (!f.exists()) {
            sendJson(client, 200, JSONObject().put("status", "none"))
            return
        }
        try {
            val obj = JSONObject(f.readText())
            enrich?.invoke(obj)
            sendJson(client, 200, obj)
        } catch (_: Exception) {
            sendJson(client, 200, JSONObject().put("status", "unreadable"))
        }
    }

    /** Fase 7: kirim respons queued (packed Rust) atau fallback JSON +
     *  notifikasi bila Space di background. `keyIsRecording` = pakai
     *  kunci "recording": true (tts-record), bukan "queued": nama.
     *  `visibleNote` = catatan tambahan cabang visible (tts-record).
     *  `extra` = field tambahan tiap aksi (files/action/file) —
     *  urutan kunci persis aslinya (key, slot, extra, visible, …).
     *  v0.1.88: `background` (tugas diminta visible:false, Space
     *  hangat) -> visible:false + note background, TANPA needs_tap
     *  dan TANPA notifikasi. */
    private fun sendQueuedOrNotify(
        client: Socket, entry: SpaceRegistry.SpaceEntry, packed: String?,
        visible: Boolean, overlay: Boolean,
        keyIsRecording: Boolean, visibleNote: String?,
        background: Boolean = false,
        extra: JSONObject.() -> Unit
    ) {
        if (packed != null && sendPackedJson(client, packed)) return
        // Fase 8: JSON fallback dibangun Rust (api_dispatch),
        // JSONObject lama bila native gagal / JSON tidak terurai.
        val extraInner = JSONObject().apply { extra() }.toString()
            .removeSurrounding("{", "}")
        val rustJson = try {
            RustBridge.nativeApiQueuedFallbackJson(entry.name, entry.slot, visible, overlay, keyIsRecording, visibleNote ?: "", extraInner, background)
        } catch (_: Throwable) { null }
        if (background) {
            if (rustJson != null) {
                try { sendJson(client, 202, JSONObject(rustJson)); return } catch (_: Exception) { /* jatuh ke legacy */ }
            }
            // Native gagal: bangun manual — teks note sama dengan
            // Rust api_routes::BG_NOTE; TANPA needs_tap / notifikasi.
            sendJson(client, 202, JSONObject().apply {
                if (keyIsRecording) put("recording", true) else put("queued", entry.name)
                put("slot", entry.slot)
                extra()
                put("visible", false)
                put("status", "queued")
                put("note", "Tugas berjalan di background — layar tidak diambil")
            })
            return
        }
        if (visible || overlay) {
            if (rustJson != null) {
                try { sendJson(client, 202, JSONObject(rustJson)); return } catch (_: Exception) { /* jatuh ke legacy */ }
            }
            sendJson(client, 202, JSONObject().apply {
                if (keyIsRecording) put("recording", true) else put("queued", entry.name)
                put("slot", entry.slot)
                extra()
                put("visible", true)
                if (overlay && !visible) put("via", "overlay")
                put("status", "queued")
                if (visibleNote != null) put("note", visibleNote)
            })
        } else {
            postOpenNotification(entry)
            if (rustJson != null) {
                try { sendJson(client, 202, JSONObject(rustJson)); return } catch (_: Exception) { /* jatuh ke legacy */ }
            }
            sendJson(client, 202, JSONObject().apply {
                if (keyIsRecording) put("recording", true) else put("queued", entry.name)
                put("slot", entry.slot)
                extra()
                put("visible", false)
                put("needs_tap", true)
                put("status", "queued")
                put("note", "Tugas sedang berjalan di background — hasilnya dilaporkan setelah selesai (ketuk notifikasi kalau mau lihat)")
            })
        }
    }

    /** Fase 7: kirim respons buka/navigasi (packed Rust) atau fallback
     *  JSON + notifikasi bila Space di background.
     *  v0.1.88: `background` (tugas diminta visible:false, Space
     *  hangat) -> 200 visible:false + note background, TANPA
     *  needs_tap dan TANPA notifikasi. */
    private fun sendLaunchOrNotify(
        client: Socket, entry: SpaceRegistry.SpaceEntry, packed: String?,
        visible: Boolean, overlay: Boolean, key: String, url: String?,
        hiddenNote: String,
        background: Boolean = false
    ) {
        if (packed != null && sendPackedJson(client, packed)) return
        // Fase 8: JSON fallback dibangun Rust (api_dispatch),
        // JSONObject lama bila native gagal / JSON tidak terurai.
        val rustJson = try {
            RustBridge.nativeApiLaunchFallbackJson(entry.name, entry.slot, visible, overlay, key, url ?: "", hiddenNote, background)
        } catch (_: Throwable) { null }
        if (background) {
            if (rustJson != null) {
                try { sendJson(client, 200, JSONObject(rustJson)); return } catch (_: Exception) { /* jatuh ke legacy */ }
            }
            // Native gagal: bangun manual — teks note sama dengan
            // Rust api_routes::BG_NOTE_OPEN (opened) / BG_NOTE
            // (navigated); TANPA needs_tap / notifikasi.
            sendJson(client, 200, JSONObject().apply {
                put(key, entry.name)
                put("slot", entry.slot)
                if (url != null) put("url", url)
                put("visible", false)
                put("note", if (key == "opened") "Space sudah hangat — tetap di background, layar tidak diambil" else "Tugas berjalan di background — layar tidak diambil")
            })
            return
        }
        if (visible || overlay) {
            if (rustJson != null) {
                try { sendJson(client, 200, JSONObject(rustJson)); return } catch (_: Exception) { /* jatuh ke legacy */ }
            }
            sendJson(client, 200, JSONObject().apply {
                put(key, entry.name)
                put("slot", entry.slot)
                if (url != null) put("url", url)
                put("visible", true)
                if (overlay && !visible) put("via", "overlay")
            })
        } else {
            postOpenNotification(entry)
            if (rustJson != null) {
                try { sendJson(client, 202, JSONObject(rustJson)); return } catch (_: Exception) { /* jatuh ke legacy */ }
            }
            sendJson(client, 202, JSONObject().apply {
                put(key, entry.name)
                put("slot", entry.slot)
                if (url != null) put("url", url)
                put("visible", false)
                put("needs_tap", true)
                put("note", hiddenNote)
            })
        }
    }

    /** Fase 7: JSON fallback respons shed (dipakai bila respons packed
     *  Rust null / gagal kirim). Bentuk 4 varian persis aslinya.
     *  Fase 8: JSON dibangun Rust (api_dispatch), JSONObject lama
     *  bila native gagal / JSON tidak terurai. */
    private fun shedFallbackJson(state: String, slot: Int): JSONObject {
        val rust = try { RustBridge.nativeApiShedFallbackJson(state, slot) } catch (_: Throwable) { null }
        if (rust != null) {
            try { return JSONObject(rust) } catch (_: Exception) { /* jatuh ke legacy */ }
        }
        val sent: Boolean
        val landed: Any
        val reason: String
        when (state) {
            "foreground" -> { sent = false; landed = false; reason = "foreground-refused" }
            "dead" -> { sent = false; landed = false; reason = "dead-activity" }
            "already-shed" -> { sent = false; landed = true; reason = "confirmed" }
            else -> { sent = true; landed = "unknown"; reason = "sent-awaiting-confirmation" }
        }
        return JSONObject().apply {
            put("action", "shed")
            put("slot", slot)
            put("sent", sent)
            put("landed", landed)
            put("reason", reason)
        }
    }

    /** Fase 7: tulis file status api-<prefix>-<suffix>.json (JSON
     *  dibangun Rust; data tambahan digabung untuk Studio). "" =
     *  tanpa field file (status_file_new: "" == null). */
    private fun writeStatusFile(prefix: String, suffix: String, status: String, detail: String, file: String = "", data: JSONObject? = null): Long {
        return try {
            val now = System.currentTimeMillis()
            val json = RustBridge.nativeApiStatusFileNew(status, detail, now, file)
            val target = java.io.File(ctx.filesDir, "api-$prefix-$suffix.json")
            if (data == null) {
                target.writeText(json)
            } else {
                val obj = JSONObject(json)
                val keys = data.keys()
                while (keys.hasNext()) {
                    val k = keys.next()
                    obj.put(k, data.get(k))
                }
                target.writeText(obj.toString())
            }
            now
        } catch (_: Throwable) {
            0L
        }
    }

    private fun route(client: Socket, method: String, path: String, query: Map<String, String>, body: String) {
        val routeId = try { RustBridge.nativeApiDispatchRouteId(method, path) } catch (_: Exception) { "unknown" }
        when (routeId) {
            "ping" -> {
                val obj = rustOrNull {
                    JSONObject(RustBridge.nativeApiPingJson(BuildConfig.VERSION_NAME, BuildConfig.VERSION_CODE.toLong()))
                } ?: JSONObject().apply {
                    put("ok", true)
                    put("app", "SenzSpace")
                    put("version", BuildConfig.VERSION_NAME)
                    put("build", BuildConfig.VERSION_CODE)
                }
                sendJson(client, 200, obj)
            }
            "status" -> sendJson(client, 200, statusJson())
            "guard_get" -> sendJson(client, 200, guardJson())
            "guard_post" -> {
                val f = validatedFields(client, rustOrNull { RustBridge.nativeApiValidateGuard(body, registryJson()) }) ?: return
                val slot = f.optInt("slot", -1)
                val suffix = SpaceRegistry.suffixForSlot(slot)
                val state = shedTargetState(slot, suffix)
                when (state) {
                    "foreground" -> WatchdogGuardService.writeShedRefusedMarker(ctx, slot, "foreground-refused")
                    "dead" -> WatchdogGuardService.writeShedRefusedMarker(ctx, slot, "dead-activity")
                    "already-shed" -> {
                    }
                    else -> WatchdogGuardService.sendShedBroadcast(ctx, slot)
                }
                val packed = rustOrNull { RustBridge.nativeApiGuardShedResponse(state, slot) }
                if (packed == null || !sendPackedJson(client, packed)) {
                    sendJson(client, 200, shedFallbackJson(state, slot))

                }
            }
            "spaces" -> {
                val arr = JSONArray()
                for (s in spaceJsonList()) arr.put(s)
                sendJson(client, 200, JSONObject().put("spaces", arr))
            }
            "open" -> {
                val f = validatedFields(client, rustOrNull { RustBridge.nativeApiValidateOpen(body, registryJson()) }) ?: return
                val slot = f.optInt("slot", -1)
                val entry = entryOr404(client, slot) ?: return
                val clearData = f.optBoolean("clearData", false)
                val splitWith = if (f.isNull("splitWith")) null else f.optInt("splitWith", -1)
                val wantVisible = f.optBoolean("visible", true)
                val visible = appHasVisibleWindow()
                val overlay = Settings.canDrawOverlays(ctx)
                if (!wantVisible) {
                    // v0.1.88: tanpa ambil layar — Space harus sudah
                    // hangat; mati = gagal jujur 409, JANGAN
                    // luncurkan / notifikasi. Hangat = tidak ada yang
                    // dijalankan, Space tetap di background.
                    if (!isSpaceWarm(slot)) {
                        sendJson(client, 409, JSONObject().put("error", spaceColdReason()))
                        return
                    }
                    try {
                        GuardPromoter.promoteAll(ctx)
                    } catch (_: Exception) {
                    }
                    sendLaunchOrNotify(client, entry, rustOrNull { RustBridge.nativeApiOpenResponse(entry.name, slot, visible, overlay, true) }, visible, overlay, "opened", null, "app di background — ketuk notifikasi 'Buka ${entry.name}' untuk menampilkan Space", background = true)
                    return
                }
                SpaceLauncher.open(
                    ctx, entry,
                    clearData = clearData,
                    splitWith = splitWith
                )
                try {
                    GuardPromoter.promoteAll(ctx)
                } catch (_: Exception) {
                }
                // Fase 7: /open tanpa url di fallback (seperti aslinya);
                // note hidden = teks asli "app di background…".
                sendLaunchOrNotify(client, entry, rustOrNull { RustBridge.nativeApiOpenResponse(entry.name, slot, visible, overlay, false) }, visible, overlay, "opened", null, "app di background — ketuk notifikasi 'Buka ${entry.name}' untuk menampilkan Space")

            }
            // v0.1.85 (audit CODE-03): POST /upload TIDAK lagi
            // di sini — ditangani handleUpload() (streaming langsung
            // ke file, tanpa ByteArray+String+copyOf).
            "stage" -> {
                val f = validatedFields(client, rustOrNull { RustBridge.nativeApiValidateStage(body) }) ?: return
                val packed = rustOrNull {
                    RustBridge.nativeApiStageExecute(rootPath(), f.optString("space", ""), f.optString("path", ""), f.optBoolean("move", false))
                }
                if (packed == null) {
                    sendJson(client, 500, JSONObject().put("error", "internal")) // Fase 5: fallback dihapus: route diganti 500 jujur (aman: klien tidak menggantung).
                } else if (!sendPackedJson(client, packed)) {
                    // Rust sudah mengeksekusi; JANGAN jalankan ulang
                    // eksekusi Rust (copy ganda) — coba kirim 500 jujur.
                    try {
                        sendJson(client, 500, JSONObject().put("error", "internal error"))
                    } catch (_: Throwable) {
                    }
                }
            }
            "delete" -> {
                val f = validatedFields(client, rustOrNull { RustBridge.nativeApiValidateDelete(body) }) ?: return
                val packed = rustOrNull {
                    RustBridge.nativeApiDeleteExecute(rootPath(), f.optString("space", ""), f.optString("path", ""))
                }
                if (packed == null) {
                    sendJson(client, 500, JSONObject().put("error", "internal")) // Fase 5: fallback dihapus: route diganti 500 jujur (aman: klien tidak menggantung).
                } else if (!sendPackedJson(client, packed)) {
                    // Rust sudah mengeksekusi; JANGAN jalankan ulang
                    // eksekusi Rust (hapus ganda) — coba kirim 500 jujur.
                    try {
                        sendJson(client, 500, JSONObject().put("error", "internal error"))
                    } catch (_: Throwable) {
                    }
                }
            }
            "prompt" -> {
                val f = validatedFields(client, rustOrNull { RustBridge.nativeApiValidatePrompt(body, registryJson(), rootPath()) }) ?: return
                val slot = f.optInt("slot", -1)
                val entry = entryOr404(client, slot) ?: return
                val text = f.optString("text", "")
                val url = if (f.isNull("url")) null else f.optString("url", "")
                val project = if (f.isNull("project")) null else f.optString("project", "")
                val files = mutableListOf<String>()
                val filesArr = f.optJSONArray("files")
                if (filesArr != null) {
                    for (i in 0 until filesArr.length()) files.add(filesArr.optString(i, ""))
                }
                val suffix = SpaceRegistry.suffixForSlot(slot)
                val wantVisible = f.optBoolean("visible", true)
                val visible = appHasVisibleWindow()
                val overlay = Settings.canDrawOverlays(ctx)
                if (!wantVisible) {
                    // v0.1.88: tanpa ambil layar — Space harus sudah
                    // hangat; mati = status failed + 409 jujur, JANGAN
                    // luncurkan / notifikasi. Hangat = kirim lewat
                    // broadcast dalam paket ke activity yang hidup.
                    if (!isSpaceWarm(slot)) {
                        val reason = spaceColdReason()
                        writePromptStatus(suffix, "failed", reason)
                        sendJson(client, 409, JSONObject().put("error", reason))
                        return
                    }
                    val queuedAt = writePromptStatus(suffix, "queued", "menunggu Space mengambil tugas")
                    sendApiTaskBroadcast(entry) {
                        putExtra(MainActivity.EXTRA_API_PROMPT_TEXT, text)
                        putStringArrayListExtra(MainActivity.EXTRA_API_PROMPT_FILES, ArrayList(files))
                        if (url != null) putExtra(MainActivity.EXTRA_API_PROMPT_URL, url)
                        if (project != null) putExtra(MainActivity.EXTRA_API_PROMPT_PROJECT, project)
                    }
                    watchPickup(suffix, "prompt", queuedAt, overlay, background = true)
                    sendQueuedOrNotify(client, entry, rustOrNull { RustBridge.nativeApiQueuedResponse(entry.name, slot, visible, overlay, JSONArray(files).toString(), true) }, visible, overlay, false, null, background = true) {
                        put("files", org.json.JSONArray(files))
                    }
                    return
                }
                val queuedAt = writePromptStatus(suffix, "queued", "menunggu Space tampil")
                SpaceLauncher.open(
                    ctx, entry,
                    promptText = text, promptFiles = files,
                    promptUrl = url, promptProject = project
                )
                watchPickup(suffix, "prompt", queuedAt, overlay)
                sendQueuedOrNotify(client, entry, rustOrNull { RustBridge.nativeApiQueuedResponse(entry.name, slot, visible, overlay, JSONArray(files).toString(), false) }, visible, overlay, false, null) {
                    put("files", org.json.JSONArray(files))
                }

            }
            "prompt_status" -> {
                val slot = query["slot"]?.toIntOrNull() ?: -1
                serveStatusFile(client, slot, "api-prompt-{suffix}.json", { rustOrNull { RustBridge.nativeApiStatusFileRead(it) } })
            }
            "tts" -> {
                val f = validatedFields(client, rustOrNull { RustBridge.nativeApiValidateTts(body, registryJson()) }) ?: return
                val slot = f.optInt("slot", 7)
                val entry = entryOr404(client, slot) ?: return
                val script = f.optString("script", "")
                val voice = f.optString("voice", "")
                val model = f.optString("model", "")
                val speaker = f.optString("speaker", "")
                val url = if (f.isNull("url")) null else f.optString("url", "")
                val suffix = SpaceRegistry.suffixForSlot(slot)
                val wantVisible = f.optBoolean("visible", true)
                val visible = appHasVisibleWindow()
                val overlay = Settings.canDrawOverlays(ctx)
                if (!wantVisible) {
                    // v0.1.88: tanpa ambil layar (pola /prompt).
                    if (!isSpaceWarm(slot)) {
                        val reason = spaceColdReason()
                        writeTtsStatus(suffix, "failed", reason)
                        sendJson(client, 409, JSONObject().put("error", reason))
                        return
                    }
                    val queuedAt = writeTtsStatus(suffix, "queued", "menunggu Space mengambil tugas")
                    sendApiTaskBroadcast(entry) {
                        putExtra(MainActivity.EXTRA_API_TTS_SCRIPT, script)
                        putExtra(MainActivity.EXTRA_API_TTS_VOICE, voice)
                        putExtra(MainActivity.EXTRA_API_TTS_MODEL, model)
                        if (url != null) putExtra(MainActivity.EXTRA_API_TTS_URL, url)
                        putExtra(MainActivity.EXTRA_API_TTS_SPEAKER, speaker)
                    }
                    watchPickup(suffix, "tts", queuedAt, overlay, background = true)
                    // Fase 7: /tts memakai nativeApiQueuedResponse (files=null)
                    // seperti aslinya; fallback "queued" (bukan "recording")
                    // tanpa text/voice — persis fallback asli.
                    sendQueuedOrNotify(client, entry, rustOrNull { RustBridge.nativeApiQueuedResponse(entry.name, slot, visible, overlay, null, true) }, visible, overlay, false, null, background = true) {}
                    return
                }
                val queuedAt = writeTtsStatus(suffix, "queued", "menunggu Space tampil")
                SpaceLauncher.open(
                    ctx, entry,
                    ttsScript = script, ttsVoice = voice,
                    ttsModel = model, ttsUrl = url,
                    ttsSpeaker = speaker
                )
                watchPickup(suffix, "tts", queuedAt, overlay)
                // Fase 7: /tts memakai nativeApiQueuedResponse (files=null)
                // seperti aslinya; fallback "queued" (bukan "recording")
                // tanpa text/voice — persis fallback asli.
                sendQueuedOrNotify(client, entry, rustOrNull { RustBridge.nativeApiQueuedResponse(entry.name, slot, visible, overlay, null, false) }, visible, overlay, false, null) {}

            }
            "tts_status" -> {
                val slot = query["slot"]?.toIntOrNull() ?: 7
                serveStatusFile(client, slot, "api-tts-{suffix}.json", { rustOrNull { RustBridge.nativeApiStatusFileRead(it) } })
            }
            "tts_record" -> {
                val f = validatedFields(client, rustOrNull { RustBridge.nativeApiValidateTtsRecord(body, registryJson(), System.currentTimeMillis()) }) ?: return
                val slot = f.optInt("slot", 7)
                val entry = entryOr404(client, slot) ?: return
                val file = f.optString("file", "")
                val suffix = SpaceRegistry.suffixForSlot(slot)
                val wantVisible = f.optBoolean("visible", true)
                val visible = appHasVisibleWindow()
                val overlay = Settings.canDrawOverlays(ctx)
                if (!wantVisible) {
                    // v0.1.88: tanpa ambil layar (pola /prompt).
                    if (!isSpaceWarm(slot)) {
                        val reason = spaceColdReason()
                        writeTtsRecordStatus(suffix, "failed", reason, file)
                        sendJson(client, 409, JSONObject().put("error", reason))
                        return
                    }
                    val queuedAt = writeTtsRecordStatus(suffix, "queued", "menunggu Space mengambil tugas", file)
                    sendApiTaskBroadcast(entry) {
                        putExtra(MainActivity.EXTRA_API_TTS_RECORD_FILE, file)
                    }
                    watchPickup(suffix, "ttsrecord", queuedAt, overlay, background = true)
                    // Fase 7: /tts-record memakai nativeApiTtsRecordResponse
                    // (recording + file) seperti aslinya; note khusus hanya
                    // di cabang visible (helper: visibleNote).
                    sendQueuedOrNotify(client, entry, rustOrNull { RustBridge.nativeApiTtsRecordResponse(slot, file, visible, overlay, true) }, visible, overlay, true, "rekaman berjalan di Space — cek /tts-record-status untuk nama + ukuran final", background = true) {
                        put("file", file)
                    }
                    return
                }
                val queuedAt = writeTtsRecordStatus(suffix, "queued", "menunggu Space tampil", file)
                SpaceLauncher.open(ctx, entry, ttsRecordFile = file)
                watchPickup(suffix, "ttsrecord", queuedAt, overlay)
                // Fase 7: /tts-record memakai nativeApiTtsRecordResponse
                // (recording + file) seperti aslinya; note khusus hanya
                // di cabang visible (helper: visibleNote).
                sendQueuedOrNotify(client, entry, rustOrNull { RustBridge.nativeApiTtsRecordResponse(slot, file, visible, overlay, false) }, visible, overlay, true, "rekaman berjalan di Space — cek /tts-record-status untuk nama + ukuran final") {
                    put("file", file)
                }

            }
            "tts_record_status" -> {
                val slot = query["slot"]?.toIntOrNull() ?: 7
                serveStatusFile(client, slot, "api-ttsrecord-{suffix}.json", { rustOrNull { RustBridge.nativeApiStatusFileRead(it) } })
            }
            "studio" -> {
                val f = validatedFields(client, rustOrNull { RustBridge.nativeApiValidateStudio(body, registryJson(), rootPath()) }) ?: return
                val slot = f.optInt("slot", -1)
                val entry = entryOr404(client, slot) ?: return
                val action = f.optString("action", "")
                val isUpload = action == "upload"
                val file = if (isUpload && !f.isNull("file")) f.optString("file", "") else null
                val title = if (isUpload) f.optString("title", "") else null
                val description = if (isUpload) f.optString("description", "") else null
                val schedule = if (isUpload) f.optString("schedule", "now") else null
                val suffix = SpaceRegistry.suffixForSlot(slot)
                val wantVisible = f.optBoolean("visible", true)
                val visible = appHasVisibleWindow()
                val overlay = Settings.canDrawOverlays(ctx)
                if (!wantVisible) {
                    // v0.1.88: tanpa ambil layar (pola /prompt).
                    if (!isSpaceWarm(slot)) {
                        val reason = spaceColdReason()
                        writeStudioStatus(suffix, "failed", reason)
                        sendJson(client, 409, JSONObject().put("error", reason))
                        return
                    }
                    val queuedAt = writeStudioStatus(suffix, "queued", "menunggu Space mengambil tugas")
                    sendApiTaskBroadcast(entry) {
                        putExtra(MainActivity.EXTRA_API_STUDIO_ACTION, action)
                        if (file != null) putExtra(MainActivity.EXTRA_API_STUDIO_FILE, file)
                        if (title != null) putExtra(MainActivity.EXTRA_API_STUDIO_TITLE, title)
                        if (description != null) putExtra(MainActivity.EXTRA_API_STUDIO_DESCRIPTION, description)
                        if (schedule != null) putExtra(MainActivity.EXTRA_API_STUDIO_SCHEDULE, schedule)
                    }
                    watchPickup(suffix, "studio", queuedAt, overlay, background = true)
                    // Fase 7: /studio memakai nativeApiStudioResponse
                    // (queued + action) seperti aslinya; fallback hanya
                    // "action" (tanpa file/title).
                    sendQueuedOrNotify(client, entry, rustOrNull { RustBridge.nativeApiStudioResponse(entry.name, slot, action, visible, overlay, true) }, visible, overlay, false, null, background = true) {
                        put("action", action)
                    }
                    return
                }
                val queuedAt = writeStudioStatus(suffix, "queued", "menunggu Space tampil")
                SpaceLauncher.open(
                    ctx, entry,
                    studioAction = action, studioFile = file,
                    studioTitle = title,
                    studioDescription = description,
                    studioSchedule = schedule
                )
                watchPickup(suffix, "studio", queuedAt, overlay)
                // Fase 7: /studio memakai nativeApiStudioResponse
                // (queued + action) seperti aslinya; fallback hanya
                // "action" (tanpa file/title).
                sendQueuedOrNotify(client, entry, rustOrNull { RustBridge.nativeApiStudioResponse(entry.name, slot, action, visible, overlay, false) }, visible, overlay, false, null) {
                    put("action", action)
                }

            }
            "studio_status" -> {
                val slot = query["slot"]?.toIntOrNull() ?: -1
                serveStatusFile(client, slot, "api-studio-{suffix}.json", { rustOrNull { RustBridge.nativeApiStatusFileRead(it) } })
            }
            "page" -> {
                // v0.1.52: baca keadaan halaman Space (ditulis
                // BrowserActivity ke api-page-<suffix>.json tiap
                // halaman selesai + tiap ~20 dtk). Balasan membawa
                // umur snapshot + basi/tidak — snapshot TIDAK PERNAH
                // segar bila proses Space mati (mis. sesudah install
                // APK baru). Isi: url (tanpa query), title, text
                // (awal halaman), tail (akhir halaman), generating,
                // limit + limitReset.
                val slot = query["slot"]?.toIntOrNull() ?: -1
                serveStatusFile(client, slot, "api-page-{suffix}.json", { rustOrNull { RustBridge.nativeApiPageEnrich(it, System.currentTimeMillis()) } }) { obj ->
                    // Fase 8: umur + basi dihitung Rust (api_dispatch),
                    // hitung lama bila native gagal / packed rusak.
                    val fields = try { RustBridge.nativeApiPageAgeFields(obj.optLong("updated", 0L), System.currentTimeMillis()) } catch (_: Throwable) { null }
                    if (fields != null) {
                        val p = fields.split("|")
                        obj.put("ageSec", p.getOrNull(0)?.toLongOrNull() ?: 0L)
                        obj.put("stale", p.getOrNull(1) == "1")
                    } else {
                        val ageSec = ((System.currentTimeMillis() - obj.optLong("updated", 0L)) / 1000L).coerceAtLeast(0L)
                        obj.put("ageSec", ageSec)
                        obj.put("stale", ageSec > 120)
                    }
                }
            }
            "navigate" -> {
                val f = validatedFields(client, rustOrNull { RustBridge.nativeApiValidateNavigate(body, registryJson()) }) ?: return
                val slot = f.optInt("slot", -1)
                val entry = entryOr404(client, slot) ?: return
                val url = f.optString("url", "")
                val wantVisible = f.optBoolean("visible", true)
                val visible = appHasVisibleWindow()
                val overlay = Settings.canDrawOverlays(ctx)
                if (!wantVisible) {
                    // v0.1.88: tanpa ambil layar — Space harus sudah
                    // hangat; mati = gagal jujur 409, JANGAN
                    // luncurkan / notifikasi. Hangat = navigasi
                    // dikirim lewat broadcast dalam paket.
                    if (!isSpaceWarm(slot)) {
                        sendJson(client, 409, JSONObject().put("error", spaceColdReason()))
                        return
                    }
                    sendApiTaskBroadcast(entry) {
                        putExtra(MainActivity.EXTRA_API_NAVIGATE_URL, url)
                    }
                    // Fase 7: /navigate memakai nativeApiNavigateResponse
                    // (nama, slot, url, visible, overlay) seperti aslinya;
                    // note hidden = teks asli "app di background…".
                    sendLaunchOrNotify(client, entry, rustOrNull { RustBridge.nativeApiNavigateResponse(entry.name, slot, url, visible, overlay, true) }, visible, overlay, "navigated", url, "app di background — ketuk notifikasi 'Buka ${entry.name}' untuk menampilkan Space", background = true)
                    return
                }
                SpaceLauncher.open(ctx, entry, navigateUrl = url)
                // Fase 7: /navigate memakai nativeApiNavigateResponse
                // (nama, slot, url, visible, overlay) seperti aslinya;
                // note hidden = teks asli "app di background…".
                sendLaunchOrNotify(client, entry, rustOrNull { RustBridge.nativeApiNavigateResponse(entry.name, slot, url, visible, overlay, false) }, visible, overlay, "navigated", url, "app di background — ketuk notifikasi 'Buka ${entry.name}' untuk menampilkan Space")

            }
            "freeze" -> {
                val f = validatedFields(client, rustOrNull { RustBridge.nativeApiValidateFreeze(body, registryJson()) }) ?: return
                val slot = f.optInt("slot", -1)
                val frozen = f.optBoolean("frozen", false)
                LiveFreeze.setFrozen(ctx, SpaceRegistry.suffixForSlot(slot), frozen)
                val packed = rustOrNull { RustBridge.nativeApiFreezeResponse(slot, frozen) }
                if (packed == null || !sendPackedJson(client, packed)) {
                    sendJson(client, 200, JSONObject().apply {
                        put("slot", slot)
                        put("frozen", frozen)
                    })
                }
            }
            "files" -> {
                if (sendPackedJson(client, rustOrNull { RustBridge.nativeApiFilesResponse(rootPath(), query["space"] ?: "", query["path"] ?: "") })) return
                val file = resolveFile(query["space"], query["path"], mustBeDir = true)
                if (file == null) {
                    sendJson(client, 404, JSONObject().put("error", "folder tidak ketemu"))
                    return
                }
                val arr = JSONArray()
                for (f in FileStore.listEntries(file)) {
                    arr.put(JSONObject().apply {
                        put("name", f.name)
                        put("dir", f.isDirectory)
                        put("size", if (f.isFile) f.length() else 0)
                        put("modified", f.lastModified())
                    })
                }
                sendJson(client, 200, JSONObject().put("entries", arr))
            }
            "download" -> {
                // Fase 2: head (resolve + mime + disposition) dari Rust;
                // streaming byte tetap Kotlin (64 KB per chunk).
                val dlEnv = rustOrNull {
                    RustBridge.nativeApiDownloadHead(rootPath(), query["space"] ?: "", query["path"] ?: "")
                }?.let { try { JSONObject(it) } catch (_: Throwable) { null } }
                if (dlEnv != null) {
                    if (!dlEnv.optBoolean("ok", false)) {
                        sendJson(client, dlEnv.optInt("code", 404), JSONObject().put("error", dlEnv.optString("message", "file tidak ketemu")))
                        return
                    }
                    val dlFile = File(dlEnv.optString("path", ""))
                    val dlOut = client.getOutputStream()
                    val dlHead = "HTTP/1.1 200 OK\r\n" +
                        "Content-Type: ${dlEnv.optString("mime", "application/octet-stream")}\r\n" +
                        "Content-Disposition: ${dlEnv.optString("disposition", "")}\r\n" +
                        "Content-Length: ${dlEnv.optLong("size", 0L)}\r\n" +
                        "Connection: close\r\n\r\n"
                    dlOut.write(dlHead.toByteArray(Charsets.US_ASCII))
                    dlOut.flush()
                    dlFile.inputStream().use { input ->
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            val n = input.read(buf)
                            if (n <= 0) break
                            dlOut.write(buf, 0, n)
                        }
                    }
                    dlOut.flush()
                    // /download menulis balasan mentah (bukan send()) —
                    // tulis baris log auditnya langsung di sini.
                    logApiRequest(method, path, 200, client)
                    return
                }
                val file = resolveFile(query["space"], query["path"], mustBeDir = false)
                if (file == null || !file.isFile) {
                    sendJson(client, 404, JSONObject().put("error", "file tidak ketemu"))
                    return
                }
                // v0.1.85 (audit CODE-07): JANGAN PERNAH baca seluruh
                // file ke memori (readBytes tanpa batas — 50 MB unduh
                // = +50 MB RSS) — streaming 64 KB per chunk. Nama
                // file TIDAK PERNAH mentah di Content-Disposition
                // (injeksi CRLF): fallback filename= disanitasi +
                // filename*= RFC 5987 (UTF-8, persen-encode).
                val safeName = FileStore.sanitizeFileName(file.name)
                val asciiName = RustBridge.nativeApiDispatchDownloadFilenameAscii(safeName)
                val encodedName = RustBridge.nativeApiDispatchDownloadFilenameEncoded(safeName)
                val out = client.getOutputStream()
                val head = RustBridge.nativeApiDispatchDownloadHead(FileStore.mimeType(file), RustBridge.nativeApiDispatchDownloadDisposition(asciiName, encodedName), file.length())
                out.write(head.toByteArray(Charsets.US_ASCII))
                out.flush()
                file.inputStream().use { input ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n <= 0) break
                        out.write(buf, 0, n)
                    }
                }
                out.flush()
                // /download menulis balasan mentah (bukan send()) —
                // tulis baris log auditnya langsung di sini.
                logApiRequest(method, path, 200, client)
            }
            "thumb" -> {
                val suffix = query["space"] ?: ""
                // Fase 2: path thumbnail dari Rust (suffix dikenal +
                // containment _live + file ada); null -> 500 di bawah.
                val thumbFile = rustOrNull { RustBridge.nativeApiThumbPath(rootPath(), suffix) }
                    ?.let { File(it) }
                if (thumbFile != null) {
                    send(client, 200, "image/jpeg", thumbFile.readBytes())
                    return
                }
                // v0.1.75 (audit #5): suffix HARUS salah satu suffix
                // Space yang dikenal — "../" tidak bisa keluar.
                val validSuffixes = (1..30).map { SpaceRegistry.suffixForSlot(it) }.toSet()
                val file = FileStore.liveThumbFile(ctx, suffix)
                // Lapisan kedua: containment kanonis — file WAJIB
                // di bawah folder _live.
                val liveCanon = try {
                    FileStore.liveDir(ctx).canonicalPath
                } catch (_: Exception) {
                    ""
                }
                val fileCanon = try {
                    file.canonicalPath
                } catch (_: Exception) {
                    ""
                }
                if (suffix !in validSuffixes || liveCanon.isEmpty() ||
                    (fileCanon != liveCanon && !fileCanon.startsWith("$liveCanon/")) ||
                    !file.exists()
                ) {
                    sendJson(client, 404, JSONObject().put("error", "thumbnail tidak ada"))
                    return
                }
                send(client, 200, "image/jpeg", file.readBytes())
            }
            else -> sendJson(client, 404, JSONObject().put("error", "rute tidak dikenal"))
        }
    }


    

    

    /** v0.1.42 - GAGAL-JUJUR: bila payload prompt/tts/studio tidak diambil
     *  Space dalam 60 detik (file status masih "queued" dengan
     *  timestamp yang SAMA seperti saat ApiServer menulisnya —
     *  artinya BrowserActivity tidak pernah jalan / consume* tidak
     *  pernah dipanggil), ubah status jadi failed dengan alasan
     *  yang jelas. Jangan diam di "queued" 12 menit seperti
     *  insiden VO Charger 00:28-00:41. Bila activity akhirnya
     *  jalan (telat), tulisannya sendiri (running/done/failed)
     *  menimpa status ini — tidak ada konflik. */
    private fun watchPickup(suffix: String, kind: String, queuedAt: Long, overlay: Boolean, background: Boolean = false) {
        Thread({
            try {
                Thread.sleep(60_000)
            } catch (_: InterruptedException) {
                return@Thread
            }
            val fileName = watchPickupFileName(kind, suffix)
            val file = java.io.File(ctx.filesDir, fileName)
            val cur = try {
                JSONObject(file.readText())
            } catch (_: Exception) {
                return@Thread
            }
            if (watchPickupShouldFail(cur.optString("status"), cur.optLong("updated"), queuedAt)) {
                // v0.1.88: jalur background pakai alasan sendiri —
                // alasan overlay (izin tampil) menyesatkan bila tugas
                // memang diminta tanpa ambil layar.
                val reason = if (background) watchPickupReasonBg() else watchPickupReason(overlay)
                try {
                    JSONObject().apply {
                        put("status", "failed")
                        put("detail", reason)
                        put("updated", System.currentTimeMillis())
                    }.let { file.writeText(it.toString()) }
                } catch (_: Exception) {
                }
            }
        }, "senz-pickup-watch").apply { isDaemon = true }.start()
    }

    

    

    

    

    // v0.1.37: app punya jendela yang terlihat? Benar hanya bila
    // ada proses app ini dengan importance FOREGROUND (100, activity
    // teratas) atau VISIBLE (200, activity terlihat tapi bukan
    // teratas). Proses ApiService sendiri importance-nya
    // FOREGROUND_SERVICE (125) — itu TIDAK dihitung, karena
    // foreground service TIDAK memberi izin BAL.
    private fun appHasVisibleWindow(): Boolean {
        val am = ctx.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        return am.runningAppProcesses?.any {
            it.processName.startsWith(ctx.packageName) &&
                (it.importance == ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND ||
                    it.importance == ActivityManager.RunningAppProcessInfo.IMPORTANCE_VISIBLE)
        } == true
    }

    // v0.1.37: notifikasi "ketuk untuk menampilkan Space". PendingIntent
    // dari notifikasi DIKECUALIKAN dari larangan BAL — ketukan user
    // boleh menarik activity ke depan. Channel sama dengan ApiService.
    private fun postOpenNotification(entry: SpaceRegistry.SpaceEntry) {
        val mgr = ctx.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= 26 &&
            mgr.getNotificationChannel(ApiService.CHANNEL_ID) == null
        ) {
            mgr.createNotificationChannel(
                NotificationChannel(
                    ApiService.CHANNEL_ID,
                    "API kontrol",
                    NotificationManager.IMPORTANCE_LOW
                ).apply {
                    description = "Server API lokal SenzSpace (localhost) untuk kontrol API"
                }
            )
        }
        val intent = SpaceLauncher.intentFor(ctx, entry, newTask = true)
        val pending = PendingIntent.getActivity(
            ctx, 1300 + entry.slot, intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val notif = NotificationCompat.Builder(ctx, ApiService.CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("SenzSpace — Buka ${entry.name}")
            .setContentText("Ketuk untuk menampilkan Space ini")
            .setContentIntent(pending)
            .setAutoCancel(true)
            .build()
        mgr.notify(1300 + entry.slot, notif)
    }

    private fun liveProcessNames(): Set<String> {
        return try {
            val am = ctx.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
            am.runningAppProcesses
                ?.mapNotNull { it.processName }
                ?.filter { it.startsWith("id.senzspace.debug") }
                ?.toSet() ?: emptySet()
        } catch (_: Exception) {
            emptySet()
        }
    }




    

    /** v0.1.78 — baca guard-state.json (ditulis WatchdogGuardService
     *  tiap tick): heartbeat_ms, shed_count, last_shed_ms, fgs.
     *  v0.1.79: + shed_confirmed_count, last_confirmed_shed_ms. */
    private fun readGuardState(): JSONObject? {
        return try {
            val f = File(ctx.filesDir, "guard-state.json")
            if (!f.isFile) null else JSONObject(f.readText())
        } catch (_: Exception) {
            null
        }
    }

    /** v0.1.78 — baca guard-heartbeat (epoch ms tick terakhir). */
    private fun readGuardHeartbeatMs(): Long {
        return try {
            val f = File(ctx.filesDir, "guard-heartbeat")
            if (!f.isFile) 0L else f.readText().trim().toLongOrNull() ?: 0L
        } catch (_: Exception) {
            0L
        }
    }
}
