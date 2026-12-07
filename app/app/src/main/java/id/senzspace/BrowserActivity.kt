package id.senzspace

import android.annotation.SuppressLint
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Message
import android.os.SystemClock
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.webkit.CookieManager
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity
import androidx.webkit.WebViewCompat
import java.io.FileOutputStream
import java.security.MessageDigest

/**
 * Browser per Space (S0).
 *
 * Isolasi: subclass memanggil WebView.setDataDirectorySuffix() SEBELUM
 * WebView pertama dibuat di proses itu. Tiap subclass jalan di prosesnya
 * sendiri (lihat AndroidManifest), jadi suffix + direktori data berbeda
 * per Space — cookie/storage tidak bocor antar Space.
 *
 * Login Google: WebViewClient standar (redirect di WebView yang sama),
 * JavaScript + DOM storage aktif. Kalau situs memaksa login ulang,
 * itu status platform, bukan error diam-diam — pengguna melihat halaman
 * login aslinya.
 */
abstract class BrowserActivity : AppCompatActivity() {

    protected abstract val dataDirectorySuffix: String

    companion object {
        private const val TAG = "SenzSpace"

        // v0.1.85 (audit CODE-06): aksi broadcast untuk toggle debug
        // WebView — dikirim Pengaturan ke semua proses Space supaya
        // saklar berlaku tanpa restart app (lihat receiver shed di
        // bawah, yang juga mendengarkan aksi ini). Nilai saklarnya
        // di PREF_WEBVIEW_DEBUG (default MATI).
        const val ACTION_WEBVIEW_DEBUG = "id.senzspace.debug.action.WEBVIEW_DEBUG"
        const val PREF_WEBVIEW_DEBUG = "webview_debug_enabled"

        /** True bila toggle "Izinkan debug WebView (adb)" di Pengaturan
         *  ON. Default MATI di semua build (dulu: selalu ON di build
         *  debug — socket DevTools menjawab lewat adb). */
        fun isWebViewDebuggingEnabled(ctx: android.content.Context): Boolean =
            ctx.getSharedPreferences("senzspace_ui", android.content.Context.MODE_PRIVATE)
                .getBoolean(PREF_WEBVIEW_DEBUG, false)

        /** Split-screen (v0.1.21): slot Space yang harus dibuka
         *  berdampingan begitu Space peminta tampil. Satu tembakan —
         *  dibersihkan setelah dipakai supaya resume berikutnya tidak
         *  membuka split lagi. */
        // v0.1.31: requestSplitWith DIHAPUS — static companion hidup
        // PER PROSES Android. MainActivity (proses utama) mengisi
        // static ini, tapi BrowserActivity yang membacanya jalan di
        // proses :spaceN yang berbeda — nilainya selalu null di sana,
        // jadi "Buka berdampingan" tidak pernah jalan (temuan HP
        // 17 Nov). Pengganti: intent extra EXTRA_SPLIT_WITH +
        // onNewIntent (lihat bawah).
        // setDataDirectorySuffix() HANYA boleh dipanggil sekali seumur hidup
        // satu proses Android — panggilan kedua melempar IllegalStateException.
        // Proses :spaceN TETAP HIDUP setelah Activity keluar (Android
        // menyimpan proses kosong), jadi masuk lagi ke Space yang sama
        // memanggil onCreate kedua kali di proses yang sama. Tanpa penjaga
        // ini, keluar-masuk Space = FC — kejadian HP 20:53-20:57 di SEMUA
        // Space (bukan cuma Space 7). Static ini hidup per proses (tiap
        // proses punya classloader sendiri), dan tiap proses hanya punya
        // satu suffix — jadi sekali setel sudah cukup selamanya.
        @Volatile
        private var dataDirectorySuffixSet = false

        /** v0.1.78 — state WebView yang disimpan saat shed (MemoryGuard),
         *  keyed by suffix. Dipulihkan onCreate berikut (restoreState)
         *  bila state sistem tidak cukup; dihapus sesudah dipakai.
         *  Hidup per proses (tiap :spaceN punya map sendiri) — bila
         *  proses mati, map hilang dan fallback URL snapshot (v0.1.77)
         *  yang berlaku. */
        private val shedStateBySuffix = mutableMapOf<String, Bundle>()
    }

    private lateinit var webView: WebView
    private lateinit var rootLayout: LinearLayout
    private var topBarView: android.view.View? = null

    /** v0.1.31: geser top bar DIHAPUS —
     *  diganti tombol ⇌ di top bar (showSwitchSpacePicker).
     *  Slot split yang diminta lewat intent (EXTRA_SPLIT_WITH)
     *  ditampung di field instance ini, dikonsumsi di onResume. */
    private var pendingSplitSlot: Int? = null
    private lateinit var downloadBtn: android.widget.ImageButton
    private lateinit var downloadBadge: android.widget.TextView

    /** dp → px (top bar ikon 44dp, badge, dsb). */
    private fun dp(v: Int): Int =
        (v * resources.displayMetrics.density).toInt()

    /** Fase 7: panggil Rust dengan default aman bila JNI gagal —
     *  pengganti blok try/catch 5-baris yang berulang (catch
     *  Throwable, sama seperti sebelumnya). Default LAZY (lambda)
     *  supaya efek samping fallback hanya jalan bila Rust gagal,
     *  persis seperti badan catch aslinya. */
    private inline fun <T> rustOr(default: () -> T, block: () -> T): T {
        return try { block() } catch (_: Throwable) { default() }
    }

    /** Fase 8: bersihkan hasil evaluateJavascript (tanda kutip JSON
     *  di sekeliling string) — pola yang berulang di semua callback
     *  JS. null / kosong -> "". Rust bila hidup (browser_logic),
     *  ekspresi lama bila gagal. */
    private fun cleanJs(raw: String?): String {
        val legacy = raw?.trim()?.removeSurrounding("\"") ?: ""
        return rustOr({ legacy }) { RustBridge.nativeBrowserCleanJs(raw ?: "") ?: legacy }
    }

    private val lockLauncher = LockGate.register(this)
    private var popupView: WebView? = null
    private var currentUrl = ""
    /** v0.1.85 (audit CODE-02): nonce jembatan JS — acak per
     *  instance Activity (per proses :spaceN). Disuntik ke frame
     *  UTAMA saja (window.__senzBridgeNonce, lewat
     *  evaluateJavascript di onPageStarted/onPageFinished).
     *  Semua 14 method @JavascriptInterface mewajibkan nonce ini
     *  sebagai argumen terakhir (banding constant-time); iframe
     *  lintas-origin TIDAK PERNAH melihat nilainya — jendela
     *  iframe tidak bisa membaca window frame utama — jadi
     *  panggilan bridge dari iframe asing selalu ditolak walau
     *  gerbang origin (isBridgeOriginAllowed, yang hanya membaca
     *  URL frame utama) meloloskannya. JS app sendiri (core/trap/
     *  executor, semua jalan di frame utama) menyertakan nonce di
     *  tiap panggilan.
     *  v0.1.86 (§6): nonce yang sama JUGA menutup jalur tidak
     *  langsung relay postMessage — balasan senz-blob-data harus
     *  membawa tag = nonce frame utama (hanya bisa dibaca frame
     *  yang same-origin dengan frame utama) + req = id permintaan
     *  downloadBlob saat ini; balasan tanpa tag / tag salah
     *  ditolak core frame utama (relay-reject di blob-debug).
     *  Batas jujur yang tersisa: pemilik blob sah di iframe
     *  opaque-origin (mis. player AI Studio di iframe sandboxed)
     *  tidak bisa membaca nonce — balasannya ikut ditolak relay
     *  dan unduhan jatuh ke fallback rekam-ulang (jalur TTS
     *  v0.1.83 yang memang sudah bekerja); relay tetap melayani
     *  pemilik same-origin + frame utama sendiri. */
    private val bridgeNonce: String = java.util.UUID.randomUUID().toString()

    /** v0.1.85 (audit CODE-16): hitung file yang dibuat lewat
     *  jembatan unduh di sesi Activity ini (maks 50 — lihat
     *  onBlobData/onChunk). */
    private var bridgeDownloadFileCount = 0
    private var spaceName = "Space"
    private var homeUrl = "https://claude.ai"
    private var activityDestroyed = false
    /** v0.1.78 — WebView sudah di-destroy MemoryGuard (shed): jangan
     *  sentuh webView lagi (url/draw melempar) sampai activity
     *  dibuat ulang (onResume → recreate()). */
    private var shedWebViewDestroyed = false
    private var shedReceiver: android.content.BroadcastReceiver? = null
    private var pendingBlobFileName = ""
    private var pendingHttpFileName = "download"
    private var httpWatchdogSeq = 0
    private var httpMetaReceived = false

    /** Listener unduhan (PRD F6): blob: → jembatan JS, data: → decode
     *  langsung, http(s) → fetch WebView (v0.1.24). */
    private val downloadListener = android.webkit.DownloadListener { dlUrl, userAgent, contentDisposition, mimeType, _ ->
        val fileName = android.webkit.URLUtil.guessFileName(
            dlUrl, contentDisposition, mimeType
        )
        when {
            dlUrl.startsWith("blob:") -> downloadBlob(dlUrl, fileName)
            dlUrl.startsWith("data:") -> downloadDataUrl(dlUrl, fileName)
            else -> downloadHttpViaWebView(dlUrl, fileName)
        }
    }

    /** Ekstensi subresource statis — shouldInterceptRequest TIDAK
     *  mengambilnya (WebView muat sendiri seperti biasa). Dokumen
     *  (.html/.htm sengaja TIDAK ada di sini) tetap diambil untuk
     *  disisipi skrip penangkap blob. */
    private val STATIC_EXTS = setOf(
        "js", "mjs", "css", "png", "jpg", "jpeg", "gif", "webp", "svg",
        "ico", "woff", "woff2", "ttf", "otf", "mp3", "wav", "ogg",
        "mp4", "webm", "mov", "json", "xml", "map", "txt", "pdf", "zip"
    )

    /** Host login Google — shouldInterceptRequest TIDAK mengambilnya.
     *  Alasan (temuan HP 17 Nov 09:14): halaman Sign-in Google
     *  (accounts.google.com) gagal dengan dialog "Something went
     *  wrong" di WebView utama, padahal di Chrome aman dan login
     *  Google jalan di prototipe S0 (16 Nov, sebelum trap blob
     *  ada). Penyebab paling mungkin: interceptDocument mengambil
     *  ulang halaman itu lewat HttpURLConnection + menyisipi skrip
     *  trap (yang membungkus appendChild/iframe srcdoc) — halaman
     *  login Google yang penuh iframe dinamis tidak tahan
     *  dimodifikasi. Halaman auth tidak butuh penangkap blob
     *  (tidak ada unduhan di sana), jadi WebView memuatnya sendiri
     *  apa adanya, persis seperti Chrome. */
    private val NO_INJECT_HOSTS = setOf(
        "accounts.google.com", "myaccount.google.com"
    )

    /** v0.1.31 — DAFTAR PUTIH trap blob: skrip penangkap blob HANYA
     *  diinjeksikan ke host Claude + AI Studio (satu-satunya yang
     *  butuh unduhan blob). Sebelumnya trap diinjeksikan ke SEMUA situs
     *  kecuali host Google — halaman login situs lain (mis. ChatGPT /
     *  auth.openai.com) ikut dimodifikasi DOM-nya sehingga login Google
     *  macet di tengah isi akun (temuan HP 17 Nov ~15:xx, Space 8).
     *  Situs lain kini dimuat apa adanya seperti Chrome; unduhan https
     *  lewat fetch WebView tetap jalan di mana saja. */
    private val TRAP_HOSTS = setOf(
        "claude.ai", "aistudio.google.com"
    )

    private fun isTrapHost(host: String): Boolean {
        // Fase 7: daftar host trap + aturan subdomain di Rust.
        return rustOr({ false }) { RustBridge.nativeBridgeIsTrapHost(host) }
    }


    /** v0.1.85 (audit CODE-02): nonce jembatan valid? Banding
     *  constant-time (MessageDigest.isEqual, seperti ApiToken.check)
     *  supaya percobaan nonce tidak membocorkan posisi benar. */
    private fun isBridgeNonceValid(nonce: String?): Boolean {
        // Fase 7: banding constant-time di Rust (bridge_nonce_valid).
        return rustOr({ false }) { RustBridge.nativeBridgeNonceValid(nonce ?: "", bridgeNonce) }
    }


    /** v0.1.85 (audit CODE-02): suntik nonce ke frame utama.
     *  Dipanggil di onPageStarted (awal, best-effort — konteks JS
     *  halaman baru bisa belum siap) DAN onPageFinished (yang
     *  diandalkan, sebelum injectLiveObserver/ensureBlobCoreInjected
     *  — evaluateJavascript dieksekusi berurutan). Idempoten (nilai
     *  sama per instance). Iframe TIDAK PERNAH dapat nilai ini. */
    private fun injectBridgeNonce() {
        if (!::webView.isInitialized) return
        try {
            webView.evaluateJavascript(
                "window.__senzBridgeNonce='$bridgeNonce';", null
            )
        } catch (e: Exception) {
        }
    }

    /** v0.1.75 (audit #1): gerbang origin jembatan JS. Jembatan
     *  (SenzLive/SenzBlob/SenzHttp) HANYA boleh dipanggil halaman
     *  yang URL-nya sekarang di host home Space ini, host trap
     *  (Claude/AI Studio), atau host login Google (OAuth) — atau
     *  subdomainnya. Halaman lain (tautan/redirect/iframe asing)
     *  tidak bisa menulis file lewat jembatan. URL kosong = tolak. */
    private fun isBridgeOriginAllowed(): Boolean {
        // Fase 7: gerbang origin jembatan di Rust (trap + login
        // Google + host home + subdomain).
        return rustOr({ false }) { RustBridge.nativeBridgeOriginAllowed(currentUrl, homeUrl) }
    }


    /** v0.1.85 (audit CODE-08): host yang boleh dimuat pop-up —
     *  sama seperti gerbang origin jembatan (host home Space ini,
     *  host trap, host login Google + subdomainnya), tapi diperiksa
     *  dari URL yang AKAN dimuat (bukan currentUrl frame utama). */
    private fun isPopupHostAllowed(url: String): Boolean {
        // Fase 7: gerbang host pop-up di Rust (aturan sama dengan
        // gerbang origin, diperiksa dari URL yang akan dimuat).
        return rustOr({ false }) { RustBridge.nativeBridgePopupHostAllowed(url, homeUrl) }
    }


    /** v0.1.38 - payload prompt API yang sedang dieksekusi di Space
     *  ini (datang lewat intent extra, lihat consumeApiPrompt).
     *  pendingPromptFiles = file _inbox yang disodorkan ke chooser
     *  saat JS mengklik tombol attach; promptChooserServed =
     *  chooser sudah dipanggil (dipakai tunggu attach). */
    private var pendingPromptText: String? = null
    private var pendingPromptFiles: List<java.io.File>? = null
    private var pendingPromptUrl: String? = null
    /** v0.1.40 - nama Project Claude tujuan (mis. "SSR CONTENT STUDIO"). */
    private var pendingPromptProject: String? = null
    private var promptProjectDone: Boolean = false
    private var promptRunning: Boolean = false
    private var promptChooserServed: Boolean = false
    private val promptHandler = Handler(Looper.getMainLooper())
    /** v0.1.39 - payload TTS API (AI Studio Space 7). */
    private var pendingTtsScript: String? = null
    private var pendingTtsVoice: String? = null
    private var pendingTtsModel: String? = null
    private var pendingTtsUrl: String? = null
    private var pendingTtsSpeaker: String? = null
    private var ttsActiveModel: String = ""
    private var ttsRunning: Boolean = false
    private var ttsFilesBefore: Set<String> = emptySet()
    private var ttsDownloadInfo: String = ""
    // v0.1.69: dump kandidat tombol unduh (label@x,y, pisah ' ;; ')
    // dari ttsDownloadButtonRectJs — dibawa ke detail gagal.
    private var ttsDownloadCandidates: String = ""
    private var ttsLastTapInfo: String = ""
    // v0.1.51: percobaan Style yang akhirnya lolos (0 = sudah menempel
    // sebelum percobaan 1), + apakah tap unduh sudah diulang sekali.
    private var ttsStyleAttempt: Int = 0
    private var ttsDownloadRetried: Boolean = false
    // v0.1.81: watchdog anti-stall TTS + hitung percobaan kartu dialog
    // + tenggat fallback rekam-ulang audio.
    private var ttsStartMs: Long = 0
    private var ttsEditorFound: Boolean = false
    private var ttsCreateAttempts: Int = 0
    private var ttsWatchdogFired: Boolean = false
    private var ttsFallbackDeadlineMs: Long = 0
    // v0.1.83: hitung siklus diagnose anti-/docs (A1) + rekam langsung
    // tanpa event unduh (B1) + endpoint rekam manual (C1).
    private var ttsDirectRecordStarted: Boolean = false
    private var ttsDiagnoseCycles: Int = 0
    private var ttsRecordManual: Boolean = false
    private var ttsRecordFileName: String = ""
    private var ttsRecordPendingFile: String? = null
    // v0.1.84: verdict gate rekam langsung — diisi bridge
    // onBlobRecordDone (async, dari onstop JS). File HANYA boleh
    // "done" bila verdict "ok"; "empty"/"short" -> gagal jujur.
    // Di-reset tiap startDirectRecord supaya verdict basi tidak
    // memberkati file rekam berikutnya.
    private var ttsRecordGateVerdict: String = ""
    private var ttsRecordGateDetail: String = ""
    private var ttsRecordGateCapturedSec: Double = 0.0
    private var ttsRecordGateDurationSec: Double = 0.0
    private var ttsRecordGateChunks: Int = 0
    private var ttsRecordGateBytes: Long = 0
    // v0.1.81 (B3): penghitung diagnostik unduh blob — dibawa ke
    // pesan gagal supaya ketahuan di mana rantai putus.
    private var blobDlIframes: Int = 0
    private var blobDlCoreReqs: Int = 0
    private var blobDlFetchTried: Boolean = false
    private var blobDlFetchOk: Boolean = false
    private var lastBlobError: String = ""
    private val ttsWatchdogRunnable = Runnable { checkTtsWatchdogTick() }

    /** v0.1.81 watchdog anti-stall (A3): anggaran 3 menit untuk
     *  mencapai editor, 10 menit total sesudah editor ketemu;
     *  ditangguhkan selama fallback rekam-ulang audio berjalan.
     *  Bila kedaluwarsa -> fail via dump inventaris (status ditulis
     *  dulu secara sinkron supaya beku langsung kelihatan walau
     *  callback dump tidak pernah kembali). Kembalikan true bila
     *  sudah fail (atau sudah pernah fail karena watchdog). */
    private fun checkTtsWatchdog(): Boolean {
        // Fase 7: keadaan watchdog di Rust (ok/fire/fired); pesan
        // timeout + dump inventaris persis aslinya.
        val state = try {
            RustBridge.nativeBridgeTtsWatchdogState(
                pendingTtsScript != null, ttsRunning, ttsWatchdogFired,
                ttsFallbackDeadlineMs, System.currentTimeMillis(), ttsStartMs, ttsEditorFound
            )
        } catch (_: Throwable) {
            ""
        }
        if (state == "fire") {
            ttsWatchdogFired = true
            val text = try {
                RustBridge.nativeBridgeTtsWatchdogTimeoutText(ttsEditorFound, currentUrl)
            } catch (_: Throwable) {
                "TTS timeout ${if (ttsEditorFound) 10 else 3} menit di halaman $currentUrl - mengumpulkan inventaris halaman"
            }
            writeTtsStatus("running", text)
            runTtsDumpInventory(text)
            return true
        }
        return state == "fired"
    }


    /** Tick watchdog berkala (A3): penangkap beku bila callback
     *  evaluateJavascript berhenti kembali sama sekali — rantai
     *  langkah tidak bisa memeriksa dirinya sendiri. Berhenti
     *  sendiri bila run sudah selesai/gagal. */
    private fun checkTtsWatchdogTick() {
        if (pendingTtsScript == null || !ttsRunning) return
        if (checkTtsWatchdog()) return
        ttsHandler.postDelayed(ttsWatchdogRunnable, 60000)
    }
    private val ttsHandler = Handler(Looper.getMainLooper())
    /** v0.1.60 - payload eksekutor YouTube Studio (POST /studio).
     *  Aksi: dashboard (ringkasan channel), videos (daftar Content),
     *  upload (file _inbox + judul + deskripsi + jadwal). Aturan host:
     *  hanya studio.youtube.com (dicek ApiServer + maybeRunApiStudio).
     *  pendingStudioFile = file _inbox yang disodorkan ke chooser
     *  saat eksekutor mengetuk "Select files" di dialog upload;
     *  studioChooserServed =
     *  chooser sudah dipanggil (dipakai tunggu upload);
     *  studioUploadFileName = nama file (tetap ada sesudah
     *  pendingStudioFile dikosongkan chooser — dipakai verifikasi
     *  nama file di dialog upload); studioSelectFilesClicked =
     *  tap "Select files" sudah dilakukan sekali di run ini
     *  (v0.1.63 — jangan tap berulang, chooser kedua jatuh ke
     *  pemilih file di layar karena file _inbox sudah terpakai). */
    private var pendingStudioAction: String? = null
    private var pendingStudioFile: java.io.File? = null
    private var pendingStudioTitle: String? = null
    private var pendingStudioDescription: String? = null
    private var pendingStudioSchedule: String? = null
    private var studioRunning: Boolean = false
    private var studioChooserServed: Boolean = false
    private var studioSelectFilesClicked: Boolean = false
    private var studioDashboardEmptyRetried: Boolean = false
    private var studioUploadFileName: String? = null
    private var studioVideoId: String? = null
    private var studioChannelId: String? = null
    private var studioUiLang: String = "en"
    private val studioHandler = Handler(Looper.getMainLooper())

    // v0.1.52 - snapshot halaman (API bridge, GET /page): pengaman
    // jalan ganda (OPT-15: latch + nomor urut untuk reset darurat
    // bila callback tidak pernah menyala). v0.1.68: cadence snapshot
    // TIDAK LAGI ikut tick live (OPT-17) — timer wall-clock sendiri
    // tiap 20 dtk (snapshotRunnable di bawah).
    private var pageSnapRunning: Boolean = false
    private var pageSnapSeq: Int = 0

    /** Callback unduhan file-chooser yang sedang menunggu pilihan user.
     *  WAJIB dipanggil tepat sekali (dengan array URI atau null). */
    private var fileChooserCallback: android.webkit.ValueCallback<Array<android.net.Uri>>? = null

