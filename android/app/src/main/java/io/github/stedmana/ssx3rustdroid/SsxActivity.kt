package io.github.stedmana.ssx3rustdroid

import android.app.NativeActivity
import android.content.Intent
import android.view.KeyEvent
import android.widget.Toast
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
 * cutout) and hosts the in-game menu: a [SidePanel] that slides in from the left
 * (a swipe or tap on the [EdgeHandle], Back, or the pad's Guide button) and
 * pauses the game while it is open. Home puts the game in the background, paused,
 * until the task is removed from Recents; the panel's Quit game ends it. On a
 * device with a second screen it also puts the touch pad there ([CompanionScreen]).
 */
class SsxActivity : NativeActivity() {
    private var backCallback: OnBackInvokedCallback? = null
    private lateinit var companion: CompanionScreen
    /** Disc in place, audio focus, display rate ([GameHost]). */
    private lateinit var host: GameHost
    private lateinit var panel: SidePanel
    private lateinit var handle: EdgeHandle

    override fun onCreate(savedInstanceState: Bundle?) {
        SettingsSchema.migrate(this)
        // Frame generation's model, fetched in the background if it is on
        // and not there yet; the game starts it when the files are.
        if (SettingsFile.read(this)["RUSTDROID_FRAMEGEN"] == "mako" && !MakoModel.installed(this)) {
            Thread({
                val why = MakoModel.ensure(applicationContext)
                android.util.Log.i("ssx3", "MAKO-FG model: ${why ?: "installed"}")
            }, "mako-model").start()
        }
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
            val cb = OnBackInvokedCallback { panel.open() }
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                cb,
            )
            backCallback = cb
        }
        hideSystemBars()
        companion = CompanionScreen(this)
        panel = SidePanel(this)
        panel.markStarted()
        handle = EdgeHandle(this, panel)
        showHintOnce()
        openRequestedPage(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        openRequestedPage(intent)
    }

    /** A launcher notice that points at a page (the GPU driver that failed) opens the panel there. */
    private fun openRequestedPage(intent: Intent?) {
        if (intent?.getStringExtra(EXTRA_PAGE) == EXTRA_PAGE_DRIVER) {
            window.decorView.postDelayed({ panel.open(DriverPage(panel)) }, 800)
        }
    }

    /** The first starts: say how to open the menu. */
    private fun showHintOnce() {
        val prefs = getSharedPreferences("ui", MODE_PRIVATE)
        val n = prefs.getInt("hint_count", 0)
        if (n >= 2) return
        prefs.edit().putInt("hint_count", n + 1).apply()
        window.decorView.postDelayed({
            Toast.makeText(this, "Swipe in from the left edge, or press Back or Guide, for the menu", Toast.LENGTH_LONG).show()
        }, 2500)
    }

    /** Close the game for good (the process ends with the Activity). */
    fun quitGame() {
        finishAndRemoveTask()
    }

    /** End this game process and start it again (settings are read at start). */
    fun restartGame() {
        quitToLauncher(LauncherActivity.ACTION_RESTART)
    }

    /** Close the game and hand [action] to the launcher, which waits for the game process to end first. */
    fun quitToLauncher(action: String) {
        startActivity(
            Intent(this, LauncherActivity::class.java)
                .putExtra(LauncherActivity.EXTRA_ACTION, action)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
        )
        finish()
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
        if (hasFocus) {
            hideSystemBars()
            handle.attach()
        }
    }

    /** Back before Android 13 (from 13 on, the callback registered above). */
    @Deprecated("Superseded by OnBackInvokedCallback on Android 13+")
    override fun onBackPressed() {
        panel.open()
    }

    /** The pad's Guide button opens the menu (the game does not use it). */
    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean {
        if (keyCode == KeyEvent.KEYCODE_BUTTON_MODE) {
            panel.open()
            return true
        }
        return super.onKeyUp(keyCode, event)
    }

    @Deprecated("Activity result API without AndroidX")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        panel.dispatchResult(requestCode, resultCode, data)
    }

    override fun onDestroy() {
        handle.detach()
        panel.dismissNow()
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

    companion object {
        /** Launch extra: open the panel at this page ("driver"). */
        const val EXTRA_PAGE = "page"
        const val EXTRA_PAGE_DRIVER = "driver"
    }
}
