package io.github.stedmana.ssx3rustdroid

import android.animation.ValueAnimator
import android.app.Dialog
import android.content.Intent
import android.graphics.Color
import android.graphics.PixelFormat
import android.graphics.Rect
import android.os.Build
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowManager
import android.view.animation.DecelerateInterpolator
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/**
 * The in-game menu: a panel that slides in from the left over the game, which
 * is paused while it is open ([NativeBridge.setPaused]). Opened by [EdgeHandle]
 * (a swipe from the left edge, or a tap on the handle), Back, or the pad's
 * Guide button; closed by Back/B, the scrim, Start or "Back to game".
 *
 * It is a [Dialog]: its own window, so it gets touches, keys and focus
 * whatever the game's NativeActivity does with its input queue. Pages
 * ([PanelPage]) stack one level deep from the home page; the header's arrow,
 * Back and the pad's B all go up one level.
 */
class SidePanel(val activity: SsxActivity) {
    private val c = activity
    private val stack = ArrayList<PanelPage>()
    private lateinit var root: FrameLayout
    private lateinit var scrim: View
    private lateinit var drawer: LinearLayout
    private lateinit var header: LinearLayout
    private lateinit var body: ScrollView
    private lateinit var banner: LinearLayout
    private lateinit var footer: LinearLayout
    private lateinit var bannerText: TextView
    private var widthAnim: ValueAnimator? = null
    private var closing = false

    /** What the running game started with: when it differs, a restart applies the change. */
    private var startedWith: String = ""

    private val dialog = object : Dialog(activity, R.style.Theme_Panel) {
        override fun onBackPressed() = back()

        override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean {
            when (keyCode) {
                KeyEvent.KEYCODE_BUTTON_B, KeyEvent.KEYCODE_ESCAPE -> { back(); return true }
                KeyEvent.KEYCODE_BUTTON_MODE, KeyEvent.KEYCODE_BUTTON_START -> { close(); return true }
            }
            return super.onKeyUp(keyCode, event)
        }
    }

    val isOpen get() = dialog.isShowing

    init {
        build()
        dialog.setOnDismissListener { NativeBridge.setPaused(false) }
    }

    /** Remember what the game started with (call once the game's settings are in). */
    fun markStarted() {
        startedWith = fingerprint()
    }

    private fun fingerprint(): String =
        SettingsFile.read(c).toString() + "|" + DriverStore.selected(c) + "|" +
            TexturePacks.list(c).joinToString { "${it.id}:${it.enabled}" } + "|" + TexturePacks.enabled(c)

    /** Whether something was changed that the running game does not use yet. */
    fun pendingRestart() = startedWith.isNotEmpty() && fingerprint() != startedWith

    // --- Building -----------------------------------------------------------------------------

