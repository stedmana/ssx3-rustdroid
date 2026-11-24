package io.github.stedmana.ssx3rustdroid

import android.app.Activity
import android.app.ActivityManager
import android.app.AlertDialog
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.util.TypedValue
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView

/**
 * The GPU driver screen: the system driver and the installed custom Vulkan drivers
 * (Mesa Turnip builds), which one the game uses, downloads from the driver projects'
 * GitHub releases, import of a package from a file, delete. [DriverStore] does the work;
 * the game loads the choice when it starts (`vkdriver.rs`).
 */
class DriverActivity : Activity() {
    private lateinit var list: LinearLayout
    private lateinit var remoteBox: LinearLayout
    private lateinit var message: TextView
    private lateinit var progress: ProgressBar
    private lateinit var progressText: TextView
    private var listing: DriverStore.Listing? = null
    /** Sources whose whole list is shown (the others show their first [SHORT]). */
    private val expanded = HashSet<String>()
    private var fetching = false
    /** The download running (its remote id), if any. */
    private var downloading: String? = null
    @Volatile private var cancel = false
    private val generation by lazy { DriverStore.adrenoGeneration() }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pad = dp(20)
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }
        column.addView(text(getString(R.string.gpu_driver), 28f, Color.WHITE, bold = true))
        column.addView(
            text(
                "The Vulkan driver the game draws with. The system driver is the phone's own; a custom driver " +
                    "(Mesa Turnip, for Adreno GPUs) is loaded from the app's storage when the game starts. " +
                    "If the game does not start with it, the next start uses the system driver again.\n" +
                    "GPU: ${DriverStore.gpuModel()}" +
                    (if (gameRunning()) "\nThe game is running: a change applies when it is started again." else ""),
                14f, GREY,
            ).apply { setPadding(0, dp(4), 0, dp(8)) },
        )
        message = text("", 15f, AMBER).apply { visibility = View.GONE; setTextIsSelectable(true) }
        column.addView(message)
        progress = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 1000
            visibility = View.GONE
        }
        column.addView(progress, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(12)))
        progressText = text("", 14f, GREY).apply { visibility = View.GONE }
        column.addView(progressText)
        column.addView(heading("Installed"))
        list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        column.addView(list)
        val buttons = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; setPadding(0, dp(12), 0, 0) }
        buttons.addView(button(getString(R.string.download_driver)) { fetch() })
        buttons.addView(button(getString(R.string.import_driver)) { pickFile() })
        column.addView(buttons)
        remoteBox = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        column.addView(remoteBox)
        column.addView(
            text(
                "Drivers are downloaded from GitHub (the only use of the network in this app) into " +
                    "${DriverStore.root(this).path}. Mesa is MIT-licensed; each package is its author's build.",
                12f, DIM,
            ).apply { setPadding(0, dp(20), 0, 0) },
        )
        setContentView(ScrollView(this).apply { addView(column) })
    }

    override fun onResume() {
        super.onResume()
        DriverStore.checkCrash(this, gameRunning())?.let { showMessage(it) }
        DriverStore.takeNotice(this)?.let { showMessage(it) }
        renderInstalled()
    }

    override fun onDestroy() {
        cancel = true
        super.onDestroy()
    }

    // --- Installed ------------------------------------------------------------------------

    private fun renderInstalled() {
        list.removeAllViews()
        val installed = DriverStore.list(this)
        val chosen = DriverStore.selected(this)?.takeIf { id -> installed.any { it.id == id } }
        list.addView(
            row(
                "System driver",
                "The phone's own Vulkan driver (default).",
                chosen == null, null,
                onUse = { DriverStore.select(this, null); renderInstalled() },
                onDelete = null,
            ),
        )
        for (d in installed) {
            val details = buildString {
                append(listOf(d.version, d.vendor, d.author).filter { it.isNotEmpty() }.distinct().joinToString(" · "))
                append("\n").append(DriverStore.mb(d.sizeBytes)).append(" · ").append(d.library)
                if (d.source.isNotEmpty()) append(" · from ").append(d.source)
                if (d.description.isNotEmpty()) append("\n").append(d.description)
            }
            list.addView(
                row(
                    d.name, details, chosen == d.id, d.failed,
                    onUse = { DriverStore.select(this, d.id); showMessage("“${d.name}” is used from the next game start.", good = true); renderInstalled() },
                    onDelete = { confirmDelete(d) },
                ),
            )
        }
        listing?.let { renderRemote(it) }
    }

    private fun confirmDelete(d: DriverStore.Installed) {
        AlertDialog.Builder(this)
            .setTitle("Delete “${d.name}”?")
            .setMessage("${DriverStore.mb(d.sizeBytes)} in ${d.dir.path}")
            .setPositiveButton("Delete") { _, _ ->
                DriverStore.delete(this, d)
                renderInstalled()
            }
            .setNegativeButton(getString(R.string.cancel), null)
            .show()
    }

    // --- Downloads ------------------------------------------------------------------------

    private fun fetch() {
        if (fetching) return
        fetching = true
        showProgress(-1, "Asking GitHub for the driver releases…")
        Thread({
            val l = DriverStore.fetch(this)
            runOnUiThread {
                fetching = false
                showProgress(null, null)
                listing = l
                if (l.drivers.isEmpty()) {
                    showMessage("No driver list: " + l.problems.joinToString("; ").ifEmpty { "nothing found" })
                } else if (l.problems.isNotEmpty()) {
                    showMessage(l.problems.joinToString("\n"))
                }
                renderRemote(l)
            }
        }, "driver-list").start()
    }

    private fun renderRemote(l: DriverStore.Listing) {
        remoteBox.removeAllViews()
        remoteBox.addView(heading("Available"))
        remoteBox.addView(
            text(
                "Newest first. " +
                    (generation?.let { "This phone has an Adreno ${it}xx: builds that name another generation are flagged. " } ?: "") +
                    "Qualcomm packages are the vendor's own driver in adrenotools form (not Turnip).",
                13f, GREY,
            ),
        )
        val installed = DriverStore.list(this).map { it.id }.toSet()
        for (src in DriverStore.SOURCES) {
            val items = l.drivers.filter { it.source == src }
            remoteBox.addView(text(src.label, 17f, Color.WHITE, bold = true).apply { setPadding(0, dp(14), 0, 0) })
            remoteBox.addView(text(src.note + "  github.com/${src.repo}", 12f, DIM))
            if (items.isEmpty()) remoteBox.addView(text("(nothing listed)", 13f, DIM))
            val all = src.repo in expanded
            for (r in if (all) items else items.take(SHORT)) remoteBox.addView(remoteRow(r, r.id in installed))
            if (!all && items.size > SHORT) {
                remoteBox.addView(button("More from ${src.label.substringBefore(" ·")} (${items.size - SHORT})…") {
                    expanded += src.repo
                    renderRemote(l)
                })
            }
        }
    }

    private fun remoteRow(r: DriverStore.Remote, installed: Boolean): View {
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(6), 0, dp(2))
        }
        val flags = buildList {
            if (r.qualcomm) add("Qualcomm driver")
            when {
                r.forGeneration == null -> {}
                generation != null && r.forGeneration != generation -> add("for Adreno ${r.forGeneration}xx, not this GPU")
                else -> add("Adreno ${r.forGeneration}xx")
            }
        }
        val info = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        info.addView(text(r.asset, 15f, if (flags.any { "not this" in it }) DIM else Color.WHITE))
        info.addView(
            text(
                "${r.release} · ${r.published} · ${DriverStore.mb(r.sizeBytes)}" +
                    (if (flags.isEmpty()) "" else "\n" + flags.joinToString(" · ")),
                12f, if (flags.any { "not this" in it }) AMBER else GREY,
            ),
        )
        box.addView(info, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        val b = button(if (installed) "Reinstall" else "Download") { download(r) }
        b.isEnabled = downloading == null
        box.addView(b)
        return box
    }

    private fun download(r: DriverStore.Remote) {
        if (downloading != null) return
        downloading = r.id
        cancel = false
        showMessage(null)
        showProgress(-1, "Downloading ${r.asset}…")
        listing?.let { renderRemote(it) }
        Thread({
            val result = runCatching {
                DriverStore.download(this, r, { done, total ->
                    runOnUiThread {
                        showProgress(
                            if (total > 0) (done * 1000 / total).toInt() else -1,
                            "Downloading ${r.asset}: ${DriverStore.mb(done)}" + (if (total > 0) " of ${DriverStore.mb(total)}" else ""),
                        )
                    }
                }, { cancel })
            }
            runOnUiThread {
                downloading = null
                showProgress(null, null)
                result.fold(
                    { showMessage("Installed “${it.name}”. Tap Use to play with it.", good = true) },
                    { showMessage("${r.asset}: ${it.message ?: it.javaClass.simpleName}") },
                )
                renderInstalled()
            }
        }, "driver-download").start()
    }

    // --- Import ---------------------------------------------------------------------------

    private fun pickFile() {
        val i = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
            putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream"))
        }
        @Suppress("DEPRECATION")
        startActivityForResult(i, REQ_IMPORT)
    }

    @Deprecated("Activity result API without AndroidX")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        val uri = data?.data
        if (requestCode != REQ_IMPORT || resultCode != RESULT_OK || uri == null) return
        showProgress(-1, "Checking the package…")
        Thread({
            val result = runCatching { DriverStore.import(this, uri) }
            runOnUiThread {
                showProgress(null, null)
                result.fold(
                    { showMessage("Installed “${it.name}”. Tap Use to play with it.", good = true) },
                    { showMessage("Not installed: ${it.message ?: it.javaClass.simpleName}") },
                )
                renderInstalled()
            }
        }, "driver-import").start()
    }

    // --- Views ----------------------------------------------------------------------------

    private fun row(
        title: String,
        details: String,
        chosen: Boolean,
        failed: String?,
        onUse: () -> Unit,
        onDelete: (() -> Unit)?,
    ): View {
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(8), 0, dp(4))
        }
        val info = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        info.addView(text((if (chosen) "● " else "○ ") + title, 17f, if (chosen) ACCENT else Color.WHITE, bold = chosen))
        info.addView(text(details, 13f, GREY))
        if (chosen) info.addView(text("Used at the next game start", 13f, ACCENT))
        failed?.let { info.addView(text("Failed the last time it was used: $it", 13f, AMBER)) }
        box.addView(info, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        if (!chosen) box.addView(button("Use") { onUse() })
        onDelete?.let { d -> box.addView(button("Delete") { d() }) }
        return box
    }

    private fun showProgress(fraction: Int?, text: String?) {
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
        message.visibility = if (text == null) View.GONE else View.VISIBLE
        message.text = text
        message.setTextColor(if (good) GREEN else AMBER)
    }

    private fun gameRunning(): Boolean {
        val am = getSystemService(ActivityManager::class.java) ?: return false
        return am.runningAppProcesses.orEmpty().any { it.processName == "$packageName:game" }
    }

    private fun heading(s: String) = text(s, 20f, ACCENT, bold = true).apply { setPadding(0, dp(20), 0, dp(4)) }

    private fun button(text: String, onClick: () -> Unit) = Button(this).apply {
        this.text = text
        isAllCaps = false
        setOnClickListener { onClick() }
    }

    private fun text(s: String, sp: Float, color: Int, bold: Boolean = false) = TextView(this).apply {
        text = s
        setTextColor(color)
        setTextSize(TypedValue.COMPLEX_UNIT_SP, sp)
        if (bold) typeface = Typeface.DEFAULT_BOLD
    }

    private fun dp(v: Int) =
        TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), resources.displayMetrics).toInt()

    companion object {
        private const val REQ_IMPORT = 1
        /** Packages listed per source before "More…". */
        private const val SHORT = 4
        private val ACCENT = Color.rgb(0x4F, 0xC3, 0xF7)
        private val GREY = Color.rgb(0x9A, 0xA8, 0xB4)
        private val DIM = Color.rgb(0x70, 0x80, 0x8C)
        private val AMBER = Color.rgb(0xFF, 0xCC, 0x80)
        private val GREEN = Color.rgb(0xA5, 0xD6, 0xA7)
    }
}
