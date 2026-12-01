package id.senzspace

import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.Switch
import android.widget.TextView
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity

// Pengaturan (mockup v2 layar 05). Isi awal = kunci app (D4).
// v0.1.10: ditambah Multi Live (interval refresh + guard anti-kill),
// Baterai (pengecualian optimasi), Perawatan (bersihkan thumbnail +
// info penyimpanan).
// Kunci MATI secara default; pengaktifan dipilih pengguna (D4).
class SettingsActivity : AppCompatActivity() {

    private lateinit var lockSwitch: Switch
    private lateinit var changePinBtn: Button
    private lateinit var guardSwitch: Switch
    private lateinit var intervalValue: TextView
    private lateinit var batteryStatus: TextView
    private lateinit var storageInfo: TextView
    // v0.1.31: folder ekspor custom + tampilkan file tersembunyi.
    private lateinit var exportPathValue: TextView
    private lateinit var hiddenSwitch: Switch
    // v0.1.36: saklar + token API kontrol lokal.
    private lateinit var apiSwitch: Switch
    // v0.1.85 (audit CODE-06): saklar debug WebView — default OFF.
    private lateinit var webviewDebugSwitch: Switch
    private lateinit var apiTokenValue: TextView
    private lateinit var overlayStatusValue: TextView
    private var expectingLockResult = false