    /** Pemilih file untuk <input type="file"> di WebView (v0.1.56,
     *  Opsi A — AKAR 7): File Manager in-app dalam mode pilih.
     *  FM menyalin file pilihan ke _inbox lalu mengembalikan path
     *  HASIL (extra EXTRA_PICK_RESULT); hasilnya diubah jadi URI
     *  FileProvider persis seperti jalur _inbox API (v0.1.38).
     *  Didaftar di sini (bukan di onCreate) supaya siap sebelum
     *  WebView pertama kali dipakai; dipanggil dari onShowFileChooser
     *  (utama + pop-up). System picker HP tetap ada sebagai jalan
     *  kedua — lewat tombol "Pilih dari HP" di dalam FM. */
    private val fmPickLauncher = registerForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult()
    ) { result ->
        val cb = fileChooserCallback
        fileChooserCallback = null
        if (cb == null) return@registerForActivityResult
        if (result.resultCode != RESULT_OK || result.data == null) {
            cb.onReceiveValue(null)
            return@registerForActivityResult
        }
        val stagedPath = result.data!!.getStringExtra(FileManagerActivity.EXTRA_PICK_RESULT)
        val staged = stagedPath?.let { java.io.File(it) }
        if (staged == null || !staged.isFile) {
            cb.onReceiveValue(null)
            return@registerForActivityResult
        }
        try {
            val uri = androidx.core.content.FileProvider.getUriForFile(
                this, "${packageName}.fileprovider", staged
            )
            grantUriPermission(
                packageName, uri,
                Intent.FLAG_GRANT_READ_URI_PERMISSION
            )
            cb.onReceiveValue(arrayOf(uri))
        } catch (e: Exception) {
            cb.onReceiveValue(null)
        }
    }

    /** v0.1.56: buka FM mode pilih untuk chooser WebView. Folder awal
     *  = folder Space ini (dataDirectorySuffix = "spaceN"/"aistudio"). */
    private fun launchFmPicker() {
        val intent = android.content.Intent(this, FileManagerActivity::class.java).apply {
            putExtra(FileManagerActivity.EXTRA_FOLDER, dataDirectorySuffix)
            putExtra(FileManagerActivity.EXTRA_PICK_MODE, true)
        }
        fmPickLauncher.launch(intent)
    }

    // Multi Live v2 (S1): tile Beranda harus menampilkan halaman web
    // yang sedang
    // berjalan sedekat mungkin dengan live. Mekanismenya tiga lapis:
    // (1) heartbeat tiap 2 detik selama Space di belakang;
    // (2) tangkap langsung tiap halaman selesai dimuat saat di belakang;
    // (3) MutationObserver di halaman (jembatan JS) — tiap DOM berubah
    // (mis. Claude sedang mengetik jawaban) picu tangkap, debounce 400ms
    // di JS + jeda minimum 1 detik di native. Tangkapannya VERTIKAL
    // 240×320 (3:4, bagian ATAS halaman — sesuai layar HP) format JPEG
    // supaya cepat, disimpan sebagai _live/<suffix>.jpg.
    // Jujur soal batas: WebView tiap Space hidup di prosesnya sendiri
    // (isolasi sesi, D3) dan Android tidak mengizinkan WebView proses
    // lain ditempel langsung di Beranda — jadi "live" di sini = gambar
    // langsung dari WebView yang sedang jalan, bukan WebView-nya sendiri.
    private val liveHandler = Handler(Looper.getMainLooper())
    // v0.1.68: SNAPSHOT_INTERVAL_MS (OPT-17) — snapshot wall-clock
    // tiap 20 dtk, lepas dari live interval user (1–10 dtk).
    // PAGE_SNAP_TIMEOUT_MS (OPT-15) — bila callback
    // evaluateJavascript snapshot tidak menyala dalam 10 dtk,
    // latch pageSnapRunning direset paksa (renderer hang) + ditandai
    // file supaya monitor bisa melihatnya.
    private val SNAPSHOT_INTERVAL_MS: Long = 20_000L
    private val PAGE_SNAP_TIMEOUT_MS: Long = 10_000L
    private var liveRunning = false
    private var isForeground = false
    private var lastCaptureMs = 0L

    // v0.1.35: status live per Space (dibaca Beranda) — detak proses,
    // perubahan DOM, perubahan piksel thumbnail. Dipakai Beranda untuk
    // membedakan "Space mati" vs "gambar basi" vs "live beneran".
    private var lastAliveMs = 0L
    private var lastDomMs = 0L
    private var lastPixelMs = 0L
    private var lastStatusWriteMs = 0L
    private var lastThumbBmp: android.graphics.Bitmap? = null
    // v0.1.68 (OPT-16): hasil snapshot terakhir — Claude sedang
    // generating atau tidak. Dipakai interval adaptif tangkapan
    // (bersama lastDomMs): saat streaming, tangkap paling 1×/5 dtk.
    private var lastSnapGenerating: Boolean = false
    // v0.1.68 (OPT-16): kompresi JPEG + tulis file thumbnail jalan
    // di thread ini (satu antrean, berurutan) — draw WebView tetap
    // di UI thread, itu keharusan API. Tidak pernah menyentuh
    // lastThumbBmp (itu tetap milik UI thread).
    private val thumbBg = java.util.concurrent.Executors.newSingleThreadExecutor()

    /** Interval tangkap live (Pengaturan → "Refresh Multi Live",
     *  default 2 detik). Dibaca segar tiap tick supaya ganti pengaturan
     *  langsung terasa tanpa buka-tutup Space. */
    private fun liveIntervalMs(): Long {
        // Fase 6: interval dijepit Rust (ui_nav::coerce_live_interval).
        val raw = try {
            getSharedPreferences("senzspace_ui", MODE_PRIVATE)
                .getLong("live_interval_ms", 2000L)
        } catch (e: Exception) {
            2000L
        }
        return try {
            RustBridge.nativeUiNavCoerceInterval(raw)
        } catch (t: Throwable) {
            raw.coerceIn(1000L, 10000L)
        }
    }

    private val liveRunnable = object : Runnable {
        override fun run() {
            if (!liveRunning) return
            // v0.1.35: detak proses — Beranda tahu Space ini masih jalan
            // atau sudah mati dibunuh sistem (RAM menipis).
            lastAliveMs = System.currentTimeMillis()
            writeLiveStatus()
            if (!isForeground) captureLiveThumbnail()
            liveHandler.postDelayed(this, liveIntervalMs())
        }
    }

    // v0.1.68 (OPT-17): snapshot halaman jalan di WALL-CLOCK tiap
    // 20 dtk (timer terpisah), TIDAK ikut tick live. Dulu snapshot
    // diambil tiap 10 tick — pada live interval 10 dtk itu berarti
    // ~100 dtk, nyaris menyentuh ambang basi monitor (120 dtk); satu
    // tick terlewat (throttling) langsung membuat Space tampak
    // UNKNOWN. Live interval tetap mengatur frekuensi thumbnail saja.
    // Ambang basi 120 dtk + field ageSec/stale di API tidak berubah;
    // isi snapshot juga tidak berubah, hanya seberapa sering ditulis.
    private val snapshotRunnable = object : Runnable {
        override fun run() {
            if (!liveRunning) return
            capturePageSnapshot()
            liveHandler.postDelayed(this, SNAPSHOT_INTERVAL_MS)
        }
    }

    private fun startLiveCapture() {
        if (liveRunning) return
        liveRunning = true
        liveHandler.postDelayed(liveRunnable, liveIntervalMs())
        liveHandler.postDelayed(snapshotRunnable, SNAPSHOT_INTERVAL_MS)
    }

    private fun stopLiveCapture() {
        liveRunning = false
        liveHandler.removeCallbacks(liveRunnable)
        liveHandler.removeCallbacks(snapshotRunnable)
        lastThumbBmp?.recycle()
        lastThumbBmp = null
    }

    /** Status live (v0.1.35) — satu file kecil di _live, ditulis proses
     *  Space, dibaca Beranda: detak proses | DOM berubah | gambar berubah.
     *  Dibatasi 1 tulis / 5 dtk supaya tidak membebani storage. */
    private fun writeLiveStatus() {
        val now = System.currentTimeMillis()
        // Fase 6: throttle 1 tulis / 5 dtk diputuskan Rust
        // (ui_nav::live_status_may_write).
        val mayWrite = try {
            RustBridge.nativeUiNavLiveStatusMayWrite(now, lastStatusWriteMs)
        } catch (t: Throwable) {
            now - lastStatusWriteMs >= 5000
        }
        if (!mayWrite) return
        lastStatusWriteMs = now
        try {
            val f = FileStore.liveStatusFile(this, dataDirectorySuffix)
            f.parentFile?.mkdirs()
            f.writeText("$lastAliveMs|$lastDomMs|$lastPixelMs")
        } catch (e: Exception) {
        }
    }

    private fun captureLiveThumbnail() {
        if (!::webView.isInitialized) return
        // v0.1.78: WebView sudah di-destroy (shed) — jangan draw.
        if (shedWebViewDestroyed) return
        val now = System.currentTimeMillis()
        // Fase 6: gerbang tangkap diputuskan Rust
        // (ui_nav::thumb_capture_gate). Dua tahap karena aslinya
        // lastCaptureMs dicatat SEBELUM cek ukuran WebView (tahap 1 =
        // beku + interval, ukuran dummy valid; tahap 2 = ukuran nyata
        // di bawah, persis aslinya).
        // v0.1.20: Live dibekukan dari Beranda (tahan lama tile →
        // Matikan Live) — thumbnail berhenti update, browser + sesi
        // tetap jalan. Satu titik cek ini menutup semua pemicu tangkap
        // (timer 2 dtk, MutationObserver, onPageFinished).
        // v0.1.68 (OPT-16): interval ADAPTIF — saat Claude streaming
        // (DOM bermutasi <15 dtk terakhir atau snapshot terakhir bilang
        // generating), tangkapan dibatasi 1×/5 dtk; saat halaman tenang
        // batas lama 1 dtk. Aturan di ui_nav::thumb_capture_gate.
        val frozen = LiveFreeze.isFrozen(this, dataDirectorySuffix)
        val gateOpen = try {
            RustBridge.nativeUiNavThumbGate(
                frozen, lastSnapGenerating, now, lastDomMs, lastCaptureMs,
                1, 1, 1
            )
        } catch (t: Throwable) {
            false
        }
        if (!gateOpen) return
        lastCaptureMs = now
        try {
            val w = webView.width
            val h = webView.height
            if (w <= 0 || h <= 0 || webView.contentHeight <= 0) return
            // Vertikal 3:4 — ambil PITA TENGAH viewport (bukan atas):
            // sapaan Claude ("What shall we think through?") adanya di
            // tengah layar; tangkapan atas (v0.1.9) bikin tile Claude 3–6
            // hitam polos (bukti screenshot HP 22:21). Skala lebar pas
            // 240px, geser vertikal supaya tengah viewport yang kepotong.
            val tw = 240
            val th = 320
            val bmp = Bitmap.createBitmap(tw, th, Bitmap.Config.RGB_565)
            val canvas = Canvas(bmp)
            val scale = tw.toFloat() / w
            canvas.scale(scale, scale)
            val scaledH = h * scale
            val offsetY = ((scaledH - th) / 2f).coerceAtLeast(0f) / scale
            canvas.translate(0f, -offsetY)
            webView.draw(canvas)
            // v0.1.35: deteksi renderer beku — draw() pada WebView latar
            // yang renderernya mati mengembalikan frame lama yang sama
            // terus-menerus (tile jadi "live baru saja" padahal gambar
            // basi berjam-jam — eneng127, 19 Nov 09:43). Bandingkan
            // piksel dengan tangkapan sebelumnya.
            val changed = try {
                lastThumbBmp?.let { !it.sameAs(bmp) } ?: true
            } catch (e: Exception) {
                true
            }
            if (changed) {
                lastPixelMs = now
                lastThumbBmp?.recycle()
                lastThumbBmp = try {
                    android.graphics.Bitmap.createBitmap(bmp)
                } catch (e: Exception) {
                    null
                }
                // v0.1.68 (OPT-8): file HANYA ditulis bila piksel
                // berubah — mtime lalu jujur mencerminkan perubahan
                // piksel terakhir, dan thumb_age_sec di /spaces
                // menjadi sinyal kesegaran yang benar (dulu file
                // ditulis ulang tiap capture walau piksel identik,
                // jadi thumb_age_sec = 0 padahal frame beku berjam-jam).
                // v0.1.68 (OPT-16): kompresi JPEG + tulis file jalan
                // di thread background (satu antrean, berurutan) —
                // draw WebView tetap di UI thread, itu keharusan API.
                // Bitmap diserahkan ke thread itu dan didaur ulang
                // di sana sesudah tulis; thread ini tidak pernah
                // menyentuh lastThumbBmp.
                val file = FileStore.liveThumbFile(this, dataDirectorySuffix)
                thumbBg.execute {
                    try {
                        file.parentFile?.mkdirs()
                        FileOutputStream(file).use { out ->
                            bmp.compress(Bitmap.CompressFormat.JPEG, 80, out)
                        }
                        // Bersihkan file PNG lama (format v0.1.8) supaya
                        // tidak menumpuk.
                        val oldPng = java.io.File(file.parentFile, "$dataDirectorySuffix.png")
                        if (oldPng.exists()) oldPng.delete()
                    } catch (_: Exception) {
                        // Thumbnail boleh gagal; jangan ganggu browsing.
                    } finally {
                        bmp.recycle()
                    }
                }
            } else {
                // Piksel sama: jangan tulis apa pun — file + mtime
                // dibiarkan apa adanya (OPT-8). Bitmap dibuang di sini.
                bmp.recycle()
            }
            writeLiveStatus()
        } catch (e: Exception) {
            // Thumbnail boleh gagal; jangan ganggu browsing.
        }
    }

    /** v0.1.52 - baca keadaan halaman (API bridge, GET /page):
     *  URL (tanpa query) § judul § lagi ngetik jawaban § kena limit
     *  § jam reset limit § teks awal § teks akhir. Dipisah "§", teks
     *  dibersihkan dulu (tanpa " \ § |, baris baru jadi spasi) supaya
     *  balasan evaluateJavascript (string JSON-quoted) gampang dipecah
     *  di Kotlin. Limit: EN "5-hour message limit" / "out of free
     *  messages", ID "kehabisan pesan gratis" / "Penggunaan gratis".
     *  Reset: EN "resets at 10:50 PM" / halaman upsell "returns at
     *  5:00 PM" / "out of free messages until 5:00 PM", ID
     *  "pukul 00.20". Generating
     *  (best effort): tombol Stop ada di halaman.
     *  v0.1.53 - field ke-8: daftar link chat sidebar (maks 20,
     *  "judul^url" dipisah "~"): semua <a href="/chat/<id>"> di DOM.
     *  v0.1.55 - DWI-BAHASA (audit API 20 Nov): label tombol sidebar
     *  kini EN + ID, dicocokkan tanpa peduli huruf besar-kecil
     *  ("buka/tutup sidebar", "buka/tutup bilah sisi", "buka menu
     *  navigasi"); label "Menu" DIHAPUS dari daftar — di UI Indonesia
     *  ia malah kena tombol titik-tiga chat dan membuka menu konteks
     *  (bukti Space 4, 21:58). Fallback substring cuma "sidebar" /
     *  "bilah" (buang "menu"). Bila tidak ada tombol yang cocok,
     *  __senzSbTried TIDAK diset (coba lagi tick berikut — dulu
     *  diset walau tidak ada yang diklik). Field ke-10 = sbClicked
     *  (label yang diklik, atau "fallback:<label>"), field ke-11 =
     *  uiLang ("id" bila teks halaman berisi "Chat baru"/"Kirim
     *  pesan"/"kehabisan pesan gratis", kalau tidak "en"). Flag
     *  generating kini juga mengenali "Berhenti". */
    private fun pageSnapshotJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPageSnapshotJs() }
    }


    /** v0.1.52 - tulis snapshot halaman ke api-page-<suffix>.json
     *  (filesDir internal, dibaca ApiServer untuk GET /page).
     *  Dijalankan tiap halaman selesai + tiap 20 dtk wall-clock
     *  (timer terpisah, OPT-17 — dulu ikut tick live).
     *  Bila limit ketemu, tulis juga file limit SpaceStatus supaya
     *  field `limit` di /spaces jujur (sebelumnya null walau modal
     *  limit tampil — bukti 20 Nov 20:30). TIDAK PERNAH menghapus
     *  file limit dari sini: halaman home tidak menampilkan modal
     *  limit, jadi "tidak ketemu" belum tentu "sudah bebas". */
    private fun pageStatusFile(): java.io.File =
        java.io.File(filesDir, "api-page-$dataDirectorySuffix.json")

    /** v0.1.77 — WebView dianggap blank bila tidak punya URL (null /
     *  kosong) atau masih di about:blank. WebView segar (activity
     *  dibuat ulang sistem) melapor null; about:blank tidak pernah
     *  halaman Space yang sah. */
    private fun isWebViewBlank(): Boolean {
        if (!::webView.isInitialized) return true
        val u = webView.url
        return u.isNullOrEmpty() || u == "about:blank"
    }

    /** v0.1.77 — URL terakhir Space ini dari snapshot halaman
     *  (api-page-<suffix>.json, ditulis capturePageSnapshot) atau
     *  homeUrl bila snapshot tidak ada / isinya bukan URL http(s).
     *  Snapshot bertahan di filesDir walau proses mati — currentUrl
     *  (memori) tidak. */
    private fun lastUrlOrHome(): String {
        try {
            val f = pageStatusFile()
            if (f.isFile) {
                val u = org.json.JSONObject(f.readText()).optString("url", "")
                if (u.startsWith("http://") || u.startsWith("https://")) return u
            }
        } catch (_: Exception) {
        }
        return homeUrl
    }

    /** v0.1.77 — muat URL terakhir Space ini (atau homeUrl).
     *  reload() adalah no-op saat WebView tanpa URL, jadi pemulihan
     *  blank HARUS loadUrl eksplisit. currentUrl disetel sesuai URL
     *  yang dimuat. */
    private fun loadLastUrlOrHome() {
        val u = lastUrlOrHome()
        currentUrl = u
        try {
            webView.loadUrl(u)
        } catch (_: Exception) {
        }
    }

    

    private fun capturePageSnapshot() {
        if (!::webView.isInitialized) return
        // v0.1.78: WebView sudah di-destroy (shed) — jangan evaluate.
        if (shedWebViewDestroyed) return
        if (pageSnapRunning) return
        pageSnapRunning = true
        pageSnapSeq++
        val seq = pageSnapSeq
        // v0.1.68 (OPT-15): latch TANPA timeout = snapshot mati
        // selamanya bila callback evaluateJavascript tidak pernah
        // menyala (renderer hang) — tanpa log, tanpa pemulihan.
        // Reset darurat: bila latch masih terkunci sesudah 10 dtk,
        // bersihkan supaya tangkapan berikut dicoba lagi, dan tandai
        // file marker supaya monitor bisa melihatnya. Nomor urut
        // mencegah reset ini membersihkan latch tangkapan BARU yang
        // dimulai sesudah callback normal menyala.
        liveHandler.postDelayed({
            if (pageSnapRunning && pageSnapSeq == seq) {
                pageSnapRunning = false
                try {
                    val f = FileStore.snapStuckFile(this, dataDirectorySuffix)
                    f.parentFile?.mkdirs()
                    f.writeText(System.currentTimeMillis().toString())
                } catch (_: Exception) {
                }
            }
        }, PAGE_SNAP_TIMEOUT_MS)
        try {
            webView.evaluateJavascript(pageSnapshotJs()) { raw ->
                pageSnapRunning = false
                try {
                    val r = raw ?: return@evaluateJavascript
                    // Fase 4: urai snapshot di Rust (JSON api-page);
                    // null = field < 11 / native gagal -> default aman.
                    val snapJson = rustOr({ null }) { RustBridge.nativeExecutorParsePageSnapshot(r) }
                    if (snapJson != null) {
                        // Fase 7: rakitan JSON api-page di Rust
                        // (bridge::snapshot_page_json) —
                        // "limited|reset|generating|json". Kosong =
                        // snapshot rusak -> no-op seperti sebelumnya.
                        val packed = rustOr({ "" }) { RustBridge.nativeBridgeSnapshotPageJson(snapJson, spaceName, System.currentTimeMillis()) }
                        if (packed.isNotEmpty()) {
                            val parts = packed.split("|", limit = 4)
                            if (parts.size == 4) {
                                lastSnapGenerating = parts[2] == "true"
                                if (parts[0] == "true") {
                                    SpaceStatus.writeLimit(this, dataDirectorySuffix, parts[1])
                                }
                                pageStatusFile().writeText(parts[3])
                            }
                        }
                    } else {
                        // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
                    }
                } catch (_: Exception) {
                }
            }
        } catch (_: Exception) {
            pageSnapRunning = false
        }
    }

    /** v0.1.52 - muat URL di Space ini (POST /navigate). Host URL
     *  HARUS sama dengan situs Space (claude.ai / aistudio) —
     *  dicek ApiServer sebelum intent dikirim; di sini cuma muat. */
    private fun consumeApiNavigate(intent: android.content.Intent) {
        val url = intent.getStringExtra(MainActivity.EXTRA_API_NAVIGATE_URL)
            ?: return
        intent.removeExtra(MainActivity.EXTRA_API_NAVIGATE_URL)
        if (!::webView.isInitialized) return
        if (currentUrl != url) webView.loadUrl(url)
    }

    /** Jembatan JS untuk Multi Live v2: halaman memanggil onChanged()
     *  tiap DOM berubah, onLimit/onLimitCleared tiap status limit Claude
     *  berubah. Dipanggil dari thread binder — lempar ke UI. Tidak ada
     *  isi halaman yang keluar: onChanged tanpa argumen, onLimit hanya
     *  membawa jam reset ("10:30 PM") untuk chip Beranda. */
    private inner class LiveBridge {
        @android.webkit.JavascriptInterface
        fun onChanged(nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            liveHandler.post {
                // v0.1.35: catat DOM berubah — Beranda pakai ini untuk
                // membedakan "halaman diam (idle)" vs "renderer beku".
                lastDomMs = System.currentTimeMillis()
                writeLiveStatus()
                if (!isForeground) captureLiveThumbnail()
            }
        }

        @android.webkit.JavascriptInterface
        fun onLimit(reset: String, nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            liveHandler.post {
                SpaceStatus.writeLimit(this@BrowserActivity, dataDirectorySuffix, reset)
            }
        }

        @android.webkit.JavascriptInterface
        fun onLimitCleared(nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            liveHandler.post {
                SpaceStatus.clearLimit(this@BrowserActivity, dataDirectorySuffix)
            }
        }
    }

    private fun injectLiveObserver() {
        if (!::webView.isInitialized) return
        try {
            webView.evaluateJavascript(
                "(function(){if(window.__senzLive)return;window.__senzLive=true;" +
                    "var t=null;var ob=new MutationObserver(function(){" +
                    "clearTimeout(t);t=setTimeout(function(){" +
                    "window.SenzLive.onChanged(window.__senzBridgeNonce);},400);});" +
                    "if(document.body){ob.observe(document.body," +
                    "{childList:true,subtree:true,characterData:true});}" +
                    // Deteksi limit 5 jam Claude: modal "You hit your 5-hour
                    // message limit. It resets at 10:30 PM" — cek tiap 5 dtk,
                    // lapor hanya bila status berubah (biar chip Beranda
                    // jujur tanpa harus buka tiap Space).
                    "window.__senzLimitState='';" +
                    "function checkLimit(){try{var txt=document.body?document.body.innerText:'';" +
                    "var hit=txt.indexOf('5-hour message limit')>=0;" +
                    "var m=txt.match(/resets at ([0-9:]+ [AP]M)/)||txt.match(/returns? at ([0-9:]+ [AP]M)/)||txt.match(/until ([0-9:]+ [AP]M)/);" +
                    "var reset=m?m[1]:'';var st=hit?('LIMIT:'+reset):'OK';" +
                    "if(window.__senzLimitState!==st){window.__senzLimitState=st;" +
                    "if(hit){window.SenzLive.onLimit(reset,window.__senzBridgeNonce);}else{window.SenzLive.onLimitCleared(window.__senzBridgeNonce);}}" +
                    "}catch(e){}};checkLimit();setInterval(checkLimit,5000);})();",
                null
            )
        } catch (e: Exception) {
        }
    }

    // Panel log kuning S0.2 SUDAH DILEPAS.
    // logEvent() sekarang no-op — crash tetap ditangkap CrashLog
    // (file _Log-Crash), bukan panel di layar.
    private fun logEvent(msg: String) {
    }

    /** S0.3: pop-up login Google harus jadi WebView popup ASLI (ditampilkan,
     *  bukan dialihkan ke WebView utama). Alasannya: halaman callback OAuth
     *  Claude didesain jalan di dalam pop-up dan menyerahkan token lewat
     *  window.opener.postMessage ke halaman claude.ai yang membukanya.
     *  Kalau URL login dimuat di WebView utama, halaman claude.ai-nya sudah
     *  pergi (navigasi ke Google) dan callback-nya tidak punya opener —
     *  hasilnya: login "selesai" tapi halaman putih kosong. Bukti 19:13:
     *  panel log S0.2 hanya menampilkan warning JS dari komponen Material
     *  Google (VfPpkd-..., halaman accounts.google.com) tanpa error —
     *  alur OAuth-nya yang patah, bukan halaman yang gagal muat. */
    private fun openPopupWindow(view: WebView, resultMsg: Message): Boolean {
        val popup = WebView(view.context).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                0,
                1f
            )
            settings.javaScriptEnabled = true
            settings.javaScriptCanOpenWindowsAutomatically = true
            settings.setSupportMultipleWindows(true)
            settings.domStorageEnabled = true
            settings.databaseEnabled = true
            // v0.1.75 (audit #2): konten campuran diblokir di popup
            // juga — sama seperti WebView utama.
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            settings.userAgentString = settings.userAgentString
                .replace("; wv", "")
                .replace(" Version/4.0", "")
            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(
                    v: WebView,
                    request: WebResourceRequest
                ): Boolean {
                    // v0.1.85 (audit CODE-08): pop-up hanya boleh
                    // navigasi ke host yang diizinkan (host home Space
                    // ini, host trap, host login Google) — host lain
                    // diblokir (true = jangan muat). Batas jujur: URL
                    // AWAL pop-up (pilihan window.open halaman
                    // pembuka) tidak lewat sini — WebView memuatnya
                    // langsung via transport; penjaga ini menahan
                    // navigasi sesudah pop-up terbuka.
                    val url = request.url.toString()
                    if (isPopupHostAllowed(url)) return false
                    android.util.Log.w(TAG, "POPUP diblokir: $url")
                    return true
                }

                override fun onPageStarted(
                    v: WebView,
                    url: String,
                    favicon: android.graphics.Bitmap?
                ) {
                    logEvent("POPUP MULAI: $url")
                }

                override fun onPageFinished(v: WebView, url: String) {
                    logEvent("POPUP SELESAI: $url")
                }
            }
            webChromeClient = object : WebChromeClient() {
                override fun onCloseWindow(window: WebView) {
                    closePopupWindow()
                }

                // File chooser (v0.1.12): tanpa override ini, <input
                // type="file"> di halaman (mis. "Choose files or photos"
                // di Claude) DIAM — tidak ada respon sama sekali (temuan
                // HP 23:21). WebView tidak membuka pemilih file sendiri;
                // app yang harus menampilkannya lalu menyerahkan URI
                // pilihan ke callback halaman.
                override fun onShowFileChooser(
                    view: WebView,
                    filePathCallback: android.webkit.ValueCallback<Array<android.net.Uri>>,
                    fileChooserParams: WebChromeClient.FileChooserParams
                ): Boolean {
                    // Batalkan chooser sebelumnya bila ada (callback lama
                    // tidak boleh digantung — halaman menunggu jawabannya).
                    fileChooserCallback?.onReceiveValue(null)
                    fileChooserCallback = filePathCallback
                    try {
                        // v0.1.56: File Manager in-app mode pilih (Opsi A)
                        // — bukan lagi system picker langsung. File di
                        // luar SenzSpace tetap bisa dipilih lewat tombol
                        // "Pilih dari HP" di dalam FM.
                        launchFmPicker()
                    } catch (e: Exception) {
                        fileChooserCallback = null
                        filePathCallback.onReceiveValue(null)
                        Toast.makeText(
                            this@BrowserActivity,
                            "Tidak bisa membuka pemilih file: ${e.message}",
                            Toast.LENGTH_LONG
                        ).show()
                    }
                    return true
                }
            }
        }
        popupView = popup
        // Tampilkan pop-up di tempat WebView utama; halaman claude.ai
        // tetap hidup di belakang (tidak dinavigasi pergi) supaya bisa
        // menerima token lewat window.opener.
        rootLayout.addView(popup, 1)
        webView.visibility = android.view.View.GONE
        popup.visibility = android.view.View.VISIBLE
        (resultMsg.obj as WebView.WebViewTransport).webView = popup
        resultMsg.sendToTarget()
        return true
    }

    private fun closePopupWindow() {
        // S0.4: JANGAN hancurkan pop-up di dalam callback onCloseWindow —
        // WebView masih menyelesaikan callback penutupan itu dan destroy()
        // sinkron di dalamnya bikin crash native ("SenzSpace has stopped",
        // kejadian HP 20:16: login Space 2 selesai → kembali ke beranda
        // malah FC). Tunda teardown ke antrean UI thread supaya callback
        // selesai dulu baru pop-up dilepas + dihancurkan.
        val popup = popupView ?: return
        popupView = null
        rootLayout.post {
            if (activityDestroyed) return@post
            rootLayout.removeView(popup)
            popup.destroy()
            webView.visibility = android.view.View.VISIBLE
            logEvent("POPUP ditutup — kembali ke $currentUrl")
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        CrashLog.install(this)
        // WAJIB sebelum WebView pertama dibuat di proses ini — DAN hanya
        // sekali per proses (lihat companion: penjaga dataDirectorySuffixSet).
        if (!dataDirectorySuffixSet) {
            try {
                WebView.setDataDirectorySuffix(dataDirectorySuffix)
                dataDirectorySuffixSet = true
            } catch (e: IllegalStateException) {
                // Suffix sudah disetel (mis. proses dipakai ulang) — lanjut
                // dengan suffix yang sudah ada, itu sudah benar.
                dataDirectorySuffixSet = true
            }
        }
        // v0.1.85 (audit CODE-06): WebContents debugging HANYA bila
        // toggle "Izinkan debug WebView (adb)" di Pengaturan ON
        // (default MATI di semua build — dulu selalu ON di build
        // debug sehingga socket DevTools menjawab lewat adb).
        // v0.1.86 (§4): SELALU setel eksplisit — false saat toggle
        // OFF, true saat ON. Build debug menciptakan socket DevTools
        // secara default; tanpa panggilan false eksplisit, tidak ada
        // yang mematikannya (bukti live v0.1.85: 8 socket hidup
        // walau toggle OFF + prefs tanpa key itu). Toggle yang diubah
        // saat Space sudah jalan berlaku langsung lewat broadcast
        // ACTION_WEBVIEW_DEBUG (lihat receiver shed); Space yang
        // dibuka sesudahnya membaca pref di sini.
        WebView.setWebContentsDebuggingEnabled(isWebViewDebuggingEnabled(this))
        super.onCreate(savedInstanceState)
        // v0.1.71: buka Space langsung (tanpa Beranda) tetap memastikan
        // API hidup + watchdog terdaftar. ApiService jalan di proses
        // utama; startService aman bila service sudah jalan.
        if (ApiToken.isEnabled(this)) {
            ApiService.start(this)
            WatchdogWorker.enqueue(this)
            // v0.1.72: guardian watchdog (:watchdog) — proses sendiri
            // yang menjaga ApiService tetap hidup; idempotent.
            WatchdogGuardService.start(this)
        }
        // v0.1.31: ikuti sensor putar HP (berlaku walau auto-rotate
        // sistem mati) — app sebelumnya tidak bisa horizontal.
        // v0.1.33: rotasi MENGIKUTI setelan sistem (auto-rotate HP) —
        // SENSOR (v0.1.31) memutar app dari sensor walau auto-rotate
        // sistem mati; UNSPECIFIED = perilaku default Android.
        requestedOrientation =
            android.content.pm.ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED

        val name = intent.getStringExtra(MainActivity.EXTRA_SPACE_NAME) ?: "Space"
        spaceName = name
        val color = intent.getStringExtra(MainActivity.EXTRA_SPACE_COLOR) ?: "#5B5BD6"
        val url = intent.getStringExtra(MainActivity.EXTRA_URL) ?: "https://claude.ai"
        homeUrl = url

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
        }
        rootLayout = root

        // Aturan anti-salah-akun (PRD F4): nama + warna Space aktif
        // tampil permanen di top bar. Fungsi top bar (lengkap, v0.1.10):
        // ⌄ Minimize = kembali ke Beranda, Space tetap berjalan;
        // ↻ Muat ulang halaman; ⌂ Beranda Space (URL awal Space ini);
        // Unduhan (badge jumlah file; tap → File Manager folder ini).
        // Sengaja TIDAK ada tombol Tutup/Matikan Space di sini — Space
        // harus tetap hidup untuk Multi Live + guard anti-kill; yang mau
        // menghapus Space pakai tahan-lama di Beranda.
        val topBarLayout = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = android.view.Gravity.CENTER_VERTICAL
            setBackgroundColor(Color.parseColor(color))
            setPadding(24, 24, 24, 24)
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        val topBar = TextView(this).apply {
            text = "● $name  —  SenzSpace S1"
            textSize = 16f
            setTypeface(null, android.graphics.Typeface.BOLD)
            setTextColor(Color.WHITE)
            // Satu baris, dipotong "…" bila sempit (jendela mengambang /
            // split-screen): nama yang wrap 4 baris (kejadian HP 23:08)
            // mendorong tombol keluar layar.
            maxLines = 1
            ellipsize = android.text.TextUtils.TruncateAt.END
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        // Ikon top bar (v0.1.12): vektor garis minimalis gaya Feather/
        // Lucide (bukan lagi huruf yang tampilannya beda-beda
        // tiap HP). Tiap ikon 44dp (area sentuh nyaman) + deskripsi
        // buat pembaca layar.
        fun topBarIcon(iconRes: Int, description: String): android.widget.ImageButton =
            android.widget.ImageButton(this).apply {
                setImageResource(iconRes)
                contentDescription = description
                scaleType = android.widget.ImageView.ScaleType.FIT_CENTER
                setBackgroundColor(Color.parseColor("#00000000"))
                setPadding(dp(10), dp(10), dp(10), dp(10))
                layoutParams = LinearLayout.LayoutParams(dp(44), dp(44))
            }
        val minimizeBtn = topBarIcon(R.drawable.ic_chevron_down, "Minimize")
        minimizeBtn.setOnClickListener { goToDashboard() }
        val reloadBtn = topBarIcon(R.drawable.ic_refresh, "Muat ulang")
        // v0.1.77: reload() no-op saat WebView tanpa URL — bila blank,
        // muat URL terakhir/homeUrl, bukan reload buta.
        reloadBtn.setOnClickListener {
            if (::webView.isInitialized) {
                if (isWebViewBlank()) loadLastUrlOrHome() else webView.reload()
            }
        }
        val homeBtn = topBarIcon(R.drawable.ic_home, "Beranda Space")
        homeBtn.setOnClickListener { if (::webView.isInitialized) webView.loadUrl(homeUrl) }
        // v0.1.31: tombol pindah Space (ganti geser top bar) — buka
        // dialog pilih Space AKTIF (sudah login).
        val switchBtn = topBarIcon(R.drawable.ic_switch, "Pindah Space")
        switchBtn.setOnClickListener { showSwitchSpacePicker() }
        // Unduhan: ikon + badge angka kecil di pojok kanan atas
        // (jumlah file di folder Space ini; tap → File Manager).
        val downloadWrap = android.widget.FrameLayout(this).apply {
            layoutParams = LinearLayout.LayoutParams(dp(44), dp(44))
        }
        downloadBtn = topBarIcon(R.drawable.ic_download, "Unduhan")
        downloadBtn.setOnClickListener {
            val intent = android.content.Intent(this, FileManagerActivity::class.java)
            intent.putExtra(FileManagerActivity.EXTRA_FOLDER, dataDirectorySuffix)
            startActivity(intent)
        }
        downloadBadge = TextView(this).apply {
            textSize = 10f
            setTypeface(null, android.graphics.Typeface.BOLD)
            setTextColor(Color.WHITE)
            gravity = android.view.Gravity.CENTER
            setBackgroundResource(R.drawable.badge_bg)
            visibility = android.view.View.GONE
            layoutParams = android.widget.FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                android.view.Gravity.TOP or android.view.Gravity.END
            )
        }
        downloadWrap.addView(downloadBtn)
        downloadWrap.addView(downloadBadge)
        topBarLayout.addView(topBar)
        topBarLayout.addView(switchBtn)
        topBarLayout.addView(minimizeBtn)
        topBarLayout.addView(reloadBtn)
        topBarLayout.addView(homeBtn)
        topBarLayout.addView(downloadWrap)
        // v0.1.31: animasi sentuh ringan (mengecil 0,88x saat ditekan)
        // untuk semua tombol top bar.
        addTouchAnimation(switchBtn)
        addTouchAnimation(minimizeBtn)
        addTouchAnimation(reloadBtn)
        addTouchAnimation(homeBtn)
        addTouchAnimation(downloadWrap)
        root.addView(topBarLayout)
        topBarView = topBarLayout

        webView = WebView(this).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                0,
                1f
            )
            // S0.1 — perbaikan blank putih setelah login (temuan HP 16 Nov 18:27):
            // cookie pihak ketiga diterima + UA dibersihkan dari "; wv".
            // Pop-up login ditangani WebChromeClient.onCreateWindow ->
            // openPopupWindow (pop-up asli, S0.3).
            CookieManager.getInstance().setAcceptCookie(true)
            CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
            settings.javaScriptEnabled = true
            settings.javaScriptCanOpenWindowsAutomatically = true
            settings.setSupportMultipleWindows(true)
            settings.domStorageEnabled = true
            settings.databaseEnabled = true
            settings.cacheMode = WebSettings.LOAD_DEFAULT
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            settings.mediaPlaybackRequiresUserGesture = false
            settings.allowContentAccess = true
            settings.allowFileAccess = true
            settings.userAgentString = settings.userAgentString
                .replace("; wv", "")
                .replace(" Version/4.0", "")
            webViewClient = object : WebViewClient() {
                override fun onPageStarted(
                    view: WebView,
                    url: String,
                    favicon: android.graphics.Bitmap?
                ) {
                    currentUrl = url
                    logEvent("MULAI: $url")
                    // v0.1.85 (audit CODE-02): nonce jembatan, awal.
                    injectBridgeNonce()
                }

                override fun onPageFinished(view: WebView, url: String) {
                    currentUrl = url
                    logEvent("SELESAI: $url")
                    // S0.4: paksa tulis cookie sesi ke disk tiap halaman
                    // selesai dimuat. WebView hanya menulis cookie ke disk
                    // secara berkala; kalau app mati mendadak (FC) sebelum
                    // sempat ditulis, sesi login hilang — kejadian HP 20:17:
                    // Space 1 balik ke halaman login setelah FC Space 2.
                    CookieManager.getInstance().flush()
                    // S1: tandai status login Space ini di file
                    // space_<suffix>.txt ("1" = login, "0" = belum) supaya
                    // chip di Dashboard jujur. Hanya bendera 1/0 — BUKAN
                    // cookie/sesi, jadi aman disimpan sebagai file biasa.
                    saveLoginState(url)
                    // v0.1.85 (audit CODE-02): nonce jembatan dulu —
                    // injectLiveObserver + ensureBlobCoreInjected di
                    // bawah memanggil bridge dengan nonce ini.
                    injectBridgeNonce()
                    // Multi Live v2: pasang pengamat DOM + tangkap langsung
                    // bila halaman selesai dimuat saat Space di belakang.
                    injectLiveObserver()
                    // v0.1.82 (A2): suntik core+trap blob via
                    // evaluateJavascript (tidak tunduk CSP) — SEBELUM
                    // executor bekerja di bawah.
                    ensureBlobCoreInjected(url)
                    // v0.1.16: penangkap blob (cache/inject) DIHAPUS — blob
                    // null-origin tidak bisa ditangkap dari frame utama.
                    if (!isForeground) captureLiveThumbnail()
                    // v0.1.38: halaman selesai - jalankan prompt API
                    // bila ada payload menunggu.
                    maybeRunApiPrompt()
                    // v0.1.39: sama untuk TTS API.
                    maybeRunApiTts()
                    // v0.1.83: sama untuk rekam manual (/tts-record).
                    maybeStartTtsRecord()
                    // v0.1.60: sama untuk eksekutor Studio.
                    maybeRunApiStudio()
                    // v0.1.52: halaman selesai - baca keadaan halaman
                    // untuk GET /page.
                    capturePageSnapshot()
                }

                override fun onRenderProcessGone(
                    view: WebView,
                    detail: android.webkit.RenderProcessGoneDetail
                ): Boolean {
                    // v0.1.35: renderer mati (biasanya dibunuh sistem saat
                    // RAM menipis — POVA 5, 8 Space, free ~412MB) bikin
                    // WebView HITAM total sampai dimuat ulang (temuan 19
                    // Nov 09:42: Space 1 hitam 60-90 dtk; refresh tidak
                    // langsung memunculkan konten, home baru memunculkan).
                    // Tanpa handler ini WebView diam hitam selamanya — dan
                    // draw() untuk tile ikut mengembalikan frame basi
                    // berjam-jam. Muat ulang di sini juga membersihkan
                    // timer Claude yang nyangkut (sisi Claude).
                    try {
                        val f = java.io.File(
                            FileStore.folderDir(
                                this@BrowserActivity, "_log-crash"
                            ),
                            "renderer-gone.txt"
                        )
                        f.parentFile?.mkdirs()
                        val ts = java.text.SimpleDateFormat(
                            "yyyy-MM-dd HH:mm:ss", java.util.Locale.US
                        ).format(java.util.Date())
                        f.appendText(
                            "$ts [${dataDirectorySuffix}] " +
                                "crash=${detail.didCrash()}\n"
                        )
                    } catch (e: Exception) {
                    }
                    Toast.makeText(
                        this@BrowserActivity,
                        "Renderer Space mati — memuat ulang",
                        Toast.LENGTH_LONG
                    ).show()
                    // v0.1.77: reload() no-op bila renderer mati sebelum
                    // halaman commit (URL kosong) — muat URL terakhir
                    // Space ini; bila ada URL, reload seperti biasa.
                    // Fallback loadUrl(homeUrl) dipertahankan.
                    try {
                        if (view.url.isNullOrEmpty() || view.url == "about:blank") {
                            view.loadUrl(lastUrlOrHome())
                        } else {
                            view.reload()
                        }
                    } catch (e: Exception) {
                        try {
                            view.loadUrl(homeUrl)
                        } catch (_: Exception) {
                        }
                    }
                    return true
                }

                override fun shouldInterceptRequest(
                    view: WebView,
                    request: WebResourceRequest
                ): android.webkit.WebResourceResponse? {
                    // v0.1.75 (audit #3): skrip penangkap blob dilayani
                    // sebagai file same-origin (bukan inline) bila
                    // halaman tidak memakai nonce CSP.
                    if (request.method == "GET" &&
                        request.url.path == TRAP_SCRIPT_PATH &&
                        isTrapHost(request.url.host ?: "")
                    ) {
                        return trapScriptResponse()
                    }
                    return interceptDocument(request)
                }

                override fun onReceivedHttpError(
                    view: WebView,
                    request: WebResourceRequest,
                    errorResponse: android.webkit.WebResourceResponse
                ) {
                    // S0.3: catat juga gagal muat subresource (mis. bundle JS
                    // Claude) — halaman bisa blank putih padahal frame utama
                    // sukses, dan itu tidak kelihatan kalau hanya main frame
                    // yang dicatat.
                    if (request.isForMainFrame) {
                        logEvent("HTTP ${errorResponse.statusCode}: ${request.url}")
                    } else {
                        logEvent("HTTP-sub ${errorResponse.statusCode}: ${request.url}")
                    }
                }

                override fun onReceivedError(
                    view: WebView,
                    request: WebResourceRequest,
                    error: WebResourceError
                ) {
                    if (request.isForMainFrame) {
                        logEvent("ERROR: ${error.description} ${request.url}")
                        Toast.makeText(
                            this@BrowserActivity,
                            "Gagal muat: ${error.description}",
                            Toast.LENGTH_LONG
                        ).show()
                    } else {
                        logEvent("ERR-sub: ${error.description} ${request.url}")
                    }
                }
            }
            webChromeClient = object : WebChromeClient() {
                override fun onConsoleMessage(
                    consoleMessage: android.webkit.ConsoleMessage
                ): Boolean {
                    logEvent(
                        "JS ${consoleMessage.messageLevel()}: " +
                            "${consoleMessage.message()} " +
                            "(${consoleMessage.sourceId()}:${consoleMessage.lineNumber()})"
                    )
                    return true
                }

                override fun onCreateWindow(
                    view: WebView,
                    isDialog: Boolean,
                    isUserGesture: Boolean,
                    resultMsg: Message
                ): Boolean {
                    // S0.3: pop-up asli (lihat openPopupWindow) — JANGAN
                    // dialihkan ke WebView utama, callback OAuth butuh opener.
                    return openPopupWindow(view, resultMsg)
                }

                override fun onCloseWindow(window: WebView) {
                    closePopupWindow()
                }

                // File chooser (v0.1.12): tanpa override ini, <input
                // type="file"> di halaman (mis. "Choose files or photos"
                // di Claude) DIAM — tidak ada respon sama sekali (temuan
                // HP 23:21). WebView tidak membuka pemilih file sendiri;
                // app yang harus menampilkannya lalu menyerahkan URI
                // pilihan ke callback halaman.
                override fun onShowFileChooser(
                    view: WebView,
                    filePathCallback: android.webkit.ValueCallback<Array<android.net.Uri>>,
                    fileChooserParams: WebChromeClient.FileChooserParams
                ): Boolean {
                    // v0.1.38: prompt API sedang melampirkan file - JANGAN
                    // buka pemilih file, sodorkan langsung URI file
                    // _inbox lewat FileProvider (otoritas
                    // ${applicationId}.fileprovider, lihat file_paths).
                    if (pendingPromptFiles != null) {
                        val staged = pendingPromptFiles
                        pendingPromptFiles = null
                        try {
                            val uris = staged!!.map { f ->
                                val uri = androidx.core.content.FileProvider
                                    .getUriForFile(
                                        this@BrowserActivity,
                                        "${packageName}.fileprovider", f
                                    )
                                grantUriPermission(
                                    packageName, uri,
                                    Intent.FLAG_GRANT_READ_URI_PERMISSION
                                )
                                uri
                            }.toTypedArray()
                            promptChooserServed = true
                            filePathCallback.onReceiveValue(uris)
                        } catch (e: Exception) {
                            // v0.1.80 (D1): JANGAN telan diam-diam — bila
                            // serving gagal, status prompt harus bilang
                            // apa yang gagal (nama file + pesan), bukan
                            // "pemilih file tidak muncul" (menyesatkan).
                            // Status "failed" tetap ditulis
                            // waitPromptChooser sesudah timeout; ini
                            // hanya jejak diagnosa.
                            val names = staged?.map { it.name }?.joinToString(", ")
                            writePromptStatus(
                                "running",
                                "gagal sodorkan file _inbox ($names): ${e.message}"
                            )
                            filePathCallback.onReceiveValue(null)
                        }
                        return true
                    }
                    // v0.1.60: eksekutor Studio sedang mengunggah video -
                    // sodorkan file _inbox yang sama lewat FileProvider
                    // (pola prompt API di atas). Sesudah disodorkan,
                    // chooser berikutnya kembali ke FM (field dikosongkan).
                    if (pendingStudioFile != null) {
                        val staged = pendingStudioFile
                        pendingStudioFile = null
                        try {
                            val uri = androidx.core.content.FileProvider
                                .getUriForFile(
                                    this@BrowserActivity,
                                    "${packageName}.fileprovider", staged!!
                                )
                            grantUriPermission(
                                packageName, uri,
                                Intent.FLAG_GRANT_READ_URI_PERMISSION
                            )
                            studioChooserServed = true
                            filePathCallback.onReceiveValue(arrayOf(uri))
                        } catch (e: Exception) {
                            filePathCallback.onReceiveValue(null)
                        }
                        return true
                    }
                    // Batalkan chooser sebelumnya bila ada (callback lama
                    // tidak boleh digantung — halaman menunggu jawabannya).
                    fileChooserCallback?.onReceiveValue(null)
                    fileChooserCallback = filePathCallback
                    try {
                        // v0.1.56: File Manager in-app mode pilih (Opsi A)
                        // — bukan lagi system picker langsung. File di
                        // luar SenzSpace tetap bisa dipilih lewat tombol
                        // "Pilih dari HP" di dalam FM.
                        launchFmPicker()
                    } catch (e: Exception) {
                        fileChooserCallback = null
                        filePathCallback.onReceiveValue(null)
                        Toast.makeText(
                            this@BrowserActivity,
                            "Tidak bisa membuka pemilih file: ${e.message}",
                            Toast.LENGTH_LONG
                        ).show()
                    }
                    return true
                }
            }
        }
        root.addView(webView)
        // Jembatan JS Multi Live v2 (MutationObserver): halaman hanya boleh
        // memanggil SenzLive.onChanged() tanpa argumen — tidak ada data
        // halaman yang keluar, cuma sinyal "halaman berubah".
        webView.addJavascriptInterface(LiveBridge(), "SenzLive")
        // Jembatan unduh blob (v0.1.11): isi file dikirim halaman
        // sebagai base64 — sekarang datang dari frame mana pun (frame
        // utama atau iframe) lewat postMessage, lihat blobInjectScript.
        webView.addJavascriptInterface(BlobDownloadBridge(), "SenzBlob")
        webView.addJavascriptInterface(HttpDownloadBridge(), "SenzHttp")

        // Unduhan per Space (PRD F6): listener WAJIB ada — pelajaran
        // v0.1.16: TANPA DownloadListener, WebView TIDAK mengunduh
        // apa-apa (tombol unduh mati total, temuan HP 01:19). Chromium
        // di WebView tidak punya download manager bawaan seperti Chrome;
        // app yang harus menangani unduhan lewat listener ini.
        webView.setDownloadListener(downloadListener)

        setContentView(root)

        // S0.1 — perbaikan blank putih setelah login (temuan HP 16 Nov 18:27):
        // cookie pihak ketiga + UA dibersihkan. S0.2: panel log. S0.3: pop-up
        // login jadi WebView popup asli (window.opener utuh) — lihat
        // openPopupWindow; pengalihan URL pop-up ke WebView utama (S0.1/S0.2)
        // bikin callback OAuth kehilangan opener → blank putih.

        if (savedInstanceState == null) {
            if (intent.getBooleanExtra(MainActivity.EXTRA_CLEAR_DATA, false)) {
                clearSpaceDataAndLoad(
                    url,
                    intent.getStringExtra(MainActivity.EXTRA_CLEAR_SUFFIX)
                )
            } else {
                webView.loadUrl(url)
            }
            intent.getIntExtra(MainActivity.EXTRA_SPLIT_WITH, -1)
                .takeIf { it > 0 }?.let { pendingSplitSlot = it }
        } else {
            // v0.1.77: activity dibuat ulang sistem (tekanan RAM —
            // LMK) — WebView segar tanpa URL bila state tidak
            // dipulihkan: blok di atas dilewati karena
            // savedInstanceState != null. Pulihkan state WebView
            // (disimpan onSaveInstanceState); bila pulih gagal atau
            // URL tetap kosong, muat URL terakhir Space ini.
            // Bersihkan data tetap didahulukan bila intent memintanya
            // (jangan pulihkan state yang baru dibersihkan).
            if (intent.getBooleanExtra(MainActivity.EXTRA_CLEAR_DATA, false)) {
                clearSpaceDataAndLoad(
                    url,
                    intent.getStringExtra(MainActivity.EXTRA_CLEAR_SUFFIX)
                )
            } else {
                // State disalin ke val non-null eksplisit supaya
                // restoreState tidak bergantung pada smart-cast
                // Bundle? di dalam try-expression; restored diisi
                // lewat statement agar tipenya pasti Boolean.
                val state: Bundle = savedInstanceState
                var restored = false
                try {
                    restored = webView.restoreState(state) != null
                } catch (_: Exception) {
                    restored = false
                }
                if (!restored || isWebViewBlank()) {
                    // v0.1.78: state yang disimpan saat shed
                    // (MemoryGuard) — coba pulihkan dulu sebelum
                    // fallback URL terakhir.
                    val shed = shedStateBySuffix.remove(dataDirectorySuffix)
                    if (shed != null) {
                        try {
                            restored = webView.restoreState(shed) != null
                        } catch (_: Exception) {
                            restored = false
                        }
                    }
                }
                if (!restored || isWebViewBlank()) {
                    loadLastUrlOrHome()
                } else {
                    currentUrl = webView.url ?: ""
                }
            }
        }
        startLiveCapture()
        // v0.1.38: payload prompt API dari intent (bila ada).
        consumeApiPrompt(intent)
        // v0.1.39: payload TTS API dari intent (bila ada).
        consumeApiTts(intent)
        // v0.1.83: perintah rekam manual /tts-record dari intent.
        consumeApiTtsRecord(intent)
        // v0.1.60: payload eksekutor Studio dari intent (bila ada).
        consumeApiStudio(intent)
        // v0.1.52: URL navigasi API dari intent (bila ada).
        consumeApiNavigate(intent)
        // Guard anti-kill: service foreground di proses Space ini supaya
        // sistem tidak mematikan Space yang lama tidak dibuka. Hormati
        // pengaturan (Pengaturan → Guard anti-kill): bila dimatikan user,
        // jangan nyalakan lagi diam-diam.
        val guardOn = try {
            getSharedPreferences("senzspace_ui", MODE_PRIVATE)
                .getBoolean("guard_enabled", true)
        } catch (e: Exception) {
            true
        }
        if (guardOn) KeepAlive.start(this, dataDirectorySuffix, spaceName)
        // v0.1.78: receiver shed terkendali (MemoryGuard). Broadcast
        // dalam-app saja (pengirim setPackage + flag NOT_EXPORTED di
        // sini) — tidak ada receiver di manifest, tidak ada aksi
        // sistem. Didaftar di akhir onCreate (webView sudah ada).
        val receiver = object : android.content.BroadcastReceiver() {
            override fun onReceive(
                context: android.content.Context?,
                intent: android.content.Intent?
            ) {
                if (intent?.action == WatchdogGuardService.ACTION_SHED_SPACE) {
                    onShedBroadcast(intent)
                } else if (intent?.action == ACTION_WEBVIEW_DEBUG) {
                    // v0.1.85 (audit CODE-06): toggle debug WebView
                    // berlaku langsung di Space yang sudah jalan —
                    // tanpa restart app (Space yang dibuka sesudahnya
                    // membaca pref di onCreate).
                    try {
                        WebView.setWebContentsDebuggingEnabled(
                            intent.getBooleanExtra("enabled", false)
                        )
                    } catch (_: Exception) {
                    }
                }
            }
        }
        shedReceiver = receiver
        try {
            val filter = android.content.IntentFilter().apply {
                addAction(WatchdogGuardService.ACTION_SHED_SPACE)
                addAction(ACTION_WEBVIEW_DEBUG)
            }
            if (android.os.Build.VERSION.SDK_INT >= 33) {
                registerReceiver(
                    receiver, filter,
                    android.content.Context.RECEIVER_NOT_EXPORTED
                )
            } else {
                @Suppress("DEPRECATION")
                registerReceiver(receiver, filter)
            }
        } catch (_: Exception) {
            shedReceiver = null
        }
        // v0.1.86 (§2 P0-B): pemicu promosi kedua — onCreate jalan
        // saat proses Space sedang dibawa ke foreground (activity
        // launch), jadi probe visible diharapkan benar; bila belum,
        // flag tetap dan onResume / tick guard mencoba lagi.
        // (Pemicu pertama: onResume; pemicu ketiga: handler /open.)
        GuardPromoter.promoteIfNeeded(this)
    }


    // ================= PROMPT API (v0.1.38) =================
    // Eksekusi prompt + lampiran ke chat Claude di WebView Space ini.
    // Alur: consumeApiPrompt (intent extra) -> maybeRunApiPrompt
    // (dipanggil tiap onPageFinished) -> diagnose -> attach (bila ada
    // file) -> isi teks -> kirim. Status tiap langkah ditulis ke file
    // api-prompt-<suffix>.json (filesDir internal, dibaca ApiServer
    // untuk /prompt-status). Selektor DOM Claude (ProseMirror +
    // aria-label) dicoba defensif: diagnose mengembalikan daftar
    // aria-label tombol di form composer, jadi log status memberi tahu
    // nama tombol attach yang sebenarnya bila selektor meleset.
    // HANYA atas perintah eksplisit per kirim (POST /prompt) - tidak
    // ada auto-kirim.

    private fun promptStatusFile(): java.io.File =
        java.io.File(filesDir, "api-prompt-$dataDirectorySuffix.json")

    private fun writePromptStatus(status: String, detail: String) {
        // Fase 7: JSON status di Rust (urutan kunci persis org.json).
        try {
            val json = RustBridge.nativeBridgeStatusJson(status, detail, System.currentTimeMillis())
            promptStatusFile().writeText(json)
        } catch (_: Exception) {
        }
    }


    private fun failPrompt(detail: String) {
        promptRunning = false
        pendingPromptText = null
        pendingPromptFiles = null
        writePromptStatus("failed", detail)
    }

    private fun consumeApiPrompt(intent: Intent) {
        val text = intent.getStringExtra(MainActivity.EXTRA_API_PROMPT_TEXT)
            ?: return
        intent.removeExtra(MainActivity.EXTRA_API_PROMPT_TEXT)
        val names = intent.getStringArrayListExtra(
            MainActivity.EXTRA_API_PROMPT_FILES
        )
        intent.removeExtra(MainActivity.EXTRA_API_PROMPT_FILES)
        val url = intent.getStringExtra(MainActivity.EXTRA_API_PROMPT_URL)
        intent.removeExtra(MainActivity.EXTRA_API_PROMPT_URL)
        val project = intent.getStringExtra(MainActivity.EXTRA_API_PROMPT_PROJECT)
        intent.removeExtra(MainActivity.EXTRA_API_PROMPT_PROJECT)
        // v0.1.56: JANGAN buang diam-diam nama file yang hilang di
        // tengah jalan (audit §6.3) — bila ada yang hilang antara
        // validasi POST /prompt dan eksekusi, gagal jujur dengan nama
        // file yang hilang; JANGAN kirim dengan lampiran lebih sedikit.
        val missing = names?.filter { n ->
            !java.io.File(FileStore.folderDir(this, "_inbox"), n).isFile
        } ?: emptyList()
        if (missing.isNotEmpty()) {
            writePromptStatus(
                "failed",
                "file lampiran tidak ketemu di _inbox: ${missing.joinToString(", ")}"
            )
            return
        }
        val files = names?.mapNotNull { n ->
            val f = java.io.File(FileStore.folderDir(this, "_inbox"), n)
            if (f.isFile) f else null
        } ?: emptyList()
        pendingPromptText = text
        pendingPromptFiles = files
        pendingPromptUrl = url
        pendingPromptProject = project
        promptProjectDone = false
        promptRunning = false
        promptChooserServed = false
        writePromptStatus("queued", "payload diterima Space $dataDirectorySuffix")
        if (url != null && currentUrl != url) {
            // Masuk ke halaman tujuan dulu (mis. Project Claude);
            // eksekusi jalan dari onPageFinished setelah halaman muat.
            if (::webView.isInitialized) webView.loadUrl(url)
        } else {
            maybeRunApiPrompt()
        }
    }

    private fun maybeRunApiPrompt() {
        val text = pendingPromptText ?: return
        if (promptRunning) return
        if (!::webView.isInitialized) return
        val host = try {
            android.net.Uri.parse(currentUrl).host
        } catch (_: Exception) {
            null
        }
        if (host == null) return
        if (host != "claude.ai") {
            failPrompt("bukan halaman Claude: $currentUrl")
            return
        }
        promptRunning = true
        // v0.1.40: prompt masuk Project - navigasi sendiri dari tombol
        // kiri atas (sidebar) ke Project.
        // v0.1.70: sesudah halaman Project kebuka, LANGSUNG diagnose
        // composer halaman Project (mengetik di situ memulai chat baru
        // DI DALAM project); tanpa klik "New chat" (tombol itu tidak
        // ada di halaman Project).
        if (pendingPromptProject != null && !promptProjectDone) {
            writePromptStatus("running", "menuju Project ${pendingPromptProject}")
            runPromptProject()
        } else {
            writePromptStatus("running", "mencari kolom chat Claude")
            runPromptDiagnose(5)
        }
    }

    /** v0.1.40 - navigasi ke Project Claude dari dalam Space.
     *  activity tidak tampil).
     *  Langkah: klik tombol kiri atas (sidebar) -> klik nama Project
     *  (by NAMA lewat sidebar — Project itu per-akun, tiap akun punya
     *  ID project sendiri, JANGAN hardcode URL project) -> tunggu URL
     *  /project/ (baca LIVE via JS, v0.1.70) -> diagnose composer
     *  halaman Project langsung.
     *  v0.1.80 (D2): cek dulu sidebar SUDAH terbuka (nama Project
     *  sudah kelihatan) — bila ya, langsung pilih Project tanpa klik
     *  toggle (toggle saat sidebar terbuka bisa menutupnya, dan
     *  tombolnya sering tidak ketemu); pencarian toggle diperluas
     *  ke button,[role="button"].
     *  Semua jalan di background (WebView tetap mengeksekusi meski
     */
    private fun promptProjectJs(project: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPromptProject(project) }
    }


    private fun runPromptProject() {
        if (pendingPromptText == null) return
        val want = pendingPromptProject ?: return runPromptDiagnose(5)
        val js = promptProjectJs(want)
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            when (clean) {
                "open" -> runPromptPickProject()
                "1" -> promptHandler.postDelayed({ runPromptPickProject() }, 1500)
                else -> failPrompt("tombol sidebar (kiri atas) tidak ketemu - tidak bisa masuk Project")
            }
        }
    }

    private fun promptPickProjectJs(project: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPromptPickProject(project) }
    }


    private fun runPromptPickProject() {
        val want = pendingPromptProject ?: return runPromptDiagnose(5)
        val js = promptPickProjectJs(want)
        webView.evaluateJavascript(js) { raw ->
            val picked = cleanJs(raw)
            if (picked.isBlank()) {
                failPrompt("Project '$want' tidak ketemu di sidebar (cek nama Project-nya)")
            } else {
                writePromptStatus("running", "Project dipilih: $picked")
                waitPromptProjectUrl(5)
            }
        }
    }

    private fun promptProjectUrlJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPromptProjectUrl() }
    }


    private fun waitPromptProjectUrl(triesLeft: Int) {
        if (pendingPromptText == null) return
        // v0.1.70 - baca URL LIVE via JS: currentUrl hanya update di
        // onPageStarted/onPageFinished, sedangkan navigasi sidebar
        // Claude itu SPA (pushState, tanpa full load) -> cache basi
        // dan wait ini tidak pernah melihat "/project/".
        val js = promptProjectUrlJs()
        webView.evaluateJavascript(js) { raw ->
            if (pendingPromptText == null) return@evaluateJavascript
            val liveUrl = cleanJs(raw)
            if (liveUrl.contains("/project/")) {
                // Composer halaman Project SUDAH ADA; mengetik di situ
                // memulai chat baru DI DALAM project — tidak perlu klik
                // "New chat" (tombol itu tidak ada di halaman Project).
                // Tandai selesai supaya onPageFinished berikutnya tidak
                // mengulang flow Project (penjaga maybeRunApiPrompt).
                promptProjectDone = true
                runPromptDiagnose(5)
            } else if (triesLeft <= 0) {
                failPrompt("halaman Project tidak kebuka (URL sekarang: $liveUrl)")
            } else {
                promptHandler.postDelayed({ waitPromptProjectUrl(triesLeft - 1) }, 2000)
            }
        }
    }

    /** Langkah 1: kolom chat (ProseMirror) ada? Balik "1|1|label,label"
     *  = composer ada | tombol kirim ada | aria-label tombol form.
     */
    private fun promptDiagnoseJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPromptDiagnose() }
    }


    // ================= ORKESTRATOR FASE 7 =================
    // Transisi packed Rust "next|arg|tries|delay|kind|flags|text"
    // (orchestrator.rs): keputusan langkah + pesan VERBATIM pindah ke
    // Rust; Kotlin di sini hanya menerapkan efek samping Android
    // (tulis status, Handler, tap, WebView) + memanggil langkah berikut.
    // Packed kosong HANYA bisa berarti JNI tidak menjawab — applier
    // gagal jujur (jangan diam/stuck tanpa status).
    private data class OrchTransition(
        val next: String, val arg: String, val tries: Int, val delay: Long,
        val kind: String, val flags: String, val text: String
    )

    private fun parseOrchTransition(packed: String): OrchTransition {
        val p = packed.split("|", limit = 7)
        return OrchTransition(
            p.getOrNull(0).orEmpty(),
            p.getOrNull(1).orEmpty(),
            p.getOrNull(2)?.toIntOrNull() ?: 0,
            p.getOrNull(3)?.toLongOrNull() ?: 0L,
            p.getOrNull(4).orEmpty(),
            p.getOrNull(5).orEmpty(),
            p.getOrNull(6).orEmpty()
        )
    }

    /** Terapkan flag efek-samping bidang dari transisi Rust.
     *  "load_home" + "direct_record" TIDAK di sini — ditangani
     *  applyTtsTransition pada titik yang tepat (sesudah tulis
     *  status, sebelum langkah berikut). Fase 8: pemetaan flag ->
     *  penugasan diputuskan Rust (browser_logic::apply_orch_flags),
     *  Kotlin hanya menerapkan penugasannya (state + efek
     *  removeCallbacks tetap milik Kotlin). */
    private fun applyOrchFlags(flags: String) {
        if (flags.isEmpty()) return
        val packed = rustOr({ "" }) { RustBridge.nativeBrowserApplyOrchFlags(flags) ?: "" }
        if (packed.isEmpty()) return
        for (a in packed.split(";")) {
            val parts = a.split("=", limit = 2)
            val k = parts.getOrNull(0).orEmpty()
            val v = parts.getOrNull(1).orEmpty()
            when (k) {
                "editor_found" -> { ttsEditorFound = true; ttsCreateAttempts = 0 }
                "cycles" -> ttsDiagnoseCycles++
                "clear_prompt" -> { promptRunning = false; pendingPromptText = null; pendingPromptFiles = null }
                "clear_studio" -> { studioRunning = false; pendingStudioAction = null }
                "clear_studio_upload" -> {
                    studioRunning = false; pendingStudioAction = null
                    pendingStudioFile = null; pendingStudioTitle = null
                    pendingStudioDescription = null; pendingStudioSchedule = null
                    studioUploadFileName = null
                }
                "select_clicked" -> studioSelectFilesClicked = true
                "empty_retried" -> studioDashboardEmptyRetried = true
                "run_reset" -> { ttsDownloadRetried = false; ttsDownloadInfo = ""; ttsDownloadCandidates = "" }
                "tts_done" -> {
                    ttsRunning = false; pendingTtsScript = null
                    ttsFallbackDeadlineMs = 0
                    ttsHandler.removeCallbacks(ttsWatchdogRunnable)
                }
                "download_retried" -> ttsDownloadRetried = true
                "style_attempt" -> v.toIntOrNull()?.let { ttsStyleAttempt = it }
            }
        }
    }

    /** Terapkan transisi prompt. True = transisi memutuskan (status
     *  ditulis / langkah berikut dijadwalkan); false = next
     *  "continue" (Kotlin lanjut — tidak dipakai keluarga prompt). */
    private fun applyPromptTransition(packed: String, occBefore: Int = 0, turnsBefore: Int = 0): Boolean {
        if (packed.isEmpty()) {
            failPrompt("transisi orkestrator gagal (JNI tidak menjawab)")
            return true
        }
        val t = parseOrchTransition(packed)
        if (t.next == "continue") return false
        applyOrchFlags(t.flags)
        when (t.kind) {
            "running" -> writePromptStatus("running", t.text)
            "sent" -> writePromptStatus("sent", t.text)
            "fail" -> failPrompt(t.text)
        }
        if (t.kind == "fail" || t.kind == "sent") return true
        if (t.next == "none" || t.next.isEmpty() || t.next == "done") return true
        val call: () -> Unit = when (t.next) {
            "attach" -> ::runPromptAttach
            "fill" -> ::runPromptFill
            "fill_verify" -> ::runPromptFillVerify
            "send" -> ::runPromptSend
            "diagnose" -> { { runPromptDiagnose(t.tries) } }
            "verify_send" -> { { runPromptVerifySend(t.tries, occBefore, turnsBefore) } }
            else -> { {} }
        }
        if (t.delay > 0) promptHandler.postDelayed({ call() }, t.delay) else call()
        return true
    }

    /** Terapkan transisi TTS. `voice`/`probe`/`attempt` = konteks
     *  langkah style; `tapX`/`tapY` = titik tap (CSS px x scale)
     *  untuk tap_create/tap_download. True = transisi memutuskan;
     *  false = next "continue"/"attempt_fill"/"menu_reopen"
     *  (langkah lanjut dengan logika bersarangnya sendiri). */
    private fun applyTtsTransition(
        packed: String,
        voice: String? = null,
        probe: String? = null,
        attempt: Int = 0,
        tapX: Float? = null,
        tapY: Float? = null
    ): Boolean {
        if (packed.isEmpty()) {
            failTts("transisi orkestrator gagal (JNI tidak menjawab)")
            return true
        }
        val t = parseOrchTransition(packed)
        if (t.next == "continue" || t.next == "attempt_fill" || t.next == "menu_reopen") {
            applyOrchFlags(t.flags)
            if (t.kind == "running") writeTtsStatus("running", t.text)
            return false
        }
        applyOrchFlags(t.flags)
        when (t.kind) {
            "running" -> writeTtsStatus("running", t.text)
            "done" -> writeTtsStatus("done", t.text)
            "fail" -> failTts(t.text)
        }
        if (t.kind == "fail") return true
        if (t.next == "none" || t.next.isEmpty() || t.next == "done") return true
        val flagSet = t.flags.split(",").toSet()
        if (flagSet.contains("load_home") && ::webView.isInitialized) {
            webView.loadUrl("https://aistudio.google.com/")
        }
        if (flagSet.contains("direct_record")) {
            ttsDirectRecordStarted = true
            startDirectRecord(ttsDirectRecordFileName(), manual = false)
        }
        when (t.next) {
            "tap_create" -> {
                if (tapX != null && tapY != null) ttsTapAt(tapX, tapY)
            }
            "tap_download" -> {
                if (tapX != null && tapY != null) ttsTapAt(tapX, tapY)
            }
            "script_after_sheet" -> {
                closeSpeakerSheet { closed ->
                    writeTtsStatus("running", "voice dipilih: ${t.arg} - sheet Speaker ${if (closed) "ditutup" else "tidak ketemu tombol tutupnya, lanjut"} - mengisi naskah")
                    ttsHandler.postDelayed({ runTtsScript() }, 800)
                }
                return true
            }
        }
        val call: () -> Unit = when (t.next) {
            "style" -> ::runTtsStyle
            "speaker" -> ::runTtsSpeaker
            "model_flow" -> ::runTtsAutoOpen
            "auto_open_panel" -> { { runTtsAutoOpenPanel(t.tries) } }
            "auto_open_picker" -> ::runTtsAutoOpenPicker
            "auto_open_pick" -> ::runTtsAutoOpenPick
            "auto_open_close" -> ::runTtsAutoOpenClose
            "create_dialog" -> ::runTtsCreateDialog
            "pick_model_card" -> ::runTtsPickModelCard
            "pick_model_entry" -> ::runTtsPickModelEntry
            "pick_speaker" -> ::runTtsPickSpeaker
            "diagnose" -> { { runTtsDiagnose(t.tries) } }
            "run" -> ::runTtsRun
            "wait_done" -> { { waitTtsDone(t.tries) } }
            "download" -> ::runTtsDownload
            "wait_file" -> { { waitTtsFile(t.tries) } }
            "wait_style_button" -> { { waitTtsStyleButton(t.tries, voice ?: "", attempt) } }
            "wait_style_field" -> { { waitTtsStyleField(t.tries, voice ?: "", probe ?: "", attempt) } }
            "verify_style" -> { { verifyTtsStyleClosed(voice ?: "", probe ?: "", attempt) } }
            "retry_style" -> { { retryTtsStyle(voice ?: "", probe ?: "", attempt) } }
            "style_retry" -> { { ensureStyleMenuOpen(voice ?: "", probe ?: "", t.tries) { waitTtsStyleField(10, voice ?: "", probe ?: "", t.tries) } } }
            "dump_inventory" -> { { runTtsDumpInventory(t.arg) } }
            "dump_menu" -> { { runTtsDumpMenu(t.arg) } }
            "dump_buttons" -> ::runTtsDumpButtons
            "dump_style" -> ::runTtsDumpStyle
            "tap_create" -> { { runTtsDiagnose(t.tries) } }
            "tap_download" -> { { waitTtsFile(t.tries) } }
            else -> { {} }
        }
        if (t.delay > 0) ttsHandler.postDelayed({ call() }, t.delay) else call()
        return true
    }

    /** Terapkan transisi Studio. `data` = objek JSON untuk status
     *  "done"; `title`/`tries`/`contentUrl`/`verifyJs`/`tapX`/`tapY`
     *  = konteks langkah. True = transisi memutuskan; false =
     *  next "continue"/"time12" (langkah lanjut bersarang). */
    private fun applyStudioTransition(
        packed: String,
        data: org.json.JSONObject? = null,
        title: String? = null,
        tries: Int = 0,
        contentUrl: String? = null,
        verifyJs: String? = null,
        tapX: Float? = null,
        tapY: Float? = null
    ): Boolean {
        if (packed.isEmpty()) {
            failStudio("transisi orkestrator gagal (JNI tidak menjawab)")
            return true
        }
        val t = parseOrchTransition(packed)
        if (t.next == "continue" || t.next == "time12") return false
        applyOrchFlags(t.flags)
        when (t.kind) {
            "running" -> writeStudioStatus("running", t.text)
            "done" -> writeStudioStatus("done", t.text, data)
            "fail" -> failStudio(t.text)
            "fail_evidence" -> failStudioWithEvidence(t.text)
        }
        if (t.kind == "fail" || t.kind == "fail_evidence") return true
        if (t.next == "none" || t.next.isEmpty() || t.next == "done") return true
        when (t.next) {
            "diag_dump_fail" -> {
                webView.evaluateJavascript(studioWaitDialogDiagJs()) { rawDiag ->
                    val diag = cleanJs(rawDiag).take(400)
                    webView.evaluateJavascript(studioDumpJs()) { rawDump ->
                        val dump = cleanJs(rawDump).take(300)
                        failStudio("dialog upload tidak kebuka sesudah file dipilih (chooser tersaji: ${if (t.arg == "1") "ya" else "tidak"}; $diag; $dump)")
                    }
                }
                return true
            }
            "dump_fail_create" -> {
                webView.evaluateJavascript(studioDumpJs()) { rawDump ->
                    val dump = cleanJs(rawDump).take(300)
                    failStudio("tombol Create tidak ketemu di Studio ($dump)")
                }
                return true
            }
            "dashboard_empty" -> {
                finishStudioDashboardEmpty(t.arg)
                return true
            }
            "open_create_menu" -> {
                studioOpenCreateMenu()
                return true
            }
            "click_then_verify_next" -> {
                val step = t.arg
                val labels = org.json.JSONArray(listOf("next", "berikutnya")).toString()
                studioClickThenVerify(labels, verifyJs ?: "", true, false, {
                    writeStudioStatus("running", "masuk langkah $step")
                    val after = rustOr({ "visibility_run" }) { RustBridge.nativeOrchStudioNextAfterClick(step) }
                    when (after) {
                        "checks" -> runStudioNext("checks")
                        "visibility" -> runStudioNext("visibility")
                        else -> runStudioVisibility()
                    }
                }, {
                    failStudio("tombol Next tidak membawa ke langkah $step")
                })
                return true
            }
            "tap_select_files" -> {
                if (tapX != null && tapY != null) studioTapAt(tapX, tapY)
            }
            "load_content_url" -> {
                if (contentUrl != null) webView.loadUrl(contentUrl)
                studioHandler.postDelayed({ runStudioVerifyUploadCheck(title ?: "", tries) }, t.delay)
                return true
            }
            "go_content" -> {
                runStudioGoContent({ runStudioVerifyUploadCheck(title ?: "", tries) })
                return true
            }
        }
        val call: () -> Unit = when (t.next) {
            "dashboard" -> { { runStudioDashboard(t.tries) } }
            "videos" -> { { runStudioVideos(t.tries) } }
            "upload_diagnose" -> { { runStudioUploadDiagnose(t.tries) } }
            "wait_dialog" -> { { runStudioWaitDialog(t.tries) } }
            "fill_title" -> ::runStudioFillTitle
            "fill_description" -> ::runStudioFillDescription
            "pick_audience" -> ::runStudioPickAudience
            "processing" -> { { waitStudioProcessing(t.tries) } }
            "next_step" -> { { runStudioNext(t.arg) } }
            "next_enabled" -> { { waitStudioNextEnabled(t.arg, verifyJs ?: "", t.tries) } }
            "click_select_files" -> { { runStudioClickSelectFiles(t.tries) } }
            "tap_select_files" -> { { runStudioWaitDialog(tries) } }
            "verify_upload_check" -> { { runStudioVerifyUploadCheck(title ?: "", t.tries) } }
            "check" -> { { runStudioVerifyUploadCheck(title ?: "", tries) } }
            "fill_schedule" -> ::runStudioFillSchedule
            "click_publish" -> ::runStudioClickPublish
            "visibility" -> ::runStudioVisibility
            else -> { {} }
        }
        if (t.delay > 0) studioHandler.postDelayed({ call() }, t.delay) else call()
        return true
    }

    private fun runPromptDiagnose(triesLeft: Int) {
        if (pendingPromptText == null) return
        val js = promptDiagnoseJs()
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 4: keputusan diagnose composer di Rust
            // ("keputusan\nlabel-tombol").
            val (decision, labels) = try {
                val packed = RustBridge.nativeExecutorPromptDiagnoseDecision(clean, triesLeft.toLong())
                val p = packed.split("\n", limit = 2)
                p.getOrNull(0).orEmpty() to p.getOrNull(1).orEmpty()
            } catch (_: Throwable) {
                "" to ""
            }
            // Fase 7: keputusan diagnose composer di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchPromptDiagnose(decision, labels, !pendingPromptFiles.isNullOrEmpty(), triesLeft.toLong()) }
            applyPromptTransition(t)

        }
    }

    /** Langkah 2 (bila ada file): ketuk tombol attach, tunggu chooser
     *  disodori file, tunggu 3 dtk, cek chip lampiran muncul.
     *  v0.1.70 - MENU ATTACH: di composer halaman Project, klik attach
     *  membuka MENU ("Upload from device" / "Unggah dari perangkat"),
     *  bukan chooser langsung. Menu bisa juga sudah terbuka dari
     *  percobaan sebelumnya -> cek item menu DULU sebelum ketuk attach
     *  (ketuk attach saat menu terbuka malah menutup menu). Pencarian
     *  item menu by teks + visibility, BUKAN koordinat (posisi menu
     *  mengikuti tinggi composer).
     *  v0.1.80 - TAP BENERAN (bukan klik JS): klik JS .click() TIDAK
     *  memicu <input type=file> Claude — akar "pemilih file tidak
     *  muncul" (lihat clickAttachMenuItem / clickAttachButton). */
    private fun runPromptAttach() {
        val files = pendingPromptFiles ?: emptyList()
        promptChooserServed = false
        writePromptStatus("running", "mencari item menu unduh (${files.size} file)")
        clickAttachMenuItem { clicked ->
            if (pendingPromptText == null) return@clickAttachMenuItem
            if (clicked) {
                waitPromptChooser(20)
            } else {
                clickAttachButton()
            }
        }
    }

    /** v0.1.70 - cari item menu "Upload from device" / "Unggah dari
     *  DOM) menang. Callback true = diketuk (rect ketemu).
     *  perangkat" yang TERLIHAT lalu klik; callback true = diklik.
     *  Bila beberapa elemen cocok (induk + anak), ambil yang
     *  TERAKHIR di urutan DOM = yang paling dalam/spesifik.
     *  v0.1.80 - TAP BENERAN: JS hanya mengembalikan pusat rect
     *  elemen terlihat (vis() gaya Studio: offsetParent + rect di
     *  viewport + computed visibility/display/opacity — offsetParent
     *  saja meloloskan elemen tersembunyi/duplikat), Kotlin mengetuk
     *  titik itu via studioTapAt (dispatchTouchEvent DOWN+UP, pola
     *  ttsTapAt/studioTapAt). Label exact didahulukan atas contains;
     *  di antara yang sejenis, yang TERDALAM (paling akhir di urutan
     */
    private fun promptAttachMenuItemJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPromptAttachMenuItem() }
    }


    private fun clickAttachMenuItem(onDone: (Boolean) -> Unit) {
        val js = promptAttachMenuItemJs()
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            val parts = clean.split("|")
            val x = parts.getOrNull(0)?.toFloatOrNull()
            val y = parts.getOrNull(1)?.toFloatOrNull()
            if (parts.size < 4 || x == null || y == null) {
                onDone(false)
                return@evaluateJavascript
            }
            val tag = parts[2]
            val label = parts[3]
            writePromptStatus("running", "item menu unduh diketuk: $label ($tag) @$x,$y")
            studioTapAt(x, y)
            onDone(true)
        }
    }

    /** Ketuk tombol attach (perilaku lama), lalu tunggu ~1,5 dtk dan
     *  attach Claude dengan andal (pelajaran v0.1.76).
     *  coba lagi item menu — bila menu muncul, ketuk; bila tidak ada
     *  menu (chooser langsung terbuka, seperti di chat biasa),
     *  langsung tunggu chooser.
     *  v0.1.80 - TAP BENERAN: JS hanya mengembalikan pusat rect
     *  tombol attach yang terlihat (vis() gaya Studio), Kotlin
     *  mengetuk via studioTapAt. Klik JS .click() tidak memicu menu
     */
    private fun promptAttachButtonJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPromptAttachButton() }
    }


    private fun clickAttachButton() {
        val js = promptAttachButtonJs()
        writePromptStatus("running", "mencari tombol attach (${pendingPromptFiles?.size ?: 0} file)")
        webView.evaluateJavascript(js) { raw ->
            if (pendingPromptText == null) return@evaluateJavascript
            val clean = cleanJs(raw)
            val parts = clean.split("|")
            val x = parts.getOrNull(0)?.toFloatOrNull()
            val y = parts.getOrNull(1)?.toFloatOrNull()
            val label = if (parts.size > 2) parts.drop(2).joinToString("|") else ""
            if (x == null || y == null || label.isBlank()) {
                failPrompt("tombol attach Claude tidak ketemu - cek /prompt-status tombol")
                return@evaluateJavascript
            }
            writePromptStatus("running", "tombol attach diketuk: $label @$x,$y")
            studioTapAt(x, y)
            promptHandler.postDelayed({
                clickAttachMenuItem {
                    if (pendingPromptText == null) return@clickAttachMenuItem
                    waitPromptChooser(20)
                }
            }, 1500)
        }
    }

    private fun waitPromptChooser(triesLeft: Int) {
        if (promptChooserServed) {
            promptHandler.postDelayed({ runPromptCheckAttached() }, 3000)
            return
        }
        if (triesLeft <= 0) {
            failPrompt("tombol attach diklik tapi pemilih file tidak muncul")
            return
        }
        promptHandler.postDelayed({ waitPromptChooser(triesLeft - 1) }, 500)
    }

    private fun promptCheckAttachedJs(namesJson: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPromptCheckAttached(namesJson) }
    }


    private fun runPromptCheckAttached() {
        val files = pendingPromptFiles ?: emptyList()
        val namesJson = org.json.JSONArray(files.map { it.name }).toString()
        val js = promptCheckAttachedJs(namesJson)
        webView.evaluateJavascript(js) { raw ->
            val found = cleanJs(raw)
            val n = if (found.isBlank()) 0 else found.split(",").size
            if (n >= files.size) {
                writePromptStatus("running", "lampiran muncul: $found")
                runPromptFill()
            } else {
                failPrompt("lampiran tidak muncul semua ($found dari ${files.size})")
            }
        }
    }

    /** Langkah 3: isi teks prompt ke kolom chat (insertText).
     *  (isi kolom, 80 karakter pertama).
     *  v0.1.61 - KOLOM DIBERSIHKAN DULU: isi lama dibaca sebelum isi
     *  baru. Kosong -> langsung isi. Sama persis dengan teks pending
     *  (sisa percobaan sebelumnya) -> hapus dulu (select-all +
     *  delete, fallback textContent='' + event input) lalu isi.
     *  Berisi teks LAIN -> gagal jujur "kolom chat berisi teks lain"
     *  + 80 karakter pertama — teks itu TIDAK disentuh dan TIDAK
     *  dikirim (insertText tanpa clear sebelumnya menempelkan teks
     *  baru ke sisa lama).
     *  v0.1.67 - ISI DIBERITAHUKAN KE FRAMEWORK (OPT-1):
     *  execCommand telanjang tidak memberitahu model ProseMirror
     *  Claude bahwa teks berubah — DOM berisi teks tapi tombol Send
     *  tetap nonaktif ("tombol kirim nonaktif"). Pola ttsFillJs:
     *  execCommand dulu; bila isi sesudahnya != teks yang diminta,
     *  fallback textContent + InputEvent('input',
     *  inputType:'insertText') + Event('input') + Event('change'),
     *  lalu isi ulang tertunda 300 ms bila framework menghapus
     *  nilainya. Verifikasi sesudah clear: clear yang gagal (isi
     *  lama masih ada) -> gagal jujur, jangan lanjut isi. Verifikasi
     *  akhir (runPromptFillVerify, 500 ms sesudah isi): innerText
     *  (normalisasi) HARUS == teks yang diminta DAN tombol Send ada
     *  dan tidak disabled — bila tidak, gagal jujur dengan bukti
     */
    private fun promptFillJs(text: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPromptFill(text) }
    }


    

    

    

    

    

    private fun runPromptFill() {
        val text = pendingPromptText ?: return
        val js = promptFillJs(text)
        writePromptStatus("running", "mengisi teks prompt")
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 4: klasifikasi hasil isi di Rust ("kode\ndetail").
            val (code, detail) = try {
                val packed = RustBridge.nativeExecutorClassifyPromptFill(clean)
                val p = packed.split("\n", limit = 2)
                p.getOrNull(0).orEmpty() to p.getOrNull(1).orEmpty()
            } catch (_: Throwable) {
                "" to ""
            }
            // Fase 7: klasifikasi hasil isi di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchPromptFill(code, detail) }
            applyPromptTransition(t)

        }
    }

    /** Langkah 3b (v0.1.67, OPT-1): verifikasi akhir isi kolom
     *  lanjut ke runPromptSend.
     *  sesudah jeda isi-ulang 300 ms — innerText (normalisasi)
     *  HARUS sama persis dengan teks pending DAN tombol Send ada
     *  dan tidak disabled. Gagal -> failPrompt jujur dengan bukti
     *  (isi kolom 80 karakter pertama / keadaan tombol), JANGAN
     */
    private fun promptFillVerifyJs(text: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPromptFillVerify(text) }
    }


    private fun runPromptFillVerify() {
        val text = pendingPromptText ?: return
        val js = promptFillVerifyJs(text)
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 4: klasifikasi hasil verifikasi isi di Rust
            // ("kode\ndetail").
            val (code, detail) = try {
                val packed = RustBridge.nativeExecutorClassifyPromptFillVerify(clean)
                val p = packed.split("\n", limit = 2)
                p.getOrNull(0).orEmpty() to p.getOrNull(1).orEmpty()
            } catch (_: Throwable) {
                "" to ""
            }
            // Fase 7: klasifikasi hasil verifikasi isi di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchPromptFillVerify(code, detail) }
            applyPromptTransition(t)

        }
    }

    /** Langkah 4: klik tombol kirim. v0.1.61 - klik SAJA bukan bukti
     *  lagi lolos sebagai "sent" (false positive).
     *  terkirim: sesudah klik, verifikasi lewat runPromptVerifySend
     *  (~10 dtk) sebelum menulis status "sent". Tombol kirim tidak
     *  ada karena Claude sedang menjawab (tombol berubah jadi Stop)
     *  -> gagal jujur "Claude sedang menjawab" (teks tetap di kolom
     *  chat — percobaan berikut akan menolaknya lewat aturan
     *  runPromptFill, bukan menimpanya diam-diam).
     *  v0.1.67 - SIDIK JARI SEBELUM KLIK (OPT-2): sebelum klik,
     *  hitung kemunculan teks prompt di body + jumlah elemen
     *  user-turn ([data-testid="user-message"]) — dikirim ke
     *  runPromptVerifySend sebagai baseline; verifikasi mewajibkan
     *  angka itu BERTAMBAH, supaya teks basi di pesan Claude
     *  sendiri ("tulis 'continue last checkpoint' lagi") tidak
     */
    private fun promptSendJs(text: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPromptSend(text) }
    }


    private fun runPromptSend() {
        val text = pendingPromptText ?: return
        val js = promptSendJs(text)
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 4: klasifikasi hasil klik kirim di Rust
            // ("kode|occ|turns" sidik jari OPT-2).
            val (code, occBefore, turnsBefore) = try {
                val packed = RustBridge.nativeExecutorClassifyPromptSend(clean)
                val p = packed.split("|")
                Triple(
                    p.getOrNull(0).orEmpty(),
                    p.getOrNull(1)?.toIntOrNull() ?: 0,
                    p.getOrNull(2)?.toIntOrNull() ?: 0
                )
            } catch (_: Throwable) {
                Triple("", 0, 0)
            }
            // Fase 7: klasifikasi hasil klik kirim di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchPromptSend(code) }
            applyPromptTransition(t, occBefore, turnsBefore)

        }
    }

    /** Langkah 4b: verifikasi kirim beneran (v0.1.61) — pesan
     *  di pesan Claude sendiri) tidak lagi cukup sebagai bukti.
     *  dianggap terkirim hanya bila kolom chat sudah kosong DAN
     *  (teks tampil sebagai pesan user ATAU Claude mulai menjawab
     *  — tombol Stop ada). Poll 5x2 dtk (~10 dtk). Kolom masih berisi
     *  teks sesudah 10 dtk -> gagal "pesan tidak terkirim (masih di
     *  kolom chat)"; kolom kosong tapi tidak terverifikasi -> gagal
     *  "pesan tidak terverifikasi terkirim". Status "sent" TIDAK
     *  PERNAH ditulis sebelum verifikasi ini lolos.
     *  v0.1.67 - SIDIK JARI HARUS BERTAMBAH (OPT-2): selain gerbang
     *  di atas, jumlah kemunculan teks prompt di body ATAU jumlah
     *  elemen user-turn HARUS lebih besar dari baseline yang
     *  ditangkap runPromptSend SEBELUM klik — teks prompt yang
     *  sudah ada di halaman (mis. frasa "continue last checkpoint"
     */
    private fun promptVerifySendJs(text: String, occBefore: Int, turnsBefore: Int): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorPromptVerifySend(text, occBefore.toLong(), turnsBefore.toLong()) }
    }


    private fun runPromptVerifySend(triesLeft: Int, occBefore: Int = 0, turnsBefore: Int = 0) {
        val text = pendingPromptText ?: return
        val js = promptVerifySendJs(text, occBefore, turnsBefore)
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 4: keputusan verifikasi kirim di Rust.
            val decision = rustOr({ "" }) { RustBridge.nativeExecutorPromptVerifySendDecision(clean, triesLeft.toLong()) }
            // Fase 7: keputusan verifikasi kirim di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchPromptVerifySend(decision, triesLeft.toLong()) }
            applyPromptTransition(t, occBefore, turnsBefore)

        }
    }
    // ================= AKHIR PROMPT API =================


    // ================= TTS API (v0.1.39) =================
    // Generate VO di AI Studio (Space 7) dari naskah: pilih model
    // starred (bila diminta) -> isi format suara -> isi naskah ->
    // Run -> tunggu selesai -> klik unduh (blob trap menyimpan wav
    // ke folder aistudio). Alur sama seperti PROMPT API: payload
    // lewat intent extra, status ke api-tts-<suffix>.json.
    // Halaman TTS AI Studio bisa ber-URL root "/" (lihat
    // AiStudioActivity) — jadi eksekutor TIDAK mensyaratkan path
    // tertentu, hanya host aistudio.google.com + ada kolom naskah.
    // Selektor DOM AI Studio defensif; diagnose mengembalikan daftar
    // textarea + tombol supaya log status memberi tahu nama kontrol
    // yang sebenarnya bila selektor meleset. HANYA atas perintah
    // eksplisit per generate (POST /tts) - tidak ada auto-generate.

    private fun ttsStatusFile(): java.io.File =
        java.io.File(filesDir, "api-tts-$dataDirectorySuffix.json")

    private fun writeTtsStatus(status: String, detail: String) {
        // Fase 7: JSON status di Rust (urutan kunci persis org.json).
        try {
            val json = RustBridge.nativeBridgeStatusJson(status, detail, System.currentTimeMillis())
            ttsStatusFile().writeText(json)
        } catch (_: Exception) {
        }
    }


    private fun failTts(detail: String) {
        ttsRunning = false
        pendingTtsScript = null
        pendingTtsSpeaker = null
        // v0.1.81: matikan watchdog + tenggat fallback saat run berakhir.
        ttsFallbackDeadlineMs = 0
        ttsHandler.removeCallbacks(ttsWatchdogRunnable)
        writeTtsStatus("failed", detail)
    }

    private fun consumeApiTts(intent: Intent) {
        val script = intent.getStringExtra(MainActivity.EXTRA_API_TTS_SCRIPT)
            ?: return
        intent.removeExtra(MainActivity.EXTRA_API_TTS_SCRIPT)
        val voice = intent.getStringExtra(MainActivity.EXTRA_API_TTS_VOICE)
        intent.removeExtra(MainActivity.EXTRA_API_TTS_VOICE)
        val model = intent.getStringExtra(MainActivity.EXTRA_API_TTS_MODEL)
        intent.removeExtra(MainActivity.EXTRA_API_TTS_MODEL)
        val url = intent.getStringExtra(MainActivity.EXTRA_API_TTS_URL)
        intent.removeExtra(MainActivity.EXTRA_API_TTS_URL)
        val speaker = intent.getStringExtra(MainActivity.EXTRA_API_TTS_SPEAKER)
        intent.removeExtra(MainActivity.EXTRA_API_TTS_SPEAKER)
        pendingTtsScript = script
        pendingTtsVoice = voice
        pendingTtsModel = model
        pendingTtsUrl = url
        pendingTtsSpeaker = speaker
        ttsRunning = false
        writeTtsStatus("queued", "payload TTS diterima Space $dataDirectorySuffix")
        if (url != null && currentUrl != url) {
            if (::webView.isInitialized) webView.loadUrl(url)
        } else {
            maybeRunApiTts()
        }
    }

    private fun maybeRunApiTts() {
        if (pendingTtsScript == null) return
        if (ttsRunning) return
        if (!::webView.isInitialized) return
        val host = try {
            android.net.Uri.parse(currentUrl).host
        } catch (_: Exception) {
            null
        }
        if (host == null) return
        if (host != "aistudio.google.com") {
            failTts("bukan halaman AI Studio: $currentUrl")
            return
        }
        ttsRunning = true
        // v0.1.81 (A3): mulai anggaran watchdog anti-stall.
        ttsStartMs = System.currentTimeMillis()
        ttsEditorFound = false
        ttsCreateAttempts = 0
        ttsWatchdogFired = false
        ttsFallbackDeadlineMs = 0
        // v0.1.83: reset hitung siklus diagnose + flag rekam langsung.
        ttsDirectRecordStarted = false
        ttsDiagnoseCycles = 0
        ttsHandler.removeCallbacks(ttsWatchdogRunnable)
        ttsHandler.postDelayed(ttsWatchdogRunnable, 60000)
        writeTtsStatus("running", "mencari halaman TTS AI Studio")
        runTtsDiagnose(5)
    }

    /** Langkah 1 (v0.1.41): kenali halaman AI Studio.
     *  (SPA lambat) -> retry terus sampai watchdog habis.
     *  Balik "ta|run|dl|model|speaker|create|taLabels|btnLabels|path|hrs":
     *  ta = kolom isian terlihat, speaker = ada dropdown
     *  "Speaker 1" (editor dialog TTS), create = ada tombol
     *  "Create new dialog" (halaman utama TTS), path =
     *  location.pathname (bukti halaman /docs), hrs = tombol Run
     *  settings TERLIHAT (bukti halaman Playground lama).
     *  Keputusan: editor -> Style; ada Create -> klik itu;
     *  selain itu -> v0.1.83 (A1/A2): alur model HANYA bila hrs=1
     *  (Playground lama terbukti); bila di /docs atau di luar
     *  halaman TTS -> navigasi pulang ke beranda lalu diagnose
     *  ulang; bila di generate-speech tapi kartu belum ke-render
     */
    private fun ttsDiagnoseJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsDiagnose() }
    }


    

    private fun runTtsDiagnose(triesLeft: Int) {
        if (pendingTtsScript == null) return
        if (checkTtsWatchdog()) return
        val js = ttsDiagnoseJs()
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 4: keputusan diagnose TTS di Rust (JSON).
            val (decision, taLabels, modelText, urlPath) = try {
                val json = RustBridge.nativeExecutorTtsDiagnoseDecision(clean, triesLeft.toLong())
                val obj = org.json.JSONObject(json)
                val mt = obj.optString("modelText")
                if (mt.isNotBlank()) ttsActiveModel = mt
                listOf(obj.optString("decision"), obj.optString("taLabels"), mt, obj.optString("urlPath"))
            } catch (_: Throwable) {
                listOf("", "", "", "")
            }
            // Fase 7: keputusan diagnose TTS di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsDiagnose(decision, taLabels, modelText, urlPath, triesLeft.toLong(), ttsDiagnoseCycles.toLong()) }
            applyTtsTransition(t)

        }
    }

    /** v0.1.41 - ALUR MODEL ASLI:
     *  ini khusus Playground lama, bukan jalan buntu UI baru.
     *  1) klik tombol Run settings (ikon slider, kanan atas) ->
     *  2) klik kartu model aktif -> 3) tab Starred -> klik entri
     *  model TTS -> 4) klik "Create new dialog" -> diagnose ulang.
     *  Hamburger kiri ("Open navigation menu") TIDAK dipakai:
     *  menunya tidak berisi entri TTS.
     *  v0.1.83 (A1): HANYA dipanggil bila runTtsDiagnose sudah
     *  membuktikan tombol Run settings TERLIHAT (hrs=1) — alur
     */
    private fun ttsModelFlowJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsModelFlow() }
    }


    private fun runTtsModelFlow() {
        if (pendingTtsScript == null) return
        if (checkTtsWatchdog()) return
        val js = ttsModelFlowJs()
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 7: keputusan alur model di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsModelFlow(clean) }
            if (!applyTtsTransition(t)) {
                runTtsDumpInventory("tombol Run settings tidak ketemu")
            }
        }
    }

    /** Langkah 2: klik kartu model aktif di panel Run settings.
     *  teksnya mengandung nama/id itu.
     *  Kartu berisi nama model (mis. "Gemini 4 Hydrogen") + id
     *  (mis. "gemini-4-hydrogen") - klik elemen terdalam yang
     */
    private fun ttsPickModelCardJs(model: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsPickModelCard(model) }
    }


    private fun runTtsPickModelCard() {
        if (pendingTtsScript == null) return
        if (checkTtsWatchdog()) return
        val js = ttsPickModelCardJs(ttsActiveModel)
        webView.evaluateJavascript(js) { raw ->
            val picked = cleanJs(raw)
            // Fase 7: keputusan kartu model di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsPickModelCard(picked) }
            if (!applyTtsTransition(t)) {
                writeTtsStatus("running", "kartu model dibuka: $picked - memilih model TTS")
                ttsHandler.postDelayed({ runTtsPickModelEntry() }, 2000)
            }
        }
    }

    /** Langkah 3: di Model selection, tab Starred dulu, lalu klik
     *  entri model TTS (default "Gemini 3.8 Flash Lite TTS").
     */
    private fun ttsPickModelEntryJs(model: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsPickModelEntry(model) }
    }


    private fun runTtsPickModelEntry() {
        if (pendingTtsScript == null) return
        if (checkTtsWatchdog()) return
        val want = pendingTtsModel ?: "Gemini 3.8 Flash Lite TTS"
        val js = ttsPickModelEntryJs(want)
        // Beri waktu tab Starred tampil sebelum klik entri.
        ttsHandler.postDelayed({
            webView.evaluateJavascript(js) { raw ->
                val picked = cleanJs(raw)
                // Fase 7: keputusan entri model di Rust (orchestrator).
                val t = rustOr({ "" }) { RustBridge.nativeOrchTtsPickModelEntry(picked, want) }
                if (!applyTtsTransition(t)) {
                    writeTtsStatus("running", "model TTS dipilih: $picked - membuka dialog baru")
                    ttsHandler.postDelayed({ runTtsCreateDialog() }, 2000)
                }
            }
        }, 1000)
    }

    /** v0.1.87 - PINTU MASUK AUTO-OPEN DIALOG TTS SLOT 7.
     *  Dipanggil saat diagnose bilang "model_flow" (editor belum
     *  kebuka, kartu "Create new dialog" tidak ada, tombol Run
     *  settings terbukti terlihat). HANYA slot 7 (suffix
     *  "aistudio"); slot lain tetap alur model lama (klik JS di
     *  runTtsModelFlow). Bila editor SUDAH kebuka, diagnose
     *  mengembalikan "editor" dan fungsi ini tidak pernah dipanggil
     *  — tidak ada tap apa pun di jalur itu. */
    private fun runTtsAutoOpen() {
        if (pendingTtsScript == null) return
        if (checkTtsWatchdog()) return
        if (dataDirectorySuffix != "aistudio") {
            runTtsModelFlow()
            return
        }
        runAdapterStep("aistudio", "auto_open", "panel", 0)
    }

    /** v0.1.87 - AUTO-OPEN DIALOG TTS LEWAT TOMBOL KANAN ATAS.
     *  Alur model lama (v0.1.41) klik tombol Run settings + kartu
     *  model + entri model lewat JS .click() — klik sintetis itu
     *  tidak membuka panel di UI baru, jadi alur mentok di "kartu
     *  model tidak ketemu". Koreksi Sendy 7 Des: JANGAN hamburger
     *  kiri atas; ketuk beneran tombol Run settings (ikon 3 garis
     *  datar / tune, pojok kanan atas).
     *  Fase B (OpenCLI): langkah-langkahnya dideklarasikan di
     *  registry adapter Rust (`profile-core/src/adapter.rs`,
     *  adapter "aistudio", perintah "auto_open") — koordinat,
     *  jeda, probe, dan decide ada di sana; Kotlin di bawah ini
     *  HANYA tap + Handler + probe. Koordinat TERVERIFIKASI LIVE
     *  7 Des 21:01 (layar 1080x2460, piksel perangkat — langsung
     *  ke ttsTapAt TANPA kali scale, berbeda dengan rect CSS dari
     *  DOM): Run settings (1010,355), kartu model (690,595),
     *  entri "Gemini 3.8 Flash Lite TTS" (400,1010), tutup panel
     *  X (~1000,355). Kartu "Create new dialog" (340,1305) sudah
     *  dipakai runTtsCreateDialog.
     *  JEBAKAN: bila drawer kiri kebuka, tap (1010,355) kena scrim
     *  dan CUMA nutup drawer — panel tidak kebuka. Karena itu tiap
     *  tap DIVERIFIKASI lewat probe halaman (Rust, baca saja),
     *  dan tap diulang maks 2x. Tiap langkah gagal sesudah
     *  percobaan wajar -> ABORT lewat dump_inventory (failTts),
     *  jangan tap buta lanjut. */

    /** Fase B (OpenCLI) — pelaksana generik satu langkah adapter.
     *  Definisi langkah (tap, jeda, probe, decide, langkah berikut)
     *  dibaca dari registry Rust (`adapter.rs`); Kotlin HANYA tap +
     *  Handler + probe. Format packed:
     *  `kind|tapX|tapY|delayMs|probeId|decideId|nextStep|attemptsDelta`
     *  (decideId dibaca Rust saat decide, Kotlin tidak memakainya).
     *  Langkah "probe": tap -> jeda -> probe JS ->
     *  `nativeAdapterDecide` -> `applyTtsTransition`. Langkah
     *  "next": tap -> jeda -> langkah berikut (atau "create_dialog"
     *  = keluar adapter ke alur lama). Langkah tidak dikenal /
     *  native gagal -> abort dump_inventory, jangan tap buta. */
    private fun runAdapterStep(adapterId: String, command: String, stepId: String, attempts: Int) {
        if (pendingTtsScript == null) return
        if (checkTtsWatchdog()) return
        val def = rustOr({ null }) { RustBridge.nativeAdapterStep(adapterId, command, stepId) } ?: run {
            runTtsDumpInventory("adapter $adapterId/$command langkah '$stepId' tidak dikenal")
            return
        }
        val p = def.split("|")
        val kind = p.getOrNull(0) ?: ""
        val tapX = p.getOrNull(1)?.toFloatOrNull()
        val tapY = p.getOrNull(2)?.toFloatOrNull()
        val delay = p.getOrNull(3)?.toLongOrNull() ?: 1200L
        val probeId = p.getOrNull(4) ?: ""
        val nextStep = p.getOrNull(6) ?: ""
        val attemptsDelta = p.getOrNull(7)?.toIntOrNull() ?: 0
        if (tapX != null && tapY != null) ttsTapAt(tapX, tapY)
        ttsHandler.postDelayed({
            if (pendingTtsScript == null) return@postDelayed
            if (checkTtsWatchdog()) return@postDelayed
            when (kind) {
                "probe" -> {
                    val js = when (probeId) {
                        "panel" -> ttsAutoOpenPanelJs()
                        "picker" -> ttsAutoOpenPickerJs()
                        else -> ""
                    }
                    webView.evaluateJavascript(js) { raw ->
                        val clean = cleanJs(raw)
                        val t = rustOr({ "" }) { RustBridge.nativeAdapterDecide(adapterId, command, stepId, clean, (attempts + attemptsDelta).toLong()) }
                        applyTtsTransition(t)
                    }
                }
                "next" -> when (nextStep) {
                    "create_dialog" -> runTtsCreateDialog()
                    "" -> runTtsDumpInventory("adapter $adapterId/$command langkah '$stepId' tanpa langkah berikut")
                    else -> runAdapterStep(adapterId, command, nextStep, attempts)
                }
                else -> runTtsDumpInventory("adapter $adapterId/$command langkah '$stepId' jenis '$kind' tidak dikenal")
            }
        }, delay)
    }

    /** Probe v0.1.87: panel Run settings kebuka + id model aktif
     *  ('closed' / 'open|<id>'). */
    private fun ttsAutoOpenPanelJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsAutoOpenPanel() }
    }

    /** Probe v0.1.87: Model selection kebuka + tab Starred ('1'/'0'). */
    private fun ttsAutoOpenPickerJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsAutoOpenPicker() }
    }

    /** Langkah B (v0.1.87, Fase B: adapter "aistudio"/"auto_open"/
     *  "panel"): ketuk beneran tombol Run settings, lalu verifikasi
     *  panel kebuka + baca model aktif. `tapsDone` = ketuk yang
     *  sudah dilakukan sebelum panggilan ini (0 = pertama). */
    private fun runTtsAutoOpenPanel(tapsDone: Int) {
        runAdapterStep("aistudio", "auto_open", "panel", tapsDone)
    }

    /** Langkah C (v0.1.87, Fase B: adapter "aistudio"/"auto_open"/
     *  "picker"): ketuk beneran kartu model di panel Run settings,
     *  lalu verifikasi Model selection kebuka + tab Starred. */
    private fun runTtsAutoOpenPicker() {
        runAdapterStep("aistudio", "auto_open", "picker", 0)
    }

    /** Langkah D (v0.1.87, Fase B: adapter "aistudio"/"auto_open"/
     *  "pick" -> "pick_verify"): ketuk beneran entri "Gemini 3.8
     *  Flash Lite TTS" di tab Starred; sesudah ketuk, picker +
     *  panel ketutup sendiri — verifikasi = buka lagi panel Run
     *  settings lalu baca kartu modelnya (harus Flash Lite TTS). */
    private fun runTtsAutoOpenPick() {
        runAdapterStep("aistudio", "auto_open", "pick", 0)
    }

    /** Langkah E (v0.1.87, Fase B: adapter "aistudio"/"auto_open"/
     *  "close"): tutup panel Run settings, lalu lanjut ke kartu
     *  "Create new dialog" (langkah lama yang sudah terbukti: tap
     *  beneran di rect live + verifikasi editor lewat diagnose ulang). */
    private fun runTtsAutoOpenClose() {
        runAdapterStep("aistudio", "auto_open", "close", 0)
    }

    /** Langkah 4 (v0.1.81): KETUK BENERAN kartu "Create new dialog",
     *  runTtsDownload). Maks 3 ketuk; sesudah itu fail dengan dump.
     *  lalu diagnose ulang (editor dialog harus muncul: ada
     *  "Speaker 1" + kolom). Klik JS .click() TIDAK menavigasi kartu
     *  ini (kelas yang sama dengan attach prompt v0.1.80 — tap ADB
     *  manual 24 Nov membuktikan tap beneran yang membuka dialog).
     *  JS hanya mengembalikan pusat rect elemen TERLIHAT (vis() gaya
     *  Studio); Kotlin mengetuk via ttsTapAt yang sudah ada
     *  (dispatchTouchEvent DOWN+UP 120 ms, kali webView.scale seperti
     */
    private fun ttsCreateDialogJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsCreateDialog() }
    }


    private fun runTtsCreateDialog() {
        if (pendingTtsScript == null) return
        if (checkTtsWatchdog()) return
        ttsCreateAttempts++
        if (ttsCreateAttempts > 3) {
            runTtsDumpInventory("kartu 'Create new dialog' sudah diketuk 3x tapi dialog tidak terbuka")
            return
        }
        val js = ttsCreateDialogJs()
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            val parts = clean.split("|")
            val scale = webView.scale
            val cx = (parts[0].toFloatOrNull() ?: 0f) * scale
            val cy = (parts[1].toFloatOrNull() ?: 0f) * scale
            val label = parts.getOrNull(2) ?: ""
            // Fase 7: keputusan kartu "Create new dialog" di Rust.
            val valid = parts.size >= 3 && parts[0] != "0"
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsCreateDialog(valid, label, cx.toInt().toLong(), cy.toInt().toLong(), ttsCreateAttempts.toLong()) }
            applyTtsTransition(t, tapX = cx, tapY = cy)

        }
    }

    /** v0.1.41 - dump inventaris halaman ke status (diagnostik):
     *  bukan tebakan.
     *  semua elemen isian (tag + type + label + terlihat/tidak) +
     *  semua tombol + URL. Dipakai saat kolom isian tetap tidak
     *  ketemu, supaya perbaikan berikut pakai selektor sebenarnya,
     */
    private fun ttsDumpInventoryJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsDumpInventory() }
    }


    private fun runTtsDumpInventory(prefix: String) {
        val js = ttsDumpInventoryJs()
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            failTts("$prefix. Inventaris halaman: $clean")
        }
    }

    private fun ttsDumpMenuJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsDumpMenu() }
    }


    private fun runTtsDumpMenu(want: String) {
        val js = ttsDumpMenuJs()
        webView.evaluateJavascript(js) { raw ->
            val names = cleanJs(raw)
            failTts("entri TTS / model '$want' tidak ketemu di menu navigasi. Isi menu: $names")
        }
    }

    /** Langkah 5 (v0.1.41): isi STYLE suara (format Riko).
     *  Klik tombol "Style" di editor -> isi kotak "Describe the
     *  voice style" -> tutup lagi menunya -> lanjut ke Speaker.
     *  Format Riko BUKAN nama voice - jangan dicari di daftar voice. */
    /** Langkah 5b: isi STYLE (format suara Riko) — v0.1.46.
     *  Pelajaran 20 Nov 15:21: klik Style SEKALI langsung gagal
     *  ("tombol tidak ketemu") padahal screenshot membuktikan
     *  tombolnya ADA — halaman masih loading/transisi, atau kontrol
     *  di dialog baru bukan <button>. Karena itu kliknya DIULANG
     *  (poll 10x1 dtk) + selektor diperluas (button -> role=button
     *  -> elemen daun teks "Style"). */
    private fun runTtsStyle() {
        if (checkTtsWatchdog()) return
        val voice = pendingTtsVoice ?: return runTtsSpeaker()
        val probe = voice.take(11) // "Very bright" — penanda isi menempel
        ttsStyleAttempt = 0
        // v0.1.49: style mungkin SUDAH menempel (diisi manual / run
        // sebelumnya) — tombol Style menampilkan formatnya, bukan
        // kata "Style". Bila label sudah berisi probe, lewati isi.
        webView.evaluateJavascript(ttsStyleButtonLabelJs(probe)) { raw ->
            val label = cleanJs(raw)
            // Fase 7: keputusan label Style di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsStyleLabel(label, probe) }
            applyTtsTransition(t, voice = voice, probe = probe, attempt = 1)

        }
    }

    /** Tunggu tombol Style muncul (poll 10x1 dtk), lalu klik.
     *  v0.1.50: nomor percobaan dialirkan (dulu hardcode 1 di
     *  pemanggilan waitTtsStyleField — percobaan ulang selalu
     *  dilaporkan sebagai percobaan 1). */
    private fun waitTtsStyleButton(triesLeft: Int, voice: String, attempt: Int) {
        val probe = voice.take(11) // "Very bright" — penanda isi menempel
        webView.evaluateJavascript(ttsClickStyleJs(probe)) { raw ->
            val clean = cleanJs(raw)
            // Fase 7: keputusan tombol Style di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsStyleButton(clean, triesLeft.toLong()) }
            applyTtsTransition(t, voice = voice, attempt = attempt)

        }
    }

    /** JS klik tombol "Style" (buka/tutup menu) — v0.1.46: tiga
     *  lapis selektor (button, [role=button], elemen daun), hasil
     *  'btn'|'role'|'leaf'|'0'. v0.1.49: tombol BERGANTI label jadi
     *  teks style sesudah menempel ("Very bright, high-p…", bukti
     *  17:07) — pencocokan terima label "Style" ATAU label yang
     *  berisi probe. */
    private fun ttsClickStyleJs(probe: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsClickStyle(probe) }
    }


    /** JS: label tombol Style saat ini — teks tombolnya, atau '0'
     *  bila tidak ketemu. Sesudah style menempel, labelnya adalah
     *  teks style itu sendiri (bukan lagi kata "Style"). */
    private fun ttsStyleButtonLabelJs(probe: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsStyleButtonLabel(probe) }
    }


    /** Gagal cari tombol Style: dump label tombol + path URL (bukti). */
    private fun ttsDumpButtonsJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsDumpButtons() }
    }


    private fun runTtsDumpButtons() {
        val js = ttsDumpButtonsJs()
        webView.evaluateJavascript(js) { raw ->
            val dump = cleanJs(raw)
            failTts("tombol Style tidak ketemu di editor dialog setelah 10 dtk. Dump tombol: $dump")
        }
    }

    /** JS baca isi kotak "Describe the voice style" ('' bila tak ada). */
    private fun ttsStyleValueJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsStyleValue() }
    }


    /** Tunggu kolom Style muncul, isi, lalu VERIFIKASI baca-balik.
     *  tidak sampai (dump v0.1.44: len=0 sesudah dua cara).
     *  v0.1.44: percobaan 1 = isi lewat JS (ttsFillJs, kini dengan
     *  InputEvent ber-data + setter dipaksa untuk voice); percobaan 2
     *  = KETIK BENERAN lewat jalur IME (InputConnection.commitText)
     *  — event input-nya trusted seperti ketikan pengguna.
     *  v0.1.45: percobaan 3 = KETIK LEWAT TOMBOL KEYBOARD
     *  (dispatchKeyEvent per karakter, tanpa IME) — commitText
     */
    private fun ttsStyleFieldFindJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsStyleFieldFind() }
    }


    private fun waitTtsStyleField(triesLeft: Int, voice: String, probe: String, attempt: Int) {
        val findJs = ttsStyleFieldFindJs()
        webView.evaluateJavascript(findJs) { raw ->
            val clean = cleanJs(raw)
            // Fase 7: keputusan kolom Style di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsStyleFieldFound(clean, triesLeft.toLong(), attempt.toLong()) }
            if (parseOrchTransition(t).next == "attempt_fill") {
                // attempt_fill: kolom ketemu — isi sesuai nomor percobaan.
                if (attempt == 1) {
                    webView.evaluateJavascript(ttsFillJs("voice", voice)) { raw2 ->
                        val len = cleanJs(raw2).toIntOrNull() ?: 0
                        // Fase 7: keputusan panjang isi di Rust.
                        val t2 = rustOr({ "" }) { RustBridge.nativeOrchTtsStyleFillLen(len.toLong(), attempt.toLong()) }
                        applyTtsTransition(t2, voice = voice, probe = probe, attempt = attempt)
                    }
                } else if (attempt == 2) {
                    // Percobaan 2: KLIK kolom (bukan cuma focus), lalu
                    // ketik lewat IME. v0.1.46: focus() saja tidak
                    // memindahkan fokus (active=BUTTON).
                    webView.evaluateJavascript(ttsClickStyleFieldJs()) { rawFocus ->
                        val focus = cleanJs(rawFocus)
                        ttsHandler.postDelayed({
                            val typed = ttsTypeReal(voice)
                            writeTtsStatus("running", "mengetik format suara lewat keyboard (percobaan 2, fokus=$focus, commitText=$typed)")
                            ttsHandler.postDelayed({ verifyTtsStyleClosed(voice, probe, attempt) }, 800)
                        }, 400)
                    }
                } else if (attempt == 3) {
                    // Percobaan 3: KLIK kolom, lalu ketik lewat KeyEvent.
                    webView.evaluateJavascript(ttsClickStyleFieldJs()) { rawFocus ->
                        val focus = cleanJs(rawFocus)
                        ttsHandler.postDelayed({
                            ttsTypeKeys(voice, ", fokus=$focus") { verifyTtsStyleClosed(voice, probe, attempt) }
                        }, 400)
                    }
                } else {
                    // Percobaan 4: tap beneran + IME hidup.
                    ttsTypeLiveIme(voice) { verifyTtsStyleClosed(voice, probe, attempt) }
                }
            } else {
                applyTtsTransition(t, voice = voice, probe = probe, attempt = attempt)
            }
        }
    }


    /** Ketik lewat KeyEvent hardware (percobaan 3) — tanpa IME, tanpa
     *  koneksi input: tiap karakter dikirim sebagai DOWN+UP langsung
     *  ke WebView, seperti keyboard fisik. onDone dipanggil 800 ms
     *  sesudah karakter terakhir. */
    private fun ttsTypeKeys(text: String, note: String = "", onDone: () -> Unit) {
        val events = ArrayList<KeyEvent>()
        var skipped = 0
        for (ch in text) {
            val code = keyCodeFor(ch)
            if (code == -1) { skipped++; continue }
            val meta = if (ch.isUpperCase()) KeyEvent.META_SHIFT_ON else 0
            val now = SystemClock.uptimeMillis()
            events.add(KeyEvent(now, now, KeyEvent.ACTION_DOWN, code, 0, meta))
            events.add(KeyEvent(now, now, KeyEvent.ACTION_UP, code, 0, meta))
        }
        writeTtsStatus("running", "mengetik format suara lewat tombol keyboard (percobaan 3, ${events.size / 2} karakter, $skipped dilewati$note)")
        Thread {
            for (ev in events) {
                ttsHandler.post { webView.dispatchKeyEvent(ev) }
                Thread.sleep(25)
            }
            ttsHandler.postDelayed({ onDone() }, 800)
        }.start()
    }

    /** Petakan satu karakter ke KeyEvent (huruf, angka, spasi, koma,
     *  titik, strip). -1 = karakter tidak didukung, dilewati. */
    private fun keyCodeFor(ch: Char): Int {
        return rustOr({ 0 }) { RustBridge.nativeExecutorKeyCodeFor(ch.toString()) }
    }


    /** Verifikasi 1 (kotak, sebelum tutup) + verifikasi 2 (label
     *  tombol yang tertutup) isi Style — v0.1.49. Pelajaran 20 Nov
     *  17:07: sesudah style menempel, tombol Style BERGANTI label
     *  jadi teks style, jadi buka-ulang + baca kotak gagal walau
     *  nilainya menempel. Label tombol yang tertutup adalah bukti
     *  yang terlihat di layar — tidak perlu buka menu lagi. */
    private fun verifyTtsStyleClosed(voice: String, probe: String, attempt: Int) {
        // Verifikasi 1: baca balik SEBELUM menu ditutup.
        webView.evaluateJavascript(ttsStyleValueJs()) { raw3 ->
            val v1 = cleanJs(raw3)
            // Fase 7: keputusan verifikasi 1 di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsStyleVerify1(v1, probe) }
            if (parseOrchTransition(t).next == "continue") {
                // Verifikasi 1 lolos — tutup menu (klik tombol Style —
                // pencocokan sudah terima label ber-probe), lalu
                // verifikasi 2 dari LABEL tombol yang tertutup.
                webView.evaluateJavascript(ttsClickStyleJs(probe)) { _ ->
                    ttsHandler.postDelayed({
                        webView.evaluateJavascript(ttsStyleButtonLabelJs(probe)) { raw4 ->
                            val label = cleanJs(raw4)
                            // Fase 7: keputusan verifikasi 2 di Rust.
                            val t2 = rustOr({ "" }) { RustBridge.nativeOrchTtsStyleVerify2(label, probe, attempt.toLong()) }
                            applyTtsTransition(t2, voice = voice, probe = probe, attempt = attempt)
                        }
                    }, 1000)
                }
            } else {
                applyTtsTransition(t, voice = voice, probe = probe, attempt = attempt)
            }
        }
    }


    /** JS KLIK kolom Style (bukan cuma focus) + blok semua isinya —
     *  v0.1.47. Pelajaran 20 Nov 15:43 (dump v0.1.46): focus()
     *  programmatic TIDAK memindahkan fokus (active=BUTTON), jadi
     *  commitText + KeyEvent tidak sampai. Klik beneran menaruh
     *  karet di dalam kotak. Hasil: 'focus' (fokus nempel di kotak),
     *  'nofocus' (kotak ketemu tapi fokus tidak pindah), '0' (kotak
     *  tidak ketemu). */
    private fun ttsClickStyleFieldJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsClickStyleField() }
    }


    /** JS: posisi tengah kotak Style di layar (CSS px) — 'x|y'
     *  atau '0' bila kotaknya tidak ketemu. */
    private fun ttsStyleFieldRectJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsStyleFieldRect() }
    }


    /** Tap beneran ke satu titik di WebView (sentuhan DOWN+UP) —
     *  v0.1.48. Tap ini dikirim aplikasi ke WebView-nya sendiri
     *  (bukan ketuk layar HP oleh pengguna), koordinat dihitung dari
     *  posisi elemen di halaman. */
    private fun ttsTapAt(x: Float, y: Float) {
        val now = SystemClock.uptimeMillis()
        val down = MotionEvent.obtain(now, now, MotionEvent.ACTION_DOWN, x, y, 0)
        webView.dispatchTouchEvent(down)
        down.recycle()
        ttsHandler.postDelayed({
            val up = MotionEvent.obtain(now, SystemClock.uptimeMillis(), MotionEvent.ACTION_UP, x, y, 0)
            webView.dispatchTouchEvent(up)
            up.recycle()
        }, 120)
    }

    /** JS: keadaan kotak Style sesudah tap — 'field|active=TAG|ph'
     *  bila kotak masih ada, 'nofield|active=…' bila menu ketutup. */
    private fun ttsStyleFieldStateJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsStyleFieldState() }
    }


    /** Percobaan 4: tap beneran + IME hidup — v0.1.48.
     *  Nilai hanya menempel lewat sesi IME hidup — tap ke kotak
     *  membuka keyboard + koneksi IME hidup, lalu paste/commitText
     *  lewat koneksi itu. Tap -> tunggu 1200 ms
     *  (keyboard naik) -> commitText lewat onCreateInputConnection
     *  (yang kini koneksi HIDUP, bukan manual) -> verifikasi.
     *  v0.1.49: jeda 500 ms sebelum baca rect (menu selesai
     *  animasi); sesudah tap dicek kotak masih ada + fokusnya;
     *  bila menu ketutup (tap meleset), buka lagi + tap ulang
     *  sekali; rect+scale+titik+state dicatat ke ttsLastTapInfo
     *  (muncul di dump gagal). onDone(true/false) = commitText
     *  diterima atau tidak. */
    private fun ttsTypeLiveIme(voice: String, onDone: (Boolean) -> Unit) {
        ttsHandler.postDelayed({ ttsTypeLiveImeOnce(voice, onDone, false) }, 500)
    }

    private fun ttsTypeLiveImeOnce(voice: String, onDone: (Boolean) -> Unit, retried: Boolean) {
        webView.evaluateJavascript(ttsStyleFieldRectJs()) { raw ->
            val clean = cleanJs(raw)
            val parts = clean.split("|")
            if (parts.size < 2) {
                writeTtsStatus("running", "kotak Style tidak ketemu buat ditap (percobaan 4)")
                onDone(false)
                return@evaluateJavascript
            }
            val scale = webView.scale
            val cx = (parts[0].toFloatOrNull() ?: 0f) * scale
            val cy = (parts[1].toFloatOrNull() ?: 0f) * scale
            ttsLastTapInfo = "tap rect=${parts[0]}x${parts[1]} scale=$scale titik=${cx.toInt()}x${cy.toInt()}"
            writeTtsStatus("running", "mengetuk kotak Style (percobaan 4, $ttsLastTapInfo) - menunggu keyboard")
            ttsTapAt(cx, cy)
            ttsHandler.postDelayed({
                webView.evaluateJavascript(ttsStyleFieldStateJs()) { rawState ->
                    val state = cleanJs(rawState)
                    ttsLastTapInfo += " state=$state"
                    if (!state.startsWith("field") && !retried) {
                        // Tap meleset / menu ketutup — buka lagi + tap ulang sekali.
                        writeTtsStatus("running", "tap pertama menutup menu (kotak hilang) - buka lagi + tap ulang (percobaan 4)")
                        webView.evaluateJavascript(ttsClickStyleJs(voice.take(11))) { _ ->
                            ttsHandler.postDelayed({ ttsTypeLiveImeOnce(voice, onDone, true) }, 1000)
                        }
                        return@evaluateJavascript
                    }
                    val typed = ttsTypeReal(voice)
                    writeTtsStatus("running", "mengetik format suara lewat IME hidup (percobaan 4, $state, commitText=$typed)")
                    ttsHandler.postDelayed({ onDone(typed) }, 800)
                }
            }, 1200)
        }
    }

    /** Ketik beneran lewat jalur IME (InputConnection.commitText) —
     *  event input-nya trusted seperti ketikan pengguna, bukan set
     *  nilai lewat kode. Mengembalikan true bila commitText diterima. */
    private fun ttsTypeReal(text: String): Boolean {
        return try {
            val ic: InputConnection? = webView.onCreateInputConnection(EditorInfo())
            if (ic == null) {
                writeTtsStatus("running", "InputConnection tidak tersedia (percobaan 2)")
                false
            } else {
                ic.commitText(text, 1)
            }
        } catch (e: Exception) {
            writeTtsStatus("running", "commitText error: ${e.message}")
            false
        }
    }

    /** v0.1.50: pastikan menu Style KEBUKA sebelum percobaan isi.
     *  Bug Run 12 (v0.1.49): sesudah verifikasi #1 lolos, menu
     *  ditutup oleh klik tutup; verifikasi #2 (label) gagal ->
     *  retry langsung cari kolom di menu yang KETUTUP -> 10 dtk
     *  tidak ketemu -> failed, padahal menunya tinggal dibuka
     *  lagi. Kolom ada -> langsung onReady (tanpa klik, jangan
     *  sampai klik malah menutup menu yang sudah kebuka); kolom
     *  tidak ada -> klik tombol Style, tunggu 1000 ms, cek lagi;
     *  masih tidak ada -> gagal jujur dengan nomor percobaan. */
    private fun ensureStyleMenuOpen(voice: String, probe: String, attempt: Int, onReady: () -> Unit) {
        webView.evaluateJavascript(ttsStyleFieldStateJs()) { raw ->
            val state = cleanJs(raw)
            // Fase 7: keputusan menu Style di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsStyleMenuOpen(state, attempt.toLong()) }
            if (parseOrchTransition(t).next == "continue") {
                // Kolom ada — langsung onReady (tanpa klik, jangan
                // sampai klik malah menutup menu yang sudah kebuka).
                onReady()
                return@evaluateJavascript
            }
            applyTtsTransition(t, voice = voice, probe = probe, attempt = attempt)
            // menu_reopen: menu ketutup — klik tombol Style, tunggu
            // 1000 ms, cek lagi; masih tidak ada -> gagal jujur.
            webView.evaluateJavascript(ttsClickStyleJs(probe)) { _ ->
                ttsHandler.postDelayed({
                    webView.evaluateJavascript(ttsStyleFieldStateJs()) { raw2 ->
                        val state2 = cleanJs(raw2)
                        // Fase 7: keputusan cek ulang menu di Rust.
                        val t2 = rustOr({ "" }) { RustBridge.nativeOrchTtsStyleMenuRecheck(state2, attempt.toLong()) }
                        if (!applyTtsTransition(t2, voice = voice, probe = probe, attempt = attempt)) {
                            onReady()
                        }
                    }
                }, 1000)
            }
        }
    }


    /** Isi Style gagal verifikasi: percobaan 1 -> ketik IME
     *  (percobaan 2); percobaan 2 -> ketik KeyEvent (percobaan 3);
     *  percobaan 3 -> tap beneran + IME hidup (percobaan 4);
     *  percobaan 4 gagal -> dump bukti + gagal jujur.
     *  v0.1.50: percobaan ulang lewat ensureStyleMenuOpen dulu
     *  (menu bisa ketutup sesudah verifikasi #2). */
    private fun retryTtsStyle(voice: String, probe: String, attempt: Int) {
        // Fase 7: keputusan percobaan Style berikut di Rust
        // (orchestrator): 1->2 ketik IME, 2->3 KeyEvent, 3->4 tap+IME,
        // 4 gagal -> dump bukti.
        val t = rustOr({ "" }) { RustBridge.nativeOrchTtsStyleRetry(attempt.toLong()) }
        applyTtsTransition(t, voice = voice, probe = probe, attempt = attempt)
    }


    /** Gagal total isi Style: dump anatomi kolom + probe satu-tugas
     *  eq=false berarti setter dicegat langsung.
     *  ke detail gagal (bukti). Probe: set nilai 'PROBE123' via
     *  setter lalu baca balik DALAM JS call yang sama — eq=true
     *  berarti setter jalan dan nilai dihapus framework secara async;
     */
    private fun ttsDumpStyleJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsDumpStyle() }
    }


    private fun runTtsDumpStyle() {
        val js = ttsDumpStyleJs()
        webView.evaluateJavascript(js) { raw ->
            val dump = cleanJs(raw)
            val tap = if (ttsLastTapInfo.isNotEmpty()) " | $ttsLastTapInfo" else ""
            failTts("format suara tidak menempel di kotak Style setelah 4 percobaan (JS + ketik keyboard + tombol keyboard + tap beneran + IME hidup) - VO dibatalkan. Dump kolom: $dump$tap")
        }
    }

    /** JS: klik tombol tutup sheet Speaker — v0.1.51. Sesudah pilih
     *  Sadaltager, sheet-nya TERTINGGAL kebuka (Gboard naik) dan
     *  eksekutor tidak pernah menutupnya — ditutup manual via X.
     *  Cari tombol tutup: aria-label berisi close/tutup, atau teks
     *  '×'/'✕'/'Close'. Hasil '1' (diklik) / '0' (tidak ketemu —
     *  lanjut saja, sheet kebuka tidak menghalangi isi naskah). */
    private fun ttsCloseSpeakerSheetJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsCloseSpeakerSheet() }
    }


    /** JS: posisi tengah tombol unduh — v0.1.69.
     *  Dulu (v0.1.51): <button> berlabel/teks PERSIS 'Download'/'Unduh',
     *  ambil yang TERAKHIR di DOM. Tap 2x ke tombol itu tidak
     *  menghasilkan file (trap nol aktivitas).
     *  Kini: cocok juga aria-label yang MENGANDUNG 'download'/'unduh'
     *  (mis. 'Download audio') + elemen [role="button"], dan utamakan
     *  kandidat yang paling dekat dengan bar player — jarak vertikal
     *  ke tombol putar/jeda, fallback ke <audio> bila tingginya > 0;
     *  bila tidak ada jangkar, tetap ambil yang terakhir di DOM.
     *  Hasil 'x|y|count|dump' — dump = label@x,y tiap kandidat
     *  (maks 6, pisah ' ;; ') — atau '0|0' bila tidak ketemu. */
    private fun ttsDownloadButtonRectJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsDownloadButtonRect() }
    }


    /** Tutup sheet Speaker (best effort) lalu onDone(clicked) —
     *  v0.1.51. Gagal ketemu tombol tutup BUKAN gagal run: lanjut
     *  saja, naskah tetap bisa diisi dengan sheet kebuka. */
    private fun closeSpeakerSheet(onDone: (Boolean) -> Unit) {
        webView.evaluateJavascript(ttsCloseSpeakerSheetJs()) { raw ->
            val clean = cleanJs(raw)
            onDone(clean == "1")
        }
    }

    /** Langkah 6: pilih VOICE (nama) - klik dropdown "Speaker 1". */
    private fun ttsSpeakerJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsSpeaker() }
    }


    private fun runTtsSpeaker() {
        if (checkTtsWatchdog()) return
        writeTtsStatus("running", "membuka pilihan Speaker")
        val js = ttsSpeakerJs()
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 7: keputusan dropdown Speaker di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsSpeaker(clean) }
            if (!applyTtsTransition(t)) {
                failTts("dropdown Speaker 1 tidak ketemu di editor dialog")
            }
        }
    }

    /** Langkah 6b: klik nama voice (default "Sadaltager", Favorites). */
    private fun ttsPickSpeakerJs(name: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsPickSpeaker(name) }
    }


    private fun runTtsPickSpeaker() {
        val want = pendingTtsSpeaker ?: "Sadaltager"
        val js = ttsPickSpeakerJs(want)
        webView.evaluateJavascript(js) { raw ->
            val picked = cleanJs(raw)
            // Fase 7: keputusan pilih voice di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsPickSpeaker(picked, want) }
            if (!applyTtsTransition(t)) {
                writeTtsStatus("running", "voice dipilih: $picked - menutup sheet Speaker lalu mengisi naskah")
                closeSpeakerSheet { closed ->
                    writeTtsStatus("running", "voice dipilih: $picked - sheet Speaker ${if (closed) "ditutup" else "tidak ketemu tombol tutupnya, lanjut"} - mengisi naskah")
                    ttsHandler.postDelayed({ runTtsScript() }, 800)
                }
            }
        }
    }

    /** JS isi satu kolom (voice = gaya suara, script = naskah):
     *  cari textarea yang cocok, isi lewat insertText (fallback ke
     *  native setter + event input untuk framework Angular/React).
     *  v0.1.44: untuk voice, setter + event SELALU dijalankan walau
     *  execCommand mengaku sukses (nilainya hilang), dan
     *  event pertama adalah InputEvent ber-data (inputType
     *  insertText, data = teks) — sebagian framework menghitung
     *  nilai baru dari event.data, dan Event polos (data kosong)
     *  bisa mengosongkan modelnya.
     *  v0.1.47: untuk voice, ISI ULANG TERTUNDA — 300 ms sesudah isi
     *  pertama, setTimeout mencari ULANG kotaknya (query segar) lalu
     *  set nilai lagi via setter + event input. Pelajaran 20 Nov
     *  15:43 (probe eq=true): setter jalan, framework menghapus
     *  nilai sesudah JS call selesai — isi ulang sesudah tick reset
     *  itu (atau pada elemen pengganti) bisa menempel. */
    private fun ttsFillJs(role: String, text: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsFill(role, text) }
    }


    /** Langkah 4: isi naskah. */
    private fun runTtsScript() {
        if (checkTtsWatchdog()) return
        val script = pendingTtsScript ?: return
        writeTtsStatus("running", "mengisi naskah")
        webView.evaluateJavascript(ttsFillJs("script", script)) { raw ->
            val len = cleanJs(raw).toIntOrNull() ?: 0
            // Fase 7: keputusan isi naskah di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsScript(len.toLong()) }
            if (!applyTtsTransition(t)) {
                failTts("kolom naskah tidak terisi")
            }
        }
    }

    /** Langkah 5: klik Run, catat isi folder aistudio sebelum generate. */
    private fun ttsRunJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsRun() }
    }


    private fun runTtsRun() {
        if (checkTtsWatchdog()) return
        val js = ttsRunJs()
        writeTtsStatus("running", "menekan Run")
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 7: tombol Run ditekan — catat isi folder aistudio
            // SEBELUM transisi (dipakai cari file VO segar nanti).
            if (clean == "1") {
                ttsFilesBefore = try {
                    FileStore.listFiles(this, "aistudio").map { it.name }.toSet()
                } catch (_: Exception) {
                    emptySet()
                }
            }
            // Fase 7: keputusan tombol Run di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsRun(clean) }
            applyTtsTransition(t)
        }
    }


    /** Langkah 6: tunggu VO SELESAI digenerate (10 mnt) — v0.1.43.
     *  siap diputar).
     *  Pelajaran 20 Nov 14:13: picu lama (tombol Download ADA atau
     *  <audio> ADA) menembak terlalu cepat — audio 1:25 baru selesai
     *  ~2 mnt, tapi eksekutor sudah klik unduh di +30 dtk (tombol
     *  dialog LAMA / belum siap) dan klik itu tidak memicu blob sama
     *  sekali. Sekarang syaratnya KETAT: ada tombol Download DAN ada
     *  <audio> dengan readyState 4 + duration > 0 (audio benar-benar
     */
    private fun ttsDoneJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorTtsDone() }
    }


    

    private fun waitTtsDone(triesLeft: Int) {
        if (pendingTtsScript == null) return
        if (checkTtsWatchdog()) return
        val js = ttsDoneJs()
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 4: keputusan tunggu selesai di Rust.
            val decision = rustOr({ "" }) { RustBridge.nativeExecutorWaitTtsDoneDecision(clean, triesLeft.toLong()) }
            // Fase 7: keputusan tunggu selesai di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchTtsWaitDone(decision, triesLeft.toLong()) }
            applyTtsTransition(t)

        }
    }

    /** Langkah 7: TAP BENERAN tombol unduh (utamakan ikon di bar
     *  player), lalu tunggu file VO — v0.1.51 + v0.1.69. JS .click()
     *  pada tombol Download TIDAK PERNAH memicu blob — blob-debug.txt
     *  NOL aktivitas sesudah klik (INJECT ada, TRAP data / core: req
     *  tidak ada). Yang jalan adalah TAP BENERAN (tap jari di ikon
     *  unduh player, dan tap+IME di kotak Style v0.1.48).
     *  Jadi eksekutor kini: tutup sheet Speaker dulu (best effort,
     *  supaya tap tidak jatuh ke sheet) -> baca rect tengah tombol
     *  Download (v0.1.69: yang paling dekat bar player, bukan lagi
     *  TERAKHIR di DOM) -> dispatchTouchEvent DOWN+UP di titik itu
     *  (ttsTapAt, pola yang sama dengan tap kotak Style) -> tunggu
     *  file. RISIKO JUJUR: tap sintetis dari dalam app mungkin
     *  tetap tidak memicu handler yang sama dengan jari beneran —
     *  bila gagal, bukti ada di blob-debug.txt + ttsDownloadInfo
     *  + dump kandidat (ttsDownloadCandidates). */
    private fun runTtsDownload() {
        if (checkTtsWatchdog()) return
        closeSpeakerSheet { _ ->
            webView.evaluateJavascript(ttsDownloadButtonRectJs()) { raw ->
                val clean = cleanJs(raw)
                val parts = clean.split("|")
                val scale = webView.scale
                val cx = (parts[0].toFloatOrNull() ?: 0f) * scale
                val cy = (parts[1].toFloatOrNull() ?: 0f) * scale
                // v0.1.69: parts[3] = dump kandidat (label@x,y, pisah ' ;; ')
                ttsDownloadCandidates = parts.getOrNull(3) ?: ""
                val valid = parts.size >= 3 && parts[0] != "0"
                val count = parts.getOrNull(2)?.toLongOrNull() ?: 0L
                if (valid) {
                    ttsDownloadInfo = "tombol unduh ditap beneran (1 dari ${parts[2]}, titik=${cx.toInt()}x${cy.toInt()})"
                }
                // Fase 7: keputusan tombol unduh di Rust (orchestrator).
                val t = rustOr({ "" }) { RustBridge.nativeOrchTtsDownload(valid, count, cx.toInt().toLong(), cy.toInt().toLong()) }
                applyTtsTransition(t, tapX = cx, tapY = cy)

            }
        }
    }

    private fun waitTtsFile(triesLeft: Int) {
        if (pendingTtsScript == null) return
        if (checkTtsWatchdog()) return
        val now = try {
            FileStore.listFiles(this, "aistudio")
        } catch (_: Exception) {
            emptyList()
        }
        // Fase 7: cari file VO segar di Rust (nama dari daftar file;
        // hanya file beneran, bukan direktori — persis aslinya).
        val filesNow = now.filter { it.isFile }
        val beforeJson = org.json.JSONArray(ttsFilesBefore.toList()).toString()
        val nowJson = org.json.JSONArray(filesNow.map { it.name }).toString()
        val freshName = rustOr({ "" }) { RustBridge.nativeOrchTtsFreshFile(beforeJson, nowJson) }
        val fresh = if (freshName.isEmpty()) null else filesNow.firstOrNull { it.name == freshName }
        if (fresh != null) {
            // Fase 7: gate file segar di Rust (v0.1.84: .webm HANYA
            // dari rekam langsung + HANYA boleh "done" bila gate lolos).
            val t = try {
                RustBridge.nativeOrchTtsWaitFileGate(
                    fresh.name, fresh.length(), fresh.name.endsWith(".webm", ignoreCase = true),
                    ttsRecordGateVerdict, ttsRecordGateDetail, ttsStyleAttempt.toLong()
                )
            } catch (_: Throwable) {
                ""
            }
            applyTtsTransition(t)
        } else {
            // Fase 7: cabang tunggu / rekam-ulang / tap-ulang / gagal
            // di Rust (orchestrator).
            val fallbackActive = ttsFallbackDeadlineMs > 0 && System.currentTimeMillis() < ttsFallbackDeadlineMs
            val t = try {
                RustBridge.nativeOrchTtsWaitFileNofresh(
                    triesLeft.toLong(), fallbackActive, ttsDirectRecordStarted,
                    ttsDownloadRetried, ttsDownloadInfo, ttsDownloadCandidates, lastBlobError
                )
            } catch (_: Throwable) {
                ""
            }
            applyTtsTransition(t)
        }
    }

    // ============ REKAM LANGSUNG + ENDPOINT /tts-record (v0.1.83) ============

    private fun ttsRecordStatusFile(): java.io.File =
        java.io.File(filesDir, "api-ttsrecord-$dataDirectorySuffix.json")

    private fun writeTtsRecordStatus(state: String, message: String, file: String = "", bytes: Long = 0) {
        try {
            // Fase 8: JSON dibangun Rust (browser_logic), ekspresi
            // lama bila native gagal / null.
            val json = rustOr<String?>({ null }) { RustBridge.nativeBrowserTtsRecordStatusJson(state, message, System.currentTimeMillis(), file, bytes) }
                ?: org.json.JSONObject().apply {
                    // Skema SAMA dengan api-tts-*.json (status/detail/
                    // updated) supaya /tts-record-status dibaca pembaca
                    // yang sama; file + bytes tambahan bila ada.
                    put("status", state)
                    put("detail", message)
                    put("updated", System.currentTimeMillis())
                    if (file.isNotEmpty()) put("file", file)
                    if (bytes > 0) put("bytes", bytes)
                }.toString()
            ttsRecordStatusFile().writeText(json)
        } catch (e: Exception) {
            android.util.Log.w(TAG, "gagal tulis status tts-record: ${e.message}")
        }
    }

    /** Nama standar jalur unduh TTS (dipakai juga rekam langsung
     *  di tengah run TTS): "Generated Audio <M d, yyyy - h:mma>"
     *  + .webm. */
    private fun ttsDirectRecordFileName(): String {
        return rustOr({ "tts-record" }) { RustBridge.nativeExecutorTtsDirectRecordFileName(System.currentTimeMillis(), java.util.TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 60000L) + ".webm" }
    }


    /** JS rekam langsung (v0.1.84, tulis ulang dari v0.1.83):
     *  ASINKRON — mengembalikan 'pending' (bukan 'started'):
     *  rantai metadata -> play -> rekam berjalan lewat
     *  setTimeout/setInterval dan melaporkan hasil via bridge
     *  onBlobFallbackStart (rekam mulai) / onBlobRecordFail (gagal)
     *  / onBlobRecordDone (verdict gate saat stop). 'no-audio' /
     *  'no-src' tetap sinkron (elemen tidak ketemu / tanpa src).
     *  (A) STABLE ELEMENT: findAudio rekursif (document + semua
     *  shadow root, v0.1.82) menemukan elemen SPA, lalu dibuat
     *  elemen <audio> BARU di main frame (document.body, hidden,
     *  DI LUAR tree React SPA) dengan src = blob URL yang sama —
     *  SPA tidak bisa mengganti / me-pause elemen ini (bukti live
     *  v0.1.83: rekam dari elemen SPA cuma menangkap 10,3 dtk dari
     *  68 dtk). Bila stable-element gagal load (error event, mis.
     *  blob cross-origin iframe sandbox) -> fallback ke elemen SPA
     *  dengan monitor yang sama.
     *  (D) TUNGGU METADATA: polling readyState>=1 + durasi finite
     *  tiap 250 ms, timeout 10 dtk -> 'metadata-timeout' (bukti live
     *  v0.1.83: rekam in-run baca durasi 1 dtk karena metadata belum
     *  ke-load -> file 0-byte). v0.1.86 (§7): syarat lolos BUKAN
     *  sekadar durasi > 0 — elemen audio yang baru digenerate bisa
     *  melaporkan durasi HANTU ~0,04 dtk sesaat (bukti live v0.1.84:
     *  'metadata ok dur=0.0' -> false done 0.0/0.0 dtk) — jadi lantai
     *  0,5 dtk: durasi < 0,5 dtk dianggap metadata belum ke-load dan
     *  polling berlanjut sampai timeout. VO asli tidak pernah
     *  sependek itu; fixture harness 0,5 dtk (Test F) tetap lolos
     *  di batas inklusif. play() diverifikasi
     *  (tidak paused + currentTime maju dalam 3 dtk) -> bila
     *  ditolak / tidak main -> 'play-denied' / 'not-playing'.
     *  (B) MONITOR tiap 1 dtk ke blob-debug
     *  ('record-monitor: t=.. ct=.. paused=.. ended=..
     *  attached=.. chunks=.. bytes=..'); pause yang belum ended ->
     *  play() lagi ('re-play'); elemen SPA ter-detach ->
     *  'spa-detached' (gagal jujur, jangan simpan pendek diam-diam).
     *  (C) GATE di onstop: verdict 'ok' hanya bila bytes>0 DAN
     *  durasi >= 0,5 dtk DAN (ended ATAU currentTime>=durasi-1 ATAU
     *  wall>=durasi); 'empty' (0 byte) / 'short' -> onBlobRecordDone
     *  saja, TANPA onBlobData (tidak ada file yang boleh jadi
     *  "done"). v0.1.86 (§7): syarat durasi >= 0,5 dtk menutup
     *  lubang v0.1.84 — saat durasi 0, kondisi 'ok' lama lolos
     *  vakum (currentTime 0.0 >= durasi-1 = -1 -> true; wall >= 0
     *  -> true).
     *  window.__senzBlobDone di-reset false saat rekam mulai
     *  (unduhan sukses sebelumnya di sesi yang sama bisa
     *  meninggalkan flag true dan membuang rekaman);
     *  perlindungan ganda-simpan tetap jalan (yang selesai
     *  duluan menang). __NAME_JSON__ diganti
     *  org.json.JSONObject.quote(fileName). */
    private fun directRecordJs(fileName: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorDirectRecord(fileName) }
    }


    /** Pemicu rekam langsung. manual=true: dari endpoint
     *  /tts-record (boleh tanpa pendingTtsScript); manual=false:
     *  dari waitTtsFile di tengah run TTS. */
    private fun startDirectRecord(fileName: String, manual: Boolean) {
        ttsRecordManual = manual
        ttsRecordFileName = fileName
        ttsRecordPendingFile = fileName
        // v0.1.84: reset verdict gate tiap rekam — verdict basi
        // tidak boleh memberkati file rekam berikutnya.
        ttsRecordGateVerdict = ""
        ttsRecordGateDetail = ""
        ttsRecordGateCapturedSec = 0.0
        ttsRecordGateDurationSec = 0.0
        ttsRecordGateChunks = 0
        ttsRecordGateBytes = 0
        if (manual) writeTtsRecordStatus("running", "merekam ulang audio dari player", fileName)
        webView.evaluateJavascript(directRecordJs(fileName)) { raw ->
            val r = cleanJs(raw)
            if (r == "started" || r == "pending") {
                // v0.1.84: 'pending' = rantai async (metadata ->
                // play -> rekam) berjalan; hasil dilaporkan via
                // bridge onBlobFallbackStart (mulai) /
                // onBlobRecordFail (gagal) / onBlobRecordDone
                // (verdict gate). Tidak ada yang dilakukan di sini.
                return@evaluateJavascript
            }
            val reason = when (r) {
                "no-audio" -> "tidak ada <audio> di halaman"
                "no-src" -> "elemen audio tanpa src"
                "no-stream" -> "captureStream tidak tersedia"
                "no-recorder" -> "MediaRecorder tidak bisa dibuat"
                "play-denied" -> "play audio ditolak halaman"
                "rec-start-fail" -> "rec.start gagal"
                else -> "rekam langsung gagal ($r)"
            }
            val msg = "fallback: $reason (langsung)"
            logBlobDiag(msg)
            if (manual) {
                ttsRecordManual = false
                writeTtsRecordStatus("failed", reason)
            } else {
                // Run TTS: gagal jujur SEKARANG (menunggu percobaan
                // waitTtsFile sia-sia — perekam sudah pasti tidak
                // jalan). failTts membersihkan pendingTtsScript
                // sehingga waitTtsFile yang sudah terjadwal langsung
                // kembali tanpa aksi.
                failTts("$msg — file VO tidak tersimpan")
            }
        }
    }

    /** Ambil perintah rekam manual dari intent (MainActivity
     *  EXTRA_API_TTS_RECORD_FILE). Dipanggil di onCreate +
     *  onNewIntent — TANPA payload TTS, TANPA pendingTtsScript.
     *  Bila halaman AI Studio SUDAH termuat (onNewIntent ke Space
     *  yang sedang aktif, progress 100) -> rekam sekarang.
     *  Bila halaman belum termuat (activity baru / restore) ->
     *  biarkan tertunda; onPageFinished memanggil
     *  maybeStartTtsRecord(). */
    private fun consumeApiTtsRecord(intent: Intent?) {
        val recFile = intent?.getStringExtra(MainActivity.EXTRA_API_TTS_RECORD_FILE) ?: return
        intent.removeExtra(MainActivity.EXTRA_API_TTS_RECORD_FILE)
        // Hanya Space AI Studio (suffix "aistudio"); slot lain sudah
        // ditolak 400 di ApiServer — ini pertahanan lapis kedua.
        if (dataDirectorySuffix != "aistudio") {
            writeTtsRecordStatus("failed", "Space $dataDirectorySuffix bukan AI Studio")
            return
        }
        ttsRecordPendingFile = recFile
        if (pendingTtsScript == null && ::webView.isInitialized) {
            val cur = try { webView.url ?: "" } catch (e: Exception) { "" }
            if (cur.contains("aistudio.google.com") && webView.progress >= 100) {
                maybeStartTtsRecord()
            }
        }
    }

    /** Jalankan rekam manual bila ada perintah tertunda DAN halaman
     *  AI Studio sudah termuat. Dipanggil dari consumeApiTtsRecord
     *  dan onPageFinished (di samping maybeRunApiTts). Jeda 3 dtk
     *  memberi waktu render SPA (player/audio belum tentu ada
     *  saat onPageFinished). */
    private fun maybeStartTtsRecord() {
        val recFile = ttsRecordPendingFile ?: return
        if (!::webView.isInitialized) return
        // Hanya Space AI Studio (suffix "aistudio"); host dicek di
        // ApiServer juga.
        if (dataDirectorySuffix != "aistudio") return
        val cur = try { webView.url ?: "" } catch (e: Exception) { "" }
        if (!cur.contains("aistudio.google.com")) return
        ttsRecordPendingFile = null
        ttsHandler.postDelayed({ startDirectRecord(recFile, manual = true) }, 3000)
    }

    // ================= AKHIR TTS API =================


    // ================= STUDIO API (v0.1.60) =================
    // Eksekutor YouTube Studio di WebView Space ini (POST /studio).
    // Alur sama seperti PROMPT API: consumeApiStudio (intent extra)
    // -> maybeRunApiStudio (dipanggil tiap onPageFinished) -> rantai
    // langkah per aksi -> status ke api-studio-<suffix>.json (filesDir
    // internal, dibaca ApiServer untuk /studio-status). Aturan host:
    // hanya studio.youtube.com (dicek ApiServer + maybeRunApiStudio);
    // Space yang belum login (halaman sign-in Google) gagal jujur.
    // Aksi: dashboard (ringkasan channel), videos (daftar Content),
    // upload (file _inbox + judul + deskripsi + jadwal "now" atau
    // "YYYY-MM-DD HH:MM" zona waktu akun Studio). Upload: diagnose
    // -> Create -> Upload videos -> chooser sodorkan file _inbox
    // (cabang onShowFileChooser yang sama seperti prompt) -> isi judul
    // + deskripsi -> audience -> tunggu pemrosesan -> Next x3 ->
    // Visibility (Schedule/Public) -> Schedule/Publish -> VERIFIKASI
    // video muncul di daftar Content (cocok judul persis) baru status
    // done + videoUrl. Klik tombol saja BUKAN bukti (pelajaran "sent"
    // palsu prompt API). Selektor dwi-bahasa EN+ID (pola v0.1.55).
    // HANYA atas perintah eksplisit per tugas (POST /studio) - tidak
    // ada auto-upload. JS di bawah TIDAK PERNAH diuji live dari VM —
    // tiap langkah verifikasi keadaan berikut + gagal jujur dengan
    // nama langkah + dump kontrol bila kontrol tidak ketemu.

    private fun studioStatusFile(): java.io.File =
        java.io.File(filesDir, "api-studio-$dataDirectorySuffix.json")

    private fun writeStudioStatus(status: String, detail: String, data: org.json.JSONObject? = null) {
        // Fase 7: JSON status Studio di Rust (status/detail/updated/
        // action + gabung data; kunci data terurut alfabetis — tidak
        // ada pembaca yang bergantung pada urutan kunci).
        try {
            val json = RustBridge.nativeBridgeStudioStatusJson(
                status, detail, System.currentTimeMillis(),
                pendingStudioAction ?: "", data?.toString()
            )
            studioStatusFile().writeText(json)
        } catch (_: Exception) {
        }
    }


    private fun failStudio(detail: String) {
        studioRunning = false
        pendingStudioAction = null
        pendingStudioFile = null
        pendingStudioTitle = null
        pendingStudioDescription = null
        pendingStudioSchedule = null
        studioUploadFileName = null
        writeStudioStatus("failed", detail)
    }

    private fun consumeApiStudio(intent: Intent) {
        val action = intent.getStringExtra(MainActivity.EXTRA_API_STUDIO_ACTION)
            ?: return
        intent.removeExtra(MainActivity.EXTRA_API_STUDIO_ACTION)
        val fileName = intent.getStringExtra(MainActivity.EXTRA_API_STUDIO_FILE)
        intent.removeExtra(MainActivity.EXTRA_API_STUDIO_FILE)
        val title = intent.getStringExtra(MainActivity.EXTRA_API_STUDIO_TITLE)
        intent.removeExtra(MainActivity.EXTRA_API_STUDIO_TITLE)
        val description = intent.getStringExtra(MainActivity.EXTRA_API_STUDIO_DESCRIPTION)
        intent.removeExtra(MainActivity.EXTRA_API_STUDIO_DESCRIPTION)
        val schedule = intent.getStringExtra(MainActivity.EXTRA_API_STUDIO_SCHEDULE)
        intent.removeExtra(MainActivity.EXTRA_API_STUDIO_SCHEDULE)
        // Fase 7: validasi aksi/file/judul di Rust (consumeApiStudio).
        // File _inbox dicek dulu (keberadaan file = input Rust).
        val uploadFile: java.io.File? = if (action == "upload" && !fileName.isNullOrBlank()) {
            java.io.File(FileStore.folderDir(this, "_inbox"), fileName)
        } else null
        val failMsg = rustOr({ "" }) { RustBridge.nativeBridgeStudioConsumeValidate(action, fileName, uploadFile?.isFile == true, title) }
        if (failMsg.isNotEmpty()) {
            writeStudioStatus("failed", failMsg)
            return
        }
        // upload: file harus masih ada di _inbox (validasi ulang —
        // pola v0.1.56); judul wajib (maks 100 karakter, dicek ApiServer).
        var file: java.io.File? = null
        if (action == "upload") file = uploadFile
        pendingStudioAction = action
        pendingStudioFile = file
        pendingStudioTitle = title
        pendingStudioDescription = description
        pendingStudioSchedule = schedule ?: "now"
        // Nama file disimpan terpisah: pendingStudioFile dikosongkan
        // cabang chooser sesudah disodorkan, sementara tunggu dialog
        // masih butuh nama file untuk verifikasi kemunculannya.
        studioUploadFileName = fileName
        studioRunning = false
        studioChooserServed = false
        studioSelectFilesClicked = false
        studioDashboardEmptyRetried = false
        studioVideoId = null
        studioChannelId = null
        writeStudioStatus("queued", "payload Studio diterima Space $dataDirectorySuffix")
        // dashboard/videos: mulai dari dasbor Studio; upload: pakai
        // halaman Studio yang sedang dibuka (tombol Create ada di
        // semua halaman Studio).
        if (action != "upload") {
            val home = "https://studio.youtube.com/"
            if (::webView.isInitialized && currentUrl != home) webView.loadUrl(home)
            else maybeRunApiStudio()
        } else {
            maybeRunApiStudio()
        }
    }


    private fun maybeRunApiStudio() {
        if (!::webView.isInitialized) return
        val host = try {
            android.net.Uri.parse(currentUrl).host
        } catch (_: Exception) {
            null
        }
        // Fase 7: dispatch aksi Studio di Rust (studio_maybe_run).
        val next = rustOr({ "" }) { RustBridge.nativeBridgeStudioMaybeRun(host, pendingStudioAction, studioRunning) }
        when (next) {
            "fail_not_studio" -> {
                failStudio("bukan halaman YouTube Studio: $currentUrl (mungkin belum login di Space ini)")
                return
            }
            "dashboard", "videos", "upload" -> {
                studioRunning = true
                writeStudioStatus("running", "memeriksa interstitial Studio")
                runStudioDismissInterstitial({
                    when (next) {
                        "dashboard" -> {
                            writeStudioStatus("running", "membaca dasbor channel")
                            runStudioDashboard(2)
                        }
                        "videos" -> {
                            writeStudioStatus("running", "membuka halaman Content")
                            runStudioGoContent({ runStudioVideos(5) })
                        }
                        else -> {
                            writeStudioStatus("running", "mencari tombol Create di Studio")
                            runStudioUploadDiagnose(5)
                        }
                    }
                })
            }
        }
    }


    /** Tap beneran di koordinat WebView (pola ttsTapAt v0.1.48):
     *  dispatchTouchEvent DOWN + UP (120 ms). Dipakai fallback klik
     *  tombol Schedule/Publish bila JS .click() diam, dan sejak
     *  v0.1.65 juga tombol Create (menu tidak kebuka sesudah klik
     *  JS). Tap fallback selalu SEKALI per pemanggilan (tombol
     *  satu-kali; klik ganda menu/Next bisa menutup menu atau
     *  melompati langkah). v0.1.66: sebelum tap, keadaan
     *  diverifikasi sekali lagi di studioClickThenVerify — tap tidak
     *  jalan bila menu sudah kebuka (klik JS lambat). */
    private fun studioTapAt(x: Float, y: Float) {
        val now = android.os.SystemClock.uptimeMillis()
        val down = android.view.MotionEvent.obtain(now, now, android.view.MotionEvent.ACTION_DOWN, x, y, 0)
        webView.dispatchTouchEvent(down)
        down.recycle()
        studioHandler.postDelayed({
            val up = android.view.MotionEvent.obtain(now, android.os.SystemClock.uptimeMillis(), android.view.MotionEvent.ACTION_UP, x, y, 0)
            webView.dispatchTouchEvent(up)
            up.recycle()
        }, 120)
    }

    /** JS: cari tombol terlihat dari daftar label (aria-label persis
     *  ATAU teks persis, tanpa peduli huruf besar-kecil — pola tiga
     *  lapis v0.1.46). v0.1.66: pilih kandidat yang BENAR-BENAR
     *  terlihat — offsetParent non-null saja tidak cukup (elemen di
     *  drawer/menu tersembunyi atau di luar viewport tetap lolos,
     *  jadi klik JS + tap beneran bisa mendarat di tombol yang tidak
     *  pernah dilihat pengguna). Syarat terlihat: offsetParent
     *  non-null DAN rect di dalam viewport (lebar/tinggi > 0, tidak
     *  di luar layar) DAN computed style visibility/display DAN
     *  opacity > 0. Bila ada beberapa kandidat, yang terlihat
     *  didahulukan (urutan DOM di antara yang terlihat). Bila tidak
     *  ada yang terlihat: "0|". Mode "click": klik dan balik
     *  "1|label"; mode "rect": balik "x|y|label" titik tengah
     *  (CSS px) — rect yang dipakai tap adalah rect elemen terlihat
     *  yang sama. Tombol yang nonaktif dilewati (kliknya tidak
     *  berbuat apa-apa). dialogScope=true mencari di dalam dialog
     *  upload (ytcp-uploads-dialog) supaya tidak kena tombol halaman
     *  di belakang modal. */
    private fun studioButtonJs(mode: String, labelsJson: String, dialogScope: Boolean): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioButton(mode, labelsJson, dialogScope) }
    }


    /** JS: klik radio dari daftar label (teks baris mengandung label).
     *  Cari [role=radio]/input[type=radio]/tp-yt-paper-radio-button
     *  dulu, lalu baris label yang mengandung radio di dalamnya.
     *  Balik "1|label" bila radio kini tercentang, "clicked|label"
     *  bila diklik tapi status tidak bisa dibaca, "0|" bila tidak
     *  ketemu. Dipakai audience + visibilitas (dialog upload). */
    private fun studioRadioJs(labelsJson: String, dialogScope: Boolean): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioRadio(labelsJson, dialogScope) }
    }


    /** JS: isi kolom Studio dari peran (title/description/date/time).
     *  Cari dari aria-label/placeholder (EN+ID), lalu isi: focus +
     *  select-all + insertText, fallback setter + event input/change
     *  (pola ttsFillJs). Balik "len|120 karakter pertama isi"
     *  (baca-balik untuk verifikasi). */
    private fun studioFillJs(role: String, text: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioFill(role, text) }
    }


    /** JS: dump kontrol terlihat (maks 15 tombol + 8 kolom isian)
     *  untuk detail gagal — pola runTtsDumpButtons/runTtsDumpStyle. */
    private fun studioDumpJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioDump() }
    }


    /** Poll verifikasi keadaan (JS balik "1") — maks triesLeft kali,
     *  intervalMs sekali (default 1 dtk). Dipakai sesudah tiap klik
     *  (menu/dialog butuh waktu animasi; jangan tembak sekali lalu
     *  gagal). */
    private fun studioVerifyLoop(verifyJs: String, triesLeft: Int, onOk: () -> Unit, onFail: () -> Unit, intervalMs: Long = 1000) {
        webView.evaluateJavascript(verifyJs) { raw ->
            val ok = cleanJs(raw) == "1"
            if (ok) {
                onOk()
            } else if (triesLeft > 1) {
                studioHandler.postDelayed({ studioVerifyLoop(verifyJs, triesLeft - 1, onOk, onFail, intervalMs) }, intervalMs)
            } else {
                onFail()
            }
        }
    }

    /** Klik tombol dari daftar label lalu verifikasi keadaan berikut.
     *  Urutan: klik JS -> tunggu 1200 ms -> verifikasi (3x, interval
     *  verifyIntervalMs) -> bila gagal dan allowTap: baca rect tombol
     *  -> verifikasi sekali lagi SEBELUM tap (menu bisa kebuka lambat
     *  sesudah klik JS — tap di atas menu yang sudah kebuka malah
     *  menutupnya lagi, race v0.1.66) -> bila masih tertutup, tap
     *  beneran sekali di rect tombol lalu verifikasi lagi (2x); bila
     *  tombol sudah tidak ada (aksi berhasil tapi verifikasi lambat),
     *  verifikasi sekali lagi sebelum gagal. onFail membawa alasan +
     *  jejak percobaan: "noclick" (tombol tidak ketemu / tidak ada
     *  yang terlihat) atau "noverify" (keadaan tidak berubah),
     *  diikuti hasil tiap langkah dalam kurung — dipakai detail
     *  gagal langkah Create. */
    private fun studioClickThenVerify(
        labelsJson: String,
        verifyJs: String,
        dialogScope: Boolean,
        allowTap: Boolean,
        onOk: () -> Unit,
        onFail: (String) -> Unit,
        verifyIntervalMs: Long = 1000
    ) {
        webView.evaluateJavascript(studioButtonJs("click", labelsJson, dialogScope)) { raw ->
            val clicked = cleanJs(raw).split("|").getOrNull(0) == "1"
            if (!clicked) {
                onFail("noclick (tombol tidak ketemu / tidak ada kandidat terlihat)")
                return@evaluateJavascript
            }
            studioHandler.postDelayed({
                studioVerifyLoop(verifyJs, 3, onOk, {
                    if (!allowTap) {
                        onFail("noverify (klik JS ok; menu=0 sesudah verifikasi 3x @${verifyIntervalMs}ms)")
                    } else {
                        webView.evaluateJavascript(studioButtonJs("rect", labelsJson, dialogScope)) { raw3 ->
                            val rp = cleanJs(raw3).split("|")
                            val rx = rp.getOrNull(0)?.toFloatOrNull()
                            val ry = rp.getOrNull(1)?.toFloatOrNull()
                            if (rx == null || ry == null) {
                                // Tombol hilang — mungkin aksi berhasil
                                // tapi verifikasi lambat: verifikasi lagi.
                                studioVerifyLoop(verifyJs, 2, onOk, { onFail("noverify (klik JS ok; tombol hilang; menu=0 sesudah verifikasi 2x)") })
                                return@evaluateJavascript
                            }
                            // v0.1.66: verifikasi sekali lagi SEBELUM tap —
                            // menu yang kebuka lambat sesudah klik JS
                            // tidak boleh ditutup lagi oleh tap fallback.
                            webView.evaluateJavascript(verifyJs) { rawV ->
                                val openNow = cleanJs(rawV) == "1"
                                if (openNow) {
                                    onOk()
                                    return@evaluateJavascript
                                }
                                val scale = webView.scale
                                studioTapAt(rx * scale, ry * scale)
                                studioHandler.postDelayed({
                                    studioVerifyLoop(verifyJs, 2, onOk, { onFail("noverify (klik JS ok; menu=0 sesudah verifikasi 3x @${verifyIntervalMs}ms; tap beneran rect=${rx}x${ry}; menu=0 sesudah tap + verifikasi 2x)") })
                                }, 1200)
                            }
                        }
                    }
                }, verifyIntervalMs)
            }, 1200)
        }
    }

    /** JS dasbor: urai ringkasan channel dari innerText. Bentuk teks
     *  sudah dibuktikan snapshot live: "Your channel DInfokan",
     *  "Current subscribers 68", "Summary Last 28 days Views 66.6K —
     *  Watch time (hours) 324.2", seksi "Top content" (judul + views
     *  per baris). Field yang tidak terurai = "" (bukan gagal) — teks
     *  mentah tetap ada di snapshot /page. Balik '§'-delimited
     *  (pola pageSnapshotJs): channel§subs§views28§watch28§top5
     *  (top5 = judul^views, dipisah '~'). */
    private fun studioDashboardJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioDashboard() }
    }


    /** JS siap-dasbor (v0.1.61): dasbor baru dianggap siap diurai
     *  bila teks khasnya sudah ada ("Current subscribers" / "Channel
     *  dashboard" + angka) — angka analitik dimuat belakangan, jadi
     *  urai tanpa tunggu = semua field kosong. */
    private fun studioDashboardReadyJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioDashboardReady() }
    }


    /** JS interstitial Studio (v0.1.62): halaman "Try out the YouTube
     *  Studio app" muncul sesudah install — dasbor tidak tampil,
     *  tombol Create tidak ada. Balik 'clean' (tidak ada interstitial),
     *  'clicked' (elemen "CONTINUE TO STUDIO" diklik), atau 'notfound'
     *  (teks interstitial ada tapi elemen kliknya tidak ketemu).
     *  Elemen dicari di button/a/div/span/[role]/[onclick] — bukan
     *  cuma <button> (diagnose menemukan daftar tombol KOSONG di
     *  halaman ini, jadi elemennya bukan <button>). Cocok teks
     *  persis (tanpa peduli huruf) dan pilih yang paling dalam,
     *  supaya tidak kena wadah yang teksnya cuma mengandung label
     *  itu. "GET THE APP" tidak pernah diklik (membuka Play Store). */
    private fun studioInterstitialJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioInterstitial() }
    }


    /** JS dasbor muncul (v0.1.62): tombol Create ada ATAU teks khas
     *  dasbor ada. Balik '1'/'0'. Dipakai poll sesudah klik
     *  "CONTINUE TO STUDIO" — halaman interstitial tidak punya
     *  keduanya, jadi '1' berarti interstitial sudah pergi. */
    private fun studioDashboardAppearedJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioDashboardAppeared() }
    }


    /** Gagal jujur dengan bukti (v0.1.62): 300 karakter pertama teks
     *  extra (v0.1.66) ditempel sesudah prefix bila tidak kosong.
     *  halaman + dump kontrol — pola runStudioWaitDialog. Param
     */
    private fun studioEvidenceDiagJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioEvidenceDiag() }
    }


    private fun failStudioWithEvidence(prefix: String, extra: String = "") {
        val diagJs = studioEvidenceDiagJs()
        webView.evaluateJavascript(diagJs) { rawDiag ->
            val diag = cleanJs(rawDiag).take(300)
            webView.evaluateJavascript(studioDumpJs()) { rawDump ->
                val dump = cleanJs(rawDump).take(300)
                failStudio("$prefix${if (extra.isNotBlank()) " ($extra)" else ""} (teks halaman: $diag; $dump)")
            }
        }
    }

    /** JS probe tombol Create (v0.1.66): hitung kandidat berlabel
     *  Create/Buat, berapa yang terlihat (syarat yang sama dengan
     *  studioButtonJs), tag + rect + dalam-viewport kandidat
     *  terpilih, dan apakah menu ("Upload videos") sudah kebuka.
     *  Balik 'ditemukan|terlihat|tag|x,y,w,h|dalamViewport|menu'. */
    private fun studioCreateProbeJs(labelsJson: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioCreateProbe(labelsJson) }
    }


    /** Gagal jujur langkah Create dengan bukti (v0.1.66): alasan +
     *  jejak percobaan dari studioClickThenVerify (klik JS, hasil
     *  verifikasi, rect tap), probe tombol Create (ditemukan /
     *  terlihat / tag / rect / dalam-viewport / menu), 300 karakter
     *  pertama teks halaman + dump kontrol — pola
     *  failStudioWithEvidence. */
    private fun failStudioCreateMenu(reason: String) {
        val labels = org.json.JSONArray(listOf("create", "buat")).toString()
        webView.evaluateJavascript(studioCreateProbeJs(labels)) { rawProbe ->
            val p = cleanJs(rawProbe).split("|")
            val probe = "Create: ditemukan=${p.getOrNull(0) ?: "?"} terlihat=${p.getOrNull(1) ?: "?"} tag=${p.getOrNull(2) ?: "?"} rect=${p.getOrNull(3) ?: "?"} dalamViewport=${p.getOrNull(4) ?: "?"} menu=${p.getOrNull(5) ?: "?"}"
            failStudioWithEvidence("menu Create tidak kebuka sesudah klik tombol Create ($reason)", probe)
        }
    }

    /** Singkirkan interstitial Studio sebelum alur apa pun (v0.1.62).
     *  Tanpa interstitial -> onOk langsung. Sesudah klik
     *  "CONTINUE TO STUDIO", poll ~10 dtk sampai dasbor muncul;
     *  bila interstitial tetap ada, gagal jujur dengan bukti teks
     *  halaman. Dipakai upload + dashboard + videos — ketiganya
     *  mentok di langkah pertama bila interstitial muncul. */
    private fun runStudioDismissInterstitial(onOk: () -> Unit) {
        if (pendingStudioAction == null) return
        webView.evaluateJavascript(studioInterstitialJs()) { raw ->
            val res = cleanJs(raw)
            when (res) {
                "clean" -> onOk()
                "notfound" -> failStudioWithEvidence("interstitial Studio tidak bisa disingkirkan — elemen 'CONTINUE TO STUDIO' tidak ketemu")
                else -> studioVerifyLoop(studioDashboardAppearedJs(), 10, onOk, {
                    failStudioWithEvidence("interstitial Studio masih ada sesudah klik 'CONTINUE TO STUDIO'")
                })
            }
        }
    }

    /** Aksi dashboard: baca ringkasan channel dari dasbor Studio.
     *  v0.1.61 - TUNGGU SIAP DULU: periksa teks khas dasbor sebelum
     *  mengurai; bila hasil urai pertama KOSONG semua, ulangi sekali
     *  sesudah ~10 dtk. Bila tetap kosong, status tetap "done"
     *  (field kosong bukan gagal) TAPI detail menyatakan eksplisit
     *  bacaannya kosong dan halaman mungkin belum lengkap — bukan
     *  field kosong diam-diam. */
    

    private fun runStudioDashboard(triesLeft: Int) {
        if (pendingStudioAction == null) return
        webView.evaluateJavascript(studioDashboardReadyJs()) { rawReady ->
            val ready = cleanJs(rawReady) == "1"
            // Fase 7: keputusan siap/tunggu di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchStudioDashboardReady(ready, triesLeft.toLong()) }
            if (parseOrchTransition(t).next == "continue") {
                // continue: dasbor siap — baca + urai.
                webView.evaluateJavascript(studioDashboardJs()) { raw ->
                    val clean = cleanJs(raw)
                    // Fase 4: urai dasbor di Rust (JSON data); null = field
                    // < 5 / native gagal -> default aman.
                    val dashJson = rustOr({ null }) { RustBridge.nativeExecutorParseStudioDashboard(clean) }
                    if (dashJson != null) {
                        val d = org.json.JSONObject(dashJson)
                        val channel = d.optString("channel")
                        val subs = d.optString("subscribers")
                        val views = d.optString("views28d")
                        val watch = d.optString("watchHours28d")
                        val topArr = d.optJSONArray("topVideos") ?: org.json.JSONArray()
                        // allEmpty dihitung di Kotlin (isBlank, bukan
                        // isEmpty Rust) supaya field berisi spasi saja
                        // tetap dihitung kosong seperti sebelumnya.
                        val allEmpty = channel.isBlank() && subs.isBlank() &&
                            views.isBlank() && watch.isBlank() && topArr.length() == 0
                        val data = org.json.JSONObject().apply {
                            put("channel", channel)
                            put("subscribers", subs)
                            put("views28d", views)
                            put("watchHours28d", watch)
                            put("topVideos", topArr)
                        }
                        // Fase 7: keputusan dasbor terurai di Rust.
                        val t2 = try {
                            RustBridge.nativeOrchStudioDashboardParsed(
                                allEmpty, studioDashboardEmptyRetried, channel, subs, topArr.length().toLong()
                            )
                        } catch (_: Throwable) {
                            ""
                        }
                        applyStudioTransition(t2, data = data)
                    } else {
                        // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
                    }
                }
            } else {
                applyStudioTransition(t)
            }
        }
    }


    /** Dasbor selesai dibaca tapi kosong: tetap "done" (field kosong
     *  bukan gagal), detail menyatakan kosong secara eksplisit. */
    private fun finishStudioDashboardEmpty(reason: String) {
        studioRunning = false
        pendingStudioAction = null
        // Fase 8: data + detail dibangun Rust (browser_logic),
        // ekspresi lama bila native gagal / null.
        val data = rustOr<String?>({ null }) { RustBridge.nativeBrowserStudioDashboardEmptyDataJson() }
            ?.let { try { org.json.JSONObject(it) } catch (_: Exception) { null } }
            ?: org.json.JSONObject().apply {
                put("channel", "")
                put("subscribers", "")
                put("views28d", "")
                put("watchHours28d", "")
                put("topVideos", org.json.JSONArray())
            }
        val detail = rustOr({ "dasbor dibaca KOSONG — $reason; halaman mungkin belum lengkap (channel: ?, subscriber: ?, 0 video teratas)" }) {
            RustBridge.nativeBrowserStudioDashboardEmptyDetail(reason)
                ?: "dasbor dibaca KOSONG — $reason; halaman mungkin belum lengkap (channel: ?, subscriber: ?, 0 video teratas)"
        }
        writeStudioStatus("done", detail, data)
    }

    /** Buka halaman Content (SPA — klik nav, bukan loadUrl penuh).
     *  "Konten". Verifikasi: pathname mengandung /videos.
     *  Jalur pertama: klik link a[href*="/videos"] (paling andal —
     *  nav Studio pakai anchor). Jalur kedua: label nav "Content" /
     */
    private fun studioGoContentVerifyJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioGoContentVerify() }
    }


    private fun studioGoContentHrefJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioGoContentHref() }
    }


    private fun runStudioGoContent(onOk: () -> Unit) {
        if (pendingStudioAction == null) return
        if (currentUrl.contains("/videos")) {
            onOk()
            return
        }
        val hrefJs = studioGoContentHrefJs()
        val verifyJs = studioGoContentVerifyJs()
        webView.evaluateJavascript(hrefJs) { raw ->
            val ok = cleanJs(raw) == "1"
            // Fase 7: keputusan jalur Content di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchStudioGoContentHref(ok) }
            if (parseOrchTransition(t).next == "verify_loop") {
                studioVerifyLoop(verifyJs, 5, onOk, {
                    runStudioGoContentByLabel(onOk)
                })
            } else {
                runStudioGoContentByLabel(onOk)
            }
        }
    }


    private fun runStudioGoContentByLabel(onOk: () -> Unit) {
        val labels = org.json.JSONArray(listOf("content", "konten")).toString()
        val verifyJs = studioGoContentVerifyJs()
        studioClickThenVerify(labels, verifyJs, false, false, onOk, {
            failStudio("menu Content tidak ketemu di dasbor Studio")
        })
    }

    /** JS daftar Content: baris video dari link judul
     *  a[href="/video/<id>/edit"] (maks 10, unik per id). Per baris:
     *  judul^url-edit^visibilitas^tanggal^views (dipisah '~').
     *  Visibilitas dari teks baris (Scheduled/Public/Private/
     *  Unlisted + padanan ID). Tanggal dari pola "Nov 22, 2026"
     *  atau "22 Nov 2026". Views = angka pertama sesudah tanggal
     *  (kolom urutan: visibilitas, tanggal, views, komentar, suka). */
    private fun studioVideosJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioVideos() }
    }


    /** Aksi videos: daftar 10 video pertama halaman Content. */
    

    private fun runStudioVideos(triesLeft: Int) {
        if (pendingStudioAction == null) return
        webView.evaluateJavascript(studioVideosJs()) { raw ->
            val clean = cleanJs(raw)
            if (clean.isBlank()) {
                // Fase 7: keputusan daftar kosong di Rust (orchestrator).
                val t = rustOr({ "" }) { RustBridge.nativeOrchStudioVideosBlank(triesLeft.toLong()) }
                applyStudioTransition(t)
                return@evaluateJavascript
            }
            // Fase 4: urai daftar Content di Rust (JSON {"videos":[...]}).
            val videosJson = rustOr({ null }) { RustBridge.nativeExecutorParseStudioVideos(clean) }
            val arr = if (videosJson != null) {
                org.json.JSONObject(videosJson).optJSONArray("videos") ?: org.json.JSONArray()
            } else {
                org.json.JSONArray()
            }
            val data = org.json.JSONObject().apply { put("videos", arr) }
            // Fase 7: keputusan daftar terurai di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchStudioVideosDone(arr.length().toLong()) }
            applyStudioTransition(t, data = data)
        }
    }


    /** Langkah 1 upload: diagnose halaman Studio. Gagal jujur bila
     *  verifikasi akhir) + bahasa UI halaman (format tanggal).
     *  belum login (halaman sign-in Google) atau tombol Create tidak
     *  ketemu sesudah 5x2 dtk (bawa dump kontrol). Sambil jalan,
     *  tangkap channel id dari URL dasbor (dipakai URL Content saat
     */
    private fun studioCreateMenuOpenJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioCreateMenuOpen() }
    }


    private fun studioUploadDiagnoseJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioUploadDiagnose() }
    }


    

    /** Fase 7: buka menu Create (klik "Create" + verifikasi menu
     *  kebuka) — diekstrak dari runStudioUploadDiagnose. */
    private fun studioOpenCreateMenu() {
        val labels = org.json.JSONArray(listOf("create", "buat")).toString()
        val verifyJs = studioCreateMenuOpenJs()
        // v0.1.66: verifikasi 3x @2 dtk (bukan 1 dtk) — menu bisa
        // kebuka lambat sesudah klik JS; tap fallback baru jalan
        // sesudah jendela itu, dan gagal membawa bukti probe.
        studioClickThenVerify(labels, verifyJs, false, true, onOk = { runStudioClickUploadMenu() }, onFail = { reason ->
            failStudioCreateMenu(reason)
        }, verifyIntervalMs = 2000)
    }

    private fun runStudioUploadDiagnose(triesLeft: Int) {
        if (pendingStudioAction == null) return
        val js = studioUploadDiagnoseJs()
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 4: keputusan diagnose upload di Rust
            // ("keputusan\nbahasa"); studioUiLang disetel sebelum
            // percabangan seperti aslinya.
            val (decision, lang) = try {
                val packed = RustBridge.nativeExecutorStudioUploadDiagnoseDecision(clean, triesLeft.toLong())
                val p = packed.split("\n", limit = 2)
                val lg = p.getOrNull(1).orEmpty()
                studioUiLang = lg
                p.getOrNull(0).orEmpty() to lg
            } catch (_: Throwable) {
                "" to ""
            }
            // Fase 7: keputusan diagnose upload di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchStudioUploadDiagnose(decision, triesLeft.toLong()) }
            // Channel id dari URL — hanya bila lanjut buka menu Create
            // (persis aslinya: ekstraksi sebelum tulis status).
            if (parseOrchTransition(t).next == "open_create_menu") {
                val chanId = rustOr({ Regex("/channel/(UC[A-Za-z0-9_-]+)").find(currentUrl)?.groupValues?.getOrNull(1) }) { RustBridge.nativeExecutorExtractStudioChannelId(currentUrl) }
                if (chanId != null) studioChannelId = chanId
            }
            applyStudioTransition(t)
        }
    }


    /** Langkah 2 upload: klik "Upload videos" di menu Create. Tanpa
     *  Verifikasi: menu ketutup (item "Upload videos" hilang).
     *  tap ulang (klik ganda membuka chooser 2x — file _inbox sudah
     *  terpakai, chooser kedua jatuh ke pemilih file di layar).
     */
    private fun studioUploadMenuGoneJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioUploadMenuGone() }
    }


    private fun runStudioClickUploadMenu() {
        if (pendingStudioAction == null) return
        val labels = org.json.JSONArray(listOf("upload videos", "upload video", "unggah video")).toString()
        val verifyJs = studioUploadMenuGoneJs()
        studioClickThenVerify(labels, verifyJs, false, false, { runStudioWaitDialog(30) }, {
            failStudio("menu 'Upload videos' tidak ketemu sesudah menu Create kebuka")
        })
    }

    /** JS posisi tengah "Select files" (v0.1.63, diubah v0.1.64):
     *  cari di dalam dialog upload (ytcp-uploads-dialog) di
     *  button/a/div/span/[role="button"]/[role="link"]/[onclick] —
     *  teks persis tanpa peduli huruf, elemen paling dalam (pola
     *  interstitial v0.1.62 — kontrol Studio bukan selalu
     *  <button>). Elemen di-scroll ke tengah viewport dulu, lalu
     *  balik 'x|y' titik tengahnya (CSS px) atau '0' bila tidak
     *  ketemu. v0.1.64: TIDAK lagi klik JS di sini — klik .click()
     *  tidak memicu chooser (Chrome butuh gestur terpercaya);
     *  pemanggil mengetuk rect ini beneran via studioTapAt
     *  (pola ttsTapAt v0.1.48, dipakai Schedule/Publish v0.1.60). */
    private fun studioSelectFilesJs(labelsJson: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioSelectFiles(labelsJson) }
    }


    /** Tap beneran "Select files" di dialog upload (v0.1.63,
     *  diubah v0.1.64): picu onShowFileChooser yang menyodorkan
     *  file _inbox pending. v0.1.64: klik JS .click() TIDAK memicu
     *  chooser (Chrome butuh gestur terpercaya — preseden tombol
     *  Download TTS v0.1.51), jadi tombol diketuk beneran:
     *  baca rect dari studioSelectFilesJs lalu dispatchTouchEvent
     *  di titik tengahnya via studioTapAt (CSS px x webView.scale,
     *  pola ttsTapAt v0.1.48 — TANPA koordinat mati, rect dibaca
     *  live dari DOM tiap tap). Sesudah tap, tunggu 2 dtk lalu
     *  lanjutkan poll tunggu dialog (chooser dipanggil async oleh
     *  Chromium). Tombol tidak ketemu -> gagal jujur dengan bukti
     *  teks halaman. */
    private fun runStudioClickSelectFiles(triesLeft: Int) {
        if (pendingStudioAction == null) return
        val labels = org.json.JSONArray(listOf("select files", "pilih file")).toString()
        webView.evaluateJavascript(studioSelectFilesJs(labels)) { raw ->
            val clean = cleanJs(raw)
            val parts = clean.split("|")
            val rx = parts.getOrNull(0)?.toFloatOrNull()
            val ry = parts.getOrNull(1)?.toFloatOrNull()
            val scale = webView.scale
            val valid = clean != "0" && clean.isNotBlank() && rx != null && ry != null
            // Fase 7: keputusan tap "Select files" di Rust (orchestrator).
            val t = try {
                RustBridge.nativeOrchStudioSelectFiles(
                    valid, ((rx ?: 0f) * scale).toInt().toLong(), ((ry ?: 0f) * scale).toInt().toLong()
                )
            } catch (_: Throwable) {
                ""
            }
            applyStudioTransition(t, tries = triesLeft, tapX = (rx ?: 0f) * scale, tapY = (ry ?: 0f) * scale)
        }
    }


    /** Langkah 3 upload (v0.1.61, diubah v0.1.63): tunggu dialog
     *  chooser tidak pernah tersaji, gagal jujur dengan bukti.
     *  upload kebuka + file benar tersaji ke chooser (flag
     *  studioChooserServed dari cabang onShowFileChooser). Dialog
     *  diterima bila ada kolom judul ATAU heading "Upload videos" /
     *  "Unggah video" di dalam dialog; nama file yang dipilih dicek
     *  kemunculannya di teks halaman DAN di nilai kolom isian
     *  (judul terisi nama file sesudah dipilih — nilai input tidak
     *  masuk innerText). Poll 30x1 dtk. Bila dialog tidak kebuka,
     *  detail gagal membawa bukti: 300 karakter pertama teks
     *  halaman + label tombol + ada/tidaknya dialog, file-input,
     *  dan flag chooser — supaya penyebabnya bisa dibaca tanpa
     *  menebak. v0.1.63: dialog kebuka TANPA flag chooser BUKAN
     *  lagi gagal langsung — klik menu "Upload videos" membuka
     *  dialog TANPA memicu chooser, jadi eksekutor mengetuk "Select
     *  files" sendiri (sekali saja per run) buat memicunya; berlaku
     *  sama untuk dialog yang baru dibuka run ini maupun dialog
     *  sisa sesi sebelumnya (keduanya dipulihkan dengan cara yang
     *  sama, tanpa dibedakan). v0.1.64: tap-nya tap beneran
     *  (dispatchTouchEvent di rect tombol, pola studioTapAt) —
     *  klik JS .click() tidak memicu chooser. Sesudah tap, poll
     *  sampai nama file
     *  muncul; bila anggaran habis dan chooser sudah tersaji, tetap
     *  lanjut isi judul — nama file bisa tidak tampil sebagai teks
     *  dan isi judul punya verifikasi baca-balik sendiri. Bila
     */
    private fun studioWaitDialogDiagJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioWaitDialogDiag() }
    }


    private fun studioWaitDialogJs(fileName: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioWaitDialog(fileName) }
    }


    

    private fun runStudioWaitDialog(triesLeft: Int) {
        if (pendingStudioAction == null) return
        val fileName = studioUploadFileName
        val js = studioWaitDialogJs(fileName ?: "")
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 4: keputusan tunggu dialog di Rust (flag chooser
            // + klik Select files + sisa anggaran).
            val decision = try {
                RustBridge.nativeExecutorStudioWaitDialogDecision(
                    clean, studioChooserServed, studioSelectFilesClicked, triesLeft.toLong()
                )
            } catch (_: Throwable) {
                ""
            }
            // Fase 7: keputusan tunggu dialog di Rust (orchestrator).
            val fileSeen = clean.split("|").getOrNull(1) == "1"
            val t = rustOr({ "" }) { RustBridge.nativeOrchStudioWaitDialog(decision, fileSeen, studioChooserServed, triesLeft.toLong()) }
            applyStudioTransition(t)

        }
    }

    /** Langkah 4 upload: isi kolom judul (wajib). Kolom sudah terisi
     *  nama file — select-all + insertText menggantinya. Verifikasi
     *  baca-balik: isi HARUS diawali judul (bila menempel di belakang
     *  nama file, gagal — jangan kirim judul salah). */
    private fun runStudioFillTitle() {
        val title = pendingStudioTitle ?: return
        webView.evaluateJavascript(studioFillJs("title", title)) { raw ->
            val parts = cleanJs(raw).split("|")
            val len = parts.getOrNull(0)?.toIntOrNull() ?: 0
            val head = parts.getOrNull(1) ?: ""
            // Fase 7: verifikasi baca-balik judul di Rust (orchestrator).
            val t = try {
                RustBridge.nativeOrchStudioFillTitle(
                    len > 0 && head.startsWith(title), !pendingStudioDescription.isNullOrBlank(), head.take(60)
                )
            } catch (_: Throwable) {
                ""
            }
            applyStudioTransition(t)
        }
    }


    /** Langkah 5 upload: isi kolom deskripsi (opsional — dilewati
     *  bila kosong). Verifikasi baca-balik: isi diawali 40 karakter
     *  pertama deskripsi. */
    private fun runStudioFillDescription() {
        val desc = pendingStudioDescription ?: return
        webView.evaluateJavascript(studioFillJs("description", desc)) { raw ->
            val parts = cleanJs(raw).split("|")
            val len = parts.getOrNull(0)?.toIntOrNull() ?: 0
            val head = parts.getOrNull(1) ?: ""
            // Fase 7: verifikasi baca-balik deskripsi di Rust.
            val t = try {
                RustBridge.nativeOrchStudioFillDescription(
                    len > 0 && head.startsWith(desc.take(40)), head.take(60)
                )
            } catch (_: Throwable) {
                ""
            }
            applyStudioTransition(t)
        }
    }


    /** Langkah 6 upload: audience "No, it's not made for kids"
     *  (wajib — tanpa ini tombol Next tidak aktif). */
    private fun runStudioPickAudience() {
        if (pendingStudioAction == null) return
        val labels = org.json.JSONArray(listOf("no, it's not made for kids", "tidak, video ini tidak dibuat untuk anak-anak")).toString()
        webView.evaluateJavascript(studioRadioJs(labels, true)) { raw ->
            val parts = cleanJs(raw).split("|")
            // Fase 7: keputusan radio audience di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchStudioPickAudience(parts.getOrNull(0) ?: "") }
            applyStudioTransition(t)
        }
    }


    /** Langkah 7 upload: tunggu pemrosesan video selesai (maks 30
     *  supaya angka % tidak ketukar statistik dasbor di belakang.
     *  menit: 180x10 dtk). Status progres ditulis tiap 1 menit.
     *  Teks dibaca dari dialog upload saja (bukan seluruh halaman)
     */
    private fun studioProcessingJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioProcessing() }
    }


    

    private fun waitStudioProcessing(triesLeft: Int) {
        if (pendingStudioAction == null) return
        val js = studioProcessingJs()
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 4: keputusan tunggu pemrosesan di Rust
            // ("keputusan\npersen").
            val (decision, pct) = try {
                val packed = RustBridge.nativeExecutorStudioProcessingDecision(clean, triesLeft.toLong())
                val p = packed.split("\n", limit = 2)
                p.getOrNull(0).orEmpty() to p.getOrNull(1).orEmpty()
            } catch (_: Throwable) {
                "" to ""
            }
            // Fase 7: keputusan tunggu pemrosesan di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchStudioProcessing(decision, pct, triesLeft.toLong()) }
            applyStudioTransition(t)

        }
    }

    /** Langkah 8 upload: klik Next masuk ke langkah berikut.
     *  sampai aktif (maks 3 menit untuk checks, 30 dtk lainnya).
     *  Verifikasi pakai isi KHAS langkah tujuan (daftar langkah di
     *  sidebar menampilkan semua nama langkah, jadi nama langkah
     *  saja bukan bukti): elements = tombol "Add an end screen" /
     *  "Add cards"; checks = teks copyright / "No issues found";
     *  visibility = radio/button "Schedule". Tombol Next yang
     *  nonaktif (langkah Checks menunggu pemeriksaan) ditunggu
     */
    private fun studioNextVerifyJs(step: String): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioNextVerify(step) }
    }


    private fun runStudioNext(step: String) {
        if (pendingStudioAction == null) return
        val verifyJs = studioNextVerifyJs(step)
        val maxWait = if (step == "checks") 90 else 15
        waitStudioNextEnabled(step, verifyJs, maxWait)
    }

    private fun studioNextEnabledJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioNextEnabled() }
    }


    

    private fun waitStudioNextEnabled(step: String, verifyJs: String, triesLeft: Int) {
        if (pendingStudioAction == null) return
        val js = studioNextEnabledJs()
        webView.evaluateJavascript(js) { raw ->
            val clean = cleanJs(raw)
            // Fase 4: keputusan tombol Next di Rust.
            val decision = rustOr({ "" }) { RustBridge.nativeExecutorStudioNextEnabledDecision(clean, triesLeft.toLong()) }
            // Fase 7: keputusan tombol Next di Rust (orchestrator).
            val t = rustOr({ "" }) { RustBridge.nativeOrchStudioNextEnabled(decision, step, triesLeft.toLong()) }
            applyStudioTransition(t, verifyJs = verifyJs)

        }
    }

    /** Langkah 9 upload: pilih visibilitas. "now" = radio Public,
     *  lalu tombol Publish. Jadwal = radio Schedule, lalu isi
     *  tanggal + jam. */
    private fun runStudioVisibility() {
        if (pendingStudioAction == null) return
        val schedule = pendingStudioSchedule ?: "now"
        if (schedule == "now") {
            writeStudioStatus("running", "memilih visibilitas Public")
            val labels = org.json.JSONArray(listOf("public", "publik")).toString()
            webView.evaluateJavascript(studioRadioJs(labels, true)) { raw ->
                val parts = cleanJs(raw).split("|")
                // Fase 7: keputusan radio visibilitas di Rust.
                val t = rustOr({ "" }) { RustBridge.nativeOrchStudioVisibility(parts.getOrNull(0) ?: "", false) }
                applyStudioTransition(t)
            }
        } else {
            writeStudioStatus("running", "memilih jadwal tayang")
            val labels = org.json.JSONArray(listOf("schedule", "jadwalkan")).toString()
            webView.evaluateJavascript(studioRadioJs(labels, true)) { raw ->
                val parts = cleanJs(raw).split("|")
                // Fase 7: keputusan radio visibilitas di Rust.
                val t = rustOr({ "" }) { RustBridge.nativeOrchStudioVisibility(parts.getOrNull(0) ?: "", true) }
                applyStudioTransition(t)
            }
        }
    }


    /** Langkah 10 upload (hanya bila terjadwal): isi tanggal + jam
     *  tayang. Format tanggal mengikuti bahasa UI akun (EN MM/DD/YYYY,
     *  ID DD/MM/YYYY — dicek runStudioUploadDiagnose). Verifikasi
     *  baca-balik longgar: nilai berisi nomor hari + nomor bulan
     *  (atau nama bulan EN/ID). Jam EN dicoba dulu 24-jam, lalu
     *  12-jam ("2:30 PM") bila tidak menempel. */
    

    

    

    private fun runStudioFillSchedule() {
        val schedule = pendingStudioSchedule ?: return
        // Fase 4: urai jadwal di Rust ("ok|tanggal|jam" / "err|pesan").
        val (datePart, timePart) = try {
            val packed = RustBridge.nativeExecutorParseSchedule(schedule)
            val p = packed.split("|", limit = 3)
            if (p.getOrNull(0) == "err") {
                failStudio(p.getOrNull(1) ?: "format jadwal tidak valid: $schedule")
                return
            }
            p.getOrNull(1).orEmpty() to p.getOrNull(2).orEmpty()
        } catch (_: Throwable) {
            null ?: return
        }
        val dp = datePart.split("-")
        val dateText = try {
            RustBridge.nativeExecutorScheduleDateText(datePart, studioUiLang)
        } catch (_: Throwable) {
            if (studioUiLang == "id") {
                "${dp[2]}/${dp[1]}/${dp[0]}"
            } else {
                "${dp[1]}/${dp[2]}/${dp[0]}"
            }
        }
        writeStudioStatus("running", "mengisi tanggal + jam tayang ($schedule)")
        webView.evaluateJavascript(studioFillJs("date", dateText)) { raw ->
            val filled = cleanJs(raw).split("|")
            val dateVal = filled.getOrNull(1) ?: ""
            val day = dp[2].toIntOrNull() ?: 0
            val month = dp[1].toIntOrNull() ?: 0
            // Fase 4: verifikasi baca-balik tanggal di Rust.
            val dateOk = rustOr({ false }) { RustBridge.nativeExecutorScheduleDateOk(dateVal, day.toLong(), month.toLong(), dateText) }
            // Fase 7: verifikasi tanggal di Rust (orchestrator).
            val t = try {
                RustBridge.nativeOrchStudioScheduleDate(
                    (filled.getOrNull(0)?.toIntOrNull() ?: 0) > 0 && dateOk, dateVal
                )
            } catch (_: Throwable) {
                ""
            }
            if (parseOrchTransition(t).next == "continue") {
                // continue: tanggal menempel — isi jam.
                webView.evaluateJavascript(studioFillJs("time", timePart)) { raw2 ->
                    val filled2 = cleanJs(raw2).split("|")
                    val timeVal = filled2.getOrNull(1) ?: ""
                    // Fase 7: verifikasi jam di Rust (orchestrator).
                    val t2 = rustOr({ "" }) { RustBridge.nativeOrchStudioScheduleTime(timeVal, timePart, studioUiLang) }
                    if (parseOrchTransition(t2).next == "time12") {
                        // time12: jam 24-jam tidak menempel + bahasa EN —
                        // coba format 12-jam.
                        // Fase 4: jam 24-jam -> 12-jam di Rust; null (jam
                        // tidak bisa diurai / terlalu pendek) -> default aman.
                        val time12pair = try {
                            val t12 = RustBridge.nativeExecutorScheduleTime12h(timePart)
                            if (t12 != null) t12 to t12.substringBefore(" ") else "" to ""
                        } catch (_: Throwable) {
                            "" to ""
                        }
                        val time12 = time12pair.first
                        val hm = time12pair.second
                        webView.evaluateJavascript(studioFillJs("time", time12)) { raw3 ->
                            val filled3 = cleanJs(raw3).split("|")
                            val timeVal3 = filled3.getOrNull(1) ?: ""
                            // Fase 7: verifikasi jam 12-jam di Rust.
                            val t3 = rustOr({ "" }) { RustBridge.nativeOrchStudioScheduleTime12(timeVal3, time12, hm) }
                            applyStudioTransition(t3)
                        }
                    } else {
                        applyStudioTransition(t2)
                    }
                }
            } else {
                applyStudioTransition(t)
            }
        }
    }


    /** Langkah terakhir upload: klik Schedule (terjadwal) atau Publish
     *  video muncul di daftar (klik saja bukan bukti).
     *  (now). Satu-satunya langkah yang memakai tap beneran sebagai
     *  fallback (tombol satu-kali; dialog ketutup sesudah klik).
     *  Verifikasi: dialog upload ketutup (kolom judul hilang). Baru
     *  sesudah itu verifikasi isi Content — status "done" HANYA bila
     */
    private fun studioClickPublishVerifyJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioClickPublishVerify() }
    }


    private fun runStudioClickPublish() {
        if (pendingStudioAction == null) return
        val scheduled = (pendingStudioSchedule ?: "now") != "now"
        // Fase 8: label + teks status diputuskan Rust (browser_logic),
        // ekspresi lama bila native gagal / null.
        val legacyLabels = org.json.JSONArray(
            if (scheduled) listOf("schedule", "jadwalkan") else listOf("publish", "publikasikan")
        ).toString()
        val legacyRunning = if (scheduled) "menjadwalkan video" else "menerbitkan video"
        val labels = rustOr({ legacyLabels }) { RustBridge.nativeBrowserStudioPublishLabels(scheduled) ?: legacyLabels }
        val verifyJs = studioClickPublishVerifyJs()
        writeStudioStatus("running", rustOr({ legacyRunning }) { RustBridge.nativeBrowserStudioPublishRunningText(scheduled) ?: legacyRunning })
        studioClickThenVerify(labels, verifyJs, true, true, {
            writeStudioStatus("running", "video terkirim — memverifikasi di daftar Content")
            runStudioVerifyUpload(6)
        }, {
            failStudio("tombol ${if (scheduled) "Schedule" else "Publish"} tidak menyelesaikan upload")
        })
    }

    /** Verifikasi akhir upload: video HARUS muncul di daftar Content
     *  (cocok judul persis). Buka halaman Content lewat URL langsung
     *  (channel id dari diagnose) atau klik nav bila id tidak ketahuan. */
    private fun runStudioVerifyUpload(triesLeft: Int) {
        if (pendingStudioAction == null) return
        val title = pendingStudioTitle ?: return
        val contentUrl = studioChannelId?.let { "https://studio.youtube.com/channel/$it/videos" }
        // Fase 7: rute verifikasi di Rust (orchestrator): lewat URL
        // langsung (channel id ketahuan), klik nav (tidak ketahuan),
        // atau langsung cek.
        val t = try {
            RustBridge.nativeOrchStudioVerifyUploadRoute(
                contentUrl != null, contentUrl != null && currentUrl == contentUrl,
                currentUrl.contains("/videos")
            )
        } catch (_: Throwable) {
            ""
        }
        applyStudioTransition(t, title = title, tries = triesLeft, contentUrl = contentUrl)
    }


    private fun studioVerifyUploadCheckJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorStudioVerifyUploadCheck() }
    }


    private fun runStudioVerifyUploadCheck(title: String, triesLeft: Int) {
        if (pendingStudioAction == null) return
        // Fase 7: keputusan halaman Content di Rust (orchestrator).
        val tPage = rustOr({ "" }) { RustBridge.nativeOrchStudioVerifyCheckPage(currentUrl.contains("/videos"), triesLeft.toLong()) }
        if (parseOrchTransition(tPage).next == "continue") {
            // continue: sudah di halaman Content — cari video.
            val js = studioVerifyUploadCheckJs()
            webView.evaluateJavascript(js) { raw ->
                val clean = cleanJs(raw)
                // Fase 4: cari video di daftar Content di Rust (cocok
                // judul persis, tanpa peduli huruf besar-kecil).
                val foundId = try {
                    RustBridge.nativeExecutorFindVideoId(clean, title)
                } catch (_: Throwable) {
                    var id: String? = null
                    if (clean.isNotBlank()) {
                        for (row in clean.split("~")) {
                            val p = row.split("^")
                            if (p.size == 2 && p[0].equals(title, ignoreCase = true)) {
                                id = p[1]
                                break
                            }
                        }
                    }
                    id
                }
                val scheduled = (pendingStudioSchedule ?: "now") != "now"
                val data = if (foundId != null) {
                    org.json.JSONObject().apply {
                        put("title", title)
                        put("videoId", foundId)
                        put("videoUrl", "https://www.youtube.com/watch?v=$foundId")
                        put("visibility", if (scheduled) "scheduled" else "public")
                        if (scheduled) put("scheduledAt", pendingStudioSchedule)
                    }
                } else null
                // Fase 7: keputusan verifikasi video di Rust.
                val t = try {
                    RustBridge.nativeOrchStudioVerifyUploadCheck(
                        foundId != null, triesLeft.toLong(), scheduled, title
                    )
                } catch (_: Throwable) {
                    ""
                }
                applyStudioTransition(t, data = data)
            }
        } else {
            applyStudioTransition(tPage, title = title, tries = triesLeft)
        }
    }


    // ================= AKHIR STUDIO API =================

    /** Bersihkan data Space ini (v0.1.30) lalu muat halaman awal.
     *  Dijalankan DI DALAM proses Space (:spaceN) — CookieManager tiap
     *  proses punya toko cookie sendiri (dataDirectorySuffix), jadi
     *  MainActivity (proses utama) TIDAK BISA membersihkannya; hanya
     *  Space ini sendiri yang bisa. Menghapus: semua cookie (termasuk
     *  cookie .google.com yang rusak → Google 400), WebStorage
     *  (localStorage/IndexedDB), cache WebView, plus file status login
     *  + limit Space ini supaya chip Beranda jujur lagi. File unduhan
     *  TIDAK disentuh. removeAllCookies bersifat async — halaman awal
     *  dimuat di callback-nya; pengaman 3 detik bila callback telat. */
    private fun clearSpaceDataAndLoad(home: String, expectedSuffix: String? = null) {
        // v0.1.31 — pengaman lintas-Space: clear HANYA jalan bila suffix
        // yang diminta pengirim sama dengan suffix proses ini. Kalau
        // tidak cocok (intent nyasar / slot salah), BATALKAN — jangan
        // pernah menghapus data Space lain. Temuan HP: clear Space 8
        // ikut menghapus Space 7 (17 Nov ~15:xx).
        // Fase 6: pengaman suffix diputuskan Rust
        // (ui_nav::clear_suffix_guard).
        val suffixOk = try {
            RustBridge.nativeUiNavClearGuard(expectedSuffix, dataDirectorySuffix)
        } catch (t: Throwable) {
            expectedSuffix == null || expectedSuffix == dataDirectorySuffix
        }
        if (!suffixOk) {
            android.widget.Toast.makeText(
                this, "Batal: Space tidak cocok — data TIDAK dihapus",
                android.widget.Toast.LENGTH_LONG
            ).show()
            if (::webView.isInitialized) webView.loadUrl(home)
            return
        }
        try {
            android.webkit.CookieManager.getInstance().removeAllCookies {
                try {
                    android.webkit.WebStorage.getInstance().deleteAllData()
                } catch (_: Exception) {
                }
                try {
                    if (::webView.isInitialized) webView.clearCache(true)
                } catch (_: Exception) {
                }
                try {
                    java.io.File(filesDir, "space_${dataDirectorySuffix}.txt").delete()
                    java.io.File(filesDir, "space_${dataDirectorySuffix}_limit.txt").delete()
                } catch (_: Exception) {
                }
                try {
                    android.webkit.CookieManager.getInstance().flush()
                } catch (_: Exception) {
                }
                runOnUiThread {
                    Toast.makeText(
                        this,
                        "Data Space dibersihkan — memuat ulang",
                        Toast.LENGTH_SHORT
                    ).show()
                    if (::webView.isInitialized) webView.loadUrl(home)
                }
            }
        } catch (_: Exception) {
            if (::webView.isInitialized) webView.loadUrl(home)
        }
        rootLayout.postDelayed({
            if (::webView.isInitialized && webView.url == null) {
                webView.loadUrl(home)
            }
        }, 3000)
    }

    /** v0.1.31: animasi sentuh ringan — tombol mengecil ke 0,88x saat
     *  ditekan, kembali saat dilepas. Mengembalikan false supaya klik
     *  tetap jalan normal. */
    private fun addTouchAnimation(v: android.view.View) {
        v.setOnTouchListener { view, ev ->
            when (ev.actionMasked) {
                android.view.MotionEvent.ACTION_DOWN ->
                    view.animate().scaleX(0.88f).scaleY(0.88f)
                        .setDuration(80).start()
                android.view.MotionEvent.ACTION_UP,
                android.view.MotionEvent.ACTION_CANCEL ->
                    view.animate().scaleX(1f).scaleY(1f)
                        .setDuration(120).start()
            }
            false
        }
    }

    /** Pindah Space lewat tombol ⇌ di top bar (ganti geser, v0.1.31).
     *  Daftar = Space AKTIF (sudah login) selain Space ini. Bila tidak
     *  ada Space aktif lain, beri tahu.
     *  v0.1.32: dialog kartu SpacePickerDialog — tiap baris ada chip
     *  status (Aktif / Beku / Limit / Belum login), jadi kelihatan
     *  mana Space yang aktif dan mana yang belum login. */
    

    /** Urai "only_one" / "none" / "ok|slot,slot" dari Rust — null =
     *  hanya 1 Space; lempar bila cacat (pemanggil pakai default aman). */
    /** Fase 8: urai rencana pool di Rust (browser_logic), pemetaan
     *  slot -> entri tetap Kotlin (Rust tidak kenal objek entri).
     *  Logika lama jadi fallback bila native gagal / null. */
    private fun parseSwitchPool(
        plan: String,
        spaces: List<SpaceRegistry.SpaceEntry>
    ): List<SpaceRegistry.SpaceEntry>? {
        val packed = try {
            RustBridge.nativeBrowserParseSwitchPool(plan, spaces.joinToString(",") { it.slot.toString() })
        } catch (_: Throwable) { null } ?: return parseSwitchPoolLegacy(plan, spaces)
        if (packed.startsWith("err|")) throw IllegalArgumentException(packed.removePrefix("err|"))
        return when {
            packed == "null" -> null
            packed == "empty" -> emptyList()
            packed.startsWith("ok|") -> {
                val bySlot = spaces.associateBy { it.slot }
                packed.removePrefix("ok|").split(",").map { slot ->
                    bySlot[slot.toInt()] ?: throw IllegalArgumentException(
                        "switch_pool slot tak dikenal: $slot"
                    )
                }
            }
            else -> throw IllegalArgumentException("switch_pool cacat: $plan")
        }
    }

    private fun parseSwitchPoolLegacy(
        plan: String,
        spaces: List<SpaceRegistry.SpaceEntry>
    ): List<SpaceRegistry.SpaceEntry>? {
        return when {
            plan == "only_one" -> null
            plan == "none" -> emptyList()
            plan.startsWith("ok|") -> {
                val slots = plan.removePrefix("ok|").split(",")
                    .map { it.toInt() }
                val bySlot = spaces.associateBy { it.slot }
                slots.map { slot ->
                    bySlot[slot] ?: throw IllegalArgumentException(
                        "switch_pool slot tak dikenal: $slot"
                    )
                }
            }
            else -> throw IllegalArgumentException("switch_pool cacat: $plan")
        }
    }

    

    /** Nama Content-Disposition ditolak? — Rust bila hidup
     *  (ui_nav::download_meta_gate), ekspresi lama bila gagal. Nama
     *  blank tidak diperiksa (aslinya lolos ke nama fallback) karena
     *  Rust menolak nama blank sedangkan aslinya hanya menolak nama
     *  non-blank yang tidak aman. */
    private fun isDownloadMetaNameRejected(cdName: String): Boolean {
        if (cdName.isBlank()) return false
        return try {
            !RustBridge.nativeUiNavDownloadMetaGate(cdName)
        } catch (t: Throwable) {
            !FileStore.isSafeFileName(cdName)
        }
    }

    /** Gerbang unduh blob — Rust bila hidup
     *  (ui_nav::download_blob_gate: "invalid_name" / "too_many" /
     *  "ok"), ekspresi lama bila gagal. Nama blank dilewat sebagai ""
     *  (aslinya lolos ke nama tebakan) karena Rust menolak nama blank
     *  sedangkan aslinya hanya menolak nama non-blank yang tidak aman. */
    private fun downloadBlobGate(fileName: String, count: Int): String {
        return try {
            RustBridge.nativeUiNavDownloadBlobGate(
                if (fileName.isBlank()) "" else fileName, count.toLong()
            )
        } catch (t: Throwable) {
            when {
                fileName.isNotBlank() && !FileStore.isSafeFileName(fileName) -> "invalid_name"
                count >= 50 -> "too_many"
                else -> "ok"
            }
        }
    }

    /** Ukuran unduhan lolos batas 100 MB? — Rust bila hidup
     *  (ui_nav::download_blob_size_ok), ekspresi lama bila gagal. */
    private fun isDownloadSizeOk(bytesLen: Long): Boolean {
        return try {
            RustBridge.nativeUiNavDownloadBlobSizeOk(bytesLen)
        } catch (t: Throwable) {
            bytesLen <= 100 * 1024 * 1024
        }
    }

    private fun showSwitchSpacePicker() {
        val spaces = try {
            SpaceRegistry.load(this)
        } catch (e: Exception) {
            return
        }
        // Fase 6: pool kandidat (login dulu bila ≥2, kalau tidak semua
        // Space, minus Space ini) diputuskan Rust (ui_nav::switch_pool)
        // — "only_one" / "none" / "ok|slot,slot".
        val others = try {
            val selfSlot = spaces.firstOrNull {
                SpaceRegistry.suffixForSlot(it.slot) == dataDirectorySuffix
            }?.slot ?: throw IllegalStateException("slot sendiri tak dikenal")
            val packed = spaces.joinToString("\n") { entry ->
                val loggedIn = SpaceStatus.readLogin(
                    this, SpaceRegistry.suffixForSlot(entry.slot)
                )
                "${entry.slot}|${if (loggedIn) 1 else 0}"
            }
            val plan = RustBridge.nativeUiNavSwitchPool(packed, selfSlot.toLong())
            parseSwitchPool(plan, spaces)
        } catch (t: Throwable) {
            null
        }
        if (others == null) {
            android.widget.Toast.makeText(this, "Hanya 1 Space", android.widget.Toast.LENGTH_SHORT).show()
            return
        }
        if (others.isEmpty()) {
            android.widget.Toast.makeText(
                this, "Tidak ada Space aktif lain", android.widget.Toast.LENGTH_SHORT
            ).show()
            return
        }
        // v0.1.33: tampilkan Space yang LIVE saja (bukan semua yang
        // Aktif) — liveOnly fallback ke daftar aktif bila tidak ada
        // yang live, supaya dialog tidak kosong.
        val shown = SpacePickerDialog.liveOnly(this, others, dataDirectorySuffix)
        SpacePickerDialog.show(
            this, "Pindah Space", shown, dataDirectorySuffix
        ) { next ->
            android.widget.Toast.makeText(this, "→ ${next.name}", android.widget.Toast.LENGTH_SHORT).show()
            val intent = android.content.Intent(this, SpaceRegistry.activityForSlot(next.slot)).apply {
                flags = android.content.Intent.FLAG_ACTIVITY_REORDER_TO_FRONT
                putExtra(MainActivity.EXTRA_SPACE_NAME, next.name)
                putExtra(MainActivity.EXTRA_SPACE_COLOR, next.color)
                putExtra(MainActivity.EXTRA_URL, next.url)
            }
            startActivity(intent)
        }
    }

    /** Buka Space lain berdampingan (split-screen, v0.1.21):
     *  FLAG_ACTIVITY_LAUNCH_ADJACENT minta sistem menaruh Space baru
     *  di panel sebelah. Bila HP menolak split, activity dibuka biasa
     *  (tanpa crash) — itu batas HP, bukan bug app. */
    private fun openSplitSpace(slot: Int) {
        val entry = try {
            SpaceRegistry.load(this).firstOrNull { it.slot == slot }
        } catch (e: Exception) {
            null
        } ?: return
        val intent = android.content.Intent(this, SpaceRegistry.activityForSlot(slot)).apply {
            flags = android.content.Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT or
                android.content.Intent.FLAG_ACTIVITY_NEW_TASK
            putExtra(MainActivity.EXTRA_SPACE_NAME, entry.name)
            putExtra(MainActivity.EXTRA_SPACE_COLOR, entry.color)
            putExtra(MainActivity.EXTRA_URL, entry.url)
        }
        android.widget.Toast.makeText(
            this, "Membuka ${entry.name} berdampingan…", android.widget.Toast.LENGTH_SHORT
        ).show()
        try {
            startActivity(intent)
        } catch (e: Exception) {
            val fallback = android.content.Intent(this, SpaceRegistry.activityForSlot(slot)).apply {
                flags = android.content.Intent.FLAG_ACTIVITY_REORDER_TO_FRONT
                putExtra(MainActivity.EXTRA_SPACE_NAME, entry.name)
                putExtra(MainActivity.EXTRA_SPACE_COLOR, entry.color)
                putExtra(MainActivity.EXTRA_URL, entry.url)
            }
            startActivity(fallback)
        }
    }

    /** v0.1.78 — shed terkendali dari MemoryGuard: simpan state WebView
     *  (jalur v0.1.77), lepas renderer + JS heap (destroy), tapi
     *  activity + proses + KeepAlive tetap hidup. Pemulihan saat Space
     *  dibuka lagi: onResume melihat flag → recreate() → onCreate
     *  memulihkan state shed (bila ada) atau URL terakhir dari snapshot
     *  (v0.1.77). Abaikan bila Space ini sedang terlihat (balapan
     *  dengan guard) atau WebView sudah di-shed / belum dibuat.
     *  v0.1.79: badan dipindah ke shedWebViewNow (dipakai juga
     *  onTrimMemory); fungsi ini tinggal memeriksa slot +
     *  foreground. */
    private fun onShedBroadcast(intent: android.content.Intent) {
        val slot = intent.getIntExtra(WatchdogGuardService.EXTRA_SHED_SLOT, -1)
        val mySlot = try {
            SpaceRegistry.load(this).firstOrNull {
                SpaceRegistry.suffixForSlot(it.slot) == dataDirectorySuffix
            }?.slot
        } catch (e: Exception) {
            null
        }
        if (slot < 0 || slot != mySlot) return
        if (isForeground) return
        if (!::webView.isInitialized || shedWebViewDestroyed) return
        shedWebViewNow("broadcast")
    }

    /** v0.1.79 — jalur shed yang dipakai onShedBroadcast (broadcast
     *  guard) dan onTrimMemory (tekanan RAM sistem): simpan state
     *  WebView (jalur v0.1.77), lepas renderer + JS heap (destroy),
     *  lalu tulis marker konfirmasi shed-<suffix>.json untuk tick
     *  guard. Activity + proses + KeepAlive tetap hidup; pemulihan
     *  saat Space dibuka lagi: onResume melihat flag → recreate()
     *  → onCreate memulihkan state shed atau URL terakhir dari
     *  snapshot (v0.1.77). Penelepon WAJIB memeriksa dulu: bukan
     *  foreground, WebView ada + belum di-shed, tidak generating
     *  (trim). */
    private fun shedWebViewNow(reason: String) {
        // Simpan state (v0.1.77) sebelum destroy — onCreate berikut
        // memulihkannya bila snapshot URL tidak cukup.
        try {
            val bundle = Bundle()
            webView.saveState(bundle)
            shedStateBySuffix[dataDirectorySuffix] = bundle
        } catch (_: Exception) {
        }
        stopLiveCapture()
        // Urutan hancur yang aman (komentar onDestroy): pop-up dulu,
        // baru WebView utama — pop-up pegang referensi ke WebView utama.
        try {
            popupView?.let {
                popupView = null
                rootLayout.removeView(it)
                it.destroy()
            }
        } catch (_: Exception) {
        }
        try {
            rootLayout.removeView(webView)
            webView.destroy()
        } catch (_: Exception) {
        }
        shedWebViewDestroyed = true
        try {
            CookieManager.getInstance().flush()
        } catch (_: Exception) {
        }
        // v0.1.79: marker konfirmasi untuk tick guard — guard
        // menghitung shed_confirmed_count dari file ini (JANGAN
        // dihapus guard; ini bukti terakhir yang dibaca verifikasi
        // live). Atomik tmp+rename, pola api-token v0.1.77.
        val shedMs = System.currentTimeMillis()
        try {
            val mySlot = try {
                SpaceRegistry.load(this).firstOrNull {
                    SpaceRegistry.suffixForSlot(it.slot) == dataDirectorySuffix
                }?.slot
            } catch (e: Exception) {
                null
            } ?: -1
            val obj = org.json.JSONObject().apply {
                put("slot", mySlot)
                put("shed_ms", shedMs)
                put("source", reason)
            }
            val f = java.io.File(filesDir, "shed-$dataDirectorySuffix.json")
            val tmp = java.io.File(filesDir, "shed-$dataDirectorySuffix.json.tmp")
            tmp.writeText(obj.toString())
            if (!tmp.renameTo(f)) f.writeText(obj.toString())
        } catch (_: Exception) {
        }
        android.util.Log.i(
            "SenzWatchdog",
            "shedWebViewNow($reason): WebView $dataDirectorySuffix di-shed (saveState + destroy + marker)"
        )
    }

    /** v0.1.79 — tekanan RAM sistem: shed mandiri per-Space tanpa
     *  menunggu tick guard 60 dtk. Tiap proses :spaceN punya
     *  instance sendiri, jadi callback ini milik proses itu saja.
     *  Hanya pada RUNNING_CRITICAL / COMPLETE; hanya bila Space
     *  ini bukan foreground dan snapshot terakhirnya tidak
     *  generating. Semua Space background non-generating boleh
     *  shed bersamaan saat kritis — itu respons yang benar. */
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level != android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL &&
            level != android.content.ComponentCallbacks2.TRIM_MEMORY_COMPLETE) return
        if (activityDestroyed) return
        if (isForeground) return
        if (!::webView.isInitialized || shedWebViewDestroyed) return
        if (snapshotGenerating()) return
        shedWebViewNow("trim")
    }

    /** v0.1.79 — snapshot terakhir Space ini bilang generating?
     *  Pola sama seperti WatchdogGuardService.snapshotGenerating.
     *  Fase 8: baca flag di Rust (browser_logic), parse lama bila
     *  native gagal. */
    private fun snapshotGenerating(): Boolean {
        val f = java.io.File(filesDir, "api-page-$dataDirectorySuffix.json")
        if (!f.isFile) return false
        val text = try { f.readText() } catch (_: Exception) { return false }
        val legacy = try { org.json.JSONObject(text).optBoolean("generating", false) } catch (_: Exception) { false }
        return rustOr({ legacy }) { RustBridge.nativeBrowserSnapshotGenerating(text) }
    }

    /** v0.1.77 — simpan state WebView supaya onCreate bisa
     *  memulihkannya bila activity dibuat ulang sistem (tekanan RAM).
     *  Tanpa ini, blok loadUrl di onCreate dilewati (savedInstanceState
     *  != null) dan WebView segar tanpa URL → blank selamanya. */
    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        if (::webView.isInitialized) {
            try {
                webView.saveState(outState)
            } catch (_: Exception) {
            }
        }
    }

    override fun onResume() {
        super.onResume()
        isForeground = true
        // v0.1.86 (§2 P0-B): promosi DULU sebelum recreate() — dulu
        // promoteIfNeeded jalan sesudah recreate() + return, jadi
        // promosi tertunda satu siklus onResume.
        GuardPromoter.promoteIfNeeded(this)
        // v0.1.78: WebView di-shed MemoryGuard — buat ulang activity
        // (WebView segar + restore v0.1.77). Jangan sentuh WebView
        // yang sudah di-destroy (url/draw melempar).
        if (shedWebViewDestroyed) {
            shedWebViewDestroyed = false
            recreate()
            return
        }
        // v0.1.31: hidupkan lagi timer tangkap live (idempotent) — bila
        // activity sempat dihancurkan sistem selagi Space dibekukan,
        // timer mati dan "Nyalakan Live" saja tidak menghidupkannya lagi
        // (temuan HP: live tidak aktif lagi setelah dibekukan).
        startLiveCapture()
        // v0.1.77: jaring pengaman — Space menjadi tampak tapi WebView
        // tanpa URL (activity dibuat ulang / renderer mati tanpa
        // handler) → muat URL terakhir. Idempotent: hanya jalan saat
        // URL kosong, tidak pernah memuat ulang halaman yang ada.
        // Bersihkan data dikecualikan: clearSpaceDataAndLoad memuat
        // homeUrl sendiri sesudah menghapus data.
        if (::webView.isInitialized && isWebViewBlank() &&
            !intent.getBooleanExtra(MainActivity.EXTRA_CLEAR_DATA, false)
        ) {
            loadLastUrlOrHome()
        }
        LockGate.check(this, lockLauncher)
        refreshDownloadCount()
        // v0.1.21: jalankan permintaan split-screen (sekali saja).
        val split = pendingSplitSlot
        if (split != null) {
            pendingSplitSlot = null
            val mySlot = try {
                SpaceRegistry.load(this).firstOrNull {
                    SpaceRegistry.suffixForSlot(it.slot) == dataDirectorySuffix
                }?.slot
            } catch (e: Exception) {
                null
            }
            if (mySlot != null && split != mySlot) openSplitSpace(split)
        }
    }

    /** v0.1.31: terima intent susulan untuk activity yang sudah jalan
     *  (REORDER_TO_FRONT tidak memanggil onCreate). Menangani Bersihkan
     *  data (dengan cek suffix) + permintaan split-screen. Tanpa ini,
     *  extra di intent yang dibawa REORDER_TO_FRONT diabaikan. */
    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (intent.getBooleanExtra(MainActivity.EXTRA_CLEAR_DATA, false)) {
            clearSpaceDataAndLoad(
                homeUrl,
                intent.getStringExtra(MainActivity.EXTRA_CLEAR_SUFFIX)
            )
        }
        intent.getIntExtra(MainActivity.EXTRA_SPLIT_WITH, -1)
            .takeIf { it > 0 }?.let { pendingSplitSlot = it }
        // v0.1.38: payload prompt API susulan (REORDER_TO_FRONT).
        consumeApiPrompt(intent)
        // v0.1.39: payload TTS API susulan.
        consumeApiTts(intent)
        // v0.1.83: perintah rekam manual /tts-record susulan.
        consumeApiTtsRecord(intent)
        // v0.1.60: payload eksekutor Studio susulan.
        consumeApiStudio(intent)
        // v0.1.52: URL navigasi API susulan.
        consumeApiNavigate(intent)
    }

    override fun onStop() {
        super.onStop()
        LockGate.onStopped()
    }

    /** Badge unduhan di top bar = jumlah file di folder Space ini. */
    private fun refreshDownloadCount() {
        if (!::downloadBtn.isInitialized || !::downloadBadge.isInitialized) return
        val n = try {
            FileStore.count(this, dataDirectorySuffix)
        } catch (e: Exception) {
            0
        }
        if (n > 0) {
            downloadBadge.text = if (n > 99) "99+" else "$n"
            downloadBadge.visibility = android.view.View.VISIBLE
        } else {
            downloadBadge.visibility = android.view.View.GONE
        }
    }

    override fun onPause() {
        super.onPause()
        isForeground = false
        // S0.4: tulis cookie sesi ke disk tiap app ditinggalkan, supaya sesi
        // tetap ada walau proses mati mendadak setelahnya.
        if (::webView.isInitialized) {
            CookieManager.getInstance().flush()
        }
        // Multi Live: begitu pengguna meninggalkan Space ini, langsung
        // ambil satu tangkapan segar supaya tile Beranda tidak menunggu
        // 5 detik untuk gambar pertama.
        captureLiveThumbnail()
    }

    /** S1: apakah URL ini berarti Space sedang login? Aturan default untuk
     *  Claude: host claude.ai dengan path selain "/" dan "/login".
     *  (Halaman "/" saat logout tampil sebagai landing "The AI for problem
     *  solvers" — itu BUKAN login.) AI Studio menimpa aturan ini. */
    protected open fun isLoggedIn(url: String): Boolean {
        return try {
            val u = android.net.Uri.parse(url)
            val path = u.path ?: ""
            u.host == "claude.ai" && path != "/" && path != "/login" &&
                !path.contains("/login")
        } catch (e: Exception) {
            false
        }
    }

    private fun saveLoginState(url: String) {
        try {
            val flag = if (isLoggedIn(url)) "1" else "0"
            openFileOutput("space_${dataDirectorySuffix}.txt", MODE_PRIVATE)
                .use { it.write(flag.toByteArray()) }
        } catch (e: Exception) {
            // Status chip boleh gagal diam-diam; login tetap jalan.
        }
    }

    // ---------- Unduhan (F6): http(s) via DownloadManager, blob:/data:
    // langsung ditulis ke folder Space ----------

    /** Tulis satu baris diagnosis ke _Log-Blob/blob-debug.txt (bisa
     *  dibaca lewat bridge + dilihat di File Manager). */
    private fun logBlobDiag(info: String) {
        Thread {
            try {
                val dir = java.io.File(FileStore.rootDir(this), "_log-blob")
                dir.mkdirs()
                val sdf = java.text.SimpleDateFormat(
                    "yyyy-MM-dd HH:mm:ss", java.util.Locale("id", "ID")
                )
                val line = "${sdf.format(java.util.Date())} [$dataDirectorySuffix] $info\n"
                java.io.File(dir, "blob-debug.txt").appendText(line)
            } catch (e: Exception) {
            }
        }.start()
    }

    /** Unduhan http(s) lewat WebView itu sendiri (v0.1.24 — Rencana B):
     *  tidak menumpuk di RAM di sisi mana pun.
     *  hop 0 ke claude.ai ditolak 403 walau cookie + header browser
     *  dikirim dari HttpURLConnection (bukti log 07:19: "UNDUH hop 0:
     *  claude.ai -> 403") — server mengenali jejak TLS non-browser.
     *  fetch() dari halaman memakai jaringan WebView sendiri: cookie
     *  lengkap, header browser asli, TLS Chrome. Isi di-streaming
     *  lewat SenzHttp per potongan (ReadableStream) supaya file besar
     */
    private fun downloadHttpJs(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorDownloadHttp() }
    }


    private fun downloadHttpViaWebView(dlUrl: String, fileName: String) {
        if (!::webView.isInitialized) return
        pendingHttpFileName = fileName
        val host = try { java.net.URL(dlUrl).host } catch (e: Exception) { dlUrl }
        logBlobDiag("UNDUH-WEB mulai: $host")
        android.widget.Toast.makeText(this, "Mengunduh $fileName…", android.widget.Toast.LENGTH_SHORT).show()
        val seq = ++httpWatchdogSeq
        httpMetaReceived = false
        android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
            if (seq == httpWatchdogSeq && !httpMetaReceived) {
                logBlobDiag("UNDUH-WEB: tidak ada respon dari WebView (SenzHttp?)")
                android.widget.Toast.makeText(
                    this, "Unduhan tidak merespon — coba lagi", android.widget.Toast.LENGTH_LONG
                ).show()
            }
        }, 6000)
        // v0.1.26: daftarkan ulang jembatan tepat sebelum dipakai +
        // selidiki konteks JS — v0.1.25 membuktikan JS tidak pernah
        // lapor balik ("fetch mulai" tidak muncul). URL dikirim lewat
        // window.__senzDlUrl (JSON-escaped) supaya isi URL tidak bisa
        // merusak string JS. Hasil probe + hasil eksekusi JS dicatat.
        webView.addJavascriptInterface(HttpDownloadBridge(), "SenzHttp")
        webView.evaluateJavascript("typeof window.SenzHttp") { v ->
            logBlobDiag("UNDUH-WEB probe SenzHttp: $v")
        }
        webView.evaluateJavascript(
            "window.__senzDlUrl=" + org.json.JSONObject.quote(dlUrl) + ";", null
        )
        val js = downloadHttpJs()
        try {
            webView.evaluateJavascript(js) { v ->
                logBlobDiag("UNDUH-WEB js-result: $v")
            }
        } catch (e: Exception) {
            android.widget.Toast.makeText(this, "Gagal mengunduh: ${e.message}", android.widget.Toast.LENGTH_LONG).show()
        }
    }

    /** Jembatan unduhan http(s) via WebView (v0.1.24). Satu unduhan
     *  aktif dalam satu waktu — unduhan kedua menimpa state yang
     *  pertama (sama seperti jalur blob). */
    private inner class HttpDownloadBridge {
        private var out: java.io.FileOutputStream? = null
        private var dest: java.io.File? = null
        private var baseName = ""
        private var total = 0L
        private var written = 0L
        private var lastPct = -1
        private var notifId = 0
        // v0.1.85 (audit CODE-16): unduhan yang sudah ditolak cap
        // (nama/cap) tidak boleh dihidupkan lagi oleh potongan
        // berikutnya dari halaman yang sama — potongan itu dibuang.
        private var downloadDead = false

        @android.webkit.JavascriptInterface
        fun onDiag(msg: String, nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            logBlobDiag("UNDUH-WEB diag: $msg")
        }

        @android.webkit.JavascriptInterface
        fun onMeta(totalStr: String, cdName: String, nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            // v0.1.85 (audit CODE-01): nama dari Content-Disposition
            // (dikontrol halaman) DITOLAK bila traversal — unduhan
            // batal sebelum satu byte ditulis.
            // Fase 6: gerbang nama diputuskan Rust
            // (ui_nav::download_meta_gate) — lihat
            // isDownloadMetaNameRejected.
            if (isDownloadMetaNameRejected(cdName)) {
                httpMetaReceived = true
                downloadDead = true
                logBlobDiag("UNDUH-WEB DITOLAK: nama file tidak valid: $cdName")
                runOnUiThread {
                    android.widget.Toast.makeText(this@BrowserActivity, "Nama file unduhan tidak valid", android.widget.Toast.LENGTH_LONG).show()
                }
                return
            }
            httpMetaReceived = true
            downloadDead = false
            total = totalStr.toLongOrNull() ?: 0L
            baseName = cdName.ifBlank { pendingHttpFileName }
            notifId = 2000 + (System.currentTimeMillis() % 90).toInt()
            written = 0L
            lastPct = -1
            out = null
            dest = null
            showProgress(0, "Mengunduh $baseName…")
        }

        @android.webkit.JavascriptInterface
        fun onChunk(base64: String, nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            if (downloadDead) return
            try {
                val bytes = android.util.Base64.decode(base64, android.util.Base64.DEFAULT)
                if (out == null) {
                    // Potongan pertama: tentukan nama final dari isi
                    // (sniff) sebelum file dibuat.
                    val finalName = fixExtension(baseName, bytes)
                    // v0.1.85 (audit CODE-01): nama final DITOLAK
                    // bila traversal — jangan buat file.
                    if (!FileStore.isSafeFileName(finalName)) {
                        downloadDead = true
                        finishError("nama file tidak valid")
                        return
                    }
                    // v0.1.85 (audit CODE-16): maks 50 file per sesi.
                    if (bridgeDownloadFileCount >= 50) {
                        downloadDead = true
                        finishError("terlalu banyak file unduhan (maks 50 per sesi)")
                        return
                    }
                    bridgeDownloadFileCount++
                    val dir = FileStore.folderDir(this@BrowserActivity, dataDirectorySuffix)
                    dir.mkdirs()
                    dest = FileStore.uniqueFile(dir, finalName)
                    out = java.io.FileOutputStream(dest)
                }
                out?.write(bytes)
                written += bytes.size
                // v0.1.85 (audit CODE-16): maks 100 MB per file —
                // lebih dari itu = batal + file parsial dihapus
                // (finishError menghapus dest) + potongan berikut
                // dibuang (downloadDead).
                if (written > 100L * 1024 * 1024) {
                    downloadDead = true
                    finishError("file unduhan melebihi 100 MB")
                    return
                }
                if (total > 0) {
                    val pct = (written * 100 / total).toInt().coerceIn(0, 100)
                    if (pct != lastPct && pct % 5 == 0) {
                        lastPct = pct
                        showProgress(pct, "Mengunduh ${dest?.name ?: baseName}…")
                    }
                }
            } catch (e: Exception) {
                finishError("gagal menulis (${e.message})")
            }
        }

        @android.webkit.JavascriptInterface
        fun onDone(nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            try { out?.close() } catch (e: Exception) {}
            out = null
            val d = dest
            cancelProgress()
            if (d == null) {
                runOnUiThread {
                    android.widget.Toast.makeText(this@BrowserActivity, "Gagal mengunduh: file kosong", android.widget.Toast.LENGTH_LONG).show()
                }
                return
            }
            logBlobDiag("UNDUH-WEB: ${d.name} ($written B)")
            runOnUiThread {
                android.widget.Toast.makeText(
                    this@BrowserActivity,
                    "Tersimpan di folder $spaceName: ${d.name}",
                    android.widget.Toast.LENGTH_LONG
                ).show()
                refreshDownloadCount()
            }
        }

        @android.webkit.JavascriptInterface
        fun onError(reason: String, nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            finishError(reason)
        }

        private fun finishError(reason: String) {
            try { out?.close() } catch (e: Exception) {}
            out = null
            try { dest?.delete() } catch (e: Exception) {}
            dest = null
            cancelProgress()
            logBlobDiag("UNDUH-WEB GAGAL: $baseName — $reason")
            runOnUiThread {
                android.widget.Toast.makeText(this@BrowserActivity, "Gagal mengunduh: $reason", android.widget.Toast.LENGTH_LONG).show()
            }
        }

        private fun showProgress(pct: Int, label: String) {
            try {
                val b = androidx.core.app.NotificationCompat.Builder(
                    this@BrowserActivity, KeepAliveService.CHANNEL_ID
                )
                    .setSmallIcon(R.drawable.ic_notification)
                    .setContentTitle(label)
                    .setOnlyAlertOnce(true)
                    .setOngoing(true)
                    .setProgress(100, pct, false)
                val nm = getSystemService(NOTIFICATION_SERVICE) as android.app.NotificationManager
                nm.notify(notifId, b.build())
            } catch (e: Exception) {
            }
        }

        private fun cancelProgress() {
            try {
                val nm = getSystemService(NOTIFICATION_SERVICE) as android.app.NotificationManager
                nm.cancel(notifId)
            } catch (e: Exception) {
            }
        }
    }

    /** Perbaiki ekstensi dari isi file (magic bytes) bila nama
     *  tidak punya ekstensi yang benar: .bin/.txt dari tebakan
     *  WebView diganti bila isinya WAV/MP3/PDF/ZIP/PNG/JPG/MP4.
     *  Nama asli dari anchor (mis. .wav/.md) tidak diubah. */



    private fun fixExtension(name: String, bytes: ByteArray): String {
        return rustOr({ name }) { RustBridge.nativeExecutorFixExtension(name, bytes) }
    }





    /** Ambil isi blob (v0.1.17, diperbaiki v0.1.81): 1) cache frame
     *  utama (Claude, blob:https://...), 2) tanya semua iframe via
     *  postMessage (AI Studio, blob:null/... — cache hidup di iframe
     *  pembuat, dipasang lewat injeksi dokumen; tiap frame yang
     *  menerima JUGA mencoba fetch(url) di konteksnya sendiri —
     *  frame pemilik blob BISA fetch karena same-origin), 3) fallback
     *  rekam-ulang via MediaRecorder dari <audio> di frame utama,
     *  4) XHR terakhir, lalu gagal. Bendera __senzBlobDone mencegah
     *  simpan ganda bila dua jalur sama-sama berhasil. */
    /** v0.1.82 (A2): suntik core+trap blob via evaluateJavascript saat
     *  halaman selesai dimuat. evaluateJavascript TIDAK tunduk pada CSP
     *  halaman — jadi core+trap PASTI ada di frame utama apapun CSP-nya
     *  (belt-and-braces di samping injeksi jaringan shouldInterceptRequest,
     *  yang buktinya tidak jalan di halaman AI Studio baru: tidak ada
     *  baris 'dl scan'/'TRAP' di log 24 Nov 13:21). Idempoten (guard
     *  __senzBlobCache/__senzTrapInstalled di JS) — aman tiap
     *  onPageFinished. Hanya host trap (Claude/AI Studio). Dipanggil
     *  SEBELUM rantai executor (maybeRunApi*) supaya core sudah ada
     *  saat executor bekerja; evaluateJavascript dieksekusi berurutan,
     *  jadi suntikan ini jalan sebelum evaluateJavascript executor. */
    private fun ensureBlobCoreInjected(url: String) {
        if (!::webView.isInitialized) return
        try {
            val host = android.net.Uri.parse(url).host ?: return
            if (!isTrapHost(host)) return
            webView.evaluateJavascript(blobInjectScript(), null)
        } catch (_: Exception) {
        }
    }




    private fun downloadBlob(dlUrl: String, fileName: String) {
        if (!::webView.isInitialized) return
        pendingBlobFileName = fileName
        // v0.1.81 (B3): penghitung diagnostik baru per unduhan.
        blobDlIframes = 0
        blobDlCoreReqs = 0
        blobDlFetchTried = false
        blobDlFetchOk = false
        lastBlobError = ""
        val js = rustOr({ "" }) { RustBridge.nativeExecutorDownloadBlob(dlUrl) }
        try {
            webView.evaluateJavascript(js, null)
        } catch (e: Exception) {
            Toast.makeText(this, "Gagal mengunduh: ${e.message}", Toast.LENGTH_LONG).show()
        }
    }

    private fun downloadDataUrl(dlUrl: String, fileName: String) {
        try {
            val comma = dlUrl.indexOf(',')
            val meta = dlUrl.substring(5, comma)
            val dataPart = dlUrl.substring(comma + 1)
            val bytes = if (meta.contains(";base64")) {
                android.util.Base64.decode(dataPart, android.util.Base64.DEFAULT)
            } else {
                java.net.URLDecoder.decode(dataPart, "UTF-8").toByteArray(Charsets.UTF_8)
            }
            saveDownloadedBytes(fileName, bytes)
        } catch (e: Exception) {
            Toast.makeText(this, "Gagal mengunduh: ${e.message}", Toast.LENGTH_LONG).show()
        }
    }

    /** Jembatan unduh blob: halaman (frame mana pun, lewat postMessage)
     *  mengirim isi file sebagai base64 + nama asli dari atribut
     *  download anchor (bisa kosong). Dipanggil dari thread binder —
     *  decode + tulis di thread pekerja. */
    

    

    

    private inner class BlobDownloadBridge {
        @android.webkit.JavascriptInterface
        fun onBlobData(base64: String, fileName: String, nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            // v0.1.85 (audit CODE-01/16): nama dari halaman DITOLAK
            // bila traversal, maks 50 file per sesi — jangan
            // decode/tulis apa pun.
            // Fase 6: gerbang diputuskan Rust
            // (ui_nav::download_blob_gate) — lihat downloadBlobGate.
            when (downloadBlobGate(fileName, bridgeDownloadFileCount)) {
                "invalid_name" -> {
                    logBlobDiag("BLOB DITOLAK: nama file tidak valid: $fileName")
                    runOnUiThread {
                        Toast.makeText(this@BrowserActivity, "Nama file unduhan tidak valid", android.widget.Toast.LENGTH_LONG).show()
                    }
                    return
                }
                "too_many" -> {
                    logBlobDiag("BLOB DITOLAK: terlalu banyak file unduhan (maks 50 per sesi)")
                    runOnUiThread {
                        Toast.makeText(this@BrowserActivity, "Terlalu banyak file unduhan (maks 50 per sesi)", android.widget.Toast.LENGTH_LONG).show()
                    }
                    return
                }
            }
            bridgeDownloadFileCount++
            // Nama asli dari atribut download anchor (mis.
            // "Generated Audio ... .wav", "PROJECT STATE.md") MENANG
            // atas nama tebakan WebView (UUID + .bin/.txt) — tebakan
            // itulah yang bikin unduhan Claude 4 jadi .bin dan AI
            // Studio jadi .txt di v0.1.18 (isi file tetap benar).
            val guessed = pendingBlobFileName.ifEmpty { "download" }
            var name = if (fileName.isNotBlank()) fileName else guessed
            Thread {
                try {
                    val bytes = android.util.Base64.decode(
                        base64, android.util.Base64.DEFAULT
                    )
                    // v0.1.85 (audit CODE-16): maks 100 MB per file.
                    // Fase 6: batas diputuskan Rust
                    // (ui_nav::download_blob_size_ok).
                    if (!isDownloadSizeOk(bytes.size.toLong())) {
                        runOnUiThread {
                            Toast.makeText(this@BrowserActivity, "File unduhan melebihi 100 MB", android.widget.Toast.LENGTH_LONG).show()
                        }
                        return@Thread
                    }
                    name = fixExtension(name, bytes)
                    // v0.1.85 (audit CODE-01): nama final (termasuk
                    // tebakan WebView) DITOLAK bila traversal.
                    if (!FileStore.isSafeFileName(name)) {
                        runOnUiThread {
                            Toast.makeText(this@BrowserActivity, "Nama file unduhan tidak valid", android.widget.Toast.LENGTH_LONG).show()
                        }
                        return@Thread
                    }
                    saveDownloadedBytes(name, bytes)
                } catch (e: Exception) {
                    runOnUiThread {
                        Toast.makeText(
                            this@BrowserActivity,
                            "Gagal mengunduh: ${e.message}",
                            Toast.LENGTH_LONG
                        ).show()
                    }
                }
            }.start()
        }


        /** Diagnosis dari halaman — ditulis ke _Log-Blob. */
        @android.webkit.JavascriptInterface
        fun onBlobDiag(info: String, nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            // v0.1.81 (B3): hitung jawaban frame untuk diagnosa gagal.
            // Fase 4: keadaan dihitung Rust (JSON in/out), fallback ke
            // cabang Kotlin bila native gagal.
            try {
                val stateJson = org.json.JSONObject().apply {
                    put("iframes", blobDlIframes)
                    put("coreReqs", blobDlCoreReqs)
                    put("fetchTried", blobDlFetchTried)
                    put("fetchOk", blobDlFetchOk)
                }.toString()
                val next = org.json.JSONObject(
                    RustBridge.nativeExecutorBlobDiagUpdate(stateJson, info)
                )
                blobDlIframes = next.optInt("iframes")
                blobDlCoreReqs = next.optInt("coreReqs")
                blobDlFetchTried = next.optBoolean("fetchTried")
                blobDlFetchOk = next.optBoolean("fetchOk")
            } catch (_: Exception) {
                // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
            }
            logBlobDiag(info)
        }

        /** v0.1.81 (B4): fallback rekam-ulang mulai — perpanjang
         *  tunggu file TTS selama durasi audio + margin (maks 5 mnt)
         *  supaya waitTtsFile tidak fail di tengah rekaman. Hanya
         *  berlaku saat run TTS aktif.
         *  v0.1.83 (C1): rekam manual (/tts-record) juga memakai
         *  jalur ini — tenggat ditulis + status rekam diperbarui,
         *  walau pendingTtsScript null. */
        @android.webkit.JavascriptInterface
        fun onBlobFallbackStart(durationSec: String, nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            val dur = rustOr({ durationSec.toIntOrNull()?.toLong() ?: 60L }) { RustBridge.nativeExecutorParseFallbackDuration(durationSec) }
            val waitMs = try {
                RustBridge.nativeExecutorFallbackWaitMs(dur)
            } catch (_: Throwable) {
                minOf(300000L, (dur + 30L) * 1000L)
            }
            ttsFallbackDeadlineMs = System.currentTimeMillis() + waitMs
            if (ttsRecordManual) {
                writeTtsRecordStatus("running", "merekam ulang audio dari player (durasi ${dur} dtk)", ttsRecordFileName)
                return
            }
            if (pendingTtsScript == null) return
            writeTtsStatus("running", "mengunduh via rekam ulang audio (fallback, ~${dur} dtk)")
        }

        /** v0.1.84: rekam langsung gagal (async — metadata / play /
         *  recorder / monitor, dari failAsync di directRecordJs).
         *  manual=true: status rekam failed; manual=false: failTts
         *  (failTts membersihkan pendingTtsScript sehingga
         *  waitTtsFile yang sudah terjadwal langsung kembali). */
        @android.webkit.JavascriptInterface
        fun onBlobRecordFail(reason: String, nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            val msg = rustOr({ "" }) { RustBridge.nativeExecutorRecordFailMessage(reason) }
            logBlobDiag("record: gagal — $msg")
            if (ttsRecordManual) {
                ttsRecordManual = false
                ttsFallbackDeadlineMs = 0
                writeTtsRecordStatus("failed", msg)
            } else if (pendingTtsScript != null) {
                failTts("fallback: $msg — file VO tidak tersimpan")
            }
        }

        /** v0.1.84: verdict gate rekam langsung (async, dari onstop
         *  JS — dipanggil SEBELUM onBlobData, jadi verdict selalu
         *  tersedia saat file ditulis). 'ok' -> file boleh "done";
         *  'empty'/'short' -> gagal jujur SEKARANG (JS tidak
         *  mengirim onBlobData, jadi tidak ada file; fail di sini
         *  supaya status tidak menggantung "running"). Detail
         *  selalu mencantumkan detik tertangkap vs durasi audio. */
        @android.webkit.JavascriptInterface
        fun onBlobRecordDone(capturedSec: String, durationSec: String, chunks: String, bytes: String, verdict: String, nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            ttsRecordGateCapturedSec = capturedSec.toDoubleOrNull() ?: 0.0
            ttsRecordGateDurationSec = durationSec.toDoubleOrNull() ?: 0.0
            ttsRecordGateChunks = chunks.toIntOrNull() ?: 0
            ttsRecordGateBytes = bytes.toLongOrNull() ?: 0
            // v0.1.86 (§7): pertahanan lapis kedua di sisi Kotlin —
            // verdict "ok" dari JS dengan durasi < 0,5 dtk TIDAK
            // BOLEH jadi "done" (bukti live v0.1.84: durasi hantu
            // 0,04 dtk lolos `>0` di JS). Paksa "short" supaya
            // status failed jujur — lapisan ini berlaku walau JS
            // berubah / verdict dikirim jalur lain.
            // Fase 4: gate dihitung Rust; bila
            // native gagal.
            val effectiveVerdict = try {
                val gatePacked = RustBridge.nativeExecutorRecordGate(
                    ttsRecordGateCapturedSec, ttsRecordGateDurationSec,
                    ttsRecordGateChunks.toLong(), ttsRecordGateBytes, verdict
                )
                val gp = gatePacked.split("|", limit = 2)
                ttsRecordGateDetail = gp.getOrNull(1) ?: ""
                gp.getOrNull(0) ?: verdict
            } catch (_: Throwable) {
                // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
                ttsRecordGateVerdict
            }
            ttsRecordGateVerdict = effectiveVerdict
            logBlobDiag("record-gate: $effectiveVerdict — ${ttsRecordGateDetail}")
            if (effectiveVerdict == "ok") return
            if (ttsRecordManual) {
                ttsRecordManual = false
                ttsFallbackDeadlineMs = 0
                writeTtsRecordStatus("failed", ttsRecordGateDetail)
            } else if (pendingTtsScript != null) {
                failTts("fallback: ${ttsRecordGateDetail} — file VO tidak tersimpan")
            }
        }

        @android.webkit.JavascriptInterface
        fun onBlobError(reason: String, nonce: String) {
            if (!isBridgeNonceValid(nonce)) return
            if (!isBridgeOriginAllowed()) return
            // v0.1.81 (B3): kegagalan membawa rantai diagnosa —
            // berapa iframe ditanya, berapa menjawab, apakah ada
            // frame yang mencoba fetch di konteksnya sendiri.
            val diag = "iframe ditanya: $blobDlIframes, menjawab core: req: $blobDlCoreReqs, fetch-try: ${if (blobDlFetchTried) "ya" else "tidak"}${if (blobDlFetchOk) " (fetch-ok)" else ""}"
            lastBlobError = "$reason ($diag)"
            logBlobDiag("GAGAL: $reason ($diag)")
            // v0.1.84: bila error datang dari rekam manual (mis.
            // FileReader gagal sesudah gate ok), jangan biarkan
            // status menggantung "running" — gagal jujur.
            if (ttsRecordManual) {
                ttsRecordManual = false
                ttsFallbackDeadlineMs = 0
                writeTtsRecordStatus("failed", reason)
            }
            runOnUiThread {
                Toast.makeText(
                    this@BrowserActivity,
                    "Gagal mengunduh file (blob tidak bisa dibaca) — coba tekan lagi tombol unduhnya",
                    Toast.LENGTH_LONG
                ).show()
            }
        }
    }

    /** Skrip penangkap blob (v0.1.17, nama diperbaiki v0.1.19) —
     *  disisipkan ke SETIAP dokumen
     *  (frame utama + iframe) lewat shouldInterceptRequest, jadi
     *  berjalan di konteks yang SAMA dengan pembuat blob — termasuk
     *  iframe sandboxed blob:null/. Isi blob di-cache base64; antar
     *  frame bicara via postMessage (tetap jalan lintas origin);
     *  frame utama meneruskan jawaban ke jembatan native SenzBlob. */
    /** Skrip penangkap blob (v0.1.17) — disisipkan ke SETIAP dokumen
     *  (frame utama + iframe) lewat shouldInterceptRequest, jadi
     *  berjalan di konteks yang SAMA dengan pembuat blob — termasuk
     *  iframe sandboxed blob:null/. Isi blob di-cache base64; antar
     *  frame bicara via postMessage (tetap jalan lintas origin);
     *  frame utama meneruskan jawaban ke jembatan native SenzBlob.
     *  v0.1.18: + perangkap iframe srcdoc/data: (lihat trap di bawah).
     *  Bukti log 01:32 WIB: injeksi masuk ke dokumen utama + 2 iframe
     *  layanan (auth_warmup, bscframe) TAPI tidak ada jawaban
     *  postMessage — pembuat blob adalah iframe yang dokumennya TIDAK
     *  lewat jaringan (srcdoc/about:blank, dibuat saat generate).
     *  Perangkap ini menangkap iframe itu saat dimasukkan ke DOM /
     *  saat srcdoc di-set, lalu menyisipkan skrip yang sama ke
     *  dalamnya.
     *  v0.1.81: perangkap jalan di SETIAP frame (iframe bersarang),
     *  hook attachShadow (shadow DOM), insertAdjacentHTML/innerHTML/
     *  Document.write, + __senzTrapRescan (pindai ulang saat unduh).
     *  Core: bila cache miss, frame mencoba fetch(url) di konteksnya
     *  sendiri (frame pemilik blob bisa — same-origin) + fallback
     *  MediaRecorder dari <audio> di frame utama.
     *  v0.1.82: heartbeat 'core: installed'/'trap: installed' saat
     *  terpasang (diagnosis pasti bila injeksi tidak mengeksekusi);
     *  trapNode + rescan menembus shadow DOM REKURSIF (walkRoots),
     *  rescan melaporkan shadowRoots; downloadBlob mencoba juga
     *  fetch di konteks frame utama (postSelf); fallback MediaRecorder
     *  mencari <audio> di shadow root (rekursif) + diag bila ketemu
     *  tapi captureStream/play ditolak. Suntikan utama kini JUGA via
     *  evaluateJavascript di onPageFinished (ensureBlobCoreInjected,
     *  tidak tunduk CSP) — injeksi jaringan dipertahankan. */
    private fun blobInjectScript(): String {
        return rustOr({ "" }) { RustBridge.nativeExecutorBlobInjectScript() }
    }


    /** v0.1.75 (audit #3): path semu skrip penangkap blob — tidak
     *  ada di server asli; shouldInterceptRequest melayaninya dari
     *  memori supaya CSP 'self' mengizinkannya tanpa strip. */
    private val TRAP_SCRIPT_PATH = "/__senzspace_blob_trap_v1.js"

    /** Layani skrip penangkap blob sebagai file JavaScript
     *  same-origin (dipakai bila halaman tidak memakai nonce CSP). */
    private fun trapScriptResponse(): android.webkit.WebResourceResponse {
        val bytes = blobInjectScript().toByteArray(Charsets.UTF_8)
        return android.webkit.WebResourceResponse(
            "application/javascript", "UTF-8", 200, "OK",
            emptyMap(), java.io.ByteArrayInputStream(bytes)
        )
    }

    /** Cari nilai nonce CSP ("nonce-...") di nilai-nilai header
     *  atau teks tag <meta> CSP. */
    private fun extractCspNonce(values: Collection<String>): String? {
        val re = Regex("nonce-([A-Za-z0-9+/=]+)")
        for (v in values) {
            val m = re.find(v)
            if (m != null) return m.groupValues[1]
        }
        return null
    }

    /** Sisipkan skrip penangkap blob ke HTML: sebelum </body> (fallback:
     *  tempel di akhir).
     *  v0.1.75 (audit #3): CSP TIDAK LAGI di-strip — meta CSP dibiarkan
     *  utuh. Bila halaman memakai nonce CSP, skrip inline diberi nonce
     *  itu (diizinkan kebijakan); bila tidak, skrip dimuat sebagai file
     *  same-origin (diizinkan 'self', dilayani dari memori). */
    private fun injectBlobScript(html: String, nonce: String?, host: String): String {
        var out = html
        try {
            val scriptTag = if (nonce != null) {
                "<script nonce=\"" + nonce + "\">" + blobInjectScript() + "</script>"
            } else {
                "<script src=\"https://" + host + TRAP_SCRIPT_PATH + "\"></script>"
            }
            val idx = out.lastIndexOf("</body>", ignoreCase = true)
            out = if (idx >= 0) {
                out.substring(0, idx) + scriptTag + out.substring(idx)
            } else {
                out + scriptTag
            }
        } catch (e: Exception) {
        }
        return out
    }

    /** Inti v0.1.17: ambil dokumen HTML (frame utama + iframe), sisipkan
     *  skrip penangkap blob, kembalikan dengan header CSP UTUH
     *  (v0.1.75, audit #3 — CSP tidak lagi di-strip; skrip diberi
     *  nonce halaman bila ada, atau dimuat sebagai file same-origin).
     *  Dipanggil dari shouldInterceptRequest (thread IO WebView).
     *  Hanya GET tanpa Range + URL yang kelihatan seperti dokumen
     *  (tanpa ekstensi statis) yang diambil; sisanya null (WebView
     *  muat sendiri seperti biasa). Gagal apa pun → null (halaman
     *  tetap jalan, cuma tanpa injeksi). */
    private fun interceptDocument(
        request: WebResourceRequest
    ): android.webkit.WebResourceResponse? {
        try {
            if (request.method != "GET") return null
            if (request.requestHeaders.containsKey("Range")) return null
            val urlStr = request.url.toString()
            if (!urlStr.startsWith("http://") &&
                !urlStr.startsWith("https://")
            ) return null
            val host = request.url.host ?: ""
            // v0.1.31: hanya host Claude / AI Studio yang diambil
            // (daftar putih TRAP_HOSTS). Host lain — termasuk halaman
            // login situs lain — dimuat WebView apa adanya.
            if (!isTrapHost(host)) return null
            val path = request.url.path ?: ""
            val last = path.substringAfterLast('/', "")
            if (last.contains('.')) {
                val ext = last.substringAfterLast('.', "").lowercase()
                if (ext in STATIC_EXTS) return null
            }
            val skipHeaders = setOf(
                "If-None-Match", "If-Modified-Since", "If-Range", "Range",
                "Accept-Encoding", "Content-Length", "Host", "Connection"
            )
            val conn = (java.net.URL(urlStr).openConnection()
                as java.net.HttpURLConnection).apply {
                connectTimeout = 15000
                readTimeout = 15000
                instanceFollowRedirects = true
                requestMethod = "GET"
                for ((k, v) in request.requestHeaders) {
                    if (skipHeaders.any { it.equals(k, true) }) continue
                    setRequestProperty(k, v)
                }
                val cookie = CookieManager.getInstance().getCookie(urlStr)
                if (cookie != null) setRequestProperty("Cookie", cookie)
            }
            val code = conn.responseCode
            if (code < 200 || code >= 400) return null
            val contentType = conn.contentType ?: ""
            if (conn.contentLengthLong > 2 * 1024 * 1024) return null
            val bytes = try {
                conn.inputStream.readBytes()
            } catch (e: Exception) {
                return null
            }
            val headers = mutableMapOf<String, String>()
            for ((k, vs) in conn.headerFields) {
                if (k == null) continue
                // v0.1.75 (audit #3): header CSP + Report-Only
                // DITERUSKAN utuh (dulu di-strip); hanya
                // Content-Length yang dibuang (panjang body berubah
                // sesudah injeksi).
                if (k.equals("Content-Length", true)) continue
                headers[k] = vs?.joinToString(", ") ?: ""
            }
            val mime = contentType.substringBefore(';').trim()
                .ifEmpty { "text/html" }
            val charset = if (contentType.contains("charset=")) {
                contentType.substringAfter("charset=")
                    .substringBefore(';').trim()
            } else "UTF-8"
            var body = bytes
            if (mime.contains("text/html")) {
                val html = String(bytes, charset(charset))
                // v0.1.75 (audit #3): nonce CSP dari header; bila
                // tidak ada, cari di <meta> CSP di HTML.
                var nonce = extractCspNonce(conn.headerFields.values.flatten())
                if (nonce == null) {
                    val metaRe = Regex(
                        "<meta[^>]*http-equiv\\s*=\\s*[\"'']?Content-Security-Policy[\"'']?[^>]*>",
                        RegexOption.IGNORE_CASE
                    )
                    val meta = metaRe.find(html)
                    if (meta != null) nonce = extractCspNonce(listOf(meta.value))
                }
                val injected = injectBlobScript(html, nonce, host)
                body = injected.toByteArray(charset(charset))
                logBlobDiag("INJECT: $urlStr (${body.size} B)")
            }
            return android.webkit.WebResourceResponse(
                mime, charset, code, conn.responseMessage ?: "OK",
                headers, java.io.ByteArrayInputStream(body)
            )
        } catch (e: Exception) {
            return null
        }
    }

    /** Tulis byte hasil unduhan ke folder Space ini.
     *  Nama bentrok → tambah (1), (2) — sama seperti pindah file. */
    private fun saveDownloadedBytes(fileName: String, bytes: ByteArray) {
        Thread {
            try {
                // v0.1.85 (audit CODE-16): maks 100 MB per file —
                // lapis sink (pemanggil sudah memeriksa; ini jaring
                // pengaman untuk jalur data: URL + rekam).
                // Fase 6: batas diputuskan Rust
                // (ui_nav::download_blob_size_ok).
                if (!isDownloadSizeOk(bytes.size.toLong())) {
                    if (ttsRecordManual) {
                        ttsRecordManual = false
                        ttsFallbackDeadlineMs = 0
                        writeTtsRecordStatus("failed", "rekaman melebihi 100 MB")
                    }
                    runOnUiThread {
                        Toast.makeText(this, "File unduhan melebihi 100 MB", android.widget.Toast.LENGTH_LONG).show()
                    }
                    return@Thread
                }
                val dir = FileStore.folderDir(this, dataDirectorySuffix)
                dir.mkdirs()
                val dest = FileStore.uniqueFile(dir, fileName)
                java.io.FileOutputStream(dest).use { it.write(bytes) }
                logBlobDiag("SIMPAN: ${dest.name} (${dest.length()} B)")
                // v0.1.83 (C1): rekam manual selesai — tulis status
                // done (nama + ukuran) supaya GET /tts-record-status
                // bisa menjawab sesudah SIMPAN. Mode manual hanya
                // dimasuki startDirectRecord(manual=true), jadi
                // simpanan apa pun di jendela ini ADALAH rekamannya
                // (uniqueFile boleh menambah suffix pada nama).
                // v0.1.84 (C): "done" HANYA bila gate lolos
                // (verdict "ok" dari onBlobRecordDone, selalu
                // diterima sebelum onBlobData). Verdict gagal /
                // tidak diterima -> "failed" (jangan pernah "done"
                // palsu seperti file 0-byte v0.1.83).
                if (ttsRecordManual) {
                    ttsRecordManual = false
                    ttsFallbackDeadlineMs = 0
                    // Fase 8: keputusan status diputuskan Rust
                    // (browser_logic), ekspresi lama bila native
                    // gagal / packed tidak lengkap.
                    val packed = rustOr<String?>({ null }) {
                        RustBridge.nativeBrowserTtsRecordSaveDecision(ttsRecordGateVerdict, ttsRecordGateDetail, dest.name, dest.length())
                    }
                    val p = packed?.split("|", limit = 4)
                    if (p != null && p.size == 4) {
                        writeTtsRecordStatus(p[0], p[1], p[2], p[3].toLongOrNull() ?: 0)
                    } else if (ttsRecordGateVerdict == "ok") {
                        writeTtsRecordStatus("done", "rekaman tersimpan: ${dest.name} (${ttsRecordGateDetail})", dest.name, dest.length())
                    } else {
                        val detail = if (ttsRecordGateVerdict.isNotEmpty()) ttsRecordGateDetail else "rekaman tidak lengkap (verdict tidak diterima)"
                        writeTtsRecordStatus("failed", detail, dest.name, dest.length())
                    }
                }
                runOnUiThread {
                    Toast.makeText(
                        this,
                        "Tersimpan di folder $spaceName: ${dest.name}",
                        Toast.LENGTH_LONG
                    ).show()
                    refreshDownloadCount()
                }
            } catch (e: Exception) {
                runOnUiThread {
                    Toast.makeText(
                        this, "Gagal menyimpan file: ${e.message}", Toast.LENGTH_LONG
                    ).show()
                }
            }
        }.start()
    }

    /** Multi Live (S1): Back dari Space TIDAK menutup Space. Activity ini
     *  tinggal di back stack (WebView + sesi tetap hidup, thumbnail live
     *  terus di-capture) dan Beranda dimunculkan ke depan. Tap tile di
     *  Beranda membawa Activity ini kembali ke depan tanpa WebView baru
     *  (MainActivity.openSpace memakai FLAG_ACTIVITY_REORDER_TO_FRONT).
     *  Keluar app tetap lewat Back di Beranda seperti biasa. */
    private fun goToDashboard() {
        val intent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_REORDER_TO_FRONT
        }
        startActivity(intent)
    }

    override fun onDestroy() {
        // Perbaikan FC 20:35 WIB: onDestroy lama menghancurkan WebView utama
        // sementara pop-up login masih hidup — pop-up itu pegang referensi ke
        // WebView utama (WebViewTransport) dan destroy() utama lebih dulu
        // bikin crash native. Urutan aman: hancurkan pop-up dulu, lepas
        // keduanya dari parent, baru hancurkan WebView utama.
        activityDestroyed = true
        stopLiveCapture()
        // v0.1.78: lepas receiver shed.
        try {
            shedReceiver?.let { unregisterReceiver(it) }
        } catch (_: Exception) {
        }
        shedReceiver = null
        try {
            popupView?.let {
                popupView = null
                rootLayout.removeView(it)
                it.destroy()
            }
        } catch (e: Exception) {
            // Jangan ikut crash saat bersih-bersih.
        }
        if (::webView.isInitialized) {
            try {
                rootLayout.removeView(webView)
                webView.destroy()
            } catch (e: Exception) {
                // Jangan ikut crash saat bersih-bersih.
            }
        }
        super.onDestroy()
    }
}

