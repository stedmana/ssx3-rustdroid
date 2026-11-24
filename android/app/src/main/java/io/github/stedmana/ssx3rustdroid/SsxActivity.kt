package io.github.stedmana.ssx3rustdroid

import android.app.NativeActivity
import android.os.Build
import android.os.Bundle
import android.view.SurfaceHolder
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher

/**
 * The game: a [NativeActivity] running `libssx3_rustdroid.so` (the
 * `android.app.lib_name` meta-data), in the `:game` process.
 *
 * Everything else happens in Rust (`crates/ssx3-rustdroid`): the engine thread,
 * the Vulkan surface, gamepad and keyboard input, the lifecycle. This class only
 * sets up the window (fullscreen and immersive, kept on, drawn under the display
 * cutout) and makes Back send the game to the background instead of ending it:
 * it stays there, paused, until the task is removed from Recents. On a device
 * with a second screen it also puts the touch pad there ([CompanionScreen]).
 */
class SsxActivity : NativeActivity() {
    private var backCallback: OnBackInvokedCallback? = null
    private lateinit var companion: CompanionScreen
    /** Disc in place, audio focus, display rate ([GameHost]). */
    private lateinit var host: GameHost

    override fun onCreate(savedInstanceState: Bundle?) {
        host = GameHost(this)
        // Before super.onCreate: the native code starts there and looks for
        // the disc at once.
        host.handOverDisc(intent)
        super.onCreate(savedInstanceState)
        host.onCreate()
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        window.attributes = window.attributes.apply {
            layoutInDisplayCutoutMode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            } else {
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val cb = OnBackInvokedCallback { moveTaskToBack(true) }
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                cb,
            )
            backCallback = cb
        }
        hideSystemBars()
        companion = CompanionScreen(this)
    }

    override fun onResume() {
        super.onResume()
        host.onResume()
        companion.onResume()
    }

    override fun onPause() {
        companion.onPause()
        host.onPause()
        super.onPause()
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        super.surfaceCreated(holder)
        host.onSurface(holder.surface)
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        super.surfaceChanged(holder, format, width, height)
        host.onSurface(holder.surface)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) hideSystemBars()
    }

    /** Back before Android 13 (from 13 on, the callback registered above). */
    @Deprecated("Superseded by OnBackInvokedCallback on Android 13+")
    override fun onBackPressed() {
        moveTaskToBack(true)
    }

    override fun onDestroy() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            backCallback?.let { onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it) }
        }
        // NativeActivity's onDestroy waits for android_main to see Destroy;
        // when the Activity is finishing, the Rust side ends this process.
        super.onDestroy()
    }

    /** Immersive: no status or navigation bar; a swipe shows them for a moment. */
    private fun hideSystemBars() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false)
            window.insetsController?.let {
                it.hide(WindowInsets.Type.systemBars())
                it.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = (
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or
                    View.SYSTEM_UI_FLAG_FULLSCREEN or
                    View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                    View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                    View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                )
        }
    }
}
