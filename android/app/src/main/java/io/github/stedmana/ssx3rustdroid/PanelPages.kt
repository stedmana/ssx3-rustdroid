package io.github.stedmana.ssx3rustdroid

import android.app.AlertDialog
import android.content.Intent
import android.net.Uri
import android.text.InputType
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast

/** The pages of the in-game [SidePanel], one level under the home page. */


/** A bordered text field in the panel's style. */
private fun field(page: PanelPage, hint: String, value: String): EditText = EditText(page.ctx).apply {
    setText(value)
    this.hint = hint
    setSingleLine()
    inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
    imeOptions = EditorInfo.IME_ACTION_DONE
    setTextColor(Ui.TEXT)
    setHintTextColor(Ui.DIM)
    textSize = 14f
    setPadding(Ui.dp(context, 12), Ui.dp(context, 10), Ui.dp(context, 12), Ui.dp(context, 10))
    background = Ui.round(context, Ui.SURFACE, 10, Ui.LINE, 1)
}


// --- Home ---------------------------------------------------------------------------------------

class HomePage(panel: SidePanel) : PanelPage(panel) {
    override val title = "Menu"

    override fun build(): View {
        val c = ctx
        val v = SettingsFile.read(c)
        val col = Ui.vbox(c)
        col.addView(
            Ui.button(c, "▶   Back to game", Ui.Kind.PRIMARY) { panel.close() }.apply { textSize = 15.5f },
            Ui.lpTop(c, 6),
        )
        fun item(glyph: String, name: String, sub: String, page: () -> PanelPage) {
            col.addView(
                Ui.row(c, name, sub, trailing = Ui.text(c, "›", 20f, Ui.MUTE), leading = Ui.icon(c, glyph)) {
                    panel.push(page())
                },
                Ui.lpTop(c, 8),
            )
        }
        col.addView(Ui.space(c, 6))
        val fr = if (SettingsFile.frameRate(v) >= 120) "120 fps" else "60 fps"
        val res = v["SSX3_RESOLUTION"]?.takeIf { it.isNotEmpty() }?.let { "$it%" } ?: "100%"
        item("▣", "Graphics and display", "$fr · $res") { SettingsPage(panel, "Graphics and display", listOf("Display" to SettingsSchema.display, "Modern graphics" to SettingsSchema.modern)) }
        item("◈", "Game", "Intro movies, second player, catch-up") { SettingsPage(panel, "Game", listOf("Game" to SettingsSchema.game)) }
        item("◉", "Controls and screens", "Touch pad, second screen, race map") { SettingsPage(panel, "Controls and screens", listOf("Controls" to SettingsSchema.controls)) }
        item("⚙", "GPU driver", driverSummary()) { DriverPage(panel) }
        item("▦", "Texture packs", packsSummary()) { PacksPage(panel) }
        item("⬒", "Saves", "Export or import the memory card") { SavesPage(panel) }
        item("◎", "Disc", discSummary()) { DiscPage(panel) }
        item("♥︎","About and credits", "Thank you, Anders") { AboutPage(panel) }
        return col
    }

    private fun driverSummary(): String {
        val c = ctx
        val chosen = DriverStore.selected(c)?.let { id -> DriverStore.list(c).firstOrNull { it.id == id } }
        return (chosen?.name ?: "System driver") + " · " + DriverStore.gpuModel()
    }

    private fun packsSummary(): String {
        val c = ctx
        val packs = TexturePacks.list(c)
        if (!TexturePacks.enabled(c)) return "Off"
        if (packs.isEmpty()) return "None installed"
        return "${packs.count { it.enabled }} of ${packs.size} on"
    }

    private fun discSummary(): String {
        val c = ctx
        val picked = Disc.load(c)
        val copy = Disc.stored(c)
        return when {
            copy != null && picked?.mode != Disc.Mode.IN_PLACE -> "Stored in the app"
            picked != null -> "${picked.name} · in place"
            else -> "Found on this device"
        }
    }
}

// --- Settings -----------------------------------------------------------------------------------

