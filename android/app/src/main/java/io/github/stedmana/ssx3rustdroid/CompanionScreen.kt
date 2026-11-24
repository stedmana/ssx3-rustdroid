package io.github.stedmana.ssx3rustdroid

import android.app.Activity
import android.app.Presentation
import android.content.Context
import android.hardware.display.DisplayManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Display
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.WindowManager
import java.io.File

/**
 * The touch pad on a second screen (the AYN Thor's bottom screen), see
 * `docs/dual-screen.md`.
 *
 * While the game is resumed and a presentation display other than the game's
 * is on, a [Presentation] on it holds a [SurfaceView]. Its surface and touches
 * go to Rust ([Native]), which draws the pad there with the game's GPU device
 * and merges its touches into pad 1. The Presentation's window never takes key
 * focus, so the physical controls keep reaching the game while the bottom
 * screen is touched.
 *
 * `RUSTDROID_DUAL_SCREEN=off` (or the older `DUAL_SCREEN=0`) in `settings.cfg`
 * turns it off; the pad then shows over the game instead.
 */
class CompanionScreen(private val activity: Activity) : DisplayManager.DisplayListener {
    private val displays = activity.getSystemService(DisplayManager::class.java)
    private val enabled = (readSetting(activity, "RUSTDROID_DUAL_SCREEN") ?: readSetting(activity, "DUAL_SCREEN"))
        ?.let { it.lowercase() !in setOf("0", "off", "false") } ?: true
    private var presentation: PadPresentation? = null
    private var resumed = false

    fun onResume() {
        resumed = true
        displays.registerDisplayListener(this, Handler(Looper.getMainLooper()))
        update()
    }

    fun onPause() {
        resumed = false
        displays.unregisterDisplayListener(this)
        dismiss()
    }

    override fun onDisplayAdded(displayId: Int) = update()

    override fun onDisplayRemoved(displayId: Int) = update()

    override fun onDisplayChanged(displayId: Int) = update()

    /** Show the pad on the right display, or nowhere. */
    private fun update() {
        val target = if (enabled && resumed) findDisplay() else null
        if (presentation?.display?.displayId == target?.displayId && presentation?.isShowing == true) return
        dismiss()
        if (target == null) return
        val p = PadPresentation(activity, target)
        try {
            p.show()
            presentation = p
            Log.i(TAG, "pad on display ${target.displayId} (${target.name})")
        } catch (e: WindowManager.InvalidDisplayException) {
            Log.w(TAG, "cannot show the pad on display ${target.displayId}: $e")
        }
    }

    private fun dismiss() {
        presentation?.let {
            Log.i(TAG, "pad off display ${it.display.displayId}")
            it.dismiss()
        }
        presentation = null
    }

    /** A presentation display that is on and is not the game's. */
    private fun findDisplay(): Display? {
        val own = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            activity.display?.displayId
        } else {
            Display.DEFAULT_DISPLAY
        }
        return displays.getDisplays(DisplayManager.DISPLAY_CATEGORY_PRESENTATION).firstOrNull {
            it.displayId != own && it.state != Display.STATE_OFF
        }
    }

    private companion object {
        const val TAG = "ssx3-companion"

        /** A `KEY=VALUE` from `settings.cfg` in the save folder (`filesDir`), as Rust reads it. */
        fun readSetting(context: Context, key: String): String? = try {
            File(context.filesDir, "settings.cfg").readLines()
                .map { it.trim() }
                .filter { !it.startsWith("#") && it.contains('=') }
                .map { it.substringBefore('=').trim() to it.substringAfter('=').trim().trim('"') }
                .lastOrNull { it.first == key }?.second?.takeIf { it.isNotEmpty() }
        } catch (_: java.io.IOException) {
            null
        }
    }
}

/** A full-screen [SurfaceView] on [display] whose surface and touches go to Rust. */
private class PadPresentation(context: Context, display: Display) : Presentation(context, display) {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Touches only: key focus stays with the game's window.
        window?.addFlags(
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON,
        )
        val view = SurfaceView(context)
        view.holder.addCallback(
            object : SurfaceHolder.Callback {
                override fun surfaceCreated(holder: SurfaceHolder) {}

                override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
                    Native.companionSurface(holder.surface)
                }

                override fun surfaceDestroyed(holder: SurfaceHolder) {
                    // Returns once the engine thread has dropped its wgpu surface.
                    Native.companionSurface(null)
                }
            },
        )
        view.setOnTouchListener { _, e -> forward(e) }
        setContentView(view)
    }

    /** The pointers still down after [e], to Rust. */
    private fun forward(e: MotionEvent): Boolean {
        val lifted = when (e.actionMasked) {
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> ALL
            MotionEvent.ACTION_POINTER_UP -> e.actionIndex
            else -> NONE
        }
        Native.companionTouchBegin()
        if (lifted != ALL) {
            for (i in 0 until e.pointerCount) {
                if (i != lifted) Native.companionTouch(e.getPointerId(i), e.getX(i), e.getY(i))
            }
        }
        Native.companionTouchEnd()
        return true
    }

    private companion object {
        const val ALL = -2
        const val NONE = -1
    }
}
