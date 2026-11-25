package io.github.stedmana.ssx3rustdroid

import android.app.AlertDialog
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.Switch
import android.widget.TextView

/**
 * The look of the launcher's setup screens and the in-game panel: one small
 * set of plain-View building blocks (no AndroidX), so both read as one app.
 * Everything that can be pressed is focusable and shows a focus ring, so a
 * controller or keyboard (d-pad, A, B) drives it as well as a finger.
 */
object Ui {
    val BG = Color.parseColor("#FF101820")
    val SURFACE = Color.parseColor("#FF162330")
    val LINE = Color.parseColor("#FF243546")
    val TEXT = Color.parseColor("#FFEAF1F7")
    val MUTE = Color.parseColor("#FF93A4B3")
    val DIM = Color.parseColor("#FF70808C")
    val ACCENT = Color.parseColor("#FF4FC3F7")
    val WARM = Color.parseColor("#FFFF9F43")
    val OK = Color.parseColor("#FF7BD88F")
    val WARN = Color.parseColor("#FFFFCC80")
    val ON_ACCENT = Color.parseColor("#FF06222F")
    val ON_WARM = Color.parseColor("#FF2B1700")

    fun dp(c: Context, v: Number): Int =
        TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), c.resources.displayMetrics).toInt()

    fun round(c: Context, fill: Int, radiusDp: Number, stroke: Int = 0, strokeDp: Number = 0): GradientDrawable =
        GradientDrawable().apply {
            setColor(fill)
            cornerRadius = dp(c, radiusDp).toFloat()
            if (strokeDp.toInt() > 0) setStroke(dp(c, strokeDp), stroke)
        }

    /** A background for something pressable: [fill], darker when pressed, ringed when focused. */
    fun pressable(c: Context, fill: Int, radiusDp: Number, stroke: Int = 0): StateListDrawable =
        StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_focused), round(c, fill, radiusDp, ACCENT, 2))
            addState(
                intArrayOf(android.R.attr.state_pressed),
                round(c, blend(fill, Color.BLACK, 0.25f), radiusDp, stroke, if (stroke != 0) 1 else 0),
            )
            addState(intArrayOf(), round(c, fill, radiusDp, stroke, if (stroke != 0) 1 else 0))
        }

    fun blend(a: Int, b: Int, t: Float): Int = Color.argb(
        255,
        (Color.red(a) * (1 - t) + Color.red(b) * t).toInt(),
        (Color.green(a) * (1 - t) + Color.green(b) * t).toInt(),
        (Color.blue(a) * (1 - t) + Color.blue(b) * t).toInt(),
    )

    fun text(c: Context, s: CharSequence, sp: Float = 15f, color: Int = TEXT, bold: Boolean = false) =
        TextView(c).apply {
            text = s
            setTextColor(color)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, sp)
            if (bold) typeface = Typeface.DEFAULT_BOLD
            includeFontPadding = false
            setLineSpacing(0f, 1.12f)
        }

    fun title(c: Context, s: String, sp: Float = 22f) = text(c, s, sp, TEXT, bold = true)

    enum class Kind { NORMAL, PRIMARY, WARM, GHOST, DANGER }

    fun button(c: Context, label: String, kind: Kind = Kind.NORMAL, onClick: () -> Unit): TextView {
        val (fill, fg, stroke) = when (kind) {
            Kind.PRIMARY -> Triple(ACCENT, ON_ACCENT, 0)
            Kind.WARM -> Triple(WARM, ON_WARM, 0)
            Kind.GHOST -> Triple(Color.TRANSPARENT, TEXT, LINE)
            Kind.DANGER -> Triple(SURFACE, Color.parseColor("#FFFF8A80"), LINE)
            Kind.NORMAL -> Triple(SURFACE, TEXT, LINE)
        }
        return TextView(c).apply {
            text = label
            setTextColor(fg)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            typeface = Typeface.DEFAULT_BOLD
            gravity = Gravity.CENTER
            isAllCaps = false
            setPadding(dp(c, 16), dp(c, 9), dp(c, 16), dp(c, 9))
            background = pressable(c, fill, 10, stroke)
            isFocusable = true
            isClickable = true
            setOnClickListener { onClick() }
            // Disabled looks disabled.
            alpha = 1f
        }
    }

    fun setEnabledLook(v: View, enabled: Boolean) {
        v.isEnabled = enabled
        v.isFocusable = enabled
        v.alpha = if (enabled) 1f else 0.4f
    }

    /** A pill showing a state ("verified", "installed"). */
    fun tag(c: Context, s: String, color: Int = ACCENT) = text(c, s, 11f, color, bold = true).apply {
        setPadding(dp(c, 8), dp(c, 3), dp(c, 8), dp(c, 3))
        background = round(c, (color and 0x00FFFFFF) or 0x24000000, 20)
    }

    /** A message strip: [good] green, otherwise amber. */
    fun note(c: Context, s: CharSequence, good: Boolean = false) = text(c, s, 13f, if (good) OK else WARN).apply {
        setPadding(dp(c, 12), dp(c, 9), dp(c, 12), dp(c, 9))
        val tint = if (good) OK else WARN
        background = round(c, (tint and 0x00FFFFFF) or 0x1F000000, 10, (tint and 0x00FFFFFF) or 0x55000000, 1)
    }

    fun progress(c: Context) = ProgressBar(c, null, android.R.attr.progressBarStyleHorizontal).apply {
        max = 1000
        progressTintList = ColorStateList.valueOf(ACCENT)
        indeterminateTintList = ColorStateList.valueOf(ACCENT)
        progressBackgroundTintList = ColorStateList.valueOf(SURFACE)
    }

    fun space(c: Context, h: Int) = View(c).apply { minimumHeight = dp(c, h) }

    fun vbox(c: Context) = LinearLayout(c).apply { orientation = LinearLayout.VERTICAL }
    fun hbox(c: Context) = LinearLayout(c).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
    }

    fun lp(w: Int = ViewGroup.LayoutParams.MATCH_PARENT, h: Int = ViewGroup.LayoutParams.WRAP_CONTENT, weight: Float = 0f) =
        LinearLayout.LayoutParams(w, h, weight)

    fun lpTop(c: Context, topDp: Int, w: Int = ViewGroup.LayoutParams.MATCH_PARENT) =
        LinearLayout.LayoutParams(w, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(c, topDp) }

    /** A small uppercase section label. */
    fun section(c: Context, s: String) = text(c, s.uppercase(), 11.5f, ACCENT, bold = true).apply {
        letterSpacing = 0.12f
        setPadding(0, dp(c, 18), 0, dp(c, 4))
    }

    /** A card-like row: [leading] (optional), title and subtitle, [trailing] (optional). Pressable when [onClick] is set. */
    fun row(
        c: Context,
        title: CharSequence,
        sub: CharSequence? = null,
        trailing: View? = null,
        leading: View? = null,
        selected: Boolean = false,
        onClick: (() -> Unit)? = null,
    ): LinearLayout = hbox(c).apply {
        setPadding(dp(c, 12), dp(c, 8), dp(c, 12), dp(c, 8))
        val fill = if (selected) blend(SURFACE, ACCENT, 0.12f) else SURFACE
        background = if (onClick != null) {
            pressable(c, fill, 12, if (selected) ACCENT else LINE)
        } else {
            round(c, fill, 12, if (selected) ACCENT else LINE, 1)
        }
        leading?.let {
            val lpl = (it.layoutParams as? LinearLayout.LayoutParams) ?: LinearLayout.LayoutParams(-2, -2)
            lpl.marginEnd = dp(c, 12)
            addView(it, lpl)
        }
        val col = vbox(c)
        col.addView(text(c, title, 14.5f, TEXT, bold = true))
        if (!sub.isNullOrEmpty()) col.addView(text(c, sub, 11.5f, MUTE).apply { setPadding(0, dp(c, 2), 0, 0) })
        addView(col, lp(0, -2, 1f))
        trailing?.let { addView(it, LinearLayout.LayoutParams(-2, -2).apply { marginStart = dp(c, 10) }) }
        if (onClick != null) {
            isFocusable = true
            isClickable = true
            setOnClickListener { onClick() }
        }
    }

    /** A radio dot for [row]'s leading slot. */
    fun radio(c: Context, on: Boolean) = View(c).apply {
        val s = dp(c, 20)
        layoutParams = LinearLayout.LayoutParams(s, s)
        background = GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setStroke(dp(c, 2), if (on) ACCENT else MUTE)
            setColor(Color.TRANSPARENT)
        }
        if (on) {
            foreground = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(ACCENT)
                setSize(dp(c, 10), dp(c, 10))
            }
            foregroundGravity = Gravity.CENTER
        }
    }

    /** A round icon with a glyph, for the panel's home rows. */
    fun icon(c: Context, glyph: String, tint: Int = ACCENT): View {
        val s = dp(c, 30)
        return TextView(c).apply {
            text = glyph
            gravity = Gravity.CENTER
            setTextColor(tint)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            layoutParams = LinearLayout.LayoutParams(s, s)
            background = GradientDrawable().apply { shape = GradientDrawable.OVAL; setColor(Color.parseColor("#FF1D2D3D")) }
        }
    }

    /** A pill-shaped single choice among a few short [options] (value, label). */
    fun segmented(c: Context, options: List<Pair<String, String>>, selected: String, onSelect: (String) -> Unit): LinearLayout {
        val box = hbox(c).apply {
            background = round(c, SURFACE, 40, LINE, 1)
            setPadding(dp(c, 3), dp(c, 3), dp(c, 3), dp(c, 3))
        }
        val cells = ArrayList<TextView>()
        fun paint(sel: String) {
            for ((i, cell) in cells.withIndex()) {
                val on = options[i].first == sel
                cell.setTextColor(if (on) ON_ACCENT else MUTE)
                cell.typeface = if (on) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
                cell.background = if (on) pressable(c, ACCENT, 40) else pressable(c, Color.TRANSPARENT, 40)
            }
        }
        for ((value, label) in options) {
            val cell = TextView(c).apply {
                text = label
                gravity = Gravity.CENTER
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                setPadding(dp(c, 11), dp(c, 5), dp(c, 11), dp(c, 5))
                maxLines = 1
                isFocusable = true
                isClickable = true
                setOnClickListener { paint(value); onSelect(value) }
            }
            cells += cell
            box.addView(cell)
        }
        paint(selected)
        return box
    }

    /** A button that shows the current choice and opens a list ([options]: value, label) for the many-valued ones. */
    fun dropdown(c: Context, options: List<Pair<String, String>>, selected: String, onSelect: (String) -> Unit): TextView {
        var cur = selected
        fun label() = options.firstOrNull { it.first == cur }?.second ?: "$cur (custom)"
        val b = button(c, "${label()}  ▾", Kind.NORMAL) {}
        b.maxLines = 1
        b.ellipsize = TextUtils.TruncateAt.END
        b.setOnClickListener {
            val names = options.map { it.second }.toTypedArray()
            AlertDialog.Builder(c, R.style.Theme_Alert)
                .setSingleChoiceItems(names, options.indexOfFirst { it.first == cur }) { d, i ->
                    cur = options[i].first
                    b.text = "${label()}  ▾"
                    onSelect(cur)
                    d.dismiss()
                }
                .show()
        }
        return b
    }

    fun toggle(c: Context, on: Boolean, onChange: (Boolean) -> Unit): Switch = Switch(c).apply {
        isChecked = on
        thumbTintList = ColorStateList(
            arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf()),
            intArrayOf(ACCENT, MUTE),
        )
        trackTintList = ColorStateList(
            arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf()),
            intArrayOf(blend(BG, ACCENT, 0.4f), SURFACE),
        )
        setOnCheckedChangeListener { _, v -> onChange(v) }
        isFocusable = true
    }

    /** A settings line: label + help on the left, [control] on the right (or below, when [stacked]). */
    fun setting(c: Context, label: String, help: String, control: View, stacked: Boolean = false): View {
        val box = if (stacked) vbox(c) else hbox(c)
        box.setPadding(0, dp(c, 8), 0, dp(c, 8))
        val col = vbox(c)
        col.addView(text(c, label, 14f, TEXT))
        if (help.isNotEmpty()) col.addView(text(c, help, 11.5f, MUTE).apply { setPadding(0, dp(c, 2), 0, 0) })
        if (stacked) {
            box.addView(col, lp())
            box.addView(control, lpTop(c, 8, -2))
        } else {
            box.addView(col, lp(0, -2, 1f))
            box.addView(control, LinearLayout.LayoutParams(-2, -2).apply { marginStart = dp(c, 14) })
        }
        return FrameLayout(c).apply {
            addView(box)
            // A hairline between settings.
            addView(View(c).apply { setBackgroundColor(LINE) }, FrameLayout.LayoutParams(-1, 1, Gravity.BOTTOM))
        }
    }
}