/** A page of `settings.cfg` options, with tabs when there are several groups of them. */
class SettingsPage(
    panel: SidePanel,
    override val title: String,
    private val tabs: List<Pair<String, List<SettingsSchema.Group>>>,
) : PanelPage(panel) {
    private var tab = tabs.first().first

    override fun build(): View {
        val c = ctx
        val values = SettingsFile.read(c)
        val col = Ui.vbox(c)
        if (tabs.size > 1) {
            col.addView(
                Ui.segmented(c, tabs.map { it.first to it.first }, tab) { tab = it; panel.refresh() },
                Ui.lpTop(c, 4, -2),
            )
        }
        val groups = tabs.first { it.first == tab }.second
        for (g in groups) {
            g.title?.let { col.addView(Ui.section(c, it)) }
            g.note?.let { col.addView(Ui.text(c, it, 12.5f, Ui.MUTE).apply { setPadding(0, Ui.dp(c, 4), 0, Ui.dp(c, 4)) }) }
            for (row in g.rows) col.addView(control(row, values[row.key].orEmpty()))
        }
        col.addView(
            Ui.button(c, "Reset these to defaults", Ui.Kind.GHOST) {
                val keys = groups.flatMap { it.rows }.map { it.key }
                runCatching { SettingsFile.write(c, keys.associateWith { null }) }
                panel.updateBanner()
                panel.refresh()
            },
            Ui.lpTop(c, 22, -2),
        )
        col.addView(
            Ui.text(c, "Saved as you change them. The game reads them when it starts.", 12f, Ui.DIM).apply {
                setPadding(0, Ui.dp(c, 12), 0, 0)
            },
        )
        return col
    }

    private fun control(row: SettingsSchema.Row, current: String): View {
        val c = ctx
        row as SettingsSchema.Choice
        fun save(value: String) {
            runCatching { SettingsFile.write(c, mapOf(row.key to value.ifEmpty { null })) }
                .onFailure { Toast.makeText(c, "Cannot save the settings: ${it.message}", Toast.LENGTH_LONG).show() }
            panel.updateBanner()
        }
        val known = row.choices.any { it.first == current }
        val short = row.choices.size <= 3 && row.choices.sumOf { it.second.length } <= 26
        // An On/Off pair is a switch.
        val onOff = row.choices.size == 2 && row.choices.map { it.second }.toSet() == setOf("Off", "On")
        val widget: View = when {
            onOff && known -> {
                val onValue = row.choices.first { it.second == "On" }.first
                Ui.toggle(c, current == onValue) { on ->
                    save(row.choices.first { (it.second == "On") == on }.first)
                }
            }
            short && known -> Ui.segmented(c, row.choices, current) { save(it) }
            else -> Ui.dropdown(c, row.choices, current) { save(it) }
        }
        return Ui.setting(c, row.label, row.help, widget)
    }
}

// --- GPU driver ---------------------------------------------------------------------------------

class DriverPage(panel: SidePanel) : PanelPage(panel) {
    override val title = "GPU driver"

    private var listing: DriverStore.Listing? = null
    private val expanded = HashSet<String>()
    private var fetching = false
    private var downloading: String? = null
    @Volatile private var cancel = false
    private var progress: android.widget.ProgressBar? = null
    private var progressText: TextView? = null
    private var message: Pair<String, Boolean>? = null
    private var envField: EditText? = null
    private val generation by lazy { DriverStore.adrenoGeneration() }

    override fun onShown() {
        DriverStore.takeNotice(ctx)?.let { message = it to false }
    }

    override fun onLeave() {
        saveEnv()
    }