/** Space 1 — proses :space1, data directory suffix "space1". */
class Space1Activity : BrowserActivity() {
    override val dataDirectorySuffix: String = "space1"
}

/** Space 2 — proses :space2, data directory suffix "space2". */
class Space2Activity : BrowserActivity() {
    override val dataDirectorySuffix: String = "space2"
}

/** Space 3 — proses :space3, data directory suffix "space3". */
class Space3Activity : BrowserActivity() {
    override val dataDirectorySuffix: String = "space3"
}

/** Space 4 — proses :space4, data directory suffix "space4". */
class Space4Activity : BrowserActivity() {
    override val dataDirectorySuffix: String = "space4"
}

/** Space 5 — proses :space5, data directory suffix "space5". */
class Space5Activity : BrowserActivity() {
    override val dataDirectorySuffix: String = "space5"
}

/** Space 6 — proses :space6, data directory suffix "space6". */
class Space6Activity : BrowserActivity() {
    override val dataDirectorySuffix: String = "space6"
}

/** Space 8 — proses :space8, data directory suffix "space8". */
class Space8Activity : BrowserActivity() {
    override val dataDirectorySuffix: String = "space8"
}

/** Space 9 — proses :space9, data directory suffix "space9". */
class Space9Activity : BrowserActivity() {
    override val dataDirectorySuffix: String = "space9"
}

