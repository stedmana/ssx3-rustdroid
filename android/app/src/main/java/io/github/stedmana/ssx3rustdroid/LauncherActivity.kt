package io.github.stedmana.ssx3rustdroid

import android.Manifest
import android.app.Activity
import android.app.ActivityManager
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.Typeface
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.util.TypedValue
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import java.io.File

/**
 * The launcher: the disc image, settings, saves, and Play.
 *
 * - **Disc image.** "Choose disc image…" opens the system file picker
 *   (`ACTION_OPEN_DOCUMENT`); the pick is checked off the UI thread (ISO 9660,
 *   `SLUS_207.72` and its SHA-256: [Disc.check]) and kept with a persisted
 *   read grant. The game then reads it in place ([GameHost.handOverDisc]), or
 *   from a copy in app storage ([DiscCopier]) when the provider cannot seek
 *   or the user prefers a copy. An image pushed with `adb` to the external
 *   files folder (`scripts/push-iso.sh`) or the development paths still
 *   work, as before. No storage permission is ever asked for.
 * - **Settings**: [SettingsActivity] (`settings.cfg`).
 * - **GPU driver**: [DriverActivity] ([DriverStore]).
 * - **Texture packs**: [TexturePacksActivity] ([TexturePacks]).
 * - **Saves**: export and import of the memory card ([SaveTransfer]).
 *
 * The app creates its external files folder itself (`getExternalFilesDir`):
 * Android 15 refuses folders under `Android/data` that `adb` created.
 *
 * While the game runs (its `:game` process is alive), opening the app goes
 * straight back to it. `--ez play true` in the launch intent starts the game
 * straight away (scripts).
 */
class LauncherActivity : Activity() {
    private lateinit var status: TextView
    private lateinit var message: TextView
    private lateinit var progress: ProgressBar
    private lateinit var progressText: TextView
    private lateinit var play: Button
    private lateinit var choose: Button
    private lateinit var copy: Button
    private lateinit var cancelCopy: Button
    private lateinit var deleteCopy: Button
    private var checking = false

    /** Where the game will read the disc from. */
    private sealed interface Source {
        data class InPlace(val disc: Disc.Picked) : Source
        data class Copied(val file: File) : Source
        data class Dev(val file: File) : Source
    }