    private val lockLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        expectingLockResult = false
        if (result.resultCode == RESULT_OK) {
            // Hasil setup/change: kunci sudah aktif (setupPin menyimpan).
            // Hasil verify saat mematikan: matikan + hapus PIN.
            if (pendingAction == "disable") {
                LockStore.clearPin(this)
                Toast.makeText(this, "Kunci app dimatikan", Toast.LENGTH_SHORT).show()
            }
            pendingAction = null
            refresh()
        } else {
            pendingAction = null
            refresh()
        }
    }

    private var pendingAction: String? = null

    // v0.1.31: pemilih folder ekspor (SAF). URI pohon disimpan
    // persisten (takePersistableUriPermission) supaya tetap bisa
    // ditulis setelah app ditutup.
    private val exportPicker = registerForActivityResult(
        ActivityResultContracts.OpenDocumentTree()
    ) { uri ->
        if (uri == null) return@registerForActivityResult
        try {
            contentResolver.takePersistableUriPermission(
                uri,
                android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION or
                    android.content.Intent.FLAG_GRANT_WRITE_URI_PERMISSION
            )
            val name = displayNameOf(uri)
            FileStore.setCustomExport(this, uri, name)
            Toast.makeText(this, "Folder ekspor: $name", Toast.LENGTH_LONG).show()
            refresh()
        } catch (e: Exception) {
            Toast.makeText(this, "Gagal menyimpan folder: ${e.message}", Toast.LENGTH_LONG).show()
        }
    }

    private fun displayNameOf(uri: android.net.Uri): String {
        return try {
            contentResolver.query(
                uri,
                arrayOf(android.provider.DocumentsContract.Document.COLUMN_DISPLAY_NAME),
                null, null, null
            )?.use { c ->
                if (c.moveToFirst()) c.getString(0)
                else uri.lastPathSegment ?: "Folder pilihan"
            } ?: (uri.lastPathSegment ?: "Folder pilihan")
        } catch (e: Exception) {
            uri.lastPathSegment ?: "Folder pilihan"
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // v0.1.31: ikuti sensor putar HP (berlaku walau auto-rotate
        // sistem mati) — app sebelumnya tidak bisa horizontal.
        // v0.1.33: rotasi MENGIKUTI setelan sistem (auto-rotate HP) —
        // SENSOR (v0.1.31) memutar app dari sensor walau auto-rotate
        // sistem mati; UNSPECIFIED = perilaku default Android.
        requestedOrientation =
            android.content.pm.ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED

        val scroll = android.widget.ScrollView(this).apply {
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
        }
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.parseColor("#0B1220"))
            setPadding(40, 48, 40, 48)
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        scroll.addView(root)

        val title = TextView(this).apply {
            text = "Pengaturan"
            textSize = 20f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor("#E8ECF4"))
            setPadding(0, 0, 0, 32)
        }
        root.addView(title)

        val lockRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, 16)
        }
        // v0.1.32: emoji kunci diganti ikon SVG minimalis (tanpa emoji).
        val lockLabel = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        lockLabel.addView(android.widget.ImageView(this).apply {
            setImageResource(R.drawable.ic_lock)
            imageTintList = android.content.res.ColorStateList.valueOf(
                Color.parseColor("#8A94A6")
            )
            layoutParams = LinearLayout.LayoutParams(dp(20), dp(20))
        })
        lockLabel.addView(TextView(this).apply {
            text = "Kunci App (PIN)"
            textSize = 16f
            setTextColor(Color.parseColor("#E8ECF4"))
            setPadding(dp(10), 0, 0, 0)
        })
        lockSwitch = Switch(this)
        lockRow.addView(lockLabel)
        lockRow.addView(lockSwitch)
        root.addView(lockRow)

        val lockHint = TextView(this).apply {
            text = "Kunci aktif sejak MVP (D4) — pengaktifan dipilih kamu. " +
                "PIN disimpan sebagai hash, bukan teks biasa. " +
                "Setelah 5× salah, app jeda 30 detik."
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 0, 0, 32)
        }
        root.addView(lockHint)

        changePinBtn = Button(this).apply {
            text = "Ubah PIN"
            setTextColor(Color.WHITE)
            // v0.1.32: tombol persegi panjang membulat (radius 12dp).
            setBackgroundResource(R.drawable.btn_primary)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        changePinBtn.setOnClickListener {
            expectingLockResult = true
            val intent = android.content.Intent(this, LockActivity::class.java)
            intent.putExtra(LockActivity.EXTRA_MODE, LockActivity.MODE_CHANGE)
            lockLauncher.launch(intent)
        }
        root.addView(changePinBtn)

        // ---------- Multi Live ----------
        root.addView(sectionTitle("Multi Live"))
        // Refresh interval
        val intervalRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, 8)
        }
        intervalRow.addView(TextView(this).apply {
            text = "Refresh Multi Live"
            textSize = 16f
            setTextColor(Color.parseColor("#E8ECF4"))
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        })
        intervalValue = TextView(this).apply {
            textSize = 14f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor("#5B5BD6"))
        }
        intervalRow.addView(intervalValue)
        intervalRow.setOnClickListener { showIntervalDialog() }
        root.addView(intervalRow)
        root.addView(TextView(this).apply {
            text = "Seberapa sering tile Beranda mengambil gambar baru dari " +
                "Space yang berjalan. 2 detik = paling live."
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 0, 0, 16)
        })
        // Guard anti-kill
        val guardRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, 8)
        }
        // v0.1.32: emoji perisai diganti ikon SVG minimalis (tanpa emoji).
        val guardLabel = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        guardLabel.addView(android.widget.ImageView(this).apply {
            setImageResource(R.drawable.ic_shield)
            imageTintList = android.content.res.ColorStateList.valueOf(
                Color.parseColor("#8A94A6")
            )
            layoutParams = LinearLayout.LayoutParams(dp(20), dp(20))
        })
        guardLabel.addView(TextView(this).apply {
            text = "Guard anti-kill"
            textSize = 16f
            setTextColor(Color.parseColor("#E8ECF4"))
            setPadding(dp(10), 0, 0, 0)
        })
        guardRow.addView(guardLabel)
        guardSwitch = Switch(this)
        guardRow.addView(guardSwitch)
        root.addView(guardRow)
        root.addView(TextView(this).apply {
            text = "Tiap Space dijaga service-nya supaya sistem tidak " +
                "mematikan Space yang lama tidak dibuka. Matikan bila " +
                "tidak mau ada notifikasi \"Space berjalan\"."
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 0, 0, 16)
        })
        guardSwitch.setOnCheckedChangeListener { _, checked ->
            if (checked == isGuardEnabled()) return@setOnCheckedChangeListener
            setGuardEnabled(checked)
            if (checked) {
                for (e in SpaceRegistry.load(this)) {
                    KeepAlive.start(this, SpaceRegistry.suffixForSlot(e.slot), e.name)
                }
                // Fase 6: teks toast diputuskan Rust
                // (ui_settings::guard_toast); fallback teks lama.
                Toast.makeText(this, guardToastText(checked), Toast.LENGTH_SHORT).show()
            } else {
                for (e in SpaceRegistry.load(this)) {
                    KeepAlive.stop(this, SpaceRegistry.suffixForSlot(e.slot))
                }
                KeepAliveService.cancelSummary(this)
                Toast.makeText(this, guardToastText(checked), Toast.LENGTH_SHORT).show()
            }
            refresh()
        }

        // ---------- Baterai ----------
        root.addView(sectionTitle("Baterai"))
        val batteryRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, 8)
        }
        batteryRow.addView(TextView(this).apply {
            text = "Jalan di latar"
            textSize = 16f
            setTextColor(Color.parseColor("#E8ECF4"))
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        })
        batteryStatus = TextView(this).apply {
            textSize = 14f
            typeface = Typeface.DEFAULT_BOLD
        }
        batteryRow.addView(batteryStatus)
        root.addView(batteryRow)
        root.addView(TextView(this).apply {
            text = "Tanpa pengecualian ini, Doze (hemat baterai Android) bisa " +
                "menidurkan Space walau guard anti-kill hidup. Tap tombol " +
                "di bawah, lalu pilih \"Izinkan\" di dialog sistem."
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 0, 0, 16)
        })
        val batteryBtn = Button(this).apply {
            text = "Minta pengecualian baterai"
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_teal)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        batteryBtn.setOnClickListener { requestBatteryException() }
        root.addView(batteryBtn)

        // ---------- Penyimpanan (v0.1.31) ----------
        root.addView(sectionTitle("Penyimpanan"))
        exportPathValue = TextView(this).apply {
            textSize = 14f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor("#5B5BD6"))
            setPadding(0, 0, 0, 8)
        }
        root.addView(exportPathValue)
        root.addView(TextView(this).apply {
            text = "Folder tujuan saat kamu mengekspor file dari File Manager. " +
                "Default: Download/SenzSpace. Folder pilihan tersimpan " +
                "dan tetap bisa ditulis setelah app ditutup."
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 0, 0, 16)
        })
        val exportPickBtn = Button(this).apply {
            text = "Pilih folder ekspor"
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_primary)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        exportPickBtn.setOnClickListener { exportPicker.launch(null) }
        root.addView(exportPickBtn)
        val exportResetBtn = Button(this).apply {
            text = "Reset ke default (Download/SenzSpace)"
            setTextColor(Color.parseColor("#E8ECF4"))
            setBackgroundResource(R.drawable.btn_dark)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        exportResetBtn.setOnClickListener {
            FileStore.clearCustomExport(this)
            Toast.makeText(
                this,
                "Folder ekspor direset ke Download/SenzSpace",
                Toast.LENGTH_SHORT
            ).show()
            refresh()
        }
        root.addView(exportResetBtn)
        // Tampilkan file tersembunyi (dipakai File Manager).
        val hiddenRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 24, 0, 8)
        }
        hiddenRow.addView(TextView(this).apply {
            text = "Tampilkan file tersembunyi"
            textSize = 16f
            setTextColor(Color.parseColor("#E8ECF4"))
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        })
        hiddenSwitch = Switch(this)
        hiddenRow.addView(hiddenSwitch)
        root.addView(hiddenRow)
        root.addView(TextView(this).apply {
            text = "File/folder yang namanya diawali titik (misal .nomedia) " +
                "ikut tampil di File Manager."
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 0, 0, 16)
        })
        hiddenSwitch.setOnCheckedChangeListener { _, checked ->
            uiPrefs().edit().putBoolean("fm_show_hidden", checked).apply()
        }

        // ---------- API Kontrol (v0.1.36) ----------
        root.addView(sectionTitle("API Kontrol"))
        val apiRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, 8)
        }
        apiRow.addView(TextView(this).apply {
            text = "API kontrol (localhost)"
            textSize = 16f
            setTextColor(Color.parseColor("#E8ECF4"))
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        })
        apiSwitch = Switch(this)
        apiRow.addView(apiSwitch)
        root.addView(apiRow)
        root.addView(TextView(this).apply {
            text = "Server API lokal di 127.0.0.1:19335 — untuk mengecek status, membuka Space, dan membaca file/log lewat API. " +
                "Hanya bisa diakses dari HP ini (via ADB). Matikan bila tidak dipakai."
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 0, 0, 16)
        })
        apiTokenValue = TextView(this).apply {
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(Color.parseColor("#5B5BD6"))
            setPadding(0, 0, 0, 8)
        }
        apiTokenValue.setOnClickListener {
            val token = ApiToken.getOrCreate(this)
            val cm = getSystemService(CLIPBOARD_SERVICE) as android.content.ClipboardManager
            cm.setPrimaryClip(android.content.ClipData.newPlainText("SenzSpace API token", token))
            Toast.makeText(this, "Token disalin — jangan dibagikan ke orang lain", Toast.LENGTH_LONG).show()
        }
        root.addView(apiTokenValue)
        root.addView(TextView(this).apply {
            text = "Ketuk token untuk menyalin. Token ini rahasia — jangan dibagikan."
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 0, 0, 16)
        })
        val apiRegenBtn = Button(this).apply {
            text = "Buat token baru"
            setTextColor(Color.parseColor("#E8ECF4"))
            setBackgroundResource(R.drawable.btn_dark)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        apiRegenBtn.setOnClickListener {
            ApiToken.regenerate(this)
            Toast.makeText(this, "Token baru dibuat — perbarui token di klien API", Toast.LENGTH_LONG).show()
            refresh()
        }
        root.addView(apiRegenBtn)
        apiSwitch.setOnCheckedChangeListener { _, checked ->
            if (checked == ApiToken.isEnabled(this)) return@setOnCheckedChangeListener
            ApiToken.setEnabled(this, checked)
            if (checked) ApiService.start(this) else ApiService.stop(this)
            refresh()
        }

        // ---------- v0.1.85 (audit CODE-06): debug WebView ----------
        // Default MATI di semua build — socket DevTools (@webview_devtools_remote_*)
        // hanya terbuka bila saklar ini ON. Berlaku langsung tanpa restart
        // (BrowserActivity mendengarkan ACTION_WEBVIEW_DEBUG).
        val webviewDebugRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, 8)
        }
        webviewDebugRow.addView(TextView(this).apply {
            text = "Izinkan debug WebView (adb)"
            textSize = 16f
            setTextColor(Color.parseColor("#E8ECF4"))
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        })
        webviewDebugSwitch = Switch(this)
        webviewDebugRow.addView(webviewDebugSwitch)
        root.addView(webviewDebugRow)
        root.addView(TextView(this).apply {
            text = "Membuka socket debug WebView untuk ADB (chrome://inspect). " +
                "MATI secara default — nyalakan hanya saat perlu memeriksa halaman lewat ADB, " +
                "lalu matikan lagi."
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 0, 0, 16)
        })
        webviewDebugSwitch.setOnCheckedChangeListener { _, checked ->
            if (checked == BrowserActivity.isWebViewDebuggingEnabled(this)) return@setOnCheckedChangeListener
            // v0.1.85: tulis ke uiPrefs() ("senzspace_ui") — file yang
            // sama dibaca BrowserActivity.isWebViewDebuggingEnabled().
            uiPrefs().edit()
                .putBoolean(BrowserActivity.PREF_WEBVIEW_DEBUG, checked).apply()
            android.webkit.WebView.setWebContentsDebuggingEnabled(checked)
            sendBroadcast(
                android.content.Intent(BrowserActivity.ACTION_WEBVIEW_DEBUG)
                    .putExtra("enabled", checked)
                    .setPackage(packageName)
            )
            Toast.makeText(
                this,
                if (checked) "Debug WebView diaktifkan — socket adb terbuka"
                else "Debug WebView dimatikan",
                Toast.LENGTH_LONG
            ).show()
            refresh()
        }

        // ---------- v0.1.42: izin overlay (BAL) ----------
        // "Tampil di atas aplikasi lain" — tanpa ini, tugas API dari
        // background mentok bila activity Space sudah dihancurkan
        // Android (RAM). Status + tombol beri izin di sini.
        overlayStatusValue = TextView(this).apply {
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 8, 0, 8)
        }
        root.addView(overlayStatusValue)
        val overlayBtn = Button(this).apply {
            text = "Beri izin tampil di atas aplikasi lain"
            setTextColor(Color.parseColor("#E8ECF4"))
            setBackgroundResource(R.drawable.btn_dark)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        overlayBtn.setOnClickListener {
            val intent = android.content.Intent(
                android.provider.Settings.ACTION_MANAGE_OVERLAY_PERMISSION,
                android.net.Uri.parse("package:$packageName")
            )
            startActivity(intent)
        }
        root.addView(overlayBtn)
        root.addView(TextView(this).apply {
            text = "Izin ini membuat API bisa membuka Space dari background tanpa ketuk, walau layar Space sudah dihancurkan Android. Minta sekali — setelah diberikan, tugas API jalan sendiri."
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 8, 0, 16)
        })

        // ---------- Perawatan ----------
        root.addView(sectionTitle("Perawatan"))
        storageInfo = TextView(this).apply {
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 0, 0, 16)
        }
        root.addView(storageInfo)
        val clearBtn = Button(this).apply {
            text = "Bersihkan thumbnail live"
            setTextColor(Color.parseColor("#E8ECF4"))
            setBackgroundResource(R.drawable.btn_dark)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        clearBtn.setOnClickListener {
            val dir = FileStore.liveDir(this)
            val files = dir.listFiles()?.filter { it.isFile } ?: emptyList()
            var n = 0
            for (f in files) if (f.delete()) n++
            Toast.makeText(
                this,
                "$n thumbnail dihapus — tile terisi lagi dalam beberapa detik",
                Toast.LENGTH_LONG
            ).show()
        }
        root.addView(clearBtn)

        val version = TextView(this).apply {
            text = "SenzSpace ${BuildConfig.VERSION_NAME} (build ${BuildConfig.VERSION_CODE})\n" +
                "Repo: github.com/Sendysyah27/senzspace"
            textSize = 12f
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 48, 0, 0)
        }
        root.addView(version)

        lockSwitch.setOnCheckedChangeListener { _, checked ->
            if (checked == LockStore.isEnabled(this)) return@setOnCheckedChangeListener
            if (checked) {
                // Hidupkan: buat PIN dulu.
                expectingLockResult = true
                val intent = android.content.Intent(this, LockActivity::class.java)
                intent.putExtra(LockActivity.EXTRA_MODE, LockActivity.MODE_SETUP)
                lockLauncher.launch(intent)
            } else {
                // Matikan: verifikasi PIN dulu.
                pendingAction = "disable"
                expectingLockResult = true
                val intent = android.content.Intent(this, LockActivity::class.java)
                intent.putExtra(LockActivity.EXTRA_MODE, LockActivity.MODE_VERIFY)
                lockLauncher.launch(intent)
            }
        }

        setContentView(scroll)
        refresh()
    }

    private fun dp(v: Int): Int =
        (v * resources.displayMetrics.density).toInt()

    private fun sectionTitle(text: String): TextView {
        return TextView(this).apply {
            this.text = text
            textSize = 14f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor("#8A94A6"))
            setPadding(0, 32, 0, 16)
        }
    }

    private fun uiPrefs() = getSharedPreferences("senzspace_ui", MODE_PRIVATE)

    /** Teks toast saklar guard — Rust bila hidup, teks lama bila gagal. */
    private fun guardToastText(checked: Boolean): String {
        return try {
            RustBridge.nativeUiSettingsGuardToast(checked)
        } catch (t: Throwable) {
            if (checked) "Guard anti-kill hidup" else "Guard anti-kill mati"
        }
    }

    private fun isGuardEnabled(): Boolean =
        uiPrefs().getBoolean("guard_enabled", true)

    private fun setGuardEnabled(on: Boolean) {
        uiPrefs().edit().putBoolean("guard_enabled", on).apply()
    }

    // Fase 6: label interval diputuskan Rust (ui_settings::
    // interval_label); fallback legacyIntervalLabel.
    private fun intervalLabel(ms: Long): String {
        return try {
            RustBridge.nativeUiSettingsIntervalLabel(ms)
        } catch (t: Throwable) {
            legacyIntervalLabel(ms)
        }
    }

    /** Implementasi lama intervalLabel (verbatim, fase 6). */
    private fun legacyIntervalLabel(ms: Long): String = when (ms) {
        5000L -> "5 detik"
        10000L -> "10 detik"
        else -> "2 detik"
    }

    private fun showIntervalDialog() {
        // Fase 6: opsi + indeks tercentang diputuskan Rust
        // (ui_settings::interval_options / interval_checked).
        val (options, values, checked) = try {
            val packed = RustBridge.nativeUiSettingsIntervalOptions()
            val rows = packed.split("\n")
            val opts = rows.map { it.substringBefore("|") }.toTypedArray()
            val vals = rows.map { it.substringAfter("|").toLong() }.toLongArray()
            val cur = uiPrefs().getLong("live_interval_ms", 2000L)
            Triple(opts, vals, RustBridge.nativeUiSettingsIntervalChecked(cur))
        } catch (t: Throwable) {
            legacyIntervalDialogData()
        }
        android.app.AlertDialog.Builder(this)
            .setTitle("Refresh Multi Live")
            .setSingleChoiceItems(options, checked) { dialog, which ->
                uiPrefs().edit().putLong("live_interval_ms", values[which]).apply()
                intervalValue.text = intervalLabel(values[which])
                Toast.makeText(this, "Refresh: ${options[which]}", Toast.LENGTH_SHORT).show()
                dialog.dismiss()
            }
            .setNegativeButton("Batal", null)
            .show()
    }

    /** Opsi dialog interval — implementasi lama (verbatim, fase 6). */
    private fun legacyIntervalDialogData(): Triple<Array<String>, LongArray, Int> {
        val options = arrayOf("2 detik (paling live)", "5 detik", "10 detik (hemat)")
        val values = longArrayOf(2000L, 5000L, 10000L)
        val current = uiPrefs().getLong("live_interval_ms", 2000L)
        val checked = values.indexOf(current).let { if (it < 0) 0 else it }
        return Triple(options, values, checked)
    }

    private fun batteryIgnored(): Boolean {
        return try {
            val pm = getSystemService(POWER_SERVICE) as android.os.PowerManager
            pm.isIgnoringBatteryOptimizations(packageName)
        } catch (e: Exception) {
            false
        }
    }

    private fun requestBatteryException() {
        try {
            val intent = android.content.Intent(
                android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS
            ).apply {
                data = android.net.Uri.parse("package:$packageName")
            }
            startActivity(intent)
        } catch (e: Exception) {
            try {
                val intent = android.content.Intent(
                    android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS
                ).apply {
                    data = android.net.Uri.parse("package:$packageName")
                }
                startActivity(intent)
            } catch (e2: Exception) {
                Toast.makeText(this, "Tidak bisa membuka pengaturan baterai", Toast.LENGTH_LONG).show()
            }
        }
    }

    /** Terapkan keputusan refresh dari Rust (ui_settings::
     *  refresh_decision): "ganti_pin|guard|label_interval|
     *  teks_baterai|warna_baterai|api|hidden". */
    private fun applyRustRefresh(enabled: Boolean) {
        val decision = RustBridge.nativeUiSettingsRefreshDecision(
            enabled,
            isGuardEnabled(),
            uiPrefs().getLong("live_interval_ms", 2000L),
            batteryIgnored(),
            ApiToken.isEnabled(this),
            uiPrefs().getBoolean("fm_show_hidden", false)
        )
        val parts = decision.split("|")
        require(parts.size == 7) { "refresh_decision cacat: $decision" }
        changePinBtn.visibility =
            if (parts[0] == "1") android.view.View.VISIBLE else android.view.View.GONE
        if (::guardSwitch.isInitialized) {
            guardSwitch.isChecked = parts[1] == "1"
        }
        if (::intervalValue.isInitialized) {
            intervalValue.text = parts[2]
        }
        if (::batteryStatus.isInitialized) {
            batteryStatus.text = parts[3]
            batteryStatus.setTextColor(Color.parseColor(parts[4]))
        }
        if (::apiSwitch.isInitialized) {
            apiSwitch.isChecked = parts[5] == "1"
        }
        if (::hiddenSwitch.isInitialized) {
            hiddenSwitch.isChecked = parts[6] == "1"
        }
    }

    /** Keputusan refresh — implementasi lama (verbatim, fase 6). */
    private fun legacyRefreshToggles(enabled: Boolean) {
        changePinBtn.visibility =
            if (enabled) android.view.View.VISIBLE else android.view.View.GONE
        if (::guardSwitch.isInitialized) {
            guardSwitch.isChecked = isGuardEnabled()
        }
        if (::intervalValue.isInitialized) {
            intervalValue.text = intervalLabel(
                uiPrefs().getLong("live_interval_ms", 2000L)
            )
        }
        if (::batteryStatus.isInitialized) {
            val ignored = batteryIgnored()
            batteryStatus.text = if (ignored) "Dikecualikan" else "Dibatasi"
            batteryStatus.setTextColor(
                Color.parseColor(if (ignored) "#34D399" else "#FBBF24")
            )
        }
        if (::apiSwitch.isInitialized) {
            apiSwitch.isChecked = ApiToken.isEnabled(this)
        }
        if (::hiddenSwitch.isInitialized) {
            hiddenSwitch.isChecked = uiPrefs().getBoolean("fm_show_hidden", false)
        }
    }

    override fun onResume() {
        super.onResume()
        refresh()
    }

    private fun refresh() {
        val enabled = LockStore.isEnabled(this)
        lockSwitch.isChecked = enabled
        // Fase 6: keputusan refresh (visibilitas tombol ganti PIN,
        // saklar guard, label interval, teks+warna baterai, saklar
        // API, saklar file tersembunyi) diputuskan Rust
        // (ui_settings::refresh_decision); fallback legacy.
        try {
            applyRustRefresh(enabled)
        } catch (t: Throwable) {
            legacyRefreshToggles(enabled)
        }
        if (::exportPathValue.isInitialized) {
            exportPathValue.text = FileStore.exportLocationLabel(this)
        }
        if (::webviewDebugSwitch.isInitialized) {
            webviewDebugSwitch.isChecked = BrowserActivity.isWebViewDebuggingEnabled(this)
        }
        if (::apiTokenValue.isInitialized) {
            apiTokenValue.text = ApiToken.getOrCreate(this)
        }
        if (::overlayStatusValue.isInitialized) {
            val granted = android.provider.Settings.canDrawOverlays(this)
            overlayStatusValue.text = "Tampil di atas aplikasi lain: " +
                if (granted) "Diberikan" else "Belum diberikan"
            overlayStatusValue.setTextColor(
                Color.parseColor(if (granted) "#34D399" else "#FBBF24")
            )
        }
        if (::storageInfo.isInitialized) {
            val rootDir = FileStore.rootDir(this)
            val total = FileStore.totalBytesRecursive(rootDir)
            var fileCount = 0
            rootDir.walkTopDown().forEach { if (it.isFile) fileCount++ }
            val spaces = SpaceRegistry.load(this).size
            storageInfo.text = "Folder kerja: ${FileStore.formatSize(total)} • " +
                "$fileCount file • $spaces Space"
        }
    }
}