/** Space 10 — proses :space10, data directory suffix "space10". */
class Space10Activity : BrowserActivity() {
    override val dataDirectorySuffix: String = "space10"
}

/** AI Studio — proses :aistudio, data directory suffix "aistudio". */
class AiStudioActivity : BrowserActivity() {
    override val dataDirectorySuffix: String = "aistudio"

    // AI Studio (perbaikan 20:45 WIB): halaman kerja sesudah login bisa
    // ber-URL root "/" — mis. Playground TTS di screenshot HP 20:39
    // (aistudio.google.com/, konten login penuh) — jadi aturan path
    // "/prompts | /app | /library" TIDAK cukup dan chip tetap
    // "Belum login" walau sudah login. Aturan baru: login bila ada cookie
    // sesi Google (SID/SAPISID) di cookie jar WebView ini, ATAU URL kerja.
    // Cookie jar WebView terpisah dari Chrome — SID di sini artinya login
    // lewat WebView ini, bukan tebakan.
    override fun isLoggedIn(url: String): Boolean {
        return try {
            val u = android.net.Uri.parse(url)
            val path = u.path ?: ""
            if (u.host != "aistudio.google.com") return false
            if (path.contains("/prompts") || path.contains("/app") ||
                path.contains("/library")
            ) return true
            val cookie = CookieManager.getInstance()
                .getCookie("https://aistudio.google.com/") ?: ""
            cookie.contains("SID=") || cookie.contains("SAPISID=") ||
                cookie.contains("__Secure-1PSID=")
        } catch (e: Exception) {
            false
        }
    }
}
