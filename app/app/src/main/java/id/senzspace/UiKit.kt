package id.senzspace

import android.app.Dialog
import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.widget.LinearLayout
import android.widget.TextView

/** Fondasi iOS light glass bersama.
 *
 *  Aturan smooth: daftar yang bisa di-scroll memakai putih transparan
 *  solid TANPA blur. Blur hanya untuk jendela dialog diam lewat
 *  blur-behind window (API 31+); RenderEffect pada View navbar/header
 *  tidak dipakai karena efek itu memburamkan isi view sendiri
 *  (ikon/teks), bukan latar di belakangnya. Navbar/header memakai
 *  putih transparan + stroke putih + elevasi sebagai kaca diam.
 */
object UiKit {
    const val BG = "#F2F2F7"
    const val TEXT = "#1C1C1E"
    const val MUTED = "#8E8E93"
    const val ACCENT = "#007AFF"
    const val GREEN = "#34C759"
    const val AMBER = "#FF9500"
    const val RED = "#FF3B30"
    const val SEPARATOR = "#E5E5EA"

    fun dp(ctx: Context, v: Int): Int =
        (v * ctx.resources.displayMetrics.density).toInt()

    fun roundedBg(color: String, radiusDp: Int, ctx: Context): GradientDrawable =
        GradientDrawable().apply {
            setColor(Color.parseColor(color))
            cornerRadius = dp(ctx, radiusDp).toFloat()
        }

    fun dotBg(color: String): GradientDrawable =
        GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setColor(Color.parseColor(color))
        }

    /** Kartu kaca untuk daftar scroll: putih transparan solid, stroke
     *  putih, tanpa blur (aman untuk scroll). */
    fun glassCardBg(ctx: Context, radiusDp: Int = 22): GradientDrawable =
        GradientDrawable().apply {
            setColor(Color.parseColor("#D9FFFFFF"))
            setStroke(dp(ctx, 1), Color.parseColor("#FFFFFF"))
            cornerRadius = dp(ctx, radiusDp).toFloat()
        }

    /** Permukaan kaca diam (navbar/header/dialog): lebih opak dari
     *  kartu daftar supaya teks di atas konten tetap terbaca. */
    fun glassBarBg(ctx: Context, radiusDp: Int = 24): GradientDrawable =
        GradientDrawable().apply {
            setColor(Color.parseColor("#E6FFFFFF"))
            setStroke(dp(ctx, 1), Color.parseColor("#FFFFFF"))
            cornerRadius = dp(ctx, radiusDp).toFloat()
        }

    fun chipBg(ctx: Context, color: String = "#EDEDF2"): GradientDrawable =
        GradientDrawable().apply {
            setColor(Color.parseColor(color))
            setStroke(dp(ctx, 1), Color.parseColor("#FFFFFF"))
            cornerRadius = dp(ctx, 999).toFloat()
        }

    fun statusChip(ctx: Context, text: String, color: String): TextView =
        TextView(ctx).apply {
            this.text = text
            textSize = 11f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(color))
            background = chipBg(ctx)
            setPadding(dp(ctx, 10), dp(ctx, 4), dp(ctx, 10), dp(ctx, 4))
        }

    /** Header judul rata tengah (aturan semua layar) + subjudul opsional. */
    fun centeredHeader(ctx: Context, title: String, subtitle: String? = null): LinearLayout {
        val root = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
        }
        root.addView(TextView(ctx).apply {
            text = title
            textSize = 20f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(TEXT))
            gravity = Gravity.CENTER
        })
        if (!subtitle.isNullOrEmpty()) {
            root.addView(TextView(ctx).apply {
                text = subtitle
                textSize = 12f
                setTextColor(Color.parseColor(MUTED))
                gravity = Gravity.CENTER
                setPadding(0, dp(ctx, 2), 0, 0)
            })
        }
        return root
    }

    fun separator(ctx: Context): View = View(ctx).apply {
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, dp(ctx, 1)
        )
        setBackgroundColor(Color.parseColor(SEPARATOR))
    }

    /** Blur latar belakang dialog (permukaan diam) di API 31+.
     *  API lama: fallback dim bawaan dialog, tanpa efek tambahan. */
    fun applyDialogGlassBlur(dialog: Dialog) {
        if (Build.VERSION.SDK_INT < 31) return
        val window = dialog.window ?: return
        window.addFlags(WindowManager.LayoutParams.FLAG_BLUR_BEHIND)
        val attrs = window.attributes
        attrs.blurBehindRadius = dp(dialog.context, 24)
        window.attributes = attrs
    }
}