    override fun build(): View {
        val c = ctx
        val col = Ui.vbox(c)
        col.addView(
            Ui.text(
                c,
                "The Vulkan driver the game draws with. A custom driver (Mesa Turnip, for Adreno GPUs) is loaded when the " +
                    "game starts; if it fails, the next start uses the system driver again.",
                13f, Ui.MUTE,
            ).apply { setPadding(0, Ui.dp(c, 4), 0, Ui.dp(c, 6)) },
        )
        message?.let { (m, good) -> col.addView(Ui.note(c, m, good), Ui.lpTop(c, 6)) }
        progress = Ui.progress(c).apply { visibility = View.GONE }
        progressText = Ui.text(c, "", 12.5f, Ui.MUTE).apply { visibility = View.GONE }
        col.addView(progress, Ui.lpTop(c, 8).apply { height = Ui.dp(c, 8) })
        col.addView(progressText, Ui.lpTop(c, 4))
        if (downloading != null || fetching) showProgress(-1, if (fetching) "Asking GitHub for the driver releases…" else "Downloading…")

        col.addView(Ui.section(c, "Use"))
        val installed = DriverStore.list(c)
        val chosen = DriverStore.selected(c)?.takeIf { id -> installed.any { it.id == id } }
        col.addView(
            Ui.row(
                c, "System driver", "The phone's own Vulkan driver. Safest.  GPU: ${DriverStore.gpuModel()}",
                leading = Ui.radio(c, chosen == null), selected = chosen == null,
                trailing = if (chosen == null) Ui.tag(c, "default") else null,
            ) { select(null) },
            Ui.lpTop(c, 6),
        )
        for (d in installed) {
            val details = buildString {
                append(listOf(d.version, d.vendor, d.author).filter { it.isNotEmpty() }.distinct().joinToString(" · "))
                append("\n").append(DriverStore.mb(d.sizeBytes))
                if (d.source.isNotEmpty()) append(" · from ").append(d.source)
                if (d.id == DriverStore.RECOMMENDED.id) append("\nRecommended for an Adreno 7xx")
                d.failed?.let { append("\nFailed the last time it was used: ").append(it) }
            }
            col.addView(
                Ui.row(
                    c, d.name, details, leading = Ui.radio(c, chosen == d.id), selected = chosen == d.id,
                    trailing = Ui.button(c, "Delete", Ui.Kind.DANGER) { confirmDelete(d) }.apply { textSize = 12.5f },
                ) { select(d.id) },
                Ui.lpTop(c, 6),
            )
        }

        col.addView(Ui.section(c, "Get more"))
        // Recommended for the Adreno 7xx the app was tuned on (docs/m9-optimisation.md): a direct
        // download, so it does not wait for the release list.
        val rec = DriverStore.RECOMMENDED
        if ((generation == null || generation == rec.forGeneration) && installed.none { it.id == rec.id }) {
            col.addView(
                Ui.row(
                    c, "Turnip 27.0.0-R2 (StevenMXZ v39)",
                    "Recommended custom driver for an Adreno 7xx. On the AYN Thor it held the same smooth 60 fps as " +
                        "the system driver in the heavy part of a race, where another Turnip build stuttered.\n" +
                        DriverStore.mb(rec.sizeBytes),
                    trailing = Ui.button(c, "Download", Ui.Kind.PRIMARY) { download(rec) }
                        .apply { textSize = 12.5f }.also { Ui.setEnabledLook(it, downloading == null) },
                ),
                Ui.lpTop(c, 6),
            )
        }
        val buttons = Ui.hbox(c)
        buttons.addView(
            Ui.button(c, if (listing == null) "Browse downloads" else "Refresh list", Ui.Kind.PRIMARY) { fetch() }
                .also { Ui.setEnabledLook(it, !fetching && downloading == null) },
        )
        buttons.addView(
            Ui.button(c, "Import from file…") { pickFile() }.also { Ui.setEnabledLook(it, downloading == null) },
            LinearLayout.LayoutParams(-2, -2).apply { marginStart = Ui.dp(c, 10) },
        )
        col.addView(buttons, Ui.lpTop(c, 6))
        listing?.let { addRemote(col, it) }

        // The Mesa options only matter for a custom driver.
        if (chosen != null) {
            col.addView(Ui.section(c, "Advanced"))
            col.addView(
                Ui.text(
                    c,
                    "Mesa options for the custom driver: NAME=value pairs separated by spaces (FD_, TU_, IR3_ and MESA_ variables).",
                    12.5f, Ui.MUTE,
                ),
            )
            val edit = field(this, "(none)", SettingsFile.read(c)[SettingsSchema.DRIVER_ENV_KEY].orEmpty())
            edit.setOnEditorActionListener { _, _, _ -> saveEnv(); false }
            edit.setOnFocusChangeListener { _, focus -> if (!focus) saveEnv() }
            envField = edit
            col.addView(edit, Ui.lpTop(c, 8))
            val chips = Ui.hbox(c)
            for (preset in listOf("TU_DEBUG=sysmem", "TU_DEBUG=noubwc", "FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1")) {
                chips.addView(
                    Ui.button(c, "+ ${preset.substringBefore('=')}=…", Ui.Kind.GHOST) {
                        val cur = edit.text.toString().trim()
                        if (preset !in cur.split(" ")) edit.setText(if (cur.isEmpty()) preset else "$cur $preset")
                        saveEnv()
                    }.apply { textSize = 12f },
                    LinearLayout.LayoutParams(-2, -2).apply { marginEnd = Ui.dp(c, 6) },
                )
            }
            col.addView(chips, Ui.lpTop(c, 8))
        }
        col.addView(
            Ui.text(
                c,
                "Drivers are downloaded from GitHub (the only use of the network in this app). Mesa is MIT-licensed; " +
                    "each package is its author's build.",
                12f, Ui.DIM,
            ).apply { setPadding(0, Ui.dp(c, 18), 0, 0) },
        )
        return col
    }

    private fun saveEnv() {
        val f = envField ?: return
        val v = f.text.toString().trim()
        if (SettingsFile.read(ctx)[SettingsSchema.DRIVER_ENV_KEY].orEmpty() == v) return
        runCatching { SettingsFile.write(ctx, mapOf(SettingsSchema.DRIVER_ENV_KEY to v.ifEmpty { null })) }
        panel.updateBanner()
    }

    private fun select(id: String?) {
        saveEnv()
        DriverStore.select(ctx, id)
        message = if (id == null) null else "Used from the next game start." to true
        panel.updateBanner()
        panel.refresh()
    }

    private fun confirmDelete(d: DriverStore.Installed) {
        AlertDialog.Builder(ctx, R.style.Theme_Alert)
            .setTitle("Delete “${d.name}”?")
            .setMessage(DriverStore.mb(d.sizeBytes))
            .setPositiveButton("Delete") { _, _ ->
                DriverStore.delete(ctx, d)
                message = null
                panel.updateBanner()
                panel.refresh()
            }
            .setNegativeButton(android.R.string.cancel, null)
            .show()
    }

    private fun fetch() {
        if (fetching) return
        fetching = true
        message = null
        panel.refresh()
        Thread({
            val l = DriverStore.fetch(ctx)
            ctx.runOnUiThread {
                fetching = false
                listing = l
                message = when {
                    l.drivers.isEmpty() -> "No driver list: " + l.problems.joinToString("; ").ifEmpty { "nothing found" } to false
                    l.problems.isNotEmpty() -> l.problems.joinToString("\n") to false
                    else -> null
                }
                panel.refresh()
            }
        }, "driver-list").start()
    }

