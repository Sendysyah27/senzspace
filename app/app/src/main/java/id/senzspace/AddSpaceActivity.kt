package id.senzspace

import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity
import com.google.android.material.card.MaterialCardView

// Tambah Space (mockup v2 layar 04): nama + preset situs + warna, maks 30 (D1).
// Desain: label 12sp/700 kapital margin-bawah 6dp, input radius 12dp
// pad 11×13dp 13.5sp, chip preset 36dp, titik warna Ø34dp gap 10dp,
// CTA 52dp radius 14dp 15sp/800. "Buat Space & Login" langsung membuka
// halaman login situsnya di Space baru.
class AddSpaceActivity : AppCompatActivity() {

    private var selectedSite = "https://claude.ai"
    private var selectedColor = SpaceRegistry.PALETTE[0]
    private var selectedIcon = ""
    private lateinit var iconRow: LinearLayout
    private lateinit var urlInput: EditText
    private lateinit var colorRow: LinearLayout
    private val siteButtons = mutableListOf<Button>()
    private val colorButtons = mutableListOf<Button>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // v0.1.31: ikuti sensor putar HP (berlaku walau auto-rotate sistem mati).
        // v0.1.33: rotasi MENGIKUTI setelan sistem (auto-rotate HP) —
        // SENSOR (v0.1.31) memutar app dari sensor walau auto-rotate
        // sistem mati; UNSPECIFIED = perilaku default Android.
        requestedOrientation =
            android.content.pm.ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        CrashLog.install(this)
        // Warna default siklus palette (Space ke-11+ tidak selalu
        // warna pertama); pengguna tetap bisa memilih manual.
        selectedColor = SpaceRegistry.PALETTE[
            SpaceRegistry.load(this).size % SpaceRegistry.PALETTE.size
        ]

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.parseColor(UiKit.BG))
            setPadding(UiKit.dp(this@AddSpaceActivity, 20), UiKit.dp(this@AddSpaceActivity, 24),
                UiKit.dp(this@AddSpaceActivity, 20), UiKit.dp(this@AddSpaceActivity, 24))
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }

        val title = TextView(this).apply {
            text = "Space baru"
            textSize = 22f
            typeface = Typeface.DEFAULT_BOLD
            gravity = Gravity.CENTER
            setTextColor(Color.parseColor(UiKit.TEXT))
            setPadding(0, 0, 0, UiKit.dp(this@AddSpaceActivity, 4))
        }
        val sub = TextView(this).apply {
            text = "Satu akun = satu Space. Maksimal 30 Space (D1)."
            textSize = 12f
            gravity = Gravity.CENTER
            setTextColor(Color.parseColor(UiKit.MUTED))
            setPadding(0, 0, 0, UiKit.dp(this@AddSpaceActivity, 24))
        }
        root.addView(title)
        root.addView(sub)

        root.addView(label("NAMA SPACE"))
        val nameInput = EditText(this).apply {
            hint = "cth: Claude 7"
            textSize = 13.5f
            setTextColor(Color.parseColor(UiKit.TEXT))
            setHintTextColor(Color.parseColor(UiKit.MUTED))
            background = UiKit.glassCardBg(this@AddSpaceActivity, 14)
            setPadding(UiKit.dp(this@AddSpaceActivity, 14), UiKit.dp(this@AddSpaceActivity, 12), UiKit.dp(this@AddSpaceActivity, 14), UiKit.dp(this@AddSpaceActivity, 12))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = 28 }
        }
        root.addView(nameInput)

        root.addView(label("SITUS"))
        val siteRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = 28 }
        }
        val sites = listOf(
            "Claude" to "https://claude.ai",
            "AI Studio" to "https://aistudio.google.com",
            "Situs lain" to ""
        )
        for ((labelText, url) in sites) {
            val btn = Button(this).apply {
                text = labelText
                textSize = 13f
                minimumHeight = 72
                setTextColor(
                    Color.parseColor(if (url == selectedSite) "#FFFFFF" else UiKit.TEXT)
                )
                background = UiKit.roundedBg(
                    if (url == selectedSite) UiKit.ACCENT else "#FFFFFF",
                    14, this@AddSpaceActivity
                )
                layoutParams = LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f
                ).apply { marginEnd = 12 }
            }
            btn.setOnClickListener {
                selectedSite = url
                urlInput.visibility =
                    if (url.isEmpty()) android.view.View.VISIBLE
                    else android.view.View.GONE
                refreshSiteButtons()
            }
            siteButtons.add(btn)
            siteRow.addView(btn)
        }
        root.addView(siteRow)

        urlInput = EditText(this).apply {
            hint = "https://…"
            textSize = 13.5f
            setTextColor(Color.parseColor(UiKit.TEXT))
            setHintTextColor(Color.parseColor(UiKit.MUTED))
            background = UiKit.glassCardBg(this@AddSpaceActivity, 14)
            setPadding(UiKit.dp(this@AddSpaceActivity, 14), UiKit.dp(this@AddSpaceActivity, 12), UiKit.dp(this@AddSpaceActivity, 14), UiKit.dp(this@AddSpaceActivity, 12))
            visibility = android.view.View.GONE
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = 28 }
        }
        root.addView(urlInput)

        root.addView(label("WARNA IDENTITAS"))
        colorRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = 32 }
        }
        for (c in SpaceRegistry.PALETTE) {
            val dot = Button(this).apply {
                text = if (c == selectedColor) "●" else "○"
                textSize = 18f
                setTextColor(Color.parseColor(c))
                setBackgroundColor(Color.parseColor("#00000000"))
                minimumHeight = 0
                minHeight = 0
                setPadding(0, 0, 0, 0)
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { marginEnd = 16 }
            }
            dot.setOnClickListener {
                selectedColor = c
                refreshColorButtons()
            }
            colorButtons.add(dot)
            colorRow.addView(dot)
        }
        root.addView(colorRow)

        root.addView(label("IKON SPACE"))
        iconRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = UiKit.glassCardBg(this@AddSpaceActivity, 18)
            setPadding(
                UiKit.dp(this@AddSpaceActivity, 14), UiKit.dp(this@AddSpaceActivity, 10),
                UiKit.dp(this@AddSpaceActivity, 14), UiKit.dp(this@AddSpaceActivity, 10)
            )
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = UiKit.dp(this@AddSpaceActivity, 24) }
            isClickable = true
            isFocusable = true
            setOnClickListener {
                SpaceIcon.showPicker(this@AddSpaceActivity, selectedIcon) { icon ->
                    selectedIcon = icon
                    refreshIconRow(nameInput.text.toString())
                }
            }
        }
        root.addView(iconRow)
        refreshIconRow("")

        val cta = Button(this).apply {
            text = "Buat Space & Login"
            textSize = 15f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_primary)
            minimumHeight = 104 // 52dp
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        cta.setOnClickListener {
            val name = nameInput.text.toString().trim()
            val customUrl = urlInput.text.toString().trim()
            // Fase 6: validasi nama + URL diputuskan Rust
            // (ui_files::add_space_validate) — "ok|url" / "err|pesan".
            val validated: Pair<String?, String?> = try {
                val packed = RustBridge.nativeUiFilesAddSpaceValidate(
                    name, selectedSite, customUrl
                )
                val parts = packed.split("|", limit = 2)
                if (parts[0] == "ok") parts[1] to null else null to parts[1]
            } catch (t: Throwable) {
                null to "Rust tidak tersedia"
            }
            val url = validated.first
            val err = validated.second
            if (err != null) {
                Toast.makeText(this, err, Toast.LENGTH_SHORT).show()
                return@setOnClickListener
            }
            val entry = SpaceRegistry.add(this, name, selectedColor, url!!, selectedIcon)
            if (entry == null) {
                Toast.makeText(this, "Maksimal 30 Space", Toast.LENGTH_LONG).show()
                return@setOnClickListener
            }
            FileStore.ensure(this)
            val intent = Intent(this, SpaceRegistry.activityForSlot(entry.slot)).apply {
                putExtra(MainActivity.EXTRA_SPACE_NAME, entry.name)
                putExtra(MainActivity.EXTRA_SPACE_COLOR, entry.color)
                putExtra(MainActivity.EXTRA_URL, entry.url)
            }
            startActivity(intent)
            finish()
        }
        root.addView(cta)

        setContentView(android.widget.ScrollView(this).apply {
            setBackgroundColor(Color.parseColor(UiKit.BG))
            addView(root)
        })
    }

    

    private fun refreshIconRow(name: String) {
        iconRow.removeAllViews()
        iconRow.addView(
            SpaceIcon.avatar(
                this, selectedIcon, selectedColor,
                name.ifBlank { "Space" }, 48
            )
        )
        val texts = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f
            ).apply { leftMargin = UiKit.dp(this@AddSpaceActivity, 12) }
        }
        texts.addView(TextView(this).apply {
            text = SpaceIcon.label(selectedIcon)
            textSize = 15f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.TEXT))
        })
        texts.addView(TextView(this).apply {
            text = "Ketuk untuk memilih ikon"
            textSize = 12f
            setTextColor(Color.parseColor(UiKit.MUTED))
        })
        iconRow.addView(texts)
        iconRow.addView(TextView(this).apply {
            text = "Pilih"
            textSize = 14f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.ACCENT))
        })
    }

    private fun label(text: String): TextView {
        return TextView(this).apply {
            this.text = text
            textSize = 12f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.MUTED))
            setPadding(0, 0, 0, 12)
        }
    }

    private fun refreshSiteButtons() {
        for (btn in siteButtons) {
            val url = when (btn.text.toString()) {
                "Claude" -> "https://claude.ai"
                "AI Studio" -> "https://aistudio.google.com"
                else -> ""
            }
            btn.setTextColor(
                Color.parseColor(if (url == selectedSite) "#FFFFFF" else UiKit.TEXT)
            )
            btn.background = UiKit.roundedBg(
                if (url == selectedSite) UiKit.ACCENT else "#FFFFFF", 14, this
            )
        }
    }

    private fun refreshColorButtons() {
        for ((i, btn) in colorButtons.withIndex()) {
            btn.text = if (SpaceRegistry.PALETTE[i] == selectedColor) "●" else "○"
        }
    }
}
