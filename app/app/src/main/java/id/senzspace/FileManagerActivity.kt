package id.senzspace

import android.app.Dialog
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.os.Bundle
import android.text.Editable
import android.text.TextWatcher
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.PopupMenu
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.FileProvider
import java.io.File

// File Manager native v2 (S1, PRD F7): tampil dan fungsi seperti
// file manager Android pada umumnya.
// Pola app file manager Android pada umumnya:
// - Baris ringkas 56dp (ikon + nama + meta + tombol menu), bukan kartu besar
//   dengan 3 tombol per file.
// - Navigasi drill-down dengan breadcrumb + tombol Back naik satu level
//   (folder bisa berisi subfolder, mis. per episode di _Arsip).
// - Tap file = Buka (viewer sistem via FileProvider); tahan = pilih banyak
//   (action bar bawah: Pindah / Salin / Ekspor / Bagikan / Hapus).
// - Menu per file: Buka, Bagikan, Pindah, Salin, Ganti nama, Detail,
//   Ekspor, Hapus.
// - Cari (filter nama), Urut (Nama / Terbaru / Terlama / Terbesar —
//   tersimpan), Buat folder, Detail file (ukuran, tanggal, path).
// Folder tujuan Pindah/Salin tetap folder tingkat atas (model F7).
class FileManagerActivity : AppCompatActivity() {

    companion object {
        const val EXTRA_FOLDER = "extra_folder"
        // v0.1.56 (Opsi A, AKAR 7-8): mode pilih — FM dipakai sebagai
        // pemilih file untuk lampiran WebView. Ketuk file → salin ke
        // _inbox → kembalikan path HASIL lewat EXTRA_PICK_RESULT.
        // JANGAN PERNAH kembalikan path asli folder Space (jejak
        // staging hilang, lampiran Space A bisa ke Space B tanpa jejak).
        const val EXTRA_PICK_MODE = "extra_pick_mode"
        const val EXTRA_PICK_RESULT = "extra_pick_result"
        // v0.1.91 (Batch 3): situs meminta banyak file sekaligus
        // (FileChooserParams.MODE_OPEN_MULTIPLE) — ketuk = toggle
        // terpilih, tombol Lampirkan mengembalikan SEMUA path hasil
        // staging lewat EXTRA_PICK_RESULTS. Situs satu-file tetap
        // satu (ketuk langsung lampir seperti dulu).
        const val EXTRA_PICK_MULTIPLE = "extra_pick_multiple"
        const val EXTRA_PICK_RESULTS = "extra_pick_results"
        // Batas ukuran pick sama seperti /upload (100 MB).
        const val PICK_MAX_BYTES = 100L * 1024 * 1024
        private const val PREFS_UI = "senzspace_ui"
        private const val KEY_SORT = "fm_sort"
        private const val KEY_VIEW = "fm_view"
        private const val KEY_SHOW_HIDDEN = "fm_show_hidden"
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()

    private val lockLauncher = LockGate.register(this)
    private val pathStack = ArrayDeque<File>()
    private val selected = mutableSetOf<File>()
    // Gerbang akhir v0.1.92: debounce pencarian, cap render entri
    // (folder ribuan file tidak membangun ribuan view sekaligus),
    // peta baris/sel untuk toggle pilih tanpa render penuh.
    private val searchHandler =
        android.os.Handler(android.os.Looper.getMainLooper())
    private var searchRunnable: Runnable? = null
    private var entryRenderLimit = 300
    private var entryLimitKey = ""
    private val entryViews = mutableMapOf<File, View>()
    private val entryCheckViews = mutableMapOf<File, android.widget.ImageView>()
    private var query = ""
    private var sortMode = "date_desc"
    // v0.1.31 (ala MiXplorer): mode tampil list/grid, clipboard
    // Potong/Salin/Tempel, tampilkan file tersembunyi.
    private var viewMode = "list"
    private var showHidden = false
    private var clipboard = listOf<File>()
    private var clipboardCut = false

    // v0.1.56: mode pilih (lihat EXTRA_PICK_MODE) + launcher system
    // picker ("Pilih dari HP") — jalan kedua bila file di luar SenzSpace.
    private var pickMode = false
    private var pickMultiple = false
    private val pickFromPhoneLauncher = registerForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult()
    ) { result ->
        if (result.resultCode != RESULT_OK) return@registerForActivityResult
        // v0.1.91: banyak Uri datang lewat ClipData; Uri tunggal
        // lama tetap lewat data. Kumpulkan dua-duanya tanpa duplikat.
        val uris = mutableListOf<android.net.Uri>()
        val clip = result.data?.clipData
        if (clip != null) {
            for (i in 0 until clip.itemCount) {
                clip.getItemAt(i).uri?.let { if (it !in uris) uris.add(it) }
            }
        }
        result.data?.data?.let { if (it !in uris) uris.add(it) }
        if (uris.isNotEmpty()) handlePhoneUris(uris)
    }

    private lateinit var content: LinearLayout
    private lateinit var crumbBar: TextView
    private lateinit var backBtn: android.widget.ImageButton
    private lateinit var toolbarRow: LinearLayout
    private lateinit var searchBox: EditText
    private lateinit var sortBtn: TextView
    private lateinit var viewBtn: TextView
    private lateinit var pasteBtn: TextView
    private lateinit var actionBar: LinearLayout
    private lateinit var actionCount: TextView
    private lateinit var pickBar: LinearLayout
    private lateinit var pickCount: TextView
    private lateinit var pickDoneBtn: TextView

    private fun currentDir(): File? = pathStack.lastOrNull()