    private fun addRemote(col: LinearLayout, l: DriverStore.Listing) {
        val c = ctx
        col.addView(
            Ui.text(
                c,
                "Newest first. " +
                    (generation?.let { "This phone has an Adreno ${it}xx: builds for another generation are flagged. " } ?: "") +
                    "Qualcomm packages are the vendor's own driver (not Turnip).",
                12.5f, Ui.MUTE,
            ).apply { setPadding(0, Ui.dp(c, 12), 0, 0) },
        )
        val installedIds = DriverStore.list(c).map { it.id }.toSet()
        for (src in DriverStore.SOURCES) {
            val items = l.drivers.filter { it.source == src }
            col.addView(Ui.text(c, src.label, 14.5f, Ui.TEXT, bold = true).apply { setPadding(0, Ui.dp(c, 14), 0, 0) })
            col.addView(Ui.text(c, src.note, 12f, Ui.DIM))
            if (items.isEmpty()) col.addView(Ui.text(c, "(nothing listed)", 12.5f, Ui.DIM))
            val all = src.repo in expanded
            for (r in if (all) items else items.take(SHORT)) col.addView(remoteRow(r, r.id in installedIds), Ui.lpTop(c, 6))
            if (!all && items.size > SHORT) {
                col.addView(
                    Ui.button(c, "More from ${src.label.substringBefore(" ·")} (${items.size - SHORT})…", Ui.Kind.GHOST) {
                        expanded += src.repo
                        panel.refresh()
                    },
                    Ui.lpTop(c, 6, -2),
                )
            }
        }
    }

    private fun remoteRow(r: DriverStore.Remote, installed: Boolean): View {
        val c = ctx
        val flags = buildList {
            if (r.qualcomm) add("Qualcomm driver")
            when {
                r.forGeneration == null -> {}
                generation != null && r.forGeneration != generation -> add("for Adreno ${r.forGeneration}xx, not this GPU")
                else -> add("Adreno ${r.forGeneration}xx")
            }
        }
        val sub = "${r.release} · ${r.published} · ${DriverStore.mb(r.sizeBytes)}" +
            (if (flags.isEmpty()) "" else "\n" + flags.joinToString(" · "))
        val b = Ui.button(c, if (installed) "Reinstall" else "Download", if (installed) Ui.Kind.NORMAL else Ui.Kind.PRIMARY) { download(r) }
        b.textSize = 12.5f
        Ui.setEnabledLook(b, downloading == null)
        return Ui.row(c, r.asset, sub, trailing = b)
    }

    private fun download(r: DriverStore.Remote) {
        if (downloading != null) return
        downloading = r.id
        cancel = false
        message = null
        panel.refresh()
        Thread({
            val result = runCatching {
                DriverStore.download(ctx, r, { done, total ->
                    ctx.runOnUiThread {
                        showProgress(
                            if (total > 0) (done * 1000 / total).toInt() else -1,
                            "Downloading ${r.asset}: ${DriverStore.mb(done)}" + (if (total > 0) " of ${DriverStore.mb(total)}" else ""),
                        )
                    }
                }, { cancel })
            }
            ctx.runOnUiThread {
                downloading = null
                message = result.fold(
                    { "Installed “${it.name}”. Choose it under Use." to true },
                    { "${r.asset}: ${it.message ?: it.javaClass.simpleName}" to false },
                )
                panel.refresh()
            }
        }, "driver-download").start()
    }

    private fun pickFile() {
        val i = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
            putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream"))
        }
        @Suppress("DEPRECATION")
        ctx.startActivityForResult(i, REQ_IMPORT)
    }

    override fun onResult(requestCode: Int, resultCode: Int, data: Intent?) {
        val uri = data?.data
        if (requestCode != REQ_IMPORT || resultCode != android.app.Activity.RESULT_OK || uri == null) return
        showProgress(-1, "Checking the package…")
        Thread({
            val result = runCatching { DriverStore.import(ctx, uri) }
            ctx.runOnUiThread {
                message = result.fold(
                    { "Installed “${it.name}”. Choose it under Use." to true },
                    { "Not installed: ${it.message ?: it.javaClass.simpleName}" to false },
                )
                panel.refresh()
            }
        }, "driver-import").start()
    }

    private fun showProgress(fraction: Int, text: String) {
        val p = progress ?: return
        p.visibility = View.VISIBLE
        p.isIndeterminate = fraction < 0
        if (fraction >= 0) p.progress = fraction
        progressText?.visibility = View.VISIBLE
        progressText?.text = text
    }

    private companion object {
        const val REQ_IMPORT = 101
        const val SHORT = 4
    }
}

// --- Texture packs ------------------------------------------------------------------------------

/** The background job of the packs page (import or delete): one at a time, survives the page being rebuilt. */
object PackJob {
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

class PacksPage(panel: SidePanel) : PanelPage(panel) {
    override val title = "Texture packs"

    private var message: Pair<String, Boolean>? = null
    private var status: TextView? = null
    private var cancelBtn: View? = null
    private val ui = android.os.Handler(android.os.Looper.getMainLooper())
    private val listener: (PackJob.State) -> Unit = { s -> ui.post { onJob(s) } }

    override fun onShown() {
        TexturePacks.sync(ctx)
        PackJob.addListener(listener)
    }

    override fun onLeave() {
        PackJob.removeListener(listener)
    }

