package id.senzspace

import android.app.Dialog
import android.content.Context
import android.graphics.Color
import android.graphics.Outline
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.widget.FrameLayout
import android.widget.GridLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView

/** Ikon kustomisasi Space: 12 ikon clay bawaan (drawable-nodpi,
 *  256px WebP) + opsi tanpa ikon (titik warna + inisial).
 *  Nama stabil disimpan di registry; daftar dikenal juga dijaga
 *  Rust (slot_registry::SPACE_ICONS). */
object SpaceIcon {
    val NAMES = listOf(
        "kucing", "robot", "roket", "panda", "hantu", "planet",
        "kopi", "jamur", "rubah", "burung-hantu", "paus", "bintang"
    )

    private val LABELS = mapOf(
        "kucing" to "Kucing", "robot" to "Robot", "roket" to "Roket",
        "panda" to "Panda", "hantu" to "Hantu", "planet" to "Planet",
        "kopi" to "Kopi", "jamur" to "Jamur", "rubah" to "Rubah",
        "burung-hantu" to "Burung hantu", "paus" to "Paus",
        "bintang" to "Bintang"
    )

    fun label(icon: String): String = LABELS[icon] ?: "Tanpa ikon"

    fun resId(icon: String): Int = when (icon) {
        "kucing" -> R.drawable.space_icon_kucing
        "robot" -> R.drawable.space_icon_robot
        "roket" -> R.drawable.space_icon_roket
        "panda" -> R.drawable.space_icon_panda
        "hantu" -> R.drawable.space_icon_hantu
        "planet" -> R.drawable.space_icon_planet
        "kopi" -> R.drawable.space_icon_kopi
        "jamur" -> R.drawable.space_icon_jamur
        "rubah" -> R.drawable.space_icon_rubah
        "burung-hantu" -> R.drawable.space_icon_burung_hantu
        "paus" -> R.drawable.space_icon_paus
        "bintang" -> R.drawable.space_icon_bintang
        else -> 0
    }

    /** Avatar Space: ikon terpilih, atau lingkaran warna + inisial. */
    fun avatar(
        ctx: Context,
        entry: SpaceRegistry.SpaceEntry,
        sizeDp: Int = 44
    ): View = avatar(ctx, entry.icon, entry.color, entry.name, sizeDp)

    fun avatar(
        ctx: Context,
        icon: String,
        color: String,
        name: String,
        sizeDp: Int = 44
    ): View {
        val size = UiKit.dp(ctx, sizeDp)
        val res = resId(icon)
        if (res != 0) {
            return ImageView(ctx).apply {
                setImageResource(res)
                scaleType = ImageView.ScaleType.CENTER_CROP
                layoutParams = LinearLayout.LayoutParams(size, size)
                outlineProvider = object : ViewOutlineProvider() {
                    override fun getOutline(view: View, outline: Outline) {
                        outline.setRoundRect(
                            0, 0, view.width, view.height,
                            UiKit.dp(ctx, 12).toFloat()
                        )
                    }
                }
                clipToOutline = true
                contentDescription = label(icon)
            }
        }
        val initial = name.trim().firstOrNull()?.uppercase() ?: "S"
        return FrameLayout(ctx).apply {
            layoutParams = LinearLayout.LayoutParams(size, size)
            background = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(Color.parseColor(color))
            }
            addView(TextView(ctx).apply {
                text = initial
                textSize = (sizeDp * 0.42f)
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

    /** Dialog picker ikon: grid 12 ikon + tanpa ikon. Judul rata tengah. */
    fun showPicker(ctx: Context, current: String, onPick: (String) -> Unit) {
        val dialog = Dialog(ctx)
        val root = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            background = UiKit.glassBarBg(ctx, 26)
            setPadding(
                UiKit.dp(ctx, 20), UiKit.dp(ctx, 20),
                UiKit.dp(ctx, 20), UiKit.dp(ctx, 12)
            )
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        root.addView(UiKit.centeredHeader(ctx, "Ikon Space", "Pilih ikon untuk Space ini"))
        val grid = GridLayout(ctx).apply {
            columnCount = 4
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = UiKit.dp(ctx, 16) }
        }
        val options = listOf("") + NAMES
        for (icon in options) {
            val selected = icon == current
            val cell = LinearLayout(ctx).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER_HORIZONTAL
                setPadding(
                    UiKit.dp(ctx, 4), UiKit.dp(ctx, 8),
                    UiKit.dp(ctx, 4), UiKit.dp(ctx, 8)
                )
                background = GradientDrawable().apply {
                    setColor(
                        Color.parseColor(if (selected) "#1F007AFF" else "#00000000")
                    )
                    if (selected) {
                        setStroke(UiKit.dp(ctx, 2), Color.parseColor(UiKit.ACCENT))
                    }
                    cornerRadius = UiKit.dp(ctx, 16).toFloat()
                }
                layoutParams = GridLayout.LayoutParams(
                    GridLayout.spec(GridLayout.UNDEFINED),
                    GridLayout.spec(GridLayout.UNDEFINED, 1f)
                ).apply {
                    width = 0
                    height = ViewGroup.LayoutParams.WRAP_CONTENT
                    setMargins(
                        UiKit.dp(ctx, 3), UiKit.dp(ctx, 3),
                        UiKit.dp(ctx, 3), UiKit.dp(ctx, 3)
                    )
                }
                isClickable = true
                isFocusable = true
            }
            if (icon.isEmpty()) {
                cell.addView(avatar(ctx, "", "#8E8E93", "S", 52))
            } else {
                cell.addView(avatar(ctx, icon, "#8E8E93", label(icon), 52))
            }
            cell.addView(TextView(ctx).apply {
                text = label(icon)
                textSize = 11f
                typeface = if (selected) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
                setTextColor(
                    Color.parseColor(if (selected) UiKit.ACCENT else UiKit.TEXT)
                )
                gravity = Gravity.CENTER
                maxLines = 1
                ellipsize = android.text.TextUtils.TruncateAt.END
                setPadding(0, UiKit.dp(ctx, 6), 0, 0)
            })
            cell.setOnClickListener {
                dialog.dismiss()
                onPick(icon)
            }
            grid.addView(cell)
        }
        root.addView(grid)
        root.addView(TextView(ctx).apply {
            text = "Batal"
            textSize = 15f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.parseColor(UiKit.ACCENT))
            gravity = Gravity.CENTER
            setPadding(0, UiKit.dp(ctx, 14), 0, UiKit.dp(ctx, 8))
            setOnClickListener { dialog.dismiss() }
        })
        dialog.setContentView(root)
        dialog.window?.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
        UiKit.applyDialogGlassBlur(dialog)
        dialog.show()
        // Lebar jendela eksplisit: sel grid width=0 berbobot butuh
        // lebar induk pasti, kalau tidak dialog menyusut sempit.
        val width = (ctx.resources.displayMetrics.widthPixels * 0.92f).toInt()
        dialog.window?.setLayout(width, ViewGroup.LayoutParams.WRAP_CONTENT)
    }
}