    private fun build() {
        root = FrameLayout(c)
        scrim = View(c).apply {
            setBackgroundColor(Color.parseColor("#B3000000"))
            setOnClickListener { close() }
        }
        root.addView(scrim, FrameLayout.LayoutParams(-1, -1))

        drawer = LinearLayout(c).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Ui.BG)
            elevation = Ui.dp(c, 16).toFloat()
            // Swallows touches so they do not reach the scrim.
            isClickable = true
        }
        header = Ui.hbox(c).apply { setPadding(Ui.dp(c, 14), Ui.dp(c, 10), Ui.dp(c, 14), Ui.dp(c, 4)) }
        drawer.addView(header, Ui.lp())
        body = ScrollView(c).apply {
            isFillViewport = false
            isVerticalScrollBarEnabled = false
            // The focused row scrolls into view for the d-pad.
            isSmoothScrollingEnabled = true
        }
        drawer.addView(body, Ui.lp(-1, 0, 1f))

        bannerText = Ui.text(c, "", 13f, Ui.WARN)
        banner = Ui.hbox(c).apply {
            setPadding(Ui.dp(c, 14), Ui.dp(c, 10), Ui.dp(c, 10), Ui.dp(c, 10))
            background = Ui.round(c, Color.parseColor("#26FFCC80"), 12, Color.parseColor("#66FFCC80"), 1)
            addView(bannerText, Ui.lp(0, -2, 1f))
            addView(Ui.button(c, "Restart game", Ui.Kind.WARM) { activity.restartGame() })
        }
        drawer.addView(
            banner,
            LinearLayout.LayoutParams(-1, -2).apply {
                setMargins(Ui.dp(c, 14), Ui.dp(c, 6), Ui.dp(c, 14), Ui.dp(c, 6))
            },
        )

        footer = Ui.hbox(c).apply {
            setPadding(Ui.dp(c, 14), Ui.dp(c, 6), Ui.dp(c, 14), Ui.dp(c, 8))
            addView(Ui.button(c, "Quit game", Ui.Kind.DANGER) { confirmQuit() })
            addView(View(c), Ui.lp(0, 1, 1f))
            addView(Ui.text(c, "B  back      Start  resume", 12f, Ui.DIM))
        }
        drawer.addView(footer, Ui.lp())

        root.addView(drawer, FrameLayout.LayoutParams(homeWidth(), -1, Gravity.START))
        root.setOnApplyWindowInsetsListener { _, insets ->
            // Keep the panel clear of a display cutout.
            val cut = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                insets.getInsets(WindowInsets.Type.displayCutout())
            } else {
                android.graphics.Insets.NONE
            }
            drawer.setPadding(cut.left, cut.top, 0, cut.bottom)
            insets
        }
        dialog.setContentView(root)
        dialog.window?.apply {
            setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
            setBackgroundDrawable(android.graphics.drawable.ColorDrawable(Color.TRANSPARENT))
            addFlags(WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS)
            attributes = attributes.apply {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                }
            }
        }
    }

    private fun screenWidth() = c.resources.displayMetrics.widthPixels

    private fun homeWidth() = (screenWidth() * 0.40f).toInt().coerceIn(Ui.dp(c, 330), Ui.dp(c, 400))

    private fun pageWidth() = (screenWidth() * 0.62f).toInt().coerceIn(Ui.dp(c, 380), Ui.dp(c, 620)).coerceAtMost(screenWidth())

    // --- Open and close -----------------------------------------------------------------------

    /** Open at the home page, or at [page] (a notice that points somewhere). */
    fun open(page: PanelPage? = null) {
        if (isOpen && !closing) return
        closing = false
        NativeBridge.setPaused(true)
        stack.clear()
        stack += HomePage(this)
        page?.let { stack += it }
        dialog.show()
        hideBars()
        render(animateWidth = false)
        drawer.translationX = -drawer.layoutParams.width.toFloat()
        scrim.alpha = 0f
        drawer.animate().translationX(0f).setDuration(180).setInterpolator(DecelerateInterpolator()).start()
        scrim.animate().alpha(1f).setDuration(180).start()
    }

    fun close() {
        if (!isOpen || closing) return
        stack.lastOrNull()?.onLeave()
        closing = true
        scrim.animate().alpha(0f).setDuration(140).start()
        drawer.animate().translationX(-drawer.width.toFloat()).setDuration(140).withEndAction {
            if (closing) {
                dialog.dismiss()
                closing = false
            }
        }.start()
    }

    /** Close and discard everything (the activity is going away). */
    fun dismissNow() {
        if (dialog.isShowing) dialog.dismiss()
        NativeBridge.setPaused(false)
    }

    private fun hideBars() {
        dialog.window?.let { w ->
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                w.insetsController?.hide(WindowInsets.Type.systemBars())
            } else {
                @Suppress("DEPRECATION")
                w.decorView.systemUiVisibility = View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_FULLSCREEN or
                    View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
            }
        }
    }

    // --- Pages --------------------------------------------------------------------------------

    fun push(page: PanelPage) {
        stack.last().onLeave()
        stack += page
        render()
    }

    /** Up one level; from home, closes. */
    fun back() {
        if (stack.size > 1) {
            stack.last().onLeave()
            stack.removeAt(stack.size - 1)
            render()
        } else {
            close()
        }
    }

    /** Draw the page again (its state changed). */
    fun refresh() = render(keepScroll = true)

    fun dispatchResult(requestCode: Int, resultCode: Int, data: Intent?) {
        stack.lastOrNull()?.onResult(requestCode, resultCode, data)
    }

    private fun render(animateWidth: Boolean = true, keepScroll: Boolean = false) {
        val page = stack.last()
        val scroll = if (keepScroll) body.scrollY else 0
        header.removeAllViews()
        if (stack.size == 1) {
            header.addView(
                TextView(c).apply {
                    text = "SSX"
                    gravity = Gravity.CENTER
                    setTextColor(Color.WHITE)
                    typeface = android.graphics.Typeface.DEFAULT_BOLD
                    setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, 14f)
                    background = Ui.round(c, Ui.ACCENT, 11)
                },
                LinearLayout.LayoutParams(Ui.dp(c, 34), Ui.dp(c, 34)).apply { marginEnd = Ui.dp(c, 12) },
            )
            val col = Ui.vbox(c)
            col.addView(Ui.title(c, c.getString(R.string.app_name), 16.5f))
            col.addView(Ui.text(c, "Paused", 11.5f, Ui.MUTE).apply { setPadding(0, Ui.dp(c, 3), 0, 0) })
            header.addView(col)
        } else {
            header.addView(
                TextView(c).apply {
                    text = "←"
                    gravity = Gravity.CENTER
                    setTextColor(Ui.TEXT)
                    setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, 17f)
                    background = Ui.pressable(c, Ui.SURFACE, 40, Ui.LINE)
                    isFocusable = true
                    isClickable = true
                    contentDescription = "Back"
                    setOnClickListener { back() }
                },
                LinearLayout.LayoutParams(Ui.dp(c, 34), Ui.dp(c, 34)).apply { marginEnd = Ui.dp(c, 12) },
            )
            header.addView(Ui.title(c, page.title, 17f))
        }
        body.removeAllViews()
        body.addView(
            page.build().apply { setPadding(Ui.dp(c, 16), Ui.dp(c, 4), Ui.dp(c, 16), Ui.dp(c, 16)) },
            ViewGroup.LayoutParams(-1, -2),
        )
        page.onShown()
        updateBanner()
        resizeFor(stack.size > 1, animateWidth)
        body.post {
            body.scrollTo(0, scroll)
            if (!keepScroll || root.findFocus() == null) focusFirst(body)?.requestFocus()
        }
    }

    private fun focusFirst(v: View): View? {
        if (v is ViewGroup) {
            for (i in 0 until v.childCount) focusFirst(v.getChildAt(i))?.let { return it }
            return null
        }
        return v.takeIf { it.isFocusable && it.visibility == View.VISIBLE && it.isEnabled }
    }

    fun updateBanner() {
        val pending = pendingRestart()
        footer.visibility = if (stack.size == 1) View.VISIBLE else View.GONE
        banner.visibility = if (pending) View.VISIBLE else View.GONE
        if (pending) bannerText.text = "Changes apply after a restart."
    }

    private fun resizeFor(wide: Boolean, animate: Boolean) {
        val target = if (wide) pageWidth() else homeWidth()
        val lp = drawer.layoutParams
        if (lp.width == target) return
        widthAnim?.cancel()
        if (!animate) {
            lp.width = target
            drawer.layoutParams = lp
            return
        }
        widthAnim = ValueAnimator.ofInt(lp.width, target).apply {
            duration = 160
            addUpdateListener {
                lp.width = it.animatedValue as Int
                drawer.layoutParams = lp
            }
            start()
        }
    }

    private fun confirmQuit() {
        android.app.AlertDialog.Builder(c, R.style.Theme_Alert)
            .setTitle("Quit the game?")
            .setMessage("Anything you haven't saved in the game will be lost.")
            .setPositiveButton("Quit") { _, _ -> activity.quitGame() }
            .setNegativeButton(android.R.string.cancel, null)
            .show()
    }
}