    override fun build(): View {
        val c = ctx
        val col = Ui.vbox(c)
        col.addView(
            Ui.text(
                c,
                "HD texture packs made for SSX 3 in PCSX2 (SLUS-20772), or for ssx3-decomp. Packs are files you add; none come with the app.",
                13f, Ui.MUTE,
            ).apply { setPadding(0, Ui.dp(c, 4), 0, Ui.dp(c, 4)) },
        )
        col.addView(
            Ui.setting(c, "Use texture packs", "", Ui.toggle(c, TexturePacks.enabled(c)) {
                TexturePacks.setEnabled(c, it)
                panel.updateBanner()
            }),
        )
        val buttons = Ui.hbox(c)
        val busy = PackJob.running
        buttons.addView(Ui.button(c, "Import zip…", Ui.Kind.PRIMARY) { pickZip() }.also { Ui.setEnabledLook(it, !busy) })
        buttons.addView(
            Ui.button(c, "Import folder…") { pickFolder() }.also { Ui.setEnabledLook(it, !busy) },
            LinearLayout.LayoutParams(-2, -2).apply { marginStart = Ui.dp(c, 10) },
        )
        col.addView(buttons, Ui.lpTop(c, 10))
        status = Ui.text(c, "", 12.5f, Ui.MUTE).apply { visibility = View.GONE }
        col.addView(status, Ui.lpTop(c, 8))
        cancelBtn = Ui.button(c, "Cancel", Ui.Kind.GHOST) { PackJob.cancel() }.apply { visibility = View.GONE }
        col.addView(cancelBtn, Ui.lpTop(c, 6, -2))
        message?.let { (m, good) -> col.addView(Ui.note(c, m, good), Ui.lpTop(c, 8)) }

        col.addView(Ui.section(c, "Installed"))
        col.addView(Ui.text(c, "Higher in the list wins where two packs replace the same texture.", 12.5f, Ui.MUTE))
        val packs = TexturePacks.list(c)
        if (packs.isEmpty()) col.addView(Ui.text(c, "No packs yet. Import a zip or a folder.", 14f, Ui.TEXT), Ui.lpTop(c, 8))
        for ((i, p) in packs.withIndex()) {
            val stats = Ui.text(c, "Counting…", 12.5f, Ui.MUTE)
            Thread({
                val s = TexturePacks.stats(p.dir).describe()
                ui.post { stats.text = s }
            }, "texpack-stats").start()
            val box = Ui.vbox(c).apply {
                setPadding(Ui.dp(c, 14), Ui.dp(c, 10), Ui.dp(c, 14), Ui.dp(c, 10))
                background = Ui.round(c, Ui.SURFACE, 12, Ui.LINE, 1)
            }
            val head = Ui.hbox(c)
            head.addView(Ui.text(c, "${i + 1}. ${p.title}", 15.5f, Ui.TEXT, bold = true), Ui.lp(0, -2, 1f))
            head.addView(Ui.toggle(c, p.enabled) { on ->
                TexturePacks.setPackEnabled(c, p.id, on)
                panel.updateBanner()
            }.also { it.isEnabled = !busy })
            box.addView(head)
            box.addView(stats)
            val actions = Ui.hbox(c)
            fun act(label: String, kind: Ui.Kind, enabled: Boolean, f: () -> Unit) {
                actions.addView(
                    Ui.button(c, label, kind) { f() }.apply { textSize = 12.5f }.also { Ui.setEnabledLook(it, enabled && !busy) },
                    LinearLayout.LayoutParams(-2, -2).apply { marginEnd = Ui.dp(c, 8) },
                )
            }
            act("Move up", Ui.Kind.NORMAL, i > 0) { TexturePacks.move(c, p.id, -1); panel.updateBanner(); panel.refresh() }
            act("Move down", Ui.Kind.NORMAL, i < packs.size - 1) { TexturePacks.move(c, p.id, 1); panel.updateBanner(); panel.refresh() }
            act("Delete", Ui.Kind.DANGER, true) {
                confirm("Delete ${p.title}?") {
                    val app = c.applicationContext
                    PackJob.start("Deleting ${p.title}…") { TexturePacks.delete(app, p.id); "${p.title} was deleted." }
                }
            }
            box.addView(actions, Ui.lpTop(c, 8))
            col.addView(box, Ui.lpTop(c, 8))
        }

        col.addView(Ui.section(c, "Options"))
        col.addView(
            choice(
                "SSX3_TEX_REPLACE_MAX", "Largest texture size",
                "Bigger replacements are scaled down when loaded (less memory, faster loading).",
                listOf("" to "Any", "2048" to "2048", "1024" to "1024", "512" to "512"),
            ),
        )
        col.addView(
            choice(
                "SSX3_TEX_REPLACE_ASYNC", "Loading",
                "In the background: the original shows for a moment while its replacement loads. Right away: no pop-in, " +
                    "but the game can stutter when a texture is first shown.",
                listOf("" to "Background", "0" to "Right away"),
            ),
        )

        col.addView(Ui.section(c, "For pack authors"))
        val dumpDir = TexturePacks.dumpDir(c)
        val dumpNote = Ui.text(c, dumpSummary(), 12.5f, Ui.MUTE).apply { setPadding(0, Ui.dp(c, 6), 0, 0) }
        col.addView(
            choice(
                "SSX3_TEX_DUMP_NAMES", "Dump textures",
                "Save every texture the game shows, once, as a PNG to edit and put in a pack. PCSX2 names make packs that " +
                    "also work in PCSX2; ssx3 names double the alpha (255 = opaque).",
                listOf("" to "Off", "ssx3" to "ssx3 names", "pcsx2" to "PCSX2 names", "both" to "Both"),
            ) { value ->
                val dir = dumpDir?.path
                SettingsFile.write(
                    c,
                    mapOf(
                        "SSX3_TEX_DUMP" to if (value.isEmpty() || dir == null) null else dir,
                        "SSX3_TEX_DUMP_NAMES" to value.ifEmpty { null }.takeIf { it != "ssx3" },
                    ),
                )
                dumpNote.text = dumpSummary()
            },
        )
        col.addView(dumpNote)
        col.addView(
            Ui.button(c, "Delete the dumped textures", Ui.Kind.DANGER) {
                confirm("Delete all dumped textures?") {
                    PackJob.start("Deleting the dumps…") { dumpDir?.deleteRecursively(); "The dumps were deleted." }
                }
            },
            Ui.lpTop(c, 8, -2),
        )
        col.addView(
            Ui.text(
                c, "Packs live in ${TexturePacks.packsDir(c)?.path ?: "the app's files folder"} (one folder each; packs copied there over USB show up here too).",
                12f, Ui.DIM,
            ).apply { setPadding(0, Ui.dp(c, 16), 0, 0) },
        )
        return col
    }

