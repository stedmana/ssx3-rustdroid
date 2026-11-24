package io.github.stedmana.ssx3rustdroid

import android.app.Activity
import android.app.ActivityManager
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.util.TypedValue
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import java.io.File

/**
 * The launcher: where the disc image goes, whether it is there, and Play.
 *
 * It creates the app's external files folder (`getExternalFilesDir`), because
 * Android 15 refuses folders under `Android/data` that `adb` created; the disc
 * image is then pushed there (`scripts/push-iso.sh`). Saves stay in internal
 * storage. Importing the image with the system file picker is milestone M4.
 *
 * While the game runs (its `:game` process is alive), opening the app goes
 * straight back to it. `--ez play true` in the launch intent starts the game
 * straight away (scripts).
 */
class LauncherActivity : Activity() {
    private lateinit var status: TextView
    private lateinit var play: Button

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pad = dp(24)
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }
        column.addView(
            TextView(this).apply {
                text = getString(R.string.app_name)
                setTextColor(Color.WHITE)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 32f)
                typeface = Typeface.DEFAULT_BOLD
            },
        )
        status = TextView(this).apply {
            setTextColor(Color.rgb(0xDD, 0xE6, 0xEE))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            setPadding(0, dp(16), 0, dp(16))
            setTextIsSelectable(true)
        }
        column.addView(status)
        play = Button(this).apply {
            text = getString(R.string.play)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 20f)
            setOnClickListener { startGame() }
        }
        column.addView(play, LinearLayout.LayoutParams(dp(240), LinearLayout.LayoutParams.WRAP_CONTENT))
        column.addView(
            TextView(this).apply {
                text = getString(R.string.controls)
                setTextColor(Color.rgb(0x9A, 0xA8, 0xB4))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
                setPadding(0, dp(24), 0, 0)
            },
        )
        setContentView(ScrollView(this).apply { addView(column) })
        if (intent.getBooleanExtra(EXTRA_PLAY, false) || gameRunning()) startGame()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.getBooleanExtra(EXTRA_PLAY, false) || gameRunning()) startGame()
    }

    /** Whether the game's process is alive (the game is running, maybe in the background). */
    private fun gameRunning(): Boolean {
        val am = getSystemService(ActivityManager::class.java) ?: return false
        return am.runningAppProcesses.orEmpty().any { it.processName == "$packageName:game" }
    }

    override fun onResume() {
        super.onResume()
        refresh()
        play.requestFocus()
    }

    private fun refresh() {
        val dir = getExternalFilesDir(null)
        dir?.mkdirs()
        val iso = dir?.let { File(it, ISO_NAME) }
        val dev = DEV_ISOS.map(::File).firstOrNull { it.canRead() } ?: File(DEV_ISOS[0])
        status.text = when {
            iso != null && iso.isFile ->
                "Disc image found:\n${iso.path}\n(${gb(iso.length())})"
            dev.canRead() ->
                "Disc image found (development copy):\n${dev.path}\n(${gb(dev.length())})"
            dir == null ->
                "No external storage: cannot look for the disc image."
            else ->
                "No disc image yet. Copy your own SSX 3 (USA) disc image to:\n\n" +
                    "${dir.path}/$ISO_NAME\n\n" +
                    "for example:\n  adb push \"$ISO_NAME\" \"${dir.path}/\"\n\n" +
                    "(the app has just created this folder; come back here afterwards)."
        }
    }

    /** Start the game, or bring the running one forward (SsxActivity is singleTask). */
    private fun startGame() {
        startActivity(Intent(this, SsxActivity::class.java))
    }

    private fun dp(v: Int) =
        TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), resources.displayMetrics).toInt()

    private fun gb(bytes: Long) = "%.2f GB".format(bytes / 1e9)

    companion object {
        const val ISO_NAME = "SSX 3 (USA).iso"
        /** Development copies (the headless runner's), read when readable. */
        val DEV_ISOS = listOf("/data/local/tmp/ssx3/$ISO_NAME", "/data/local/tmp/ssx3/ssx3.iso")
        const val EXTRA_PLAY = "play"
    }
}
