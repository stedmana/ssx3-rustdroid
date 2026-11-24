package io.github.stedmana.ssx3rustdroid

import android.app.Activity
import android.content.Intent
import android.hardware.display.DisplayManager
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Display
import android.view.Surface

/**
 * What [SsxActivity] does for the game besides input (milestone M4), kept
 * out of the Activity class so that file stays small:
 *
 * - **Disc in place**: [handOverDisc] opens the picked document
 *   (`openFileDescriptor(uri, "r")`), detaches the descriptor and gives it to
 *   Rust before the native code starts. If that fails (the grant was lost,
 *   the provider cannot seek), the game falls back to an image file.
 * - **Audio focus**: requested while the game is in the foreground; losing
 *   it (a call, another app's media) suspends the game's sound
 *   (`Engine::audio_suspend`), getting it back resumes it.
 * - **Display rate** (Android 11+): the game's surface asks for the game rate
 *   (`Surface.setFrameRate`, 60 or 120 Hz from `SSX3_TICK_HZ`) and the window
 *   for a display mode at that rate, so a 120 Hz panel runs at 60 Hz for a
 *   60 Hz game and at 120 Hz for a 120 Hz one. The rate the display then
 *   actually runs at goes to `Engine::set_display_hz` (a display listener).
 *   `RUSTDROID_MATCH_REFRESH=0` turns the requests off.
 */
class GameHost(private val activity: Activity) {
    private val settings = SettingsFile.read(activity)
    private val gameHz = SettingsFile.tickHz(settings)
    private val matchRefresh = settings["RUSTDROID_MATCH_REFRESH"] != "0"
    private val audio = activity.getSystemService(AudioManager::class.java)
    private var focusRequest: AudioFocusRequest? = null
    private val main = Handler(Looper.getMainLooper())

    /** Before `super.onCreate` (the native code starts there). */
    fun handOverDisc(intent: Intent?) {
        val uri = intent?.getStringExtra(EXTRA_DISC_URI)?.let(Uri::parse) ?: return
        try {
            val pfd = activity.contentResolver.openFileDescriptor(uri, "r")
            if (pfd == null) {
                Log.w(TAG, "cannot open the disc image $uri")
                return
            }
            val fd = pfd.detachFd()
            val ok = NativeBridge.setDiscFd(fd)
            Log.i(TAG, "disc image $uri as fd $fd: ${if (ok) "read in place" else "refused, falling back to a file"}")
        } catch (e: Exception) {
            // A lost grant (SecurityException), a deleted file: the launcher
            // shows why next time; the game looks for an image file.
            Log.w(TAG, "cannot open the disc image $uri: $e")
        }
    }

    /** After `super.onCreate`: ask for a display mode at the game rate. */
    fun onCreate() {
        if (!matchRefresh) return
        val display = display() ?: return
        val current = display.mode
        val modes = display.supportedModes.filter {
            it.physicalWidth == current.physicalWidth && it.physicalHeight == current.physicalHeight
        }
        // The mode closest to the game rate, preferring an exact match, then a
        // multiple of it (120 Hz for a 60 Hz game on a 120-only panel).
        val best = modes.minByOrNull { m ->
            val r = m.refreshRate
            val multiple = (r / gameHz).let { it >= 0.99f && kotlin.math.abs(it - Math.round(it)) < 0.02f }
            (if (multiple) 0f else 1000f) + kotlin.math.abs(r - gameHz)
        } ?: return
        Log.i(
            TAG,
            "game rate $gameHz Hz: display mode ${best.modeId} (${best.refreshRate} Hz) of " +
                modes.joinToString { "${it.modeId}:${it.refreshRate}" },
        )
        activity.window.attributes = activity.window.attributes.apply { preferredDisplayModeId = best.modeId }
    }

    /** The game's surface exists (NativeActivity's `surfaceCreated`/`surfaceChanged`). */
    fun onSurface(surface: Surface?) {
        if (surface == null || !surface.isValid) return
        if (matchRefresh && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    surface.setFrameRate(
                        gameHz.toFloat(),
                        Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE,
                        Surface.CHANGE_FRAME_RATE_ALWAYS,
                    )
                } else {
                    surface.setFrameRate(gameHz.toFloat(), Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE)
                }
                Log.i(TAG, "surface frame rate $gameHz Hz requested")
            } catch (e: Exception) {
                Log.w(TAG, "setFrameRate: $e")
            }
        }
        reportRefreshRate()
    }

    fun onResume() {
        activity.getSystemService(DisplayManager::class.java)?.registerDisplayListener(displayListener, main)
        reportRefreshRate()
        requestAudioFocus()
    }

    fun onPause() {
        activity.getSystemService(DisplayManager::class.java)?.unregisterDisplayListener(displayListener)
        focusRequest?.let { audio?.abandonAudioFocusRequest(it) }
        focusRequest = null
    }

    private fun requestAudioFocus() {
        val am = audio ?: return
        val req = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_GAME)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build(),
            )
            // Ducking is done by the system; only real losses silence the game.
            .setWillPauseWhenDucked(false)
            .setAcceptsDelayedFocusGain(true)
            .setOnAudioFocusChangeListener(focusListener, main)
            .build()
        focusRequest = req
        val r = am.requestAudioFocus(req)
        Log.i(TAG, "audio focus request: $r")
        NativeBridge.setAudioFocus(r == AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
    }

    private val focusListener = AudioManager.OnAudioFocusChangeListener { change ->
        Log.i(TAG, "audio focus change $change")
        when (change) {
            AudioManager.AUDIOFOCUS_GAIN -> NativeBridge.setAudioFocus(true)
            AudioManager.AUDIOFOCUS_LOSS, AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> NativeBridge.setAudioFocus(false)
            // AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK: the system lowers the volume.
        }
    }

    private val displayListener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) {}
        override fun onDisplayRemoved(displayId: Int) {}
        override fun onDisplayChanged(displayId: Int) {
            if (displayId == display()?.displayId) reportRefreshRate()
        }
    }

    private var reportedHz = 0f

    private fun reportRefreshRate() {
        val hz = display()?.refreshRate ?: return
        if (hz == reportedHz) return
        reportedHz = hz
        Log.i(TAG, "display refresh rate $hz Hz (game $gameHz Hz)")
        NativeBridge.setDisplayHz(hz)
    }

    private fun display(): Display? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            activity.display
        } else {
            @Suppress("DEPRECATION")
            activity.windowManager.defaultDisplay
        }

    companion object {
        const val TAG = "ssx3-host"
        /** The picked disc image's `content://` URI, read in place. */
        const val EXTRA_DISC_URI = "disc_uri"
    }
}