/** One page of the panel: a title and the views under it. Pages are rebuilt on [SidePanel.refresh]. */
abstract class PanelPage(protected val panel: SidePanel) {
    /** Leaving the page (up, down or closing): save what is half typed, stop listening. */
    open fun onLeave() {}
    abstract val title: String
    abstract fun build(): View
    open fun onShown() {}
    open fun onResult(requestCode: Int, resultCode: Int, data: Intent?) {}
    val ctx get() = panel.activity
}

/**
 * The strip on the left edge that opens the [SidePanel]: a thin window above
 * the game (a window of its own: the game's input queue never sees it). A
 * swipe in from the edge or a tap opens the panel. It excludes itself from
 * the system's back gesture, so a swipe there is ours, and fades to nearly
 * invisible a few seconds after it appears.
 */
class EdgeHandle(private val activity: SsxActivity, private val panel: SidePanel) {
    private val wm = activity.getSystemService(WindowManager::class.java)
    private var view: FrameLayout? = null

    fun attach() {
        if (view != null) return
        val c = activity
        val w = Ui.dp(c, 30)
        val h = Ui.dp(c, 220)
        val v = FrameLayout(c)
        val pill = View(c).apply { background = Ui.round(c, Color.WHITE, 3) }
        v.addView(pill, FrameLayout.LayoutParams(Ui.dp(c, 5), Ui.dp(c, 64), Gravity.START or Gravity.CENTER_VERTICAL).apply {
            marginStart = Ui.dp(c, 2)
        })
        pill.alpha = 0.55f
        pill.animate().alpha(0.18f).setStartDelay(3500).setDuration(1500).start()
        var downX = 0f
        var opened = false
        v.setOnTouchListener { _, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> { downX = e.rawX; opened = false; pill.animate().cancel(); pill.alpha = 0.8f }
                MotionEvent.ACTION_MOVE -> if (!opened && e.rawX - downX > Ui.dp(c, 18)) { opened = true; panel.open() }
                MotionEvent.ACTION_UP -> {
                    if (!opened && Math.abs(e.rawX - downX) < Ui.dp(c, 12)) panel.open()
                    pill.alpha = 0.18f
                }
                MotionEvent.ACTION_CANCEL -> pill.alpha = 0.18f
            }
            true
        }
        v.addOnLayoutChangeListener { _, l, t, r, b, _, _, _, _ ->
            v.systemGestureExclusionRects = listOf(Rect(0, 0, r - l, b - t))
        }
        val lp = WindowManager.LayoutParams(
            w, h,
            WindowManager.LayoutParams.TYPE_APPLICATION_PANEL,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
            PixelFormat.TRANSLUCENT,
        ).apply {
            gravity = Gravity.START or Gravity.CENTER_VERTICAL
            token = activity.window.decorView.windowToken
            title = "ssx3-panel-handle"
        }
        runCatching { wm.addView(v, lp) }.onSuccess { view = v }
    }

    fun detach() {
        view?.let { runCatching { wm.removeView(it) } }
        view = null
    }
}