    private fun dumpSummary(): String {
        val dir = TexturePacks.dumpDir(ctx)
        val on = SettingsFile.read(ctx)["SSX3_TEX_DUMP"].orEmpty().let { it.isNotEmpty() && it != "0" }
        return (if (on) "Dumping is on: restart the game and play. " else "") + "${dir?.listFiles()?.size ?: 0} files in ${dir?.path ?: "-"}"
    }

    private fun choice(
        key: String, label: String, help: String, choices: List<Pair<String, String>>,
        onChange: ((String) -> Unit)? = null,
    ): View {
        val c = ctx
        val values = SettingsFile.read(c)
        val current = values[key].orEmpty().let {
            // Dumping is on when SSX3_TEX_DUMP is set; ssx3 names are the default.
            if (key == "SSX3_TEX_DUMP_NAMES") {
                val dump = values["SSX3_TEX_DUMP"].orEmpty()
                if (dump.isEmpty() || dump == "0") "" else it.ifEmpty { "ssx3" }
            } else {
                it
            }
        }
        val short = choices.size <= 3 && choices.sumOf { it.second.length } <= 26
        val select: (String) -> Unit = { v ->
            runCatching {
                if (onChange != null) onChange(v) else SettingsFile.write(c, mapOf(key to v.ifEmpty { null }))
            }.onFailure { Toast.makeText(c, "Cannot save the settings: ${it.message}", Toast.LENGTH_LONG).show() }
            panel.updateBanner()
        }
        val widget = if (short) Ui.segmented(c, choices, current, select) else Ui.dropdown(c, choices, current, select)
        return Ui.setting(c, label, help, widget, stacked = !short)
    }

    private fun confirm(question: String, yes: () -> Unit) {
        AlertDialog.Builder(ctx, R.style.Theme_Alert)
            .setMessage(question)
            .setPositiveButton("Delete") { _, _ -> yes() }
            .setNegativeButton(android.R.string.cancel, null)
            .show()
    }

    private fun pickZip() {
        val i = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
            putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream"))
        }
        @Suppress("DEPRECATION")
        ctx.startActivityForResult(i, REQ_ZIP)
    }

    private fun pickFolder() {
        @Suppress("DEPRECATION")
        ctx.startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), REQ_FOLDER)
    }

    override fun onResult(requestCode: Int, resultCode: Int, data: Intent?) {
        val uri: Uri = data?.data ?: return
        if (resultCode != android.app.Activity.RESULT_OK) return
        val app = ctx.applicationContext
        when (requestCode) {
            REQ_ZIP -> PackJob.start("Importing…") { TexturePacks.importZip(app, uri, PackJob.progress) }
            REQ_FOLDER -> PackJob.start("Importing…") { TexturePacks.importFolder(app, uri, PackJob.progress) }
        }
    }

    private fun onJob(s: PackJob.State) {
        when (s) {
            is PackJob.State.Running -> {
                status?.visibility = View.VISIBLE
                status?.text = s.text
                cancelBtn?.visibility = if (s.cancellable) View.VISIBLE else View.GONE
            }
            is PackJob.State.Done -> {
                message = s.message to (s.message.startsWith("Imported") || s.message.endsWith("deleted."))
                PackJob.clear()
                panel.updateBanner()
                panel.refresh()
            }
            PackJob.State.Idle -> {}
        }
    }

    private companion object {
        const val REQ_ZIP = 111
        const val REQ_FOLDER = 112
    }
}

// --- Saves --------------------------------------------------------------------------------------