    private val copyListener: (DiscCopier.State) -> Unit = { onCopyState(it) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pad = dp(24)
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }
        column.addView(label(getString(R.string.app_name), 32f, Color.WHITE, bold = true))
        status = label("", 16f, Color.rgb(0xDD, 0xE6, 0xEE)).apply {
            setPadding(0, dp(16), 0, dp(8))
            setTextIsSelectable(true)
        }
        column.addView(status)
        progress = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 1000
            visibility = View.GONE
        }
        column.addView(progress, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(12)))
        progressText = label("", 14f, Color.rgb(0x9A, 0xA8, 0xB4)).apply { visibility = View.GONE }
        column.addView(progressText)
        message = label("", 15f, Color.rgb(0xFF, 0xCC, 0x80)).apply {
            setPadding(0, dp(8), 0, dp(8))
            visibility = View.GONE
        }
        column.addView(message)

        val discRow = row()
        choose = button(getString(R.string.choose_disc)) { pickDisc() }
        copy = button(getString(R.string.copy_disc)) { startCopy() }
        cancelCopy = button(getString(R.string.cancel)) { DiscCopier.cancel() }
        deleteCopy = button(getString(R.string.delete_copy)) { deleteCopy() }
        listOf(choose, copy, cancelCopy, deleteCopy).forEach { discRow.addView(it) }
        column.addView(discRow)

        play = Button(this).apply {
            text = getString(R.string.play)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 20f)
            setOnClickListener { startGame() }
        }
        column.addView(
            play,
            LinearLayout.LayoutParams(dp(240), LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(12) },
        )
        val more = row()
        more.addView(button(getString(R.string.settings)) { startActivity(Intent(this, SettingsActivity::class.java)) })
        more.addView(button(getString(R.string.gpu_driver)) { startActivity(Intent(this, DriverActivity::class.java)) })
        more.addView(button(getString(R.string.texture_packs)) { startActivity(Intent(this, TexturePacksActivity::class.java)) })
        column.addView(more)
        // A second row: five buttons do not fit side by side on a phone.
        val saves = row()
        saves.addView(button(getString(R.string.export_saves)) { exportSaves() })
        saves.addView(button(getString(R.string.import_saves)) { importSaves() })
        column.addView(saves)
        column.addView(
            label(getString(R.string.controls), 14f, Color.rgb(0x9A, 0xA8, 0xB4)).apply { setPadding(0, dp(24), 0, 0) },
        )
        setContentView(ScrollView(this).apply { addView(column) })
        DiscCopier.cleanUp(this)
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
        DiscCopier.addListener(copyListener)
        // A custom GPU driver that crashed the game's start, or failed in it.
        val driverNews = listOfNotNull(DriverStore.checkCrash(this, gameRunning()), DriverStore.takeNotice(this))
        if (driverNews.isNotEmpty()) {
            AlertDialog.Builder(this)
                .setTitle(getString(R.string.gpu_driver))
                .setMessage(driverNews.joinToString("\n\n"))
                .setPositiveButton(android.R.string.ok, null)
                .setNeutralButton(getString(R.string.gpu_driver)) { _, _ ->
                    startActivity(Intent(this, DriverActivity::class.java))
                }
                .show()
        }
        refresh()
        play.requestFocus()
    }

    override fun onPause() {
        DiscCopier.removeListener(copyListener)
        super.onPause()
    }

    /** Where the disc comes from now (the grant is checked: it can be lost). */
    private fun source(): Source? {
        val picked = Disc.load(this)
        val copied = Disc.copyFile(this)?.takeIf { it.isFile }
        val inPlace = picked != null && picked.verified && picked.seekable && Disc.usable(this, picked.uri)
        if (inPlace && picked!!.mode == Disc.Mode.IN_PLACE) return Source.InPlace(picked)
        if (copied != null) return Source.Copied(copied)
        if (inPlace) return Source.InPlace(picked!!)
        return DEV_ISOS.map(::File).firstOrNull { it.canRead() }?.let { Source.Dev(it) }
    }

    private fun refresh() {
        val dir = getExternalFilesDir(null)
        dir?.mkdirs()
        val picked = Disc.load(this)
        val lost = picked != null && !Disc.usable(this, picked.uri)
        val src = source()
        val copying = DiscCopier.running
        val text = StringBuilder()
        when (src) {
            is Source.InPlace ->
                text.append("Disc: ${src.disc.name} (${gb(src.disc.size)})\nVerified SSX 3 (USA), read in place from the file you picked.")
            is Source.Copied ->
                text.append("Disc: the copy in app storage (${gb(src.file.length())})\n${src.file.path}")
            is Source.Dev ->
                text.append("Disc found (development copy):\n${src.file.path}\n(${gb(src.file.length())})")
            null -> text.append(
                "No disc image yet.\n\nChoose the image of your own SSX 3 (USA) disc (an .iso of SLUS-20772): " +
                    "the app checks it, then plays it where it is or copies it into its storage.\n\n" +
                    "(Or copy it to ${dir?.path ?: "the app's files folder"}/$ISO_NAME, e.g. with adb push.)",
            )
        }
        if (lost && picked != null) {
            text.append(
                "\n\nAccess to ${picked.name} was lost (the file was moved or deleted, or the permission " +
                    "was revoked). Choose it again.",
            )
        } else if (picked != null && !picked.seekable && src !is Source.Copied && !copying) {
            text.append("\n\n${picked.name} cannot be read in place: copy it into the app storage.")
        }
        val driver = DriverStore.selected(this)?.let { id -> DriverStore.list(this).firstOrNull { it.id == id } }
        text.append("\n\nGPU driver: ").append(driver?.name ?: "system")
        status.text = text
        val hasCopy = Disc.copyFile(this)?.isFile == true
        val canCopy = picked != null && !lost && !hasCopy && !copying
        copy.visibility = if (canCopy) View.VISIBLE else View.GONE
        cancelCopy.visibility = if (copying) View.VISIBLE else View.GONE
        // A copy is only worth deleting when the picked file can be read in place.
        val inPlaceOk = picked != null && !lost && picked.seekable && picked.verified
        deleteCopy.visibility = if (hasCopy && inPlaceOk && !copying) View.VISIBLE else View.GONE
        choose.isEnabled = !copying && !checking
        play.isEnabled = src != null && !copying && !checking
    }

    // --- Picking and checking -------------------------------------------------------------

    private fun pickDisc() {
        val i = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            // Providers label .iso files inconsistently (application/x-iso9660-image,
            // application/octet-stream, ...): offer every file and check what is picked.
            type = "*/*"
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
        }
        @Suppress("DEPRECATION")
        startActivityForResult(i, REQ_DISC)
    }

    private fun onDiscPicked(uri: Uri) {
        val (name, size) = Disc.describe(this, uri)
        val persisted = Disc.takeGrant(this, uri)
        checking = true
        showMessage(null)
        showProgress(-1, "Checking $name…")
        refresh()
        Thread({
            val check = Disc.check(this, uri)
            runOnUiThread {
                checking = false
                showProgress(null, null)
                onChecked(uri, name, if (check.size > 0) check.size else size, persisted, check)
            }
        }, "disc-check").start()
    }

    private fun onChecked(uri: Uri, name: String, size: Long, persisted: Boolean, check: Disc.Check) {
        val notIso = !name.lowercase().endsWith(".iso")
        when {
            check.ok -> {
                Disc.save(
                    this,
                    Disc.Picked(uri, name, size, check.seekable, verified = true,
                        mode = if (check.seekable && persisted) Disc.Mode.IN_PLACE else Disc.Mode.COPY),
                )
                showMessage(
                    check.message + when {
                        !persisted -> "\nThe file picker did not allow keeping access: copy it into the app."
                        check.seekable -> "\nIt will be read in place (or copy it into the app's storage)."
                        else -> ""
                    },
                    good = true,
                )
            }
            check.code == "not_seekable" -> {
                // Only a copy can be checked; the copy is checked before it is used.
                Disc.save(this, Disc.Picked(uri, name, size, seekable = false, verified = false, mode = Disc.Mode.COPY))
                showMessage(check.message)
            }
            else -> {
                runCatching {
                    contentResolver.releasePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
                showMessage(
                    "$name: ${check.message}" +
                        if (notIso && check.code == "not_iso") "\n(It does not have the .iso extension either.)" else "",
                )
            }
        }
        refresh()
    }

    // --- Copying into app storage ---------------------------------------------------------

    private fun startCopy() {
        val picked = Disc.load(this) ?: return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            // Only for the progress notification; the copy runs either way.
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_NOTIFY)
        }
        val size = if (picked.size > 0) picked.size else Disc.describe(this, picked.uri).second
        DiscCopier.start(this, picked.uri, size)?.let { showMessage(it) } ?: showMessage(null)
        refresh()
    }

    private fun onCopyState(s: DiscCopier.State) {
        when (s) {
            is DiscCopier.State.Running -> {
                val frac = if (s.total > 0) (s.done * 1000 / s.total).toInt() else -1
                showProgress(frac, "Copying into app storage: %.2f of %.2f GB".format(s.done / 1e9, s.total / 1e9))
            }
            is DiscCopier.State.Finished -> {
                showProgress(null, null)
                showMessage(s.message, good = s.ok)
            }
            DiscCopier.State.Idle -> {}
        }
        if (::status.isInitialized) refresh()
    }

    private fun deleteCopy() {
        Disc.copyFile(this)?.delete()
        Disc.setMode(this, Disc.Mode.IN_PLACE)
        showMessage("The copy was deleted; the disc is read in place again.", good = true)
        refresh()
    }

    // --- Saves ------------------------------------------------------------------------------

    private fun exportSaves() {
        if (!SaveTransfer.card(this).isFile) {
            showMessage("There is no memory card yet: play and save first.")
            return
        }
        val i = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "application/octet-stream"
            putExtra(Intent.EXTRA_TITLE, SaveTransfer.CARD_NAME)
        }
        @Suppress("DEPRECATION")
        startActivityForResult(i, REQ_EXPORT)
    }

    private fun importSaves() {
        if (gameRunning()) {
            showMessage("Quit the game first (remove it from Recents): it would overwrite the imported card.")
            return
        }
        val i = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
        }
        @Suppress("DEPRECATION")
        startActivityForResult(i, REQ_IMPORT)
    }

    @Deprecated("Activity result API without AndroidX")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        val uri = data?.data
        if (resultCode != RESULT_OK || uri == null) return
        when (requestCode) {
            REQ_DISC -> onDiscPicked(uri)
            REQ_EXPORT, REQ_IMPORT -> Thread({
                val result = runCatching {
                    if (requestCode == REQ_EXPORT) SaveTransfer.export(this, uri) else SaveTransfer.import(this, uri)
                }
                runOnUiThread {
                    result.fold(
                        { showMessage(it, good = it.startsWith("Memory card")) },
                        { showMessage("Failed: ${it.message}") },
                    )
                }
            }, "saves").start()
        }
    }

    // --- Play -------------------------------------------------------------------------------

    /** Start the game, or bring the running one forward (SsxActivity is singleTask). */
    private fun startGame() {
        // Packs copied in over USB since the packs screen was last open.
        TexturePacks.sync(this)
        val i = Intent(this, SsxActivity::class.java)
        (source() as? Source.InPlace)?.let { i.putExtra(GameHost.EXTRA_DISC_URI, it.disc.uri.toString()) }
        startActivity(i)
    }

    // --- Views ------------------------------------------------------------------------------

    private fun showProgress(fraction: Int?, text: String?) {
        if (!::progress.isInitialized) return
        if (fraction == null) {
            progress.visibility = View.GONE
            progressText.visibility = View.GONE
            return
        }
        progress.visibility = View.VISIBLE
        progress.isIndeterminate = fraction < 0
        if (fraction >= 0) progress.progress = fraction
        progressText.visibility = View.VISIBLE
        progressText.text = text
    }

    private fun showMessage(text: String?, good: Boolean = false) {
        if (!::message.isInitialized) return
        message.visibility = if (text == null) View.GONE else View.VISIBLE
        message.text = text
        message.setTextColor(if (good) Color.rgb(0xA5, 0xD6, 0xA7) else Color.rgb(0xFF, 0xCC, 0x80))
    }

    private fun row() = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        setPadding(0, dp(8), 0, 0)
    }

    private fun button(text: String, onClick: () -> Unit) = Button(this).apply {
        this.text = text
        isAllCaps = false
        setOnClickListener { onClick() }
    }

    private fun label(s: String, sp: Float, color: Int, bold: Boolean = false) = TextView(this).apply {
        text = s
        setTextColor(color)
        setTextSize(TypedValue.COMPLEX_UNIT_SP, sp)
        if (bold) typeface = Typeface.DEFAULT_BOLD
    }

    private fun dp(v: Int) =
        TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), resources.displayMetrics).toInt()

    private fun gb(bytes: Long) = "%.2f GB".format(bytes / 1e9)

    companion object {
        const val ISO_NAME = "SSX 3 (USA).iso"
        /** Development copies (the headless runner's), read when readable. */
        val DEV_ISOS = listOf("/data/local/tmp/ssx3/$ISO_NAME", "/data/local/tmp/ssx3/ssx3.iso")
        const val EXTRA_PLAY = "play"
        private const val REQ_DISC = 1
        private const val REQ_EXPORT = 2
        private const val REQ_IMPORT = 3
        private const val REQ_NOTIFY = 4
    }
}
