package id.senzspace

import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.GridLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat

// Layar kunci (D4, mockup v2 layar 06): keypad PIN 4 digit + tombol
// biometrik, jeda 30 dtk setelah 5× salah. Mode:
//  - verify: buka app (dipakai LockGate)
//  - setup: buat PIN baru (2× masukkan)
//  - change: verifikasi PIN lama, lalu buat PIN baru
class LockActivity : AppCompatActivity() {

    companion object {
        const val EXTRA_MODE = "extra_mode"
        const val MODE_VERIFY = "verify"
        const val MODE_SETUP = "setup"
        const val MODE_CHANGE = "change"
    }

    private var mode = MODE_VERIFY
    private var step = 0 // 0 = PIN lama (change) / PIN baru (setup), 1 = ulangi PIN
    private var firstPin = ""
    private var entered = ""
    private lateinit var dots: TextView
    private lateinit var titleView: TextView
    private lateinit var subView: TextView
    private lateinit var errorView: TextView
    private lateinit var keypad: GridLayout
    private val handler = Handler(Looper.getMainLooper())
    private var countdownRunning = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // v0.1.31: ikuti sensor putar HP (berlaku walau auto-rotate sistem mati).
        // v0.1.33: rotasi MENGIKUTI setelan sistem (auto-rotate HP) —
        // SENSOR (v0.1.31) memutar app dari sensor walau auto-rotate
        // sistem mati; UNSPECIFIED = perilaku default Android.
        requestedOrientation =
            android.content.pm.ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        mode = intent.getStringExtra(EXTRA_MODE) ?: MODE_VERIFY
        if (mode == MODE_CHANGE) step = 0 else step = 0

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setBackgroundColor(Color.parseColor(UiKit.BG))
            setPadding(48, 120, 48, 48)
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
        }

        // v0.1.32: emoji kunci diganti ikon SVG minimalis (tanpa emoji).
        val logo = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        val dens = resources.displayMetrics.density
        logo.addView(android.widget.ImageView(this).apply {
            setImageResource(R.drawable.ic_lock)
            imageTintList = android.content.res.ColorStateList.valueOf(
                Color.parseColor(UiKit.ACCENT)
            )
            layoutParams = LinearLayout.LayoutParams(
                (24 * dens).toInt(), (24 * dens).toInt()
            )
        })
        logo.addView(TextView(this).apply {
            text = "SenzSpace"
            textSize = 24f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.TEXT))
            setPadding((10 * dens).toInt(), 0, 0, 0)
        })
        titleView = TextView(this).apply {
            textSize = 18f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.TEXT))
            gravity = Gravity.CENTER
            setPadding(0, 48, 0, 8)
        }
        subView = TextView(this).apply {
            textSize = 12f
            setTextColor(Color.parseColor(UiKit.MUTED))
            gravity = Gravity.CENTER
        }
        dots = TextView(this).apply {
            textSize = 28f
            setTextColor(Color.parseColor(UiKit.ACCENT))
            gravity = Gravity.CENTER
            setPadding(0, 48, 0, 32)
        }
        errorView = TextView(this).apply {
            textSize = 13f
            setTextColor(Color.parseColor(UiKit.RED))
            gravity = Gravity.CENTER
            setPadding(0, 0, 0, 16)
        }

        keypad = GridLayout(this).apply {
            rowCount = 4
            columnCount = 3
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        val keys = listOf("1", "2", "3", "4", "5", "6", "7", "8", "9", "", "0", "⌫")
        for (k in keys) {
            val btn = Button(this).apply {
                text = k
                textSize = 22f
                setTextColor(Color.parseColor(UiKit.TEXT))
                background = if (k.isEmpty()) {
                    android.graphics.drawable.ColorDrawable(Color.TRANSPARENT)
                } else {
                    UiKit.glassCardBg(this@LockActivity, 20)
                }
                elevation = if (k.isEmpty()) 0f else
                    (2 * resources.displayMetrics.density)
                stateListAnimator = null
                minimumHeight = 140
                layoutParams = GridLayout.LayoutParams().apply {
                    width = 0
                    columnSpec = GridLayout.spec(GridLayout.UNDEFINED, 1f)
                    setMargins(8, 8, 8, 8)
                }
            }
            if (k.isNotEmpty()) {
                btn.setOnTouchListener { v, ev ->
                    when (ev.actionMasked) {
                        android.view.MotionEvent.ACTION_DOWN ->
                            v.animate().scaleX(0.94f).scaleY(0.94f)
                                .setDuration(80).start()
                        android.view.MotionEvent.ACTION_UP,
                        android.view.MotionEvent.ACTION_CANCEL ->
                            v.animate().scaleX(1f).scaleY(1f)
                                .setDuration(120).start()
                    }
                    false
                }
            }
            btn.setOnClickListener {
                if (k == "") return@setOnClickListener
                // Fase 6: satu ketukan keypad diputuskan Rust
                // (ui_lock::keypad_step) — "entered_baru|complete(0|1)".
                val (next, done) = try {
                    val packed = RustBridge.nativeUiLockKeypadStep(entered, k)
                    val parts = packed.split("|", limit = 2)
                    parts[0] to (parts[1] == "1")
                } catch (t: Throwable) {
                    entered to false
                }
                entered = next
                renderDots()
                if (done) {
                    handler.postDelayed({ onPinComplete() }, 150)
                }
            }
            keypad.addView(btn)
        }

        val bioBtn = Button(this).apply {
            // v0.1.32: emoji gembok-buka diganti ikon SVG unlock +
            // tombol persegi panjang membulat.
            text = "Sidik jari / wajah"
            textSize = 15f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_primary)
            setCompoundDrawablesWithIntrinsicBounds(R.drawable.ic_unlock, 0, 0, 0)
            compoundDrawablePadding = (8 * resources.displayMetrics.density).toInt()
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = 32 }
        }
        val bioAvailable = biometricAvailable()
        // Fase 6: tombol biometrik tampil diputuskan Rust
        // (ui_lock::biometric_visible); fallback ekspresi lama.
        val bioVisible = try {
            RustBridge.nativeUiLockBiometricVisible(mode, bioAvailable)
        } catch (t: Throwable) {
            mode == MODE_VERIFY && bioAvailable
        }
        bioBtn.visibility =
            if (bioVisible) android.view.View.VISIBLE
            else android.view.View.GONE
        bioBtn.setOnClickListener { showBiometric() }

        root.addView(logo)
        root.addView(titleView)
        root.addView(subView)
        root.addView(dots)
        root.addView(errorView)
        root.addView(keypad)
        root.addView(bioBtn)
        setContentView(root)

        updateStepText()
        renderDots()
        refreshLockout()

        // Di mode buka-app, tawarkan biometrik langsung bila tersedia.
        // Fase 6: penawaran otomatis diputuskan Rust
        // (ui_lock::biometric_auto); fallback kondisi lama.
        val bioAuto = try {
            RustBridge.nativeUiLockBiometricAuto(
                mode, bioAvailable, LockStore.isLockedOut(this)
            )
        } catch (t: Throwable) {
            mode == MODE_VERIFY && bioAvailable && !LockStore.isLockedOut(this)
        }
        if (bioAuto) {
            handler.postDelayed({ showBiometric() }, 400)
        }
    }

    override fun onBackPressed() {
        // Kembali dari layar kunci = batal masuk.
        setResult(RESULT_CANCELED)
        super.onBackPressed()
    }

    // Fase 6: judul + subjudul langkah diputuskan Rust
    // (ui_lock::step_text) — "judul\nsubjudul".
    private fun updateStepText() {
        try {
            val packed = RustBridge.nativeUiLockStepText(mode, step)
            val parts = packed.split("\n", limit = 2)
            titleView.text = parts[0]
            subView.text = parts[1]
        } catch (t: Throwable) {
            // Fase 5: fallback dihapus: no-op (aman: tidak ada efek samping yang hilang di jalur ini).
        }
    }

    

    // Fase 6: titik-titik PIN diputuskan Rust (ui_lock::dots_text).
    private fun renderDots() {
        dots.text = try {
            RustBridge.nativeUiLockDotsText(entered.length)
        } catch (t: Throwable) {
            ""
        }
    }

    

    // Fase 6: PIN lengkap — keputusan dari Rust (ui_lock::
    // pin_complete), "aksi|step_berikut|error|toast".
    // Efek samping LockStore dihitung SEKALI di computePinInputs
    // (urutan persis aslinya); bila Rust gagal, keputusan dihitung
    // cermin Kotlin murni — tanpa mutasi ganda.
    private fun onPinComplete() {
        if (LockStore.isLockedOut(this)) {
            entered = ""
            renderDots()
            refreshLockout()
            return
        }
        val inputs = computePinInputs()
        val decision = try {
            RustBridge.nativeUiLockPinComplete(
                mode, step, entered, firstPin,
                inputs.first, inputs.second, inputs.third
            )
        } catch (t: Throwable) {
            "none|0||"
        }
        applyPinDecision(decision)
    }

    /** Masukan keputusan PIN: (verifyOk, failN, failLockout).
     *  verify = baca saja; salah -> recordFailure (sekali) +
     *  isLockedOut; change step 0 benar -> resetFailures. */
    private fun computePinInputs(): Triple<Boolean, Int, Boolean> {
        // Fase 8: efek samping (verify/record/reset/lockout) TETAP di
        // sini dalam urutan persis aslinya — Rust hanya memutuskan
        // hasil akhir dari hasil efek itu (lock::pin_inputs_decision).
        // Fallback logika lama dipertahankan: jalur PIN tidak boleh
        // menolak PIN benar bila native gagal (alasan yang sama
        // dengan keeper legacyHash/legacyRecordFailure di LockStore).
        var verifyOk = false
        var failures = 0
        var lockedOut = false
        when (mode) {
            MODE_VERIFY -> {
                verifyOk = LockStore.verifyPin(this, entered)
                if (!verifyOk) {
                    failures = LockStore.recordFailure(this)
                    lockedOut = LockStore.isLockedOut(this)
                }
            }
            MODE_CHANGE -> {
                if (step == 0) {
                    verifyOk = LockStore.verifyPin(this, entered)
                    if (verifyOk) {
                        LockStore.resetFailures(this)
                    } else {
                        LockStore.recordFailure(this)
                    }
                }
            }
        }
        val packed = try {
            RustBridge.nativeLockPinInputsDecision(mode, step, verifyOk, failures, lockedOut)
        } catch (_: Throwable) { null }
        if (packed != null) {
            val p = packed.split("|")
            return Triple(p.getOrNull(0) == "1", p.getOrNull(1)?.toIntOrNull() ?: 0, p.getOrNull(2) == "1")
        }
        return when (mode) {
            MODE_VERIFY -> {
                if (verifyOk) {
                    Triple(true, 0, false)
                } else {
                    Triple(false, failures, lockedOut)
                }
            }
            MODE_CHANGE -> {
                if (step == 0) {
                    if (verifyOk) {
                        Triple(true, 0, false)
                    } else {
                        Triple(false, 0, false)
                    }
                } else {
                    Triple(false, 0, false)
                }
            }
            else -> Triple(false, 0, false)
        }
    }

    

    /** Terapkan keputusan PIN ("aksi|step|error|toast") ke state
     *  Activity + LockStore + tampilan. */
    private fun applyPinDecision(decision: String) {
        val parts = decision.split("|")
        val action = parts[0]
        val nextStep = parts[1].toInt()
        val error = parts.getOrNull(2) ?: ""
        val toast = parts.getOrNull(3) ?: ""
        when (action) {
            "unlock" -> {
                LockStore.resetFailures(this)
                unlockOk()
            }
            "unlock_setup", "unlock_change" -> {
                LockStore.setupPin(this, entered)
                if (toast.isNotEmpty()) {
                    Toast.makeText(this, toast, Toast.LENGTH_SHORT).show()
                }
                unlockOk()
            }
            "advance" -> {
                // Setup langkah 0 + change langkah 1 menyimpan PIN
                // pertama; change langkah 0 tidak (tetap "").
                if ((mode == MODE_SETUP && step == 0) ||
                    (mode == MODE_CHANGE && step == 1)
                ) {
                    firstPin = entered
                }
                entered = ""
                step = nextStep
                // Bersihkan error lama (change langkah 0 benar
                // menghapus "PIN lama salah"; di langkah lain error
                // memang sudah kosong).
                errorView.text = ""
                updateStepText()
                renderDots()
            }
            "wrong", "wrong_lockout", "wrong_old" -> {
                entered = ""
                renderDots()
                errorView.text = error
                if (action == "wrong_lockout") refreshLockout()
            }
            "mismatch_setup", "mismatch_change" -> {
                entered = ""
                firstPin = ""
                step = nextStep
                updateStepText()
                renderDots()
                errorView.text = error
            }
            else -> {
                entered = ""
                renderDots()
                errorView.text = error
            }
        }
    }

    

    private fun unlockOk() {
        LockGate.markVerified()
        setResult(RESULT_OK)
        finish()
    }

    private fun biometricAvailable(): Boolean {
        val mgr = BiometricManager.from(this)
        return if (android.os.Build.VERSION.SDK_INT >= 30) {
            mgr.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_WEAK) ==
                BiometricManager.BIOMETRIC_SUCCESS
        } else {
            @Suppress("DEPRECATION")
            mgr.canAuthenticate() == BiometricManager.BIOMETRIC_SUCCESS
        }
    }

    private fun showBiometric() {
        if (LockStore.isLockedOut(this)) return
        val executor = ContextCompat.getMainExecutor(this)
        val prompt = BiometricPrompt(this, executor,
            object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(
                    result: BiometricPrompt.AuthenticationResult
                ) {
                    LockStore.resetFailures(this@LockActivity)
                    unlockOk()
                }

                override fun onAuthenticationFailed() {
                    errorView.text = "Biometrik tidak cocok — coba lagi atau pakai PIN"
                }

                override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                    // Pengguna batal / sensor error — biarkan pakai PIN.
                    if (errorCode != BiometricPrompt.ERROR_USER_CANCELED &&
                        errorCode != BiometricPrompt.ERROR_NEGATIVE_BUTTON
                    ) {
                        errorView.text = errString.toString()
                    }
                }
            })
        val info = BiometricPrompt.PromptInfo.Builder()
            .setTitle("Buka SenzSpace")
            .setSubtitle("Sidik jari atau wajah")
            .setNegativeButtonText("Pakai PIN")
            .build()
        prompt.authenticate(info)
    }

    private fun refreshLockout() {
        if (!LockStore.isLockedOut(this)) {
            keypad.isEnabled = true
            for (i in 0 until keypad.childCount) keypad.getChildAt(i).isEnabled = true
            countdownRunning = false
            return
        }
        keypad.isEnabled = false
        for (i in 0 until keypad.childCount) keypad.getChildAt(i).isEnabled = false
        if (countdownRunning) return
        countdownRunning = true
        val tick = object : Runnable {
            override fun run() {
                val left = LockStore.lockoutRemainingMs(this@LockActivity)
                if (left > 0) {
                    // Fase 6: teks hitung mundur diputuskan Rust
                    // (ui_lock::lockout_tick_text); fallback ekspresi lama.
                    errorView.text = try {
                        RustBridge.nativeUiLockTickText(left)
                    } catch (t: Throwable) {
                        "Jeda ${left / 1000 + 1} detik — coba lagi nanti"
                    }
                    handler.postDelayed(this, 1000)
                } else {
                    errorView.text = ""
                    countdownRunning = false
                    refreshLockout()
                }
            }
        }
        handler.post(tick)
    }
}