class SavesPage(panel: SidePanel) : PanelPage(panel) {
    override val title = "Saves"
    private var message: Pair<String, Boolean>? = null

    override fun build(): View {
        val c = ctx
        val col = Ui.vbox(c)
        col.addView(
            Ui.text(
                c,
                "Saves live on the virtual memory card, as on the PS2. Export a copy to back it up or move it; import one to restore it.",
                13f, Ui.MUTE,
            ).apply { setPadding(0, Ui.dp(c, 4), 0, Ui.dp(c, 8)) },
        )
        message?.let { (m, good) -> col.addView(Ui.note(c, m, good), Ui.lpTop(c, 4)) }
        col.addView(
            Ui.row(c, "Export saves…", "Copy the memory card to a file you choose.", trailing = Ui.text(c, "›", 20f, Ui.MUTE)) { export() },
            Ui.lpTop(c, 10),
        )
        col.addView(
            Ui.row(
                c, "Import saves…",
                "Replaces the memory card. The game closes first, so it cannot overwrite what you import, then you start it again.",
                trailing = Ui.text(c, "›", 20f, Ui.MUTE),
            ) { importSaves() },
            Ui.lpTop(c, 8),
        )
        return col
    }

    private fun export() {
        if (!SaveTransfer.card(ctx).isFile) {
            message = "There is no memory card yet: save in the game first." to false
            panel.refresh()
            return
        }
        val i = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "application/octet-stream"
            putExtra(Intent.EXTRA_TITLE, SaveTransfer.CARD_NAME)
        }
        @Suppress("DEPRECATION")
        ctx.startActivityForResult(i, REQ_EXPORT)
    }

    private fun importSaves() {
        AlertDialog.Builder(ctx, R.style.Theme_Alert)
            .setTitle("Import saves")
            .setMessage("The game will close, then you pick the memory card file. When it is done, tap Start to play again.")
            .setPositiveButton("Continue") { _, _ -> ctx.quitToLauncher(LauncherActivity.ACTION_IMPORT_SAVES) }
            .setNegativeButton(android.R.string.cancel, null)
            .show()
    }

    override fun onResult(requestCode: Int, resultCode: Int, data: Intent?) {
        val uri = data?.data ?: return
        if (requestCode != REQ_EXPORT || resultCode != android.app.Activity.RESULT_OK) return
        Thread({
            val result = runCatching { SaveTransfer.export(ctx, uri) }
            ctx.runOnUiThread {
                message = result.fold({ it to it.startsWith("Memory card") }, { "Failed: ${it.message}" to false })
                panel.refresh()
            }
        }, "saves").start()
    }

    private companion object {
        const val REQ_EXPORT = 121
    }
}

// --- Disc ---------------------------------------------------------------------------------------

class DiscPage(panel: SidePanel) : PanelPage(panel) {
    override val title = "Disc"

    override fun build(): View {
        val c = ctx
        val col = Ui.vbox(c)
        val picked = Disc.load(c)
        val copy = Disc.stored(c)
        val packed = copy != null && copy == Disc.packFile(c)
        val text = when {
            copy != null && picked?.mode != Disc.Mode.IN_PLACE ->
                "The ${if (packed) "pack" else "copy"} in app storage (%.2f GB)".format(copy.length() / 1e9)
            picked != null -> "${picked.name} (%.2f GB), read in place from the file you picked.".format(picked.size / 1e9)
            else -> "A disc image found on this device (development copy)."
        }
        col.addView(Ui.section(c, "Current disc"))
        col.addView(Ui.row(c, "SSX 3 (USA)", text, trailing = Ui.tag(c, "verified", Ui.OK)), Ui.lpTop(c, 6))
        col.addView(
            Ui.text(
                c, "Changing the disc closes the game and opens the setup screen, where you pick another image.",
                12.5f, Ui.MUTE,
            ).apply { setPadding(0, Ui.dp(c, 14), 0, Ui.dp(c, 6)) },
        )
        if (!packed || picked?.mode == Disc.Mode.IN_PLACE) {
            col.addView(
                Ui.button(c, "Pack the disc into the app…") {
                    AlertDialog.Builder(c, R.style.Theme_Alert)
                        .setTitle("Pack the disc into the app?")
                        .setMessage("The game will close. A 2.5 GB copy without the disc's padding is made in app storage and played from then on.")
                        .setPositiveButton("Pack") { _, _ ->
                            // A pack already there: only switch to it.
                            if (packed) {
                                Disc.setMode(c, Disc.Mode.COPY)
                                c.quitToLauncher(LauncherActivity.ACTION_RESTART)
                            } else {
                                c.quitToLauncher(LauncherActivity.ACTION_PACK)
                            }
                        }
                        .setNegativeButton(android.R.string.cancel, null)
                        .show()
                },
                Ui.lpTop(c, 4, -2),
            )
        }
        Disc.original(c)?.let { d ->
            col.addView(
                Ui.button(c, "Delete the original ISO (frees %.2f GB)…".format(d.size / 1e9), Ui.Kind.DANGER) {
                    // The launcher asks for confirmation and deletes.
                    c.quitToLauncher(LauncherActivity.ACTION_DELETE_ORIGINAL)
                },
                Ui.lpTop(c, 4, -2),
            )
        }
        Disc.leftoverDevIso(c)?.let { f ->
            col.addView(
                Ui.text(c, "The old ISO at ${f.path} was put there from a computer, so the app cannot delete it.", 12.5f, Ui.MUTE),
                Ui.lpTop(c, 4),
            )
        }
        col.addView(
            Ui.button(c, "Change disc image…") {
                AlertDialog.Builder(c, R.style.Theme_Alert)
                    .setTitle("Change the disc image?")
                    .setMessage("The game will close and the setup screen opens.")
                    .setPositiveButton("Continue") { _, _ -> c.quitToLauncher(LauncherActivity.ACTION_SETUP) }
                    .setNegativeButton(android.R.string.cancel, null)
                    .show()
            },
            Ui.lpTop(c, 4, -2),
        )
        return col
    }
}

