package io.github.stedmana.ssx3rustdroid

import android.app.Activity
import android.app.ActivityManager
import android.app.AlertDialog
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.TypedValue
import android.view.View
import android.widget.AdapterView
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.CheckBox
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.Spinner
import android.widget.TextView

/**
 * The texture packs screen ([TexturePacks]): import a pack from a zip or a
 * folder (PCSX2 or ssx3-decomp format, detected by the file names), turn
 * packs on and off, order them (the first wins where two replace the same
 * texture), delete them; the pack options and texture dumping for pack
 * authors. Every change is written to `settings.cfg` at once and applies at
 * the next game start.
 */
class TexturePacksActivity : Activity() {
    private lateinit var list: LinearLayout
    private lateinit var message: TextView
    private lateinit var progress: ProgressBar
    private lateinit var progressText: TextView
    private lateinit var cancel: Button
    private lateinit var importZip: Button
    private lateinit var importFolder: Button
    private lateinit var dumpInfo: TextView
    private val ui = Handler(Looper.getMainLooper())

    private val jobListener: (Job.State) -> Unit = { ui.post { onJob(it) } }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pad = dp(20)
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }
        column.addView(text(getString(R.string.texture_packs), 28f, Color.WHITE, bold = true))
        column.addView(
            text(
                if (gameRunning()) {
                    "The game is running: changes apply when it is started again (remove it from Recents to quit it)."
                } else {
                    "HD texture packs made for SSX 3 on the PS2 in PCSX2 (SLUS-20772), or for ssx3-decomp. " +
                        "Changes apply when the game starts."
                },
                14f, Color.rgb(0x9A, 0xA8, 0xB4),
            ).apply { setPadding(0, dp(4), 0, dp(8)) },
        )
        column.addView(CheckBox(this).apply {
            text = "Use texture packs"
            setTextColor(Color.WHITE)
            isChecked = TexturePacks.enabled(this@TexturePacksActivity)
            setOnCheckedChangeListener { _, on -> TexturePacks.setEnabled(this@TexturePacksActivity, on) }
        })
        val buttons = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        importZip = button("Import zip…") { pickZip() }
        importFolder = button("Import folder…") { pickFolder() }
        buttons.addView(importZip)
        buttons.addView(importFolder)
        column.addView(buttons)
        progress = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            isIndeterminate = true
            visibility = View.GONE
        }
        column.addView(progress, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(12)))
        progressText = text("", 14f, Color.rgb(0x9A, 0xA8, 0xB4)).apply { visibility = View.GONE }
        column.addView(progressText)
        cancel = button(getString(R.string.cancel)) { Job.cancel() }.apply { visibility = View.GONE }
        column.addView(cancel)
        message = text("", 15f, Color.rgb(0xFF, 0xCC, 0x80)).apply {
            setPadding(0, dp(8), 0, dp(8))
            visibility = View.GONE
        }
        column.addView(message)

        column.addView(section("Installed packs"))
        column.addView(text("Higher in the list wins where two packs replace the same texture.", 13f, Color.rgb(0x9A, 0xA8, 0xB4)))
        list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        column.addView(list)

        column.addView(section("Options"))
        column.addView(
            choice(
                "SSX3_TEX_REPLACE_MAX", "Largest texture size",
                "Bigger replacements are scaled down when loaded (less memory, faster loading).",
                listOf("" to "Any", "2048" to "2048 pixels", "1024" to "1024 pixels", "512" to "512 pixels"),
            ),
        )
        column.addView(
            choice(
                "SSX3_TEX_REPLACE_ASYNC", "Loading",
                "In the background: the original texture shows for a moment while its replacement loads. " +
                    "Right away: no pop-in, but the game can stutter when a texture is first shown.",
                listOf("" to "In the background", "0" to "Right away"),
            ),
        )

        column.addView(section("For pack authors"))
        val dumpDir = TexturePacks.dumpDir(this)
        column.addView(
            choice(
                "SSX3_TEX_DUMP_NAMES", "Dump textures",
                "Save every texture the game shows, once, as a PNG file to edit and put in a pack. " +
                    "PCSX2 names make packs that also work in PCSX2 (alpha as on the PS2: 128 = opaque); " +
                    "ssx3 names double the alpha (255 = opaque).",
                listOf("" to "Off", "ssx3" to "On, ssx3 names", "pcsx2" to "On, PCSX2 names", "both" to "On, both names"),
            ) { value ->
                val dir = dumpDir?.path
                SettingsFile.write(
                    this,
                    mapOf(
                        "SSX3_TEX_DUMP" to if (value.isEmpty() || dir == null) null else dir,
                        "SSX3_TEX_DUMP_NAMES" to value.ifEmpty { null }.takeIf { it != "ssx3" },
                    ),
                )
                refreshDump()
            },
        )
        dumpInfo = text("", 13f, Color.rgb(0x9A, 0xA8, 0xB4)).apply { setTextIsSelectable(true) }
        column.addView(dumpInfo)
        column.addView(button("Delete the dumped textures") {
            confirm("Delete all dumped textures?") {
                Job.start("Deleting the dumps…") { dumpDir?.deleteRecursively(); "The dumps were deleted." }
            }
        })
        column.addView(
            text(
                "Packs are stored in ${TexturePacks.packsDir(this)?.path ?: "the app's files folder"} " +
                    "(one folder each; packs copied there over USB show up here too).",
                12f, Color.rgb(0x70, 0x80, 0x8C),
            ).apply {
                setPadding(0, dp(16), 0, 0)
                setTextIsSelectable(true)
            },
        )
        setContentView(ScrollView(this).apply { addView(column) })
    }

    override fun onResume() {
        super.onResume()
        Job.addListener(jobListener)
        if (!Job.running) TexturePacks.cleanUp(this)
        TexturePacks.sync(this)
        refresh()
        refreshDump()
    }

    override fun onPause() {
        Job.removeListener(jobListener)
        super.onPause()
    }

    // --- The list --------------------------------------------------------------------------

    private fun refresh() {
        list.removeAllViews()
        val packs = TexturePacks.list(this)
        if (packs.isEmpty()) {
            list.addView(text("No packs yet. Import a zip or a folder.", 15f, Color.rgb(0xDD, 0xE6, 0xEE)).apply {
                setPadding(0, dp(8), 0, 0)
            })
        }
        val busy = Job.running
        for ((i, p) in packs.withIndex()) {
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(0, dp(10), 0, dp(4))
            }
            val head = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            head.addView(CheckBox(this).apply {
                isChecked = p.enabled
                isEnabled = !busy
                contentDescription = "Use ${p.title}"
                setOnCheckedChangeListener { _, on -> TexturePacks.setPackEnabled(this@TexturePacksActivity, p.id, on) }
            })
            head.addView(text("${i + 1}. ${p.title}", 17f, Color.WHITE, bold = true))
            row.addView(head)
            val stats = text("Counting…", 13f, Color.rgb(0x9A, 0xA8, 0xB4))
            row.addView(stats)
            Thread({
                val s = TexturePacks.stats(p.dir).describe()
                ui.post { stats.text = s }
            }, "texpack-stats").start()
            val actions = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            actions.addView(button("Up") { TexturePacks.move(this, p.id, -1); refresh() }.apply { isEnabled = i > 0 && !busy })
            actions.addView(button("Down") { TexturePacks.move(this, p.id, 1); refresh() }.apply {
                isEnabled = i < packs.size - 1 && !busy
            })
            actions.addView(button("Delete") {
                confirm("Delete ${p.title}?") {
                    Job.start("Deleting ${p.title}…") { TexturePacks.delete(applicationContext, p.id); "${p.title} was deleted." }
                }
            }.apply { isEnabled = !busy })
            row.addView(actions)
            list.addView(row)
        }
    }

    private fun refreshDump() {
        val dir = TexturePacks.dumpDir(this)
        val on = SettingsFile.read(this)["SSX3_TEX_DUMP"].orEmpty().let { it.isNotEmpty() && it != "0" }
        val n = dir?.listFiles()?.size ?: 0
        dumpInfo.text = (if (on) "Dumping is on: start the game and play; " else "") +
            "$n files in ${dir?.path ?: "-"}"
    }

    // --- Import --------------------------------------------------------------------------

    private fun pickZip() {
        val i = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
            putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream"))
        }
        @Suppress("DEPRECATION")
        startActivityForResult(i, REQ_ZIP)
    }

    private fun pickFolder() {
        @Suppress("DEPRECATION")
        startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), REQ_FOLDER)
    }

    @Deprecated("Activity result API without AndroidX")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        val uri: Uri = data?.data ?: return
        if (resultCode != RESULT_OK) return
        val app = applicationContext
        when (requestCode) {
            REQ_ZIP -> Job.start("Importing…") { TexturePacks.importZip(app, uri, Job.progress) }
            REQ_FOLDER -> Job.start("Importing…") { TexturePacks.importFolder(app, uri, Job.progress) }
        }
    }

    private fun onJob(s: Job.State) {
        val running = s is Job.State.Running
        progress.visibility = if (running) View.VISIBLE else View.GONE
        progressText.visibility = if (running) View.VISIBLE else View.GONE
        cancel.visibility = if (running && s is Job.State.Running && s.cancellable) View.VISIBLE else View.GONE
        importZip.isEnabled = !running
        importFolder.isEnabled = !running
        when (s) {
            is Job.State.Running -> progressText.text = s.text
            is Job.State.Done -> {
                showMessage(s.message, good = !s.message.contains("fail", true) && !s.message.startsWith("No"))
                Job.clear()
                refresh()
                refreshDump()
            }
            Job.State.Idle -> {}
        }
    }

    /** The background job (import or delete): one at a time, survives the screen being recreated. */
    object Job {
        sealed interface State {
            data object Idle : State
            data class Running(val text: String, val cancellable: Boolean) : State
            data class Done(val message: String) : State
        }

        @Volatile var running = false
            private set
        @Volatile private var cancelled = false
        private var state: State = State.Idle
        private val listeners = mutableListOf<(State) -> Unit>()
        private var lastPost = 0L

        @Synchronized fun addListener(l: (State) -> Unit) { listeners += l; l(state) }
        @Synchronized fun removeListener(l: (State) -> Unit) { listeners -= l }
        @Synchronized private fun publish(s: State) { state = s; listeners.toList().forEach { it(s) } }
        @Synchronized fun clear() { if (state is State.Done) state = State.Idle }
        fun cancel() { cancelled = true }

        val progress = TexturePacks.Progress { files, bytes, current ->
            val now = System.nanoTime()
            if (now - lastPost > 100_000_000) {
                lastPost = now
                publish(State.Running("$files files, %.1f MB: %s".format(bytes / 1e6, current.substringAfterLast('/')), true))
            }
            !cancelled
        }

        fun start(text: String, body: () -> String) {
            if (running) return
            running = true
            cancelled = false
            publish(State.Running(text, false))
            Thread({
                val msg = runCatching(body).getOrElse { "Failed: ${it.message}" }
                running = false
                publish(State.Done(msg))
            }, "texpack-job").start()
        }
    }

    // --- Views ---------------------------------------------------------------------------

    private fun choice(
        key: String, label: String, help: String, choices: List<Pair<String, String>>,
        onChange: ((String) -> Unit)? = null,
    ): View {
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, dp(10), 0, dp(4))
            addView(text(label, 17f, Color.WHITE))
            addView(text(help, 13f, Color.rgb(0x9A, 0xA8, 0xB4)))
        }
        val values = SettingsFile.read(this)
        val current = values[key].orEmpty().let {
            // Dumping is on when SSX3_TEX_DUMP is set; ssx3 names are the default.
            if (key == "SSX3_TEX_DUMP_NAMES") {
                val dump = values["SSX3_TEX_DUMP"].orEmpty()
                if (dump.isEmpty() || dump == "0") "" else it.ifEmpty { "ssx3" }
            } else {
                it
            }
        }
        val spinner = Spinner(this)
        spinner.adapter = ArrayAdapter(this, android.R.layout.simple_spinner_item, choices.map { it.second }).apply {
            setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item)
        }
        spinner.setSelection(choices.indexOfFirst { it.first == current }.coerceAtLeast(0), false)
        spinner.onItemSelectedListener = object : AdapterView.OnItemSelectedListener {
            override fun onItemSelected(parent: AdapterView<*>?, view: View?, position: Int, id: Long) {
                val v = choices[position].first
                runCatching {
                    if (onChange != null) {
                        onChange(v)
                    } else if (SettingsFile.read(this@TexturePacksActivity)[key].orEmpty() != v) {
                        SettingsFile.write(this@TexturePacksActivity, mapOf(key to v.ifEmpty { null }))
                    }
                }.onFailure { showMessage("Cannot save the settings: ${it.message}") }
            }

            override fun onNothingSelected(parent: AdapterView<*>?) {}
        }
        box.addView(spinner)
        return box
    }

    private fun confirm(question: String, yes: () -> Unit) {
        AlertDialog.Builder(this)
            .setMessage(question)
            .setPositiveButton("Delete") { _, _ -> yes() }
            .setNegativeButton(getString(R.string.cancel), null)
            .show()
    }

    private fun showMessage(text: String?, good: Boolean = false) {
        message.visibility = if (text == null) View.GONE else View.VISIBLE
        message.text = text
        message.setTextColor(if (good) Color.rgb(0xA5, 0xD6, 0xA7) else Color.rgb(0xFF, 0xCC, 0x80))
    }

    private fun gameRunning(): Boolean {
        val am = getSystemService(ActivityManager::class.java) ?: return false
        return am.runningAppProcesses.orEmpty().any { it.processName == "$packageName:game" }
    }

    private fun section(title: String) = text(title, 20f, Color.rgb(0x4F, 0xC3, 0xF7), bold = true).apply {
        setPadding(0, dp(20), 0, dp(4))
    }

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
        private const val REQ_ZIP = 1
        private const val REQ_FOLDER = 2
    }
}
