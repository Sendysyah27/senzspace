package id.senzspace

import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.GridLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity

// Tambah Space: nama bebas + situs universal (kolom URL selalu tampil,
// domain polos dinormalisasi validator Rust jadi https://) + preset
// chip pintas + 18 warna + ikon, maks 30. Preview langsung di atas
// form; kartu kaca per seksi; proporsi iOS (input 52dp/16sp).
class AddSpaceActivity : AppCompatActivity() {

    private var selectedColor = SpaceRegistry.PALETTE[0]
    private var selectedIcon = ""
    private var lastSuggestedName = ""
    private lateinit var nameInput: EditText
    private lateinit var urlInput: EditText
    private lateinit var iconRow: LinearLayout
    private lateinit var previewAvatar: FrameLayout
    private lateinit var previewName: TextView
    private lateinit var previewSite: TextView
    private val siteChips = mutableListOf<Pair<String, TextView>>()
    private val colorSwatches = mutableListOf<Pair<String, FrameLayout>>()

    private fun dp(v: Int): Int = UiKit.dp(this, v)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Rotasi mengikuti setelan sistem (auto-rotate HP).
        requestedOrientation =
            android.content.pm.ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        CrashLog.install(this)
        // Warna default siklus palette; pengguna tetap bisa memilih.
        selectedColor = SpaceRegistry.PALETTE[
            SpaceRegistry.load(this).size % SpaceRegistry.PALETTE.size
        ]

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.parseColor(UiKit.BG))
            setPadding(dp(20), dp(28), dp(20), dp(28))
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        root.addView(TextView(this).apply {
            text = "Space baru"
            textSize = 24f
            typeface = Typeface.DEFAULT_BOLD
            gravity = Gravity.CENTER
            setTextColor(Color.parseColor(UiKit.TEXT))
        })
        root.addView(TextView(this).apply {
            text = "Satu akun = satu Space. Maksimal 30 Space."
            textSize = 13f
            gravity = Gravity.CENTER
            setTextColor(Color.parseColor(UiKit.MUTED))
            setPadding(0, dp(4), 0, dp(20))
        })

        // ---- Preview langsung ----
        val preview = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = UiKit.glassCardBg(this@AddSpaceActivity, 22)
            setPadding(dp(18), dp(16), dp(18), dp(16))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(20) }
        }
        previewAvatar = FrameLayout(this)
        preview.addView(previewAvatar)
        val previewTexts = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f
            ).apply { leftMargin = dp(14) }
        }
        previewName = TextView(this).apply {
            textSize = 17f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.TEXT))
            maxLines = 1
            ellipsize = android.text.TextUtils.TruncateAt.END
        }
        previewSite = TextView(this).apply {
            textSize = 13f
            setTextColor(Color.parseColor(UiKit.MUTED))
            maxLines = 1
            ellipsize = android.text.TextUtils.TruncateAt.END
            setPadding(0, dp(2), 0, 0)
        }
        previewTexts.addView(previewName)
        previewTexts.addView(previewSite)
        preview.addView(previewTexts)
        root.addView(preview)

        // ---- Kartu Nama + Situs ----
        val nameSiteCard = card()
        nameSiteCard.addView(label("NAMA SPACE"))
        nameInput = EditText(this).apply {
            hint = "cth: Claude 7"
            textSize = 16f
            minHeight = dp(52)
            setTextColor(Color.parseColor(UiKit.TEXT))
            setHintTextColor(Color.parseColor(UiKit.MUTED))
            background = UiKit.glassCardBg(this@AddSpaceActivity, 16)
            setPadding(dp(16), dp(14), dp(16), dp(14))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        nameSiteCard.addView(nameInput)
        nameSiteCard.addView(label("SITUS").apply {
            setPadding(0, dp(18), 0, dp(8))
        })
        urlInput = EditText(this).apply {
            setText("https://claude.ai")
            hint = "cth: youtube.com"
            textSize = 16f
            minHeight = dp(52)
            inputType = InputType.TYPE_CLASS_TEXT or
                InputType.TYPE_TEXT_VARIATION_URI
            setTextColor(Color.parseColor(UiKit.TEXT))
            setHintTextColor(Color.parseColor(UiKit.MUTED))
            background = UiKit.glassCardBg(this@AddSpaceActivity, 16)
            setPadding(dp(16), dp(14), dp(16), dp(14))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        nameSiteCard.addView(urlInput)

        // Chip preset pintas: ketuk mengisi kolom URL; ketik manual bebas.
        val chipRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(12), 0, 0)
        }
        val presets = listOf(
            "Claude" to "https://claude.ai",
            "AI Studio" to "https://aistudio.google.com",
            "YouTube" to "https://youtube.com",
            "ChatGPT" to "https://chatgpt.com",
            "Gmail" to "https://gmail.com"
        )
        for ((labelText, url) in presets) {
            val chip = TextView(this).apply {
                text = labelText
                textSize = 13.5f
                typeface = Typeface.DEFAULT_BOLD
                gravity = Gravity.CENTER
                minHeight = dp(40)
                setPadding(dp(16), dp(10), dp(16), dp(10))
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { marginEnd = dp(8) }
                isClickable = true
                isFocusable = true
                setOnClickListener {
                    urlInput.setText(url)
                    urlInput.setSelection(url.length)
                }
            }
            siteChips.add(url to chip)
            chipRow.addView(chip)
        }
        nameSiteCard.addView(HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            addView(chipRow)
        })
        root.addView(nameSiteCard)

        // ---- Kartu Warna ----
        val colorCard = card()
        colorCard.addView(label("WARNA IDENTITAS"))
        val grid = GridLayout(this).apply {
            columnCount = 6
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        for (c in SpaceRegistry.PALETTE) {
            val cell = FrameLayout(this).apply {
                layoutParams = GridLayout.LayoutParams(
                    GridLayout.spec(GridLayout.UNDEFINED),
                    GridLayout.spec(GridLayout.UNDEFINED, 1f)
                ).apply {
                    width = 0
                    height = ViewGroup.LayoutParams.WRAP_CONTENT
                    setMargins(0, dp(4), 0, dp(4))
                }
                isClickable = true
                isFocusable = true
                setOnClickListener {
                    selectedColor = c
                    refreshSwatches()
                    refreshPreview()
                    refreshIconRow()
                }
            }
            val swatch = FrameLayout(this).apply {
                layoutParams = FrameLayout.LayoutParams(dp(46), dp(46), Gravity.CENTER)
            }
            cell.addView(swatch)
            colorSwatches.add(c to swatch)
            grid.addView(cell)
        }
        colorCard.addView(grid)
        root.addView(colorCard)

        // ---- Kartu Ikon ----
        val iconCard = card()
        iconCard.addView(label("IKON SPACE"))
        iconRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = UiKit.glassCardBg(this@AddSpaceActivity, 18)
            setPadding(dp(14), dp(10), dp(14), dp(10))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
            isClickable = true
            isFocusable = true
            setOnClickListener {
                SpaceIcon.showPicker(this@AddSpaceActivity, selectedIcon) { icon ->
                    selectedIcon = icon
                    refreshIconRow()
                    refreshPreview()
                }
            }
        }
        iconCard.addView(iconRow)
        root.addView(iconCard)

        val cta = Button(this).apply {
            text = "Buat Space & Login"
            textSize = 16f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_primary)
            minHeight = dp(54)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = dp(4) }
        }
        cta.setOnClickListener {
            val name = nameInput.text.toString().trim()
            val customUrl = urlInput.text.toString().trim()
            // Validasi nama + URL diputuskan Rust
            // (ui_files::add_space_validate): selected_site kosong =
            // URL kolom dipakai apa adanya, domain polos
            // dinormalisasi jadi https:// oleh validator.
            val validated: Pair<String?, String?> = try {
                val packed = RustBridge.nativeUiFilesAddSpaceValidate(
                    name, "", customUrl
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

        nameInput.addTextChangedListener(simpleWatcher { refreshPreview() })
        urlInput.addTextChangedListener(simpleWatcher {
            suggestNameFromUrl()
            refreshChips()
            refreshPreview()
        })
        refreshChips()
        refreshSwatches()
        refreshIconRow()
        refreshPreview()

        setContentView(ScrollView(this).apply {
            setBackgroundColor(Color.parseColor(UiKit.BG))
            addView(root)
        })
    }

    private fun card(): LinearLayout = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        background = UiKit.glassCardBg(this@AddSpaceActivity, 22)
        setPadding(dp(18), dp(16), dp(18), dp(16))
        layoutParams = LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(20) }
    }

    private fun label(text: String): TextView = TextView(this).apply {
        this.text = text
        textSize = 12f
        typeface = Typeface.DEFAULT_BOLD
        setTextColor(Color.parseColor(UiKit.MUTED))
        setPadding(0, 0, 0, dp(8))
    }

    private fun simpleWatcher(onChange: () -> Unit): TextWatcher =
        object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
            override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
            override fun afterTextChanged(s: Editable?) = onChange()
        }

    /** Saran nama dari domain; hanya mengisi bila kolom kosong atau
     *  masih berisi saran sebelumnya — ketikan user tidak ditimpa. */
    private fun suggestNameFromUrl() {
        val current = nameInput.text.toString()
        if (current.isNotBlank() && current != lastSuggestedName) return
        val suggestion = nameFromDomain(urlInput.text.toString())
        if (suggestion.isEmpty() || suggestion == current) return
        lastSuggestedName = suggestion
        nameInput.setText(suggestion)
        nameInput.setSelection(suggestion.length)
    }

    private fun nameFromDomain(raw: String): String {
        var host = raw.trim().lowercase()
        host = host.removePrefix("https://").removePrefix("http://")
        host = host.substringBefore('/').substringBefore('?')
        host = host.removePrefix("www.")
        if (host.isEmpty()) return ""
        val label = host.substringBefore('.')
        if (label.isEmpty()) return ""
        return when (label) {
            "youtube" -> "YouTube"
            "chatgpt" -> "ChatGPT"
            "gmail" -> "Gmail"
            "claude" -> "Claude"
            "aistudio" -> "AI Studio"
            else -> label.replaceFirstChar { it.uppercase() }
        }
    }

    private fun refreshPreview() {
        val name = nameInput.text.toString().trim()
        previewAvatar.removeAllViews()
        previewAvatar.addView(
            SpaceIcon.avatar(
                this, selectedIcon, selectedColor,
                name.ifBlank { "Space" }, 56
            )
        )
        previewName.text = name.ifBlank { "Space baru" }
        previewSite.text = urlInput.text.toString().trim()
            .ifBlank { "Isi alamat situs" }
    }

    private fun refreshChips() {
        val current = urlInput.text.toString().trim()
        for ((url, chip) in siteChips) {
            val active = url == current
            chip.setTextColor(
                Color.parseColor(if (active) "#FFFFFF" else UiKit.TEXT)
            )
            chip.background = UiKit.roundedBg(
                if (active) UiKit.ACCENT else "#FFFFFF", 999, this
            )
        }
    }

    private fun refreshSwatches() {
        for ((c, swatch) in colorSwatches) {
            val selected = c == selectedColor
            swatch.removeAllViews()
            swatch.background = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(Color.parseColor(c))
                if (selected) {
                    setStroke(dp(3), Color.parseColor(UiKit.ACCENT))
                }
            }
            if (selected) {
                swatch.addView(TextView(this).apply {
                    text = "✓"
                    textSize = 20f
                    typeface = Typeface.DEFAULT_BOLD
                    setTextColor(Color.WHITE)
                    gravity = Gravity.CENTER
                    layoutParams = FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT
                    )
                })
            }
        }
    }

    private fun refreshIconRow() {
        iconRow.removeAllViews()
        iconRow.addView(
            SpaceIcon.avatar(
                this, selectedIcon, selectedColor,
                nameInput.text.toString().ifBlank { "Space" }, 48
            )
        )
        val texts = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f
            ).apply { leftMargin = dp(12) }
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
}