    // Fase 6: label urut diputuskan Rust (ui_files::sort_label).
    private fun sortLabel(): String {
        return try {
            RustBridge.nativeUiFilesSortLabel(sortMode)
        } catch (t: Throwable) {
            ""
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
        CrashLog.install(this)
        FileStore.ensure(this)
        val uiPrefs = getSharedPreferences(PREFS_UI, MODE_PRIVATE)
        sortMode = uiPrefs.getString(KEY_SORT, "date_desc") ?: "date_desc"
        viewMode = uiPrefs.getString(KEY_VIEW, "list") ?: "list"
        showHidden = uiPrefs.getBoolean(KEY_SHOW_HIDDEN, false)
        intent.getStringExtra(EXTRA_FOLDER)?.let { key ->
            pathStack.addLast(FileStore.folderDir(this, key))
        }
        // v0.1.56: mode pilih (Opsi A) — FM dibuka dari chooser WebView.
        pickMode = intent.getBooleanExtra(EXTRA_PICK_MODE, false)
        pickMultiple = pickMode &&
            intent.getBooleanExtra(EXTRA_PICK_MULTIPLE, false)

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
            setBackgroundColor(Color.parseColor(UiKit.BG))
        }

        // App bar kaca terang, judul + subjudul rata tengah.
        val appBar = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            background = UiKit.glassBarBg(this@FileManagerActivity, 0)
            elevation = dp(2).toFloat()
            setPadding(dp(16), dp(12), dp(16), dp(10))
        }
        appBar.addView(TextView(this).apply {
            text = "File Manager"
            textSize = 20f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.TEXT))
            gravity = Gravity.CENTER
        })
        appBar.addView(TextView(this).apply {
            // v0.1.56: mode pilih — judul menjelaskan tugasnya.
            text = when {
                pickMultiple ->
                    "Ketuk file untuk memilih banyak • salinan masuk _Inbox"
                pickMode -> "Ketuk file untuk dilampirkan • salinan masuk _Inbox"
                else -> "Folder per Space • pindah antar-Space"
            }
            textSize = 11.5f
            setTextColor(Color.parseColor(UiKit.MUTED))
            gravity = Gravity.CENTER
            setPadding(0, dp(2), 0, 0)
        })
        root.addView(appBar)

        // Breadcrumb + kembali (hanya di dalam folder)
        val crumbRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(16), dp(4), dp(16), dp(4))
        }
        // v0.1.32: tombol kembali jadi ikon SVG chevron-left yang
        // lebih besar (ikon 28dp, area sentuh 44dp) — dulu cuma
        // huruf ‹ kecil.
        backBtn = android.widget.ImageButton(this).apply {
            setImageResource(R.drawable.ic_chevron_left)
            imageTintList = android.content.res.ColorStateList.valueOf(
                Color.parseColor(UiKit.ACCENT)
            )
            setBackgroundResource(android.R.drawable.list_selector_background)
            layoutParams = LinearLayout.LayoutParams(dp(44), dp(44))
            scaleType = android.widget.ImageView.ScaleType.CENTER_INSIDE
            setPadding(dp(8), dp(8), dp(8), dp(8))
        }
        backBtn.setOnClickListener { goUp() }
        crumbBar = TextView(this).apply {
            textSize = 13f
            setTextColor(Color.parseColor(UiKit.MUTED))
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        crumbRow.addView(backBtn)
        crumbRow.addView(crumbBar)
        root.addView(crumbRow)

        // Toolbar file view: cari + urut + buat folder
        toolbarRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(16), dp(4), dp(16), dp(8))
        }
        searchBox = EditText(this).apply {
            hint = "Cari file…"
            textSize = 13f
            setTextColor(Color.parseColor(UiKit.TEXT))
            setHintTextColor(Color.parseColor(UiKit.MUTED))
            // v0.1.32: sudut membulat (radius 12dp).
            setBackgroundResource(R.drawable.chip_rounded)
            setPadding(dp(10), dp(8), dp(10), dp(8))
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
                override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
                override fun afterTextChanged(s: Editable?) {
                    query = s?.toString() ?: ""
                    // Debounce 150 ms: dulu render penuh tiap ketukan.
                    searchRunnable?.let { searchHandler.removeCallbacks(it) }
                    val r = Runnable { render() }
                    searchRunnable = r
                    searchHandler.postDelayed(r, 150L)
                }
            })
        }
        sortBtn = TextView(this).apply {
            // v0.1.32: simbol urut dihapus (tanpa simbol) + sudut membulat.
            text = sortLabel()
            textSize = 12f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.TEXT))
            setBackgroundResource(R.drawable.chip_rounded)
            setPadding(dp(10), dp(8), dp(10), dp(8))
        }
        sortBtn.setOnClickListener { showSortMenu() }
        val newFolderBtn = TextView(this).apply {
            // v0.1.32: tanda plus lebar diganti + biasa + sudut membulat.
            text = "+ Folder"
            textSize = 12f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_primary)
            setPadding(dp(10), dp(8), dp(10), dp(8))
        }
        newFolderBtn.setOnClickListener { showNewFolderDialog() }
        // v0.1.31: ganti tampilan Grid/Daftar + Tempel (clipboard).
        viewBtn = TextView(this).apply {
            // v0.1.32: simbol grid/daftar dihapus (tanpa simbol) + sudut membulat.
            text = if (viewMode == "grid") "Daftar" else "Grid"
            textSize = 12f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.TEXT))
            setBackgroundResource(R.drawable.chip_rounded)
            setPadding(dp(10), dp(8), dp(10), dp(8))
        }
        viewBtn.setOnClickListener {
            viewMode = if (viewMode == "grid") "list" else "grid"
            getSharedPreferences(PREFS_UI, MODE_PRIVATE)
                .edit().putString(KEY_VIEW, viewMode).apply()
            viewBtn.text = if (viewMode == "grid") "Daftar" else "Grid"
            render()
        }
        pasteBtn = TextView(this).apply {
            text = "Tempel"
            textSize = 12f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_primary)
            setPadding(dp(10), dp(8), dp(10), dp(8))
            visibility = View.GONE
        }
        pasteBtn.setOnClickListener { pasteClipboard() }
        // v0.1.56: mode pilih — tombol "Pilih dari HP" (jalan kedua):
        // system picker HP untuk file di luar SenzSpace; hasilnya
        // disalin ke _inbox seperti pick file SenzSpace.
        val phoneBtn = TextView(this).apply {
            text = "Pilih dari HP"
            textSize = 12f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_primary)
            setPadding(dp(10), dp(8), dp(10), dp(8))
        }
        phoneBtn.setOnClickListener {
            val intent = android.content.Intent(
                android.content.Intent.ACTION_GET_CONTENT
            ).apply {
                addCategory(android.content.Intent.CATEGORY_OPENABLE)
                type = "*/*"
                // v0.1.91: impor normal + lampiran multi boleh banyak
                // sekaligus; lampiran satu-file tetap satu.
                if (!pickMode || pickMultiple) {
                    putExtra(android.content.Intent.EXTRA_ALLOW_MULTIPLE, true)
                }
                addFlags(android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            try {
                pickFromPhoneLauncher.launch(
                    android.content.Intent.createChooser(intent, "Pilih file dari HP")
                )
            } catch (e: Exception) {
                Toast.makeText(
                    this, "Tidak bisa membuka pemilih HP: ${e.message}", Toast.LENGTH_LONG
                ).show()
            }
        }
        toolbarRow.addView(searchBox)
        toolbarRow.addView(sortBtn.apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { leftMargin = dp(8) }
        })
        toolbarRow.addView(newFolderBtn.apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { leftMargin = dp(8) }
        })
        toolbarRow.addView(viewBtn.apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { leftMargin = dp(8) }
        })
        toolbarRow.addView(pasteBtn.apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { leftMargin = dp(8) }
        })
        // v0.1.91: "Pilih dari HP" juga untuk impor ke folder yang
        // sedang dibuka (toolbar hanya tampil di dalam folder).
        run {
            toolbarRow.addView(phoneBtn.apply {
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { leftMargin = dp(8) }
            })
        }
        root.addView(toolbarRow)

        val scroll = ScrollView(this).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                0,
                1f
            )
        }
        content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(8), dp(16), dp(16))
        }
        scroll.addView(content)
        root.addView(scroll)

        // Action bar bawah (mode pilih banyak)
        val actionScroll = HorizontalScrollView(this).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
            background = UiKit.glassBarBg(this@FileManagerActivity, 0)
            elevation = dp(4).toFloat()
            visibility = View.GONE
        }
        actionBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(8), dp(8), dp(8))
        }
        actionCount = TextView(this).apply {
            textSize = 13f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.TEXT))
            setPadding(dp(8), 0, dp(8), 0)
        }
        actionBar.addView(actionCount)
        // Chip aksi terang: primer biru iOS, netral abu terang,
        // Hapus merah iOS. Pasangan (latar, teks).
        for ((label, colors, fn) in listOf(
            // v0.1.31: Pindah/Salin jadi clipboard (Potong/Salin) —
            // tempel di folder tujuan lewat tombol Tempel di toolbar.
            Triple("Potong", UiKit.ACCENT to "#FFFFFF", { cutSelected() }),
            Triple("Salin", "#0EA5A5" to "#FFFFFF", { copySelected() }),
            Triple("Ekspor", "#0EA5A5" to "#FFFFFF", { exportSelected() }),
            Triple("Bagikan", "#EDEDF2" to UiKit.TEXT, { shareFiles(selected.toList()) }),
            Triple("ZIP", "#0EA5A5" to "#FFFFFF", { zipSelected() }),
            Triple("Hapus", UiKit.RED to "#FFFFFF", { deleteSelected() }),
            Triple("Pilih semua", "#EDEDF2" to UiKit.TEXT, { selectAll() }),
            Triple("Balik pilihan", "#EDEDF2" to UiKit.TEXT, { invertSelection() }),
            Triple("Batal", "#EDEDF2" to UiKit.TEXT, { clearSelection() })
        )) {
            actionBar.addView(TextView(this).apply {
                text = label
                textSize = 13f
                typeface = Typeface.DEFAULT_BOLD
                setTextColor(Color.parseColor(colors.second))
                background = UiKit.roundedBg(colors.first, 14, this@FileManagerActivity)
                setPadding(dp(12), dp(8), dp(12), dp(8))
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { leftMargin = dp(6) }
                setOnClickListener { fn() }
            })
        }
        actionScroll.addView(actionBar)
        root.addView(actionScroll)

        // v0.1.91: bar bawah mode pilih-banyak — hitungan terpilih,
        // Pilih semua (file saja), Lampirkan. Kaca terang, aksen biru.
        pickBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = UiKit.glassBarBg(this@FileManagerActivity, 0)
            elevation = dp(4).toFloat()
            setPadding(dp(16), dp(10), dp(16), dp(10))
            visibility = View.GONE
        }
        pickCount = TextView(this).apply {
            textSize = 13f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.TEXT))
            layoutParams = LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f
            )
        }
        pickBar.addView(pickCount)
        pickBar.addView(TextView(this).apply {
            text = "Pilih semua"
            textSize = 13f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.TEXT))
            background = UiKit.roundedBg("#EDEDF2", 14, this@FileManagerActivity)
            setPadding(dp(12), dp(8), dp(12), dp(8))
            setOnClickListener {
                val dir = currentDir() ?: return@setOnClickListener
                selected.clear()
                selected.addAll(visibleEntries(dir).filter { it.isFile })
                render()
            }
        })
        pickDoneBtn = TextView(this).apply {
            text = "Lampirkan"
            textSize = 13f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.WHITE)
            background = UiKit.roundedBg(UiKit.ACCENT, 14, this@FileManagerActivity)
            setPadding(dp(16), dp(8), dp(16), dp(8))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { leftMargin = dp(8) }
            setOnClickListener {
                val files = selected.filter { it.isFile }
                if (files.isEmpty()) {
                    Toast.makeText(
                        this@FileManagerActivity,
                        "Pilih minimal satu file dulu",
                        Toast.LENGTH_SHORT
                    ).show()
                } else {
                    stageAndFinish(files)
                }
            }
        }
        pickBar.addView(pickDoneBtn)
        root.addView(pickBar)
        // Simpan referensi scroll untuk show/hide
        actionScroll.tag = "actionScroll"
        this.actionScroll = actionScroll

        setContentView(root)
        // Render pertama di onResume (selalu menyusul onCreate) —
        // dulu render dua kali berturut-turut sebelum layar tampil.
    }

    private lateinit var actionScroll: HorizontalScrollView

    override fun onResume() {
        super.onResume()
        LockGate.check(this, lockLauncher)
        render()
    }

    override fun onStop() {
        super.onStop()
        LockGate.onStopped()
    }

    override fun onBackPressed() {
        // Fase 6: aksi tombol kembali diputuskan Rust
        // (ui_files::back_action) — "clear" | "up" | "back".
        val action = try {
            RustBridge.nativeUiFilesBackAction(
                selected.size.toLong(), pathStack.size.toLong()
            )
        } catch (t: Throwable) {
            "back"
        }
        when (action) {
            "clear" -> clearSelection()
            "up" -> goUp()
            else -> super.onBackPressed()
        }
    }

    

    private fun goUp() {
        if (pathStack.isNotEmpty()) {
            pathStack.removeLast()
            clearSelection()
            render()
        }
    }

    private fun render() {
        content.removeAllViews()
        val dir = currentDir()
        val inFolder = dir != null
        toolbarRow.visibility = if (inFolder) View.VISIBLE else View.GONE
        updatePasteBtn()
        backBtn.visibility = if (inFolder) View.VISIBLE else View.GONE
        crumbBar.text = try {
            // Fase 6: breadcrumb diputuskan Rust (ui_files::breadcrumb).
            // Nama folder berbaris-baru tidak bisa dipack aman — fallback.
            if (pathStack.any { it.name.contains("\n") }) throw IllegalStateException("nama folder berbaris-baru")
            val packed = pathStack.joinToString("\n") { it.name }
            RustBridge.nativeUiFilesBreadcrumb(packed)
        } catch (t: Throwable) {
            if (!inFolder) {
                "Semua folder"
            } else {
                "File Manager › " + pathStack.joinToString(" › ") { it.name }
            }
        }
        updateActionBar()
        if (!inFolder) renderFolders() else renderEntries(dir!!)
    }

    /** Tombol Tempel muncul bila clipboard berisi item dan sedang di
     *  dalam folder (tujuan tempel).
     *  Fase 6: keputusan diputuskan Rust (ui_files::paste_visible). */
    private fun updatePasteBtn() {
        if (!::pasteBtn.isInitialized) return
        pasteBtn.visibility = try {
            val visible = RustBridge.nativeUiFilesPasteVisible(
                clipboard.size.toLong(), currentDir() != null
            )
            if (visible) View.VISIBLE else View.GONE
        } catch (t: Throwable) {
            if (clipboard.isNotEmpty() && currentDir() != null) View.VISIBLE else View.GONE
        }
    }

    // Fase 6: baris aksi seleksi diputuskan Rust (ui_files::action_bar)
    // — "tampil(0|1)|teks".
    private fun updateActionBar() {
        if (pickMode) {
            // Mode pilih: chip aksi FM (Potong/Hapus/…) tidak tampil.
            actionScroll.visibility = View.GONE
            if (::pickBar.isInitialized) {
                val n = selected.count { it.isFile }
                pickBar.visibility =
                    if (pickMultiple) View.VISIBLE else View.GONE
                pickCount.text = "$n file dipilih"
                pickDoneBtn.text =
                    if (n > 0) "Lampirkan ($n)" else "Lampirkan"
                pickDoneBtn.alpha = if (n > 0) 1f else 0.45f
            }
            return
        }
        if (::pickBar.isInitialized) pickBar.visibility = View.GONE
        try {
            val packed = RustBridge.nativeUiFilesActionBar(selected.size.toLong())
            val parts = packed.split("|", limit = 2)
            actionScroll.visibility = if (parts[0] == "1") View.VISIBLE else View.GONE
            actionCount.text = parts[1]
        } catch (t: Throwable) {
            val n = selected.size
            actionScroll.visibility = if (n > 0) View.VISIBLE else View.GONE
            actionCount.text = "$n dipilih"
        }
    }

    private fun clearSelection() {
        selected.clear()
        render()
    }

    private fun selectAll() {
        val dir = currentDir() ?: return
        selected.clear()
        selected.addAll(visibleEntries(dir))
        render()
    }

    /** v0.1.31: balik pilihan — yang terpilih jadi batal, yang belum
     *  jadi terpilih (di folder yang sedang dibuka).
     *  Fase 6: himpunan hasil diputuskan Rust (ui_files::
     *  invert_selection); nama berbaris-baru tidak bisa dipack aman. */
    private fun invertSelection() {
        val dir = currentDir() ?: return
        val all = visibleEntries(dir)
        try {
            if (all.any { it.name.contains("\n") } ||
                selected.any { it.name.contains("\n") }
            ) throw IllegalStateException("nama berbaris-baru")
            val visiblePacked = all.joinToString("\n") { it.name }
            val selectedPacked = selected.joinToString("\n") { it.name }
            val out = RustBridge.nativeUiFilesInvertSelection(visiblePacked, selectedPacked)
            val byName = all.associateBy { it.name }
            selected.clear()
            selected.addAll(
                out.split("\n").filter { it.isNotEmpty() }.mapNotNull { byName[it] }
            )
        } catch (t: Throwable) {
            val old = selected.toSet()
            selected.clear()
            selected.addAll(all.filter { it !in old })
        }
        render()
    }

    // ---------- Daftar folder tingkat atas ----------

    /** Avatar folder: Space terdaftar memakai ikon Space-nya
     *  (clay terpilih / lingkaran warna + inisial); folder bersama
     *  memakai ikon folder vektor tint warna folder di chip terang. */
    private fun folderAvatar(
        folder: FileStore.Folder,
        entry: SpaceRegistry.SpaceEntry?,
        sizeDp: Int = 40
    ): View {
        if (entry != null) return SpaceIcon.avatar(this, entry, sizeDp)
        val box = LinearLayout(this).apply {
            gravity = Gravity.CENTER
            layoutParams = LinearLayout.LayoutParams(dp(sizeDp), dp(sizeDp))
            background = UiKit.roundedBg("#EDEDF2", 12, this@FileManagerActivity)
        }
        box.addView(android.widget.ImageView(this).apply {
            setImageResource(R.drawable.ic_nav_folder)
            imageTintList = android.content.res.ColorStateList.valueOf(
                Color.parseColor(folder.color)
            )
            layoutParams = LinearLayout.LayoutParams(dp(22), dp(22))
        })
        return box
    }

    private fun renderFolders() {
        // Kelompok gaya iOS: satu kartu kaca, baris dipisah separator.
        // Aturan tampilan tetap: hanya folder Space terdaftar +
        // folder bersama (FileStore.visibleFolders).
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = UiKit.glassCardBg(this@FileManagerActivity)
            elevation = dp(1).toFloat()
            setPadding(dp(4), dp(4), dp(4), dp(4))
        }
        // Registry dibaca SEKALI untuk seluruh daftar (dulu
        // findBySuffix memuat ulang registry per baris folder).
        val entries = SpaceRegistry.load(this)
        val entryBySuffix = entries.associateBy {
            SpaceRegistry.suffixForSlot(it.slot)
        }
        val folders = FileStore.visibleFolders(this, entries)
        for ((index, folder) in folders.withIndex()) {
            val displayName = entryBySuffix[folder.key]?.name ?: folder.name
            // Satu scan per folder: dulu count + totalBytes = dua
            // list_files penuh (read_dir+stat+sort) per folder.
            // Semantik sama: file tingkat atas saja.
            val topFiles = try {
                FileStore.listEntries(FileStore.folderDir(this, folder.key))
                    .filter { it.isFile }
            } catch (e: Exception) {
                emptyList()
            }
            val count = topFiles.size
            val bytes = topFiles.sumOf { it.length() }
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                minimumHeight = dp(56)
                setPadding(dp(12), dp(8), dp(12), dp(8))
            }
            row.addView(folderAvatar(folder, entryBySuffix[folder.key]))
            row.addView(TextView(this).apply {
                text = displayName
                textSize = 15f
                typeface = Typeface.DEFAULT_BOLD
                setTextColor(Color.parseColor(UiKit.TEXT))
                maxLines = 1
                ellipsize = android.text.TextUtils.TruncateAt.END
                layoutParams = LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f
                ).apply { leftMargin = dp(12) }
            })
            row.addView(TextView(this).apply {
                text = if (count == 0) "kosong" else "$count file • ${FileStore.formatSize(bytes)}"
                textSize = 12f
                setTextColor(Color.parseColor(UiKit.MUTED))
            })
            row.addView(TextView(this).apply {
                text = "  ›"
                textSize = 18f
                setTextColor(Color.parseColor(UiKit.MUTED))
            })
            row.setOnClickListener {
                pathStack.addLast(FileStore.folderDir(this, folder.key))
                render()
            }
            card.addView(row)
            if (index < folders.size - 1) card.addView(divider())
        }
        content.addView(card)
        content.addView(TextView(this).apply {
            text = "File unduhan dari tiap Space masuk ke folder Space-nya. " +
                "Pindah file ke _Inbox-Bersama supaya bisa dipakai Space lain. " +
                "Tombol Ekspor menyalin file ke folder Download/SenzSpace di HP."
            textSize = 12f
            setTextColor(Color.parseColor(UiKit.MUTED))
            setPadding(dp(8), dp(16), dp(8), 0)
        })
    }

    private fun divider(): View = View(this).apply {
        layoutParams = LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            dp(1)
        ).apply { leftMargin = dp(64); rightMargin = dp(12) }
        setBackgroundColor(Color.parseColor(UiKit.SEPARATOR))
    }

    // ---------- Isi folder (subfolder + file) ----------

    /** Entri yang terlihat: sembunyikan file titik (kecuali pengaturan
     *  "Tampilkan file tersembunyi"), saring pencarian, urut sesuai
     *  sortMode. Dipakai render + Pilih semua + Balik pilihan.
     *  Fase 6: saring + urut diputuskan Rust (ui_files::visible_order)
     *  — entri dipack "nama|is_dir|size|mtime" per baris, balik indeks
     *  dipisah koma. Nama ber-'|' / berbaris-baru tidak bisa dipack
     *  aman — nama itu dipisah sebelum pack. */
    private fun visibleEntries(dir: File): List<File> {
        return try {
            val all = FileStore.listEntries(dir)
            if (all.any { it.name.contains('|') || it.name.contains('\n') }) {
                throw IllegalStateException("nama tidak bisa dipack")
            }
            val packed = all.joinToString("\n") {
                "${it.name}|${if (it.isDirectory) 1 else 0}|${it.length()}|${it.lastModified()}"
            }
            val order = RustBridge.nativeUiFilesVisibleOrder(
                packed, showHidden, query, sortMode
            )
            order.split(",").filter { it.isNotEmpty() }.map { all[it.toInt()] }
        } catch (t: Throwable) {
            emptyList()
        }
    }

    

    private fun renderEntries(dir: File) {
        val allEntries = visibleEntries(dir)
        // Cap render 300 + muat lagi: folder 1000 file dulu membangun
        // ±7000 view sekaligus dan mengukur semuanya di ScrollView.
        val limitKey = dir.absolutePath + "|" + query + "|" +
            sortMode + "|" + viewMode
        if (limitKey != entryLimitKey) {
            entryLimitKey = limitKey
            entryRenderLimit = 300
        }
        val entries = allEntries.take(entryRenderLimit)
        entryViews.clear()
        entryCheckViews.clear()
        if (entries.isEmpty()) {
            content.addView(TextView(this).apply {
                text = if (query.isNotBlank()) "Tidak ada file bernama \"$query\"."
                    else "Folder kosong — file unduhan dari Space akan muncul di sini."
                textSize = 13f
                setTextColor(Color.parseColor(UiKit.MUTED))
                gravity = Gravity.CENTER
                setPadding(dp(8), dp(24), dp(8), 0)
            })
            return
        }
        if (viewMode == "grid") {
            renderEntriesGrid(entries)
            addShowMore(allEntries.size, entries.size)
            return
        }
        // Daftar berkelompok satu kartu kaca, separator antar baris.
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = UiKit.glassCardBg(this@FileManagerActivity)
            elevation = dp(1).toFloat()
            setPadding(dp(4), dp(4), dp(4), dp(4))
        }
        for ((index, entry) in entries.withIndex()) {
            card.addView(entryRow(entry))
            if (index < entries.size - 1) card.addView(divider())
        }
        content.addView(card)
        addShowMore(allEntries.size, entries.size)
    }

    private fun addShowMore(total: Int, shown: Int) {
        if (shown >= total) return
        content.addView(TextView(this).apply {
            text = "Tampilkan lebih banyak (${total - shown} lagi)"
            textSize = 14f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.ACCENT))
            gravity = Gravity.CENTER
            setPadding(0, dp(16), 0, dp(16))
            setOnClickListener {
                entryRenderLimit += 300
                render()
            }
        })
    }

    /** v0.1.31: tampilan grid 3 kolom (ikon besar + nama) — ala
     *  galeri file manager. Ketuk/buka dan tahan/pilih sama seperti
     *  mode daftar. */
    private fun renderEntriesGrid(entries: List<File>) {
        val grid = android.widget.GridLayout(this).apply {
            columnCount = 3
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        for (entry in entries) grid.addView(entryCell(entry))
        content.addView(grid)
    }

    private fun entryCell(entry: File): View {
        val isFolder = entry.isDirectory
        val isSelected = selected.contains(entry)
        val cell = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(8), dp(12), dp(8), dp(12))
            layoutParams = android.widget.GridLayout.LayoutParams().apply {
                width = 0
                height = ViewGroup.LayoutParams.WRAP_CONTENT
                columnSpec = android.widget.GridLayout.spec(
                    android.widget.GridLayout.UNDEFINED, 1f
                )
                setMargins(dp(4), dp(4), dp(4), dp(4))
            }
            background = if (isSelected) {
                android.graphics.drawable.GradientDrawable().apply {
                    setColor(Color.parseColor("#1F007AFF"))
                    setStroke(dp(2), Color.parseColor(UiKit.ACCENT))
                    cornerRadius = dp(18).toFloat()
                }
            } else {
                UiKit.glassCardBg(this@FileManagerActivity, 18)
            }
            // Tanpa elevation: bayangan per sel berat di folder besar;
            // stroke kaca sudah cukup membedakan sel.
            elevation = 0f
        }
        if (pickMode && pickMultiple && !isFolder) {
            cell.addView(android.widget.ImageView(this).apply {
                entryCheckViews[entry] = this
                setImageResource(
                    if (isSelected) R.drawable.ic_check_circle
                    else R.drawable.ic_circle
                )
                imageTintList = android.content.res.ColorStateList.valueOf(
                    Color.parseColor(
                        if (isSelected) UiKit.ACCENT else UiKit.MUTED
                    )
                )
                layoutParams = LinearLayout.LayoutParams(dp(20), dp(20))
            })
        }
        cell.addView(android.widget.ImageView(this).apply {
            if (isFolder) {
                setImageResource(R.drawable.ic_nav_folder)
                imageTintList = android.content.res.ColorStateList.valueOf(
                    Color.parseColor(UiKit.AMBER)
                )
            } else {
                setImageResource(FileStore.iconResFor(entry))
                imageTintList = android.content.res.ColorStateList.valueOf(
                    Color.parseColor(UiKit.MUTED)
                )
            }
            layoutParams = LinearLayout.LayoutParams(dp(32), dp(32))
        })
        cell.addView(TextView(this).apply {
            text = entry.name
            textSize = 12f
            setTextColor(Color.parseColor(UiKit.TEXT))
            gravity = Gravity.CENTER
            maxLines = 2
            ellipsize = android.text.TextUtils.TruncateAt.END
            setPadding(0, dp(6), 0, 0)
        })
        cell.setOnClickListener {
            // Mode pilih: satu-file ketuk langsung lampir; multi
            // ketuk = toggle terpilih. Folder tetap drill-down.
            if (pickMode && !isFolder && pickMultiple) {
                toggleSelect(entry)
            } else if (pickMode && !isFolder && selected.isEmpty()) {
                pickFile(entry)
            } else if (selected.isNotEmpty()) {
                toggleSelect(entry)
            } else if (isFolder) {
                pathStack.addLast(entry)
                render()
            } else if (FileStore.isPreviewable(entry)) {
                viewFile(entry)
            } else {
                openFile(entry)
            }
        }
        cell.setOnLongClickListener {
            // Mode pilih multi: tahan file = toggle juga; satu-file
            // tahan tidak memilih banyak.
            if (pickMode && pickMultiple && !isFolder) {
                toggleSelect(entry); true
            } else if (pickMode) true else { toggleSelect(entry); true }
        }
        entryViews[entry] = cell
        return cell
    }

    private fun entryRow(entry: File): View {
        val isFolder = entry.isDirectory
        val isSelected = selected.contains(entry)
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(56)
            setPadding(dp(12), dp(8), dp(12), dp(8))
            if (isSelected) {
                background = UiKit.roundedBg("#1F007AFF", 16, this@FileManagerActivity)
            }
        }
        // Ikon tipe 40dp — vektor garis minimalis (v0.1.13), bukan emoji.
        val iconBox = LinearLayout(this).apply {
            gravity = Gravity.CENTER
            layoutParams = LinearLayout.LayoutParams(dp(40), dp(40))
            background = UiKit.roundedBg("#EDEDF2", 12, this@FileManagerActivity)
        }
        iconBox.addView(android.widget.ImageView(this).apply {
            if (isFolder) {
                setImageResource(R.drawable.ic_nav_folder)
                // Subfolder: kuning folder klasik.
                imageTintList = android.content.res.ColorStateList.valueOf(
                    Color.parseColor(UiKit.AMBER)
                )
            } else {
                setImageResource(FileStore.iconResFor(entry))
                imageTintList = android.content.res.ColorStateList.valueOf(
                    Color.parseColor(UiKit.MUTED)
                )
            }
            layoutParams = LinearLayout.LayoutParams(dp(24), dp(24))
        })
        row.addView(iconBox)
        // Nama + meta
        val texts = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
                .apply { leftMargin = dp(12) }
        }
        texts.addView(TextView(this).apply {
            text = entry.name
            textSize = 15f
            setTextColor(Color.parseColor(UiKit.TEXT))
            maxLines = 1
            ellipsize = android.text.TextUtils.TruncateAt.END
        })
        texts.addView(TextView(this).apply {
            text = if (isFolder) {
                val n = entry.listFiles()?.size ?: 0
                "$n item"
            } else {
                "${FileStore.formatSize(entry.length())}  •  ${FileStore.formatDate(entry.lastModified())}"
            }
            textSize = 12f
            setTextColor(Color.parseColor(UiKit.MUTED))
        })
        row.addView(texts)
        // Kanan: ceklis (mode pilih) atau tombol menu
        // v0.1.32: radio pilih dan tombol menu diganti ikon SVG (tanpa simbol teks).
        if (selected.isNotEmpty() || (pickMode && pickMultiple && !isFolder)) {
            row.addView(android.widget.ImageView(this).apply {
                entryCheckViews[entry] = this
                setImageResource(
                    if (isSelected) R.drawable.ic_check_circle else R.drawable.ic_circle
                )
                imageTintList = android.content.res.ColorStateList.valueOf(
                    Color.parseColor(if (isSelected) UiKit.ACCENT else UiKit.MUTED)
                )
                layoutParams = LinearLayout.LayoutParams(dp(22), dp(22))
                setPadding(dp(8), 0, dp(4), 0)
            })
        } else {
            // v0.1.33: area sentuh 44dp (dulu kotak 20dp, sulit ditekan)
            // — ikon tetap 20dp di tengah.
            val more = android.widget.ImageView(this).apply {
                setImageResource(R.drawable.ic_more_vertical)
                imageTintList = android.content.res.ColorStateList.valueOf(
                    Color.parseColor(UiKit.MUTED)
                )
                layoutParams = LinearLayout.LayoutParams(dp(44), dp(44))
                scaleType = android.widget.ImageView.ScaleType.CENTER_INSIDE
                setPadding(dp(12), dp(12), dp(12), dp(12))
            }
            more.setOnClickListener { showEntryMenu(more, entry) }
            row.addView(more)
        }
        row.setOnClickListener {
            // Mode pilih: satu-file ketuk langsung lampir; multi
            // ketuk = toggle terpilih. Folder tetap drill-down.
            if (pickMode && !isFolder && pickMultiple) {
                toggleSelect(entry)
            } else if (pickMode && !isFolder && selected.isEmpty()) {
                pickFile(entry)
            } else if (selected.isNotEmpty()) {
                toggleSelect(entry)
            } else if (isFolder) {
                pathStack.addLast(entry)
                render()
            } else if (FileStore.isPreviewable(entry)) {
                viewFile(entry)
            } else {
                openFile(entry)
            }
        }
        row.setOnLongClickListener {
            // Mode pilih multi: tahan file = toggle juga; satu-file
            // tahan tidak memilih banyak.
            if (pickMode && pickMultiple && !isFolder) {
                toggleSelect(entry); true
            } else if (pickMode) true else { toggleSelect(entry); true }
        }
        entryViews[entry] = row
        return row
    }

    private fun toggleSelect(entry: File) {
        val wasEmpty = selected.isEmpty()
        if (selected.contains(entry)) selected.remove(entry) else selected.add(entry)
        // Gerbang akhir v0.1.92: update baris/sel yang diketuk saja
        // (dulu render penuh seluruh daftar per ketukan). Render
        // penuh hanya saat seleksi mulai dari kosong / jadi kosong,
        // karena tombol menu <-> ceklis berganti di semua baris.
        val view = entryViews[entry]
        if (wasEmpty || selected.isEmpty() || view == null) {
            render()
            return
        }
        val nowSelected = selected.contains(entry)
        if (viewMode == "grid") {
            view.background = if (nowSelected) {
                android.graphics.drawable.GradientDrawable().apply {
                    setColor(Color.parseColor("#1F007AFF"))
                    setStroke(dp(2), Color.parseColor(UiKit.ACCENT))
                    cornerRadius = dp(18).toFloat()
                }
            } else {
                UiKit.glassCardBg(this, 18)
            }
        } else {
            view.background = if (nowSelected) {
                UiKit.roundedBg("#1F007AFF", 16, this)
            } else {
                null
            }
        }
        entryCheckViews[entry]?.apply {
            setImageResource(
                if (nowSelected) R.drawable.ic_check_circle
                else R.drawable.ic_circle
            )
            imageTintList = android.content.res.ColorStateList.valueOf(
                Color.parseColor(if (nowSelected) UiKit.ACCENT else UiKit.MUTED)
            )
        }
        updateActionBar()
    }

    // ---------- Menu per entri ----------

    private fun showEntryMenu(anchor: View, entry: File) {
        val menu = PopupMenu(this, anchor)
        val isFolder = entry.isDirectory
        // Fase 6: isi + urutan menu diputuskan Rust (ui_files::
        // entry_menu); Kotlin hanya memasang aksi tiap label.
        val labels = try {
            RustBridge.nativeUiFilesEntryMenu(isFolder, entry.extension.lowercase())
                .split("\n")
        } catch (t: Throwable) {
            emptyList()
        }
        for (label in labels) {
            when (label) {
                // Lihat = pratinjau di dalam app (gambar/teks/video); untuk
                // tipe lain viewer menampilkan tombol Buka ke app lain.
                "Lihat" -> menu.menu.add("Lihat").setOnMenuItemClickListener { viewFile(entry); true }
                "Buka" -> menu.menu.add("Buka").setOnMenuItemClickListener { openFile(entry); true }
                "Bagikan" -> menu.menu.add("Bagikan").setOnMenuItemClickListener { shareFiles(listOf(entry)); true }
                "Pindah…" -> menu.menu.add("Pindah…").setOnMenuItemClickListener { showMoveDialog(listOf(entry)); true }
                // v0.1.31: Potong/Salin masuk clipboard — tempel di folder
                // tujuan lewat tombol Tempel di toolbar.
                "Potong" -> menu.menu.add("Potong").setOnMenuItemClickListener { cutToClipboard(listOf(entry)); true }
                "Salin" -> menu.menu.add("Salin").setOnMenuItemClickListener { copyToClipboard(listOf(entry)); true }
                "Ekstrak di sini" -> menu.menu.add("Ekstrak di sini").setOnMenuItemClickListener { unzipFile(entry); true }
                "Buat ZIP" -> menu.menu.add("Buat ZIP").setOnMenuItemClickListener { zipFiles(listOf(entry)); true }
                "Ganti nama" -> menu.menu.add("Ganti nama").setOnMenuItemClickListener { showRenameDialog(entry); true }
                "Detail" -> menu.menu.add("Detail").setOnMenuItemClickListener { showDetailsDialog(entry); true }
                "Ekspor" -> menu.menu.add("Ekspor").setOnMenuItemClickListener { exportFiles(listOf(entry)); true }
                "Hapus" -> menu.menu.add("Hapus").setOnMenuItemClickListener { showDeleteDialog(listOf(entry)); true }
                else -> { /* label tak dikenal — abaikan */ }
            }
        }
        menu.show()
    }

    

    private fun showSortMenu() {
        val menu = PopupMenu(this, sortBtn)
        // Fase 6: opsi urut diputuskan Rust (ui_files::sort_menu) —
        // "kunci|label" per baris.
        val options = try {
            RustBridge.nativeUiFilesSortMenu().split("\n").map {
                val parts = it.split("|", limit = 2)
                parts[0] to parts[1]
            }
        } catch (t: Throwable) {
            listOf(
                "date_desc" to "Terbaru",
                "date_asc" to "Terlama",
                "name" to "Nama A–Z",
                "size_desc" to "Terbesar",
                "type" to "Tipe file"
            )
        }
        for ((key, label) in options) {
            menu.menu.add(label).setOnMenuItemClickListener {
                sortMode = key
                getSharedPreferences(PREFS_UI, MODE_PRIVATE)
                    .edit().putString(KEY_SORT, key).apply()
                sortBtn.text = sortLabel()
                render()
                true
            }
        }
        menu.show()
    }

    // ---------- Aksi file ----------

    /** Lihat = pratinjau di dalam app (FileViewerActivity). */
    private fun viewFile(file: File) {
        val intent = Intent(this, FileViewerActivity::class.java)
        intent.putExtra(FileViewerActivity.EXTRA_FILE, file.absolutePath)
        startActivity(intent)
    }

    private fun openFile(file: File) {
        try {
            val uri = FileProvider.getUriForFile(
                this, "${packageName}.fileprovider", file
            )
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, FileStore.mimeType(file))
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            startActivity(Intent.createChooser(intent, "Buka dengan"))
        } catch (e: Exception) {
            Toast.makeText(
                this, "Tidak ada app untuk membuka file ini", Toast.LENGTH_LONG
            ).show()
        }
    }

    // ---------- Mode pilih v0.1.56 (Opsi A) ----------

    /** Ketuk file mode pilih satu-file — staging ke _inbox lalu
     *  kembalikan path HASIL. JANGAN PERNAH kembalikan path asli
     *  folder Space. */
    private fun pickFile(file: File) = stageAndFinish(listOf(file))

    /** v0.1.91: staging BANYAK file ke _inbox di background thread
     *  (file besar tidak memacetkan UI), gerbang ukuran per file
     *  diputuskan Rust (ui_files::pick_size_ok). Berhasil sebagian
     *  tetap dilampirkan + dilaporkan jujur; nol berhasil = tetap
     *  di pemilih. */
    private fun stageAndFinish(files: List<File>) {
        Thread {
            val staged = mutableListOf<File>()
            var failed = 0
            for (file in files) {
                val sizeOk = try {
                    RustBridge.nativeUiFilesPickSizeOk(file.length())
                } catch (t: Throwable) {
                    file.length() <= PICK_MAX_BYTES
                }
                if (!sizeOk) {
                    failed++
                    continue
                }
                val copy = FileStore.copy(this, file, "_inbox")
                if (copy == null) failed++ else staged.add(copy)
            }
            runOnUiThread {
                if (staged.isEmpty()) {
                    Toast.makeText(
                        this,
                        if (files.size == 1 && failed == 1)
                            "File lebih dari 100 MB atau gagal disalin — " +
                                "tidak bisa dilampirkan"
                        else "Semua file gagal dilampirkan",
                        Toast.LENGTH_LONG
                    ).show()
                } else {
                    if (failed > 0) {
                        Toast.makeText(
                            this,
                            "$failed file gagal dilampirkan " +
                                "(lebih dari 100 MB / gagal salin)",
                            Toast.LENGTH_LONG
                        ).show()
                    }
                    finishWithPicks(staged)
                }
            }
        }.start()
    }

    /** v0.1.91: file dari system picker ("Pilih dari HP"), bisa
     *  banyak sekaligus. Mode pilih: salin ke _inbox lalu kembalikan
     *  semua path hasil. Mode normal: impor ke folder yang sedang
     *  dibuka. Nama bentrok = nama unik (pola lama, tidak pernah
     *  menimpa diam-diam), salin di background, laporan jujur
     *  berhasil/gagal. Batas 100 MB per file seperti /upload. */
    private fun handlePhoneUris(uris: List<android.net.Uri>) {
        val destDir = if (pickMode) {
            FileStore.folderDir(this, "_inbox")
        } else {
            currentDir() ?: run {
                Toast.makeText(
                    this, "Buka folder tujuan dulu", Toast.LENGTH_LONG
                ).show()
                return
            }
        }
        Thread {
            destDir.mkdirs()
            val staged = mutableListOf<File>()
            var failed = 0
            for (uri in uris) {
                val copy = copyPhoneUri(uri, destDir)
                if (copy == null) failed++ else staged.add(copy)
            }
            runOnUiThread {
                if (pickMode) {
                    if (staged.isEmpty()) {
                        Toast.makeText(
                            this,
                            "Tidak ada file yang bisa dilampirkan " +
                                "(lebih dari 100 MB / gagal salin)",
                            Toast.LENGTH_LONG
                        ).show()
                    } else {
                        if (failed > 0) {
                            Toast.makeText(
                                this,
                                "$failed file gagal dilampirkan",
                                Toast.LENGTH_LONG
                            ).show()
                        }
                        finishWithPicks(staged)
                    }
                } else {
                    Toast.makeText(
                        this,
                        when {
                            failed == 0 -> "${staged.size} file diimpor ke ${destDir.name}"
                            staged.isEmpty() ->
                                "Impor gagal semua ($failed file)"
                            else ->
                                "${staged.size} file diimpor, $failed gagal"
                        },
                        Toast.LENGTH_LONG
                    ).show()
                    render()
                }
            }
        }.start()
    }

    /** Salin satu Uri HP ke destDir; null bila nama tak bisa dipakai,
     *  tidak terbaca, atau melewati 100 MB (dihitung SELAMA menyalin,
     *  audit CODE-10). Jalan di background thread pemanggil. */
    private fun copyPhoneUri(uri: android.net.Uri, destDir: File): File? {
        val rawName = contentResolver.query(
            uri,
            arrayOf(android.provider.OpenableColumns.DISPLAY_NAME),
            null, null, null
        )?.use { c -> if (c.moveToFirst()) c.getString(0) else null } ?: "file"
        val clean = rawName.trim().replace("/", "_").replace("\\", "_")
        if (clean.isEmpty() || clean == "." || clean == ".." ||
            clean.contains("..")
        ) {
            return null
        }
        val dest = try {
            FileStore.uniqueFile(destDir, clean)
        } catch (e: Exception) {
            return null
        }
        var oversize = false
        try {
            val input = contentResolver.openInputStream(uri) ?: return null
            input.use { stream ->
                dest.outputStream().use { out ->
                    val buf = ByteArray(8192)
                    var copied = 0L
                    while (true) {
                        val n = stream.read(buf)
                        if (n <= 0) break
                        copied += n
                        if (copied > PICK_MAX_BYTES) {
                            oversize = true
                            break
                        }
                        out.write(buf, 0, n)
                    }
                }
            }
        } catch (e: Exception) {
            dest.delete()
            return null
        }
        if (oversize || dest.length() > PICK_MAX_BYTES) {
            dest.delete()
            return null
        }
        return dest
    }

    private fun finishWithPicks(staged: List<File>) {
        val result = Intent()
            .putExtra(EXTRA_PICK_RESULT, staged.first().absolutePath)
            .putStringArrayListExtra(
                EXTRA_PICK_RESULTS,
                ArrayList(staged.map { it.absolutePath })
            )
        setResult(RESULT_OK, result)
        finish()
    }

    /** v0.1.85 (audit CODE-13): folder sensitif (_log-* dan _live)
     *  tidak bisa dibagikan/diekspor lewat File Manager — isinya
     *  (jejak crash, diagnosa blob, thumbnail live) tetap bisa dibaca
     *  agen lewat API /files + /download, tapi aksi user-facing
     *  menolak dengan pesan jujur. Penentuan lewat folder tingkat
     *  atas kanonis di bawah root (subfolder ikut terlindungi). */
    private fun isSensitiveFolder(file: File): Boolean {
        val root = try {
            FileStore.rootDir(this).canonicalFile
        } catch (_: Exception) {
            return false
        }
        val canon = try {
            file.canonicalFile
        } catch (_: Exception) {
            return false
        }
        // Fase 6: penentuan top-level sensitif diputuskan Rust
        // (ui_files::sensitive_top); kanonikalisasi tetap Kotlin.
        return try {
            RustBridge.nativeUiFilesSensitiveTop(root.path, canon.path)
        } catch (t: Throwable) {
            false
        }
    }

    

    private fun shareFiles(files: List<File>) {
        val onlyFiles = files.filter { it.isFile }
        // Fase 6: keputusan bagikan diputuskan Rust
        // (ui_files::share_check) — "err_folder" | "err_log" |
        // "ok_single" | "ok_multi".
        val decision = try {
            val packed = onlyFiles.joinToString("\n") {
                "1|${if (isSensitiveFolder(it)) 1 else 0}"
            }
            RustBridge.nativeUiFilesShareCheck(packed)
        } catch (t: Throwable) {
            if (onlyFiles.isEmpty()) "err_folder"
            else if (onlyFiles.any { isSensitiveFolder(it) }) "err_log"
            else if (onlyFiles.size == 1) "ok_single" else "ok_multi"
        }
        if (decision == "err_folder") {
            Toast.makeText(this, "Folder tidak bisa dibagikan", Toast.LENGTH_SHORT).show()
            return
        }
        if (decision == "err_log") {
            Toast.makeText(this, "File log tidak bisa dibagikan", Toast.LENGTH_LONG).show()
            return
        }
        try {
            val uris = onlyFiles.map {
                FileProvider.getUriForFile(this, "${packageName}.fileprovider", it)
            }
            val intent = if (uris.size == 1) {
                Intent(Intent.ACTION_SEND).apply {
                    type = FileStore.mimeType(onlyFiles[0])
                    putExtra(Intent.EXTRA_STREAM, uris[0])
                }
            } else {
                Intent(Intent.ACTION_SEND_MULTIPLE).apply {
                    type = "*/*"
                    putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(uris))
                }
            }.apply { addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION) }
            startActivity(Intent.createChooser(intent, "Bagikan"))
        } catch (e: Exception) {
            Toast.makeText(this, "Gagal membagikan", Toast.LENGTH_LONG).show()
        }
    }

    // ---------- Dialog kartu kaca (judul rata tengah + blur) ----------

    private fun glassDialog(
        title: String,
        subtitle: String? = null
    ): Pair<Dialog, LinearLayout> {
        val dialog = Dialog(this)
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = UiKit.glassBarBg(this@FileManagerActivity, 26)
            setPadding(dp(20), dp(20), dp(20), dp(12))
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        root.addView(UiKit.centeredHeader(this, title, subtitle))
        dialog.setContentView(root)
        dialog.window?.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
        UiKit.applyDialogGlassBlur(dialog)
        return dialog to root
    }

    /** Baris tombol dialog gaya iOS: Batal | aksi (aksen/merah). */
    private fun dialogButtons(
        dialog: Dialog,
        positive: String,
        positiveColor: String = UiKit.ACCENT,
        onPositive: () -> Unit
    ): LinearLayout {
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = dp(16) }
        }
        box.addView(UiKit.separator(this))
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        row.addView(TextView(this).apply {
            text = "Batal"
            textSize = 15f
            setTextColor(Color.parseColor(UiKit.MUTED))
            gravity = Gravity.CENTER
            setPadding(0, dp(14), 0, dp(8))
            layoutParams = LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f
            )
            setOnClickListener { dialog.dismiss() }
        })
        row.addView(TextView(this).apply {
            text = positive
            textSize = 15f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(positiveColor))
            gravity = Gravity.CENTER
            setPadding(0, dp(14), 0, dp(8))
            layoutParams = LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f
            )
            setOnClickListener {
                dialog.dismiss()
                onPositive()
            }
        })
        box.addView(row)
        return box
    }

    private fun dialogInput(hintText: String?, initial: String?): EditText =
        EditText(this).apply {
            if (hintText != null) hint = hintText
            if (initial != null) {
                setText(initial)
                setSelection(initial.length)
            }
            textSize = 16f
            setTextColor(Color.parseColor(UiKit.TEXT))
            setHintTextColor(Color.parseColor(UiKit.MUTED))
            background = UiKit.roundedBg("#EDEDF2", 12, this@FileManagerActivity)
            setPadding(dp(12), dp(10), dp(12), dp(10))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = dp(16) }
        }

    private fun showMoveDialog(entries: List<File>) {
        val registry = SpaceRegistry.load(this)
        val entryBySuffix = registry.associateBy {
            SpaceRegistry.suffixForSlot(it.slot)
        }
        val dests = FileStore.visibleFolders(this, registry)
        // Fase 6: judul dialog diputuskan Rust (ui_files::move_title).
        val title = try {
            RustBridge.nativeUiFilesMoveTitle(entries.size.toLong())
        } catch (t: Throwable) {
            "Pindah ${entries.size} item ke…"
        }
        val (dialog, root) = glassDialog(title)
        val list = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, dp(8), 0, 0)
        }
        for ((index, dest) in dests.withIndex()) {
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                minimumHeight = dp(52)
                setPadding(dp(4), dp(6), dp(4), dp(6))
            }
            // Avatar ikon Space (utang 2A) / ikon folder bersama.
            row.addView(folderAvatar(dest, entryBySuffix[dest.key]))
            row.addView(TextView(this).apply {
                text = dest.name
                textSize = 15f
                setTextColor(Color.parseColor(UiKit.TEXT))
                maxLines = 1
                ellipsize = android.text.TextUtils.TruncateAt.END
                layoutParams = LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f
                ).apply { leftMargin = dp(12) }
            })
            row.setOnClickListener {
                dialog.dismiss()
                val destDir = FileStore.folderDir(this, dest.key)
                Thread {
                    var ok = 0
                    for (e in entries) {
                        if (e.parentFile == destDir) continue
                        if (FileStore.move(this, e, dest.key) != null) ok++
                    }
                    runOnUiThread {
                        if (isDestroyed) return@runOnUiThread
                        Toast.makeText(
                            this, "$ok item dipindah ke ${dest.name}",
                            Toast.LENGTH_SHORT
                        ).show()
                        clearSelection()
                    }
                }.start()
            }
            list.addView(row)
            if (index < dests.size - 1) list.addView(divider())
        }
        root.addView(ScrollView(this).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
            addView(list)
        })
        root.addView(TextView(this).apply {
            text = "Batal"
            textSize = 15f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.ACCENT))
            gravity = Gravity.CENTER
            setPadding(0, dp(14), 0, dp(8))
            setOnClickListener { dialog.dismiss() }
        })
        dialog.show()
    }

    // ---------- Clipboard ala MiXplorer (v0.1.31) ----------
    // Potong/Salin hanya menaruh item di clipboard; Tempel mengeksekusi
    // di folder yang sedang dibuka (bisa subfolder, bukan cuma folder
    // tingkat atas seperti dialog Pindah/Salin lama).

    private fun copyToClipboard(entries: List<File>) {
        if (entries.isEmpty()) return
        clipboard = entries.toList()
        clipboardCut = false
        Toast.makeText(
            this,
            clipboardToastText(entries.size, false),
            Toast.LENGTH_LONG
        ).show()
        updatePasteBtn()
        clearSelection()
    }

    private fun cutToClipboard(entries: List<File>) {
        if (entries.isEmpty()) return
        clipboard = entries.toList()
        clipboardCut = true
        Toast.makeText(
            this,
            clipboardToastText(entries.size, true),
            Toast.LENGTH_LONG
        ).show()
        updatePasteBtn()
        clearSelection()
    }

    /** Teks toast clipboard — Rust bila hidup (ui_files::
     *  clipboard_toast), teks lama bila gagal. */
    private fun clipboardToastText(count: Int, cut: Boolean): String {
        return try {
            RustBridge.nativeUiFilesClipboardToast(count.toLong(), cut)
        } catch (t: Throwable) {
            val verb = if (cut) "dipotong" else "disalin"
            "$count item $verb — buka folder tujuan, lalu Tempel"
        }
    }

    private fun copySelected() {
        if (selected.isEmpty()) return
        copyToClipboard(selected.toList())
    }

    private fun cutSelected() {
        if (selected.isEmpty()) return
        cutToClipboard(selected.toList())
    }

    private fun pasteClipboard() {
        val dir = currentDir() ?: return
        val items = clipboard
        if (items.isEmpty()) return
        // Fase 8: tempel dikerjakan Rust (fm_logic::paste). Gagal
        // native = gagal jujur (clipboard TIDAK dikosongkan supaya
        // item tidak hilang). Gerbang akhir: di thread latar — salin
        // rekursif folder besar dulu memblokir UI.
        val cut = clipboardCut
        Thread {
            try {
                val ok = RustBridge.nativeFmPaste(
                    org.json.JSONArray(items.map { it.absolutePath }).toString(),
                    dir.absolutePath, cut
                ).toInt()
                runOnUiThread {
                    if (isDestroyed) return@runOnUiThread
                    if (cut) clipboard = emptyList()
                    Toast.makeText(
                        this,
                        "$ok item ditempel di ${dir.name}",
                        Toast.LENGTH_SHORT
                    ).show()
                    updatePasteBtn()
                    render()
                }
            } catch (e: Throwable) {
                runOnUiThread {
                    if (isDestroyed) return@runOnUiThread
                    Toast.makeText(
                        this, "Gagal menempel: ${e.message}", Toast.LENGTH_LONG
                    ).show()
                    updatePasteBtn()
                    render()
                }
            }
        }.start()
    }

    // ---------- ZIP (v0.1.31) ----------

    private fun zipSelected() {
        if (selected.isEmpty()) return
        zipFiles(selected.toList())
        clearSelection()
    }

    private fun zipFiles(files: List<File>) {
        val dir = currentDir() ?: return
        val base = if (files.size == 1) files[0].nameWithoutExtension
            else "arsip-${files.size}-item"
        Thread {
            try {
                val dest = FileStore.uniqueFile(dir, "$base.zip")
                // Fase 8: ZIP dibuat Rust (fm_logic::zip_create).
                // Gagal native / "err|..." = gagal jujur, jangan
                // diam-diam lewati.
                val filesJson = org.json.JSONArray(files.map { it.absolutePath }).toString()
                val result = RustBridge.nativeFmZipCreate(filesJson, dest.absolutePath)
                    ?: throw IllegalStateException("native ZIP tidak menjawab")
                if (result.startsWith("err|")) throw IllegalStateException(result.removePrefix("err|"))
                runOnUiThread {
                    Toast.makeText(this, "ZIP dibuat: ${dest.name}", Toast.LENGTH_LONG).show()
                    render()
                }
            } catch (e: Exception) {
                runOnUiThread {
                    Toast.makeText(this, "Gagal membuat ZIP: ${e.message}", Toast.LENGTH_LONG).show()
                }
            }
        }.start()
    }

    private fun unzipFile(file: File) {
        // v0.1.85 (audit CODE-09): batas ekstrak — total 100 MB,
        // per file 50 MB, maks 1000 entri; lebih dari itu = tolak
        // (jangan ekstrak). File yang sudah ada TIDAK PERNAH ditimpa
        // diam-diam (nama unik). Gagal di tengah jalan = folder
        // parsial dihapus bila folder itu baru dibuat run ini
        // (folder yang sudah ada sebelumnya tidak ikut dihapus).
        // Fase 8: ekstrak dikerjakan Rust (fm_logic::unzip) dengan
        // batas + anti Zip-Slip yang sama; gagal = gagal jujur.
        val dir = currentDir() ?: return
        Thread {
            val destDir = File(dir, file.nameWithoutExtension)
            val destExisted = destDir.exists()
            try {
                val result = RustBridge.nativeFmUnzip(file.absolutePath, destDir.absolutePath, destExisted)
                    ?: throw IllegalStateException("native unzip tidak menjawab")
                if (result.startsWith("err|")) throw IllegalStateException(result.removePrefix("err|"))
                runOnUiThread {
                    Toast.makeText(this, "Diekstrak ke ${destDir.name}", Toast.LENGTH_LONG).show()
                    render()
                }
            } catch (e: Exception) {
                if (!destExisted) {
                    try {
                        destDir.deleteRecursively()
                    } catch (_: Exception) {
                    }
                }
                runOnUiThread {
                    Toast.makeText(this, "Gagal mengekstrak: ${e.message}", Toast.LENGTH_LONG).show()
                }
            }
        }.start()
    }



    private fun exportFiles(files: List<File>) {
        val onlyFiles = files.filter { it.isFile }
        // Fase 6: gerbang ekspor diputuskan Rust (ui_files::
        // export_has_sensitive).
        val hasSensitive = try {
            val packed = onlyFiles.joinToString("\n") {
                "1|${if (isSensitiveFolder(it)) 1 else 0}"
            }
            RustBridge.nativeUiFilesExportHasSensitive(packed)
        } catch (t: Throwable) {
            onlyFiles.any { isSensitiveFolder(it) }
        }
        if (hasSensitive) {
            Toast.makeText(this, "File log tidak bisa diekspor", Toast.LENGTH_LONG).show()
            clearSelection()
            return
        }
        // Salin ekspor di thread latar (file 100 MB dulu membekukan UI).
        Thread {
            var ok = 0
            for (f in onlyFiles) {
                if (FileStore.exportToDownloads(this, f) != null) ok++
            }
            val done = ok
            runOnUiThread {
                if (isDestroyed) return@runOnUiThread
                Toast.makeText(
                    this,
                    if (done > 0) "$done file diekspor ke ${FileStore.exportLocationLabel(this)}"
                    else "Gagal mengekspor",
                    Toast.LENGTH_LONG
                ).show()
                clearSelection()
            }
        }.start()
    }

    private fun exportSelected() {
        if (selected.isEmpty()) return
        exportFiles(selected.toList())
    }

    private fun showDeleteDialog(entries: List<File>) {
        // Fase 6: judul dialog diputuskan Rust (ui_files::delete_title).
        val title = try {
            RustBridge.nativeUiFilesDeleteTitle(entries.size.toLong())
        } catch (t: Throwable) {
            "Hapus ${entries.size} item?"
        }
        val (dialog, root) = glassDialog(
            title, "Dihapus permanen dari HP (folder beserta isinya)."
        )
        root.addView(dialogButtons(dialog, "Hapus", UiKit.RED) {
            // Hapus rekursif di thread latar.
            Thread {
                var ok = 0
                for (e in entries) {
                    if (FileStore.delete(this, e)) ok++
                }
                val done = ok
                runOnUiThread {
                    if (isDestroyed) return@runOnUiThread
                    Toast.makeText(this, "$done item dihapus", Toast.LENGTH_SHORT).show()
                    clearSelection()
                }
            }.start()
        })
        dialog.show()
    }

    private fun deleteSelected() {
        if (selected.isEmpty()) return
        showDeleteDialog(selected.toList())
    }

    private fun showRenameDialog(entry: File) {
        val (dialog, root) = glassDialog("Ganti nama")
        val input = dialogInput(null, entry.name)
        root.addView(input)
        root.addView(dialogButtons(dialog, "Simpan") {
            val name = input.text.toString().trim()
            if (name.isEmpty()) return@dialogButtons
            if (FileStore.rename(this, entry, name) != null) {
                Toast.makeText(this, "Nama diganti", Toast.LENGTH_SHORT).show()
            } else {
                Toast.makeText(this, "Gagal mengganti nama", Toast.LENGTH_LONG).show()
            }
            render()
        })
        dialog.show()
    }

    private fun showNewFolderDialog() {
        val dir = currentDir() ?: return
        // Fase 6: judul dialog diputuskan Rust (ui_files::new_folder_title).
        val title = try {
            RustBridge.nativeUiFilesNewFolderTitle(dir.name)
        } catch (t: Throwable) {
            "Buat folder di \"${dir.name}\""
        }
        val (dialog, root) = glassDialog(title)
        val input = dialogInput("Nama folder, mis. Episode 37", null)
        root.addView(input)
        root.addView(dialogButtons(dialog, "Buat") {
            val name = input.text.toString().trim()
            if (name.isEmpty()) return@dialogButtons
            if (FileStore.newFolder(this, dir, name) != null) {
                Toast.makeText(this, "Folder \"$name\" dibuat", Toast.LENGTH_SHORT).show()
            } else {
                Toast.makeText(this, "Gagal — nama sudah ada / tidak valid", Toast.LENGTH_LONG).show()
            }
            render()
        })
        dialog.show()
    }

    private fun showDetailsDialog(entry: File) {
        // Fase 6: isi dialog Detail diputuskan Rust (ui_files::
        // details_text); hitungan + format tetap dihitung Kotlin.
        // Gerbang akhir: walk rekursif di thread latar, dialog
        // ditampilkan sesudah hitungan selesai.
        Thread {
            val message = computeDetails(entry)
            runOnUiThread {
                if (isDestroyed) return@runOnUiThread
                showDetailsResult(message)
            }
        }.start()
    }

    private fun computeDetails(entry: File): String {
        return try {
            val isDir = entry.isDirectory
            val mime = if (isDir) "" else FileStore.mimeType(entry)
            val sizeText = if (isDir) "" else FileStore.formatSize(entry.length())
            var totalText = ""
            var files = 0L
            var folders = 0L
            if (isDir) {
                // v0.1.31: ukuran total rekursif + hitungan file/folder.
                val total = FileStore.totalBytesRecursive(entry)
                entry.walkTopDown().forEach {
                    if (it.isFile) files++
                    else if (it.isDirectory && it != entry) folders++
                }
                totalText = FileStore.formatSize(total)
            }
            val dateText = FileStore.formatDate(entry.lastModified())
            val root = FileStore.rootDir(this)
            val rel = try { entry.relativeTo(root).path } catch (e: Exception) { entry.absolutePath }
            RustBridge.nativeUiFilesDetailsText(
                entry.name, isDir, mime, sizeText, totalText,
                files, folders, dateText, rel
            )
        } catch (t: Throwable) {
            ""
        }
    }

    private fun showDetailsResult(message: String) {
        val (dialog, root) = glassDialog("Detail")
        root.addView(TextView(this).apply {
            text = message
            textSize = 13f
            setTextColor(Color.parseColor(UiKit.TEXT))
            setPadding(0, dp(16), 0, 0)
        })
        root.addView(TextView(this).apply {
            text = "Tutup"
            textSize = 15f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.ACCENT))
            gravity = Gravity.CENTER
            setPadding(0, dp(16), 0, dp(8))
            setOnClickListener { dialog.dismiss() }
        })
        dialog.show()
    }

    
}