// --- About --------------------------------------------------------------------------------------

class AboutPage(panel: SidePanel) : PanelPage(panel) {
    override val title = "About and credits"

    override fun build(): View {
        val c = ctx
        val col = Ui.vbox(c)
        val version = runCatching { c.packageManager.getPackageInfo(c.packageName, 0).versionName }.getOrNull().orEmpty()
        col.addView(
            Ui.text(c, "SSX 3 Rustdroid $version", 13f, Ui.MUTE).apply { setPadding(0, Ui.dp(c, 4), 0, Ui.dp(c, 8)) },
        )
        // The big one.
        col.addView(
            Ui.vbox(c).apply {
                setPadding(Ui.dp(c, 16), Ui.dp(c, 14), Ui.dp(c, 16), Ui.dp(c, 14))
                background = Ui.round(c, Ui.blend(Ui.BG, Ui.WARM, 0.1f), 14, Ui.WARM and 0x00FFFFFF or 0x66000000.toInt(), 1)
                addView(Ui.text(c, "Anders Fischer-Nielsen", 19f, Ui.WARM, bold = true))
                addView(Ui.text(c, "ssx3-decomp", 13f, Ui.MUTE).apply { setPadding(0, Ui.dp(c, 2), 0, Ui.dp(c, 8)) })
                addView(
                    Ui.text(
                        c,
                        "The reason any of this exists. ssx3-decomp turns SSX 3 into a native Rust library: the hand-ported " +
                            "game, the renderer, the sound, and a front-end API made for ports like this one. " +
                            "Hundreds of commits of patient reverse engineering, done in the open. This app is a thin Android " +
                            "shell around his work. Go and star it, and say thank you.",
                        13.5f, Ui.TEXT,
                    ),
                )
                addView(
                    Ui.button(c, "github.com/andersfischernielsen/ssx3-decomp", Ui.Kind.WARM) {
                        open("https://github.com/andersfischernielsen/ssx3-decomp")
                    }.apply { textSize = 12.5f },
                    Ui.lpTop(c, 12, -2),
                )
            },
            Ui.lpTop(c, 4),
        )
        col.addView(Ui.section(c, "Built on, and inspired by"))
        fun credit(name: String, what: String, url: String) = col.addView(
            if (url.isEmpty()) Ui.row(c, name, what) else Ui.row(c, name, what, trailing = Ui.text(c, "↗", 16f, Ui.MUTE)) { open(url) },
            Ui.lpTop(c, 6),
        )
        credit("Brad Richardson", "ssx3-120: a C++ PS2Recomp port of SSX 3 with Android builds, and an early Android branch of ssx3-decomp", "https://github.com/brad-richardson/ssx3-120")
        credit("ssx3-web", "The browser front end for ssx3-decomp", "https://github.com/andersfischernielsen/ssx3-web")
        credit("ruffle-android", "Rust + wgpu on Android: Gradle, surfaces, AAudio", "https://github.com/ruffle-rs/ruffle-android")
        credit("android-activity", "The NativeActivity glue for Rust", "https://github.com/rust-mobile/android-activity")
        credit("libadrenotools", "bylaws: loads custom Vulkan drivers. ARMSX2's driver manager was the model for ours", "https://github.com/bylaws/libadrenotools")
        credit("Mesa Turnip and its package builders", "StevenMXZ, K11MCH1, nihui, MrPurple666, bmdhacks, Weab-chan, Droid-Deck", "https://docs.mesa3d.org/drivers/freedreno.html")
        credit("PCSX2 and HD texture pack makers", "The texture pack format this app imports as it is", "https://pcsx2.net")
        credit("The Bloodborne Android port", "The slide-open panel this menu is modelled on", "")
        col.addView(
            Ui.text(
                c,
                "SSX 3 is © Electronic Arts; “SSX” is an EA trademark. This project is not affiliated with or endorsed by EA " +
                    "and contains no game data: you need your own copy of the game.",
                12f, Ui.DIM,
            ).apply { setPadding(0, Ui.dp(c, 18), 0, 0) },
        )
        return col
    }

    private fun open(url: String) {
        runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
            .onFailure { Toast.makeText(ctx, "No browser to open $url", Toast.LENGTH_LONG).show() }
    }
}
