package io.github.stedmana.ssx3rustdroid

import android.Manifest
import android.app.Activity
import android.app.ActivityManager
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import java.io.File

/**
 * The way in: first-boot setup, and nothing else once it is done.
 *
 * - **First boot.** A welcome screen with one job: choose the disc image.
 *   The pick is checked off the UI thread (ISO 9660, `SLUS_207.72` and its
 *   SHA-256: [Disc.check]) and kept with a persisted read grant; the screen
 *   says what is going on at each step. A verified disc waits for a tap on
 *   **Start**, where the one choice left is to play from the file (default)
 *   or pack it into app storage ([DiscCopier]).
 * - **Every later launch** starts the game at once and finishes: the game's
 *   own menu (the left side panel, [SidePanel]) holds everything else. The
 *   setup screen only comes back when there is no disc (lost access, moved
 *   or deleted file) or the panel asks for it ([ACTION_SETUP]).
 * - A GPU driver that crashed the game's start, or failed in it, is
 *   explained once before the game starts, with a button to the driver page.
 * - [ACTION_RESTART] and [ACTION_IMPORT_SAVES] come from the panel: wait for
 *   the game's process to end, then start it again (after importing the
 *   memory card).
 *
 * An image pushed with `adb` to the external files folder
 * (`scripts/push-iso.sh`) or the development paths still count as a disc.
 * No storage permission is ever asked for; the app creates its external
 * files folder itself (`getExternalFilesDir`): Android 15 refuses folders
 * under `Android/data` that `adb` created. `--ez play true` in the launch
 * intent starts the game straight away (scripts).
 */
class LauncherActivity : Activity() {
    private enum class State { WELCOME, CHECKING, VERIFIED, COPYING, BUSY }

    private lateinit var heroTitle: TextView
    private lateinit var heroSub: TextView
    private lateinit var card: LinearLayout
    private val ui = Handler(Looper.getMainLooper())

    private var state = State.WELCOME
    /** Opened from the panel to change the disc: do not start the game by itself. */
    private var setupMode = false
    /** What the card says about the last pick, copy or import. */
    private var message: Pair<String, Boolean>? = null
    private var busyText = ""
    private var checkingName = ""
    private var copyProgress: Pair<Int, String>? = null
    /** The save import is waiting for the file the user picks. */
    private var importing = false

    /** Where the game will read the disc from. */
    private sealed interface Source {
        data class InPlace(val disc: Disc.Picked) : Source
        data class Copied(val file: File) : Source
        data class Dev(val file: File) : Source
    }

    private val copyListener: (DiscCopier.State) -> Unit = { s -> ui.post { onCopyState(s) } }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        buildViews()
        DiscCopier.cleanUp(this)
        dispatch(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        dispatch(intent)
    }

    /** What this launch is for. */
    private fun dispatch(i: Intent) {
        when (i.getStringExtra(EXTRA_ACTION)) {
            ACTION_RESTART -> {
                setBusy("Restarting…")
                afterGameExit { startGame() }
            }
            ACTION_SETUP -> {
                setupMode = true
                setBusy("Closing the game…")
                afterGameExit { state = State.WELCOME; render() }
            }
            ACTION_PACK -> {
                setBusy("Closing the game…")
                afterGameExit { state = State.VERIFIED; startCopy() }
            }
            ACTION_DELETE_ORIGINAL -> {
                setupMode = true
                setBusy("Closing the game…")
                afterGameExit {
                    state = State.VERIFIED
                    render()
                    confirmDelete()
                }
            }
            ACTION_IMPORT_SAVES -> {
                importing = true
                setBusy("Closing the game…")
                afterGameExit { pickSaves() }
            }
            else -> if (i.getBooleanExtra(EXTRA_PLAY, false) || gameRunning() || (source() != null && !setupMode)) {
                autoStart()
            } else {
                render()
            }
        }
    }

    /** Start now, after telling about a GPU driver that failed (the notice is shown once). */
    private fun autoStart() {
        val news = listOfNotNull(DriverStore.checkCrash(this, gameRunning()), DriverStore.takeNotice(this))
        if (news.isEmpty() || gameRunning()) {
            startGame()
            return
        }
        setBusy("Starting…")
        AlertDialog.Builder(this, R.style.Theme_Alert)
            .setTitle(getString(R.string.gpu_driver))
            .setMessage(news.joinToString("\n\n"))
            .setCancelable(false)
            .setPositiveButton("Start the game") { _, _ -> startGame() }
            .setNeutralButton("Open GPU driver") { _, _ -> startGame(SsxActivity.EXTRA_PAGE_DRIVER) }
            .show()
    }

    override fun onResume() {
        super.onResume()
        DiscCopier.addListener(copyListener)
    }

    override fun onPause() {
        DiscCopier.removeListener(copyListener)
        super.onPause()
    }

    /** Whether the game's process is alive (the game is running, maybe in the background). */
    private fun gameRunning(): Boolean {
        val am = getSystemService(ActivityManager::class.java) ?: return false
        return am.runningAppProcesses.orEmpty().any { it.processName == "$packageName:game" }
    }

    /** Run [then] once the game's process has ended (it ends with its Activity), or after a few seconds. */
    private fun afterGameExit(then: () -> Unit) {
        val deadline = System.currentTimeMillis() + 8000
        fun poll() {
            if (!gameRunning() || System.currentTimeMillis() > deadline) then() else ui.postDelayed({ poll() }, 150)
        }
        poll()
    }

    // --- Where the disc is -----------------------------------------------------------------

    /** Where the disc comes from now (the grant is checked: it can be lost). */
    private fun source(): Source? {
        val picked = Disc.load(this)
        val copied = Disc.stored(this)
        val inPlace = picked != null && picked.verified && picked.seekable && Disc.usable(this, picked.uri)
        if (inPlace && picked!!.mode == Disc.Mode.IN_PLACE) return Source.InPlace(picked)
        if (copied != null) return Source.Copied(copied)
        if (inPlace) return Source.InPlace(picked!!)
        return DEV_ISOS.map(::File).firstOrNull { it.canRead() }?.let { Source.Dev(it) }
    }

    // --- Views ------------------------------------------------------------------------------

    private fun buildViews() {
        val c = this
        val wide = resources.configuration.screenWidthDp >= 700
        val outer = LinearLayout(c).apply {
            orientation = if (wide) LinearLayout.HORIZONTAL else LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            val p = Ui.dp(c, if (wide) 48 else 20)
            setPadding(p, p, p, p)
        }
        val logo = TextView(c).apply {
            text = "SSX"
            gravity = Gravity.CENTER
            setTextColor(Color.WHITE)
            typeface = android.graphics.Typeface.DEFAULT_BOLD
            setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, 24f)
            background = Ui.round(c, Ui.ACCENT, 18)
        }
        heroTitle = Ui.text(c, "", if (wide) 38f else 30f, Ui.TEXT, bold = true).apply { setLineSpacing(0f, 0.98f) }
        heroSub = Ui.text(c, "", 16f, Ui.MUTE).apply { setLineSpacing(0f, 1.18f) }
        val hero = Ui.vbox(c).apply {
            gravity = if (wide) Gravity.CENTER_VERTICAL else Gravity.START
            addView(logo, LinearLayout.LayoutParams(Ui.dp(c, 64), Ui.dp(c, 64)))
            addView(heroTitle, Ui.lpTop(c, 18))
            addView(heroSub, Ui.lpTop(c, 10))
        }
        card = Ui.vbox(c).apply {
            val p = Ui.dp(c, 22)
            setPadding(p, p, p, p)
            background = Ui.round(c, Ui.BG, 22, Ui.LINE, 1)
            elevation = Ui.dp(c, 8).toFloat()
        }
        if (wide) {
            outer.addView(hero, Ui.lp(0, -2, 1f))
            outer.addView(card, LinearLayout.LayoutParams(Ui.dp(c, 400), -2).apply { marginStart = Ui.dp(c, 40) })
        } else {
            outer.addView(hero, Ui.lp())
            outer.addView(card, Ui.lpTop(c, 22))
        }
        val about = Ui.button(c, "About and credits", Ui.Kind.GHOST) { showCredits() }.apply { textSize = 12.5f }
        val page = LinearLayout(c).apply {
            orientation = LinearLayout.VERTICAL
            addView(outer, Ui.lp(-1, 0, 1f))
            addView(
                about,
                LinearLayout.LayoutParams(-2, -2).apply { gravity = Gravity.START; setMargins(Ui.dp(c, 48), 0, 0, Ui.dp(c, 18)) },
            )
        }
        val scroll = ScrollView(c).apply {
            isFillViewport = true
            setBackgroundColor(Color.TRANSPARENT)
            background = android.graphics.drawable.GradientDrawable(
                android.graphics.drawable.GradientDrawable.Orientation.TL_BR,
                intArrayOf(Color.parseColor("#FF16314A"), Ui.BG, Color.parseColor("#FF0B1218")),
            )
            addView(page, ViewGroup.LayoutParams(-1, -1))
        }
        setContentView(scroll)
    }

    private fun setBusy(text: String) {
        state = State.BUSY
        busyText = text
        render()
    }

    private fun render() {
        val c = this
        card.removeAllViews()
        when (state) {
            State.BUSY -> {
                heroTitle.text = busyText
                heroSub.text = ""
                card.addView(Ui.progress(c).apply { isIndeterminate = true }, Ui.lp(-1, Ui.dp(c, 8)))
                card.addView(Ui.text(c, busyText, 14f, Ui.MUTE), Ui.lpTop(c, 10))
            }
            State.WELCOME -> renderWelcome()
            State.CHECKING -> {
                heroTitle.text = "Checking\nyour disc"
                heroSub.text = checkingName
                card.addView(Ui.title(c, "Verifying", 20f))
                card.addView(step(done = true, "Reading the disc"), Ui.lpTop(c, 14))
                card.addView(step(done = false, "Checking it is SSX 3 (USA)…"), Ui.lpTop(c, 8))
                card.addView(Ui.progress(c).apply { isIndeterminate = true }, Ui.lpTop(c, 16).apply { height = Ui.dp(c, 8) })
                card.addView(
                    Ui.text(c, "This reads the whole file once, so it takes a few seconds.", 12.5f, Ui.MUTE),
                    Ui.lpTop(c, 10),
                )
            }
            State.COPYING -> {
                heroTitle.text = "Packing\nthe disc"
                heroSub.text = "Into the app's storage. You can leave the app: packing continues with a notification."
                card.addView(Ui.title(c, "Packing", 20f))
                val (frac, text) = copyProgress ?: (-1 to "Starting…")
                card.addView(
                    Ui.progress(c).apply { isIndeterminate = frac < 0; if (frac >= 0) progress = frac },
                    Ui.lpTop(c, 16).apply { height = Ui.dp(c, 8) },
                )
                card.addView(Ui.text(c, text, 13f, Ui.MUTE), Ui.lpTop(c, 10))
                card.addView(Ui.button(c, "Cancel", Ui.Kind.GHOST) { DiscCopier.cancel() }, Ui.lpTop(c, 16))
            }
            State.VERIFIED -> renderVerified()
        }
        message?.let { (m, good) -> card.addView(Ui.note(c, m, good), Ui.lpTop(c, 14)) }
    }

    private fun step(done: Boolean, text: String): View {
        val c = this
        return Ui.hbox(c).apply {
            addView(
                TextView(c).apply {
                    this.text = if (done) "✓" else "•"
                    gravity = Gravity.CENTER
                    setTextColor(if (done) Color.parseColor("#FF06220F") else Ui.ON_ACCENT)
                    typeface = android.graphics.Typeface.DEFAULT_BOLD
                    setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, 12f)
                    background = Ui.round(c, if (done) Ui.OK else Ui.ACCENT, 20)
                },
                LinearLayout.LayoutParams(Ui.dp(c, 22), Ui.dp(c, 22)).apply { marginEnd = Ui.dp(c, 12) },
            )
            addView(Ui.text(c, text, 14.5f, Ui.TEXT))
        }
    }

    private fun renderWelcome() {
        val c = this
        val dir = getExternalFilesDir(null)?.also { it.mkdirs() }
        val picked = Disc.load(this)
        val lost = picked != null && !Disc.usable(this, picked.uri)
        heroTitle.text = if (setupMode) "Change\nthe disc" else "SSX 3\non Android"
        heroSub.text = if (setupMode) {
            "Choose another disc image. It is checked first, then you tap Start."
        } else {
            "Native, no emulator. Bring your own disc image and you are racing in under a minute."
        }
        card.addView(Ui.title(c, if (setupMode) "Choose a disc image" else "Let's get you set up", 18f))
        if (!setupMode) {
            val steps = Ui.vbox(c)
            steps.addView(stepLine(1, true, "Choose your SSX 3 (USA) disc image"))
            steps.addView(stepLine(2, false, "We check it (a few seconds)"), Ui.lpTop(c, 8))
            steps.addView(stepLine(3, false, "Tap Start and you are playing"), Ui.lpTop(c, 8))
            card.addView(steps, Ui.lpTop(c, 16))
        }
        card.addView(
            Ui.button(c, "Choose disc image…", Ui.Kind.PRIMARY) { pickDisc() }.apply { textSize = 16f; setPadding(0, Ui.dp(c, 12), 0, Ui.dp(c, 12)) },
            Ui.lpTop(c, if (setupMode) 16 else 20),
        )
        card.addView(
            Ui.text(
                c,
                "An .iso of your own disc (SLUS-20772). It stays where it is; nothing is uploaded." +
                    (if (setupMode) "" else "\n\nDevelopers: adb push it to ${dir?.path ?: "the app's files folder"}/$ISO_NAME."),
                12.5f, Ui.MUTE,
            ),
            Ui.lpTop(c, 12),
        )
        if (lost && picked != null) {
            card.addView(
                Ui.note(
                    c,
                    "Access to ${picked.name} was lost (the file was moved or deleted, or the permission was revoked). Choose it again.",
                ),
                Ui.lpTop(c, 14),
            )
        }
        if (setupMode && source() != null) {
            card.addView(Ui.button(c, "Keep the current disc and play", Ui.Kind.GHOST) { startGame() }, Ui.lpTop(c, 12))
        }
    }

    private fun stepLine(n: Int, now: Boolean, text: String): View {
        val c = this
        return Ui.hbox(c).apply {
            addView(
                TextView(c).apply {
                    this.text = "$n"
                    gravity = Gravity.CENTER
                    setTextColor(if (now) Ui.ON_ACCENT else Ui.MUTE)
                    typeface = android.graphics.Typeface.DEFAULT_BOLD
                    setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, 12f)
                    background = Ui.round(c, if (now) Ui.ACCENT else Ui.SURFACE, 20, Ui.LINE, 1)
                },
                LinearLayout.LayoutParams(Ui.dp(c, 24), Ui.dp(c, 24)).apply { marginEnd = Ui.dp(c, 12) },
            )
            addView(Ui.text(c, text, 14.5f, if (now) Ui.TEXT else Ui.MUTE))
        }
    }

    private fun renderVerified() {
        val c = this
        val picked = Disc.load(this)
        val src = source()
        heroTitle.text = "Ready."
        heroSub.text = "Tap Start when you are. The first start prepares your GPU and takes about a minute; after that it is instant."
        card.addView(
            Ui.hbox(c).apply {
                addView(Ui.text(c, "✓", 20f, Ui.OK, bold = true), LinearLayout.LayoutParams(-2, -2).apply { marginEnd = Ui.dp(c, 8) })
                addView(Ui.title(c, "SSX 3 (USA) verified", 20f))
            },
        )
        val canInPlace = picked != null && picked.verified && picked.seekable && Disc.usable(this, picked.uri)
        val hasCopy = Disc.stored(this) != null
        val packed = Disc.packFile(this)?.isFile == true
        val copyChosen = picked != null && (picked.mode == Disc.Mode.COPY || !canInPlace) || src is Source.Copied
        if (picked != null && !(hasCopy && !canInPlace)) {
            card.addView(
                Ui.row(
                    c, "Play from the file", "Reads the disc where it is: ${picked.name}. No extra space.",
                    leading = Ui.radio(c, !copyChosen), selected = !copyChosen,
                    trailing = if (canInPlace) Ui.tag(c, "recommended") else null,
                ) { if (canInPlace) { Disc.setMode(this, Disc.Mode.IN_PLACE); render() } }.also { if (!canInPlace) Ui.setEnabledLook(it, false) },
                Ui.lpTop(c, 14),
            )
            card.addView(
                Ui.row(
                    c, "Pack into the app", if (hasCopy) "Already in the app: ${gb(Disc.stored(this)!!.length())}." else "A 2.5 GB copy without the disc's padding. You can then delete the original.",
                    leading = Ui.radio(c, copyChosen), selected = copyChosen,
                ) { Disc.setMode(this, Disc.Mode.COPY); render() },
                Ui.lpTop(c, 8),
            )
        } else {
            card.addView(
                Ui.text(
                    c,
                    when (src) {
                        is Source.Copied -> "Reading the disc from app storage (${gb(src.file.length())})."
                        is Source.Dev -> "Using a disc image found on this device:\n${src.file.path}"
                        else -> ""
                    },
                    13f, Ui.MUTE,
                ),
                Ui.lpTop(c, 12),
            )
        }
        val needsCopy = picked != null && copyChosen && !hasCopy
        val row = Ui.hbox(c)
        row.addView(
            Ui.button(c, if (needsCopy) "Pack into the app" else "Start", Ui.Kind.WARM) {
                if (needsCopy) startCopy() else startGame()
            }.apply { textSize = 17f; setPadding(0, Ui.dp(c, 13), 0, Ui.dp(c, 13)) },
            Ui.lp(0, -2, 1f),
        )
        row.addView(
            Ui.button(c, "Change disc", Ui.Kind.GHOST) { state = State.WELCOME; message = null; render() },
            LinearLayout.LayoutParams(-2, -2).apply { marginStart = Ui.dp(c, 10) },
        )
        card.addView(row, Ui.lpTop(c, 16))
        // A plain ISO copy (an earlier version's, or pushed over USB) can be packed in its place.
        if (!packed && Disc.copyFile(this)?.isFile == true) {
            card.addView(Ui.button(c, "Pack the app's ISO copy (saves 0.5 GB)", Ui.Kind.GHOST) { startCopy() }, Ui.lpTop(c, 10))
        }
        Disc.original(this)?.let { d ->
            card.addView(
                Ui.button(c, "Delete the original ISO (frees ${gb(d.size)})", Ui.Kind.DANGER) { confirmDelete() },
                Ui.lpTop(c, 10),
            )
        }
        Disc.leftoverDevIso(this)?.let { f ->
            card.addView(
                Ui.text(c, "The old ISO at ${f.path} was put there from a computer, so the app cannot delete it.", 12.5f, Ui.MUTE),
                Ui.lpTop(c, 10),
            )
        }
    }

    private fun showCredits() {
        AlertDialog.Builder(this, R.style.Theme_Alert)
            .setTitle("About and credits")
            .setMessage(
                "Anders Fischer-Nielsen: ssx3-decomp. The reason any of this exists: SSX 3 as a native Rust library, " +
                    "with a front-end API made for ports like this one. This app is a thin Android shell around his work.\n\n" +
                    "Also: Brad Richardson (ssx3-120), ssx3-web, ruffle-android, android-activity, libadrenotools " +
                    "(bylaws) and ARMSX2, Mesa Turnip and its package builders, PCSX2 and the HD texture pack makers, " +
                    "and the Bloodborne Android port, whose side panel this menu is modelled on.\n\n" +
                    "More in the game's menu (About and credits) and the README.\n\n" +
                    "SSX 3 is © Electronic Arts; not affiliated with or endorsed by EA. No game data is included.",
            )
            .setPositiveButton(android.R.string.ok, null)
            .setNeutralButton("ssx3-decomp") { _, _ ->
                runCatching {
                    startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://github.com/andersfischernielsen/ssx3-decomp")))
                }
            }
            .show()
    }

    // --- Picking and checking ---------------------------------------------------------------

    private fun pickDisc(request: Int = REQ_DISC) {
        val i = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            // Providers label .iso files inconsistently (application/x-iso9660-image,
            // application/octet-stream, ...): offer every file and check what is picked.
            type = "*/*"
            addFlags(
                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                    Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
            )
        }
        @Suppress("DEPRECATION")
        startActivityForResult(i, request)
    }

    private fun onDiscPicked(uri: Uri) {
        val (name, size) = Disc.describe(this, uri)
        val persisted = Disc.takeGrant(this, uri)
        checkingName = "$name · ${gb(size)}"
        message = null
        state = State.CHECKING
        render()
        Thread({
            val check = Disc.check(this, uri)
            ui.post { onChecked(uri, name, if (check.size > 0) check.size else size, persisted, check) }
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
                message = if (!persisted) "The file picker did not allow keeping access, so the disc has to be packed into the app." to false else null
                state = State.VERIFIED
            }
            check.code == "not_seekable" -> {
                // Only a copy can be checked; the copy is checked before it is used.
                Disc.save(this, Disc.Picked(uri, name, size, seekable = false, verified = false, mode = Disc.Mode.COPY))
                message = (check.message + "\nIt will be packed into the app's storage first.") to false
                state = State.VERIFIED
            }
            else -> {
                runCatching {
                    contentResolver.releasePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
                message = ("$name: ${check.message}" +
                    if (notIso && check.code == "not_iso") "\n(It does not have the .iso extension either.)" else "") to false
                state = State.WELCOME
            }
        }
        render()
    }

    // --- Copying into app storage ---------------------------------------------------------

    private fun startCopy() {
        // What to pack: a plain copy already in the app, else the picked file, else a development copy.
        val copy = Disc.copyFile(this)?.takeIf { it.isFile }
        val picked = Disc.load(this)
        val uri = copy?.let(Uri::fromFile) ?: picked?.uri
            ?: DEV_ISOS.map(::File).firstOrNull { it.canRead() }?.let(Uri::fromFile)
            ?: return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            // Only for the progress notification; the copy runs either way.
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_NOTIFY)
        }
        val size = copy?.length() ?: picked?.size?.takeIf { it > 0 } ?: Disc.describe(this, uri).second
        val err = DiscCopier.start(this, uri, size)
        message = err?.let { it to false }
        state = if (err == null) State.COPYING else State.VERIFIED
        copyProgress = null
        render()
    }

    private fun onCopyState(s: DiscCopier.State) {
        when (s) {
            is DiscCopier.State.Running -> {
                copyProgress = s.permille to "${s.permille / 10}%"
                if (state != State.COPYING) state = State.COPYING
                render()
            }
            is DiscCopier.State.Finished -> {
                message = s.message to s.ok
                state = if (s.ok || source() != null) State.VERIFIED else State.WELCOME
                render()
            }
            DiscCopier.State.Idle -> {}
        }
    }

    // --- Deleting the original after packing -----------------------------------------------------

    private fun confirmDelete() {
        val d = Disc.original(this) ?: return
        AlertDialog.Builder(this, R.style.Theme_Alert)
            .setTitle("Delete the original ISO?")
            .setMessage(
                "${d.name} (${gb(d.size)}) is deleted for good. The game keeps playing from the pack.\n\n" +
                    "Uninstalling the app deletes the pack too, so keep a copy of your disc somewhere else, such as a computer.",
            )
            .setPositiveButton("Delete") { _, _ -> deleteOriginal(d.uri) }
            .setNegativeButton(android.R.string.cancel, null)
            .show()
    }

    private fun deleteOriginal(uri: Uri) {
        val deleted = try {
            Disc.delete(this, uri)
        } catch (e: SecurityException) {
            // Picked before the app kept write access: picking it again grants it.
            AlertDialog.Builder(this, R.style.Theme_Alert)
                .setTitle("Pick the ISO again")
                .setMessage("The app may only read the file you picked. Pick the same ISO once more to let the app delete it.")
                .setPositiveButton("Pick") { _, _ -> pickDisc(REQ_DELETE) }
                .setNegativeButton(android.R.string.cancel, null)
                .show()
            return
        }
        if (deleted) {
            Disc.forget(this)
            message = "The original ISO was deleted." to true
        } else {
            message = "This location does not let apps delete files. Delete it with a file manager." to false
        }
        render()
    }

    /** The ISO picked again for deleting: only a verified disc image is removed, after asking. */
    private fun onDeletePicked(uri: Uri) {
        val (name, size) = Disc.describe(this, uri)
        Disc.takeGrant(this, uri)
        setBusy("Checking $name…")
        Thread({
            val check = Disc.check(this, uri)
            ui.post {
                state = State.VERIFIED
                val old = Disc.load(this)
                if (check.ok && old != null) {
                    Disc.save(this, old.copy(uri = uri, name = name, size = size))
                    message = null
                    render()
                    confirmDelete()
                } else {
                    message = "$name was not deleted: it is not your SSX 3 disc image." to false
                    render()
                }
            }
        }, "disc-check").start()
    }

    // --- Saves (from the panel's "Import saves…") ----------------------------------------------

    private fun pickSaves() {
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
        when (requestCode) {
            REQ_DISC -> if (resultCode == RESULT_OK && uri != null) onDiscPicked(uri) else if (state == State.BUSY) { state = State.WELCOME; render() }
            REQ_DELETE -> if (resultCode == RESULT_OK && uri != null) onDeletePicked(uri)
            REQ_IMPORT -> {
                if (resultCode != RESULT_OK || uri == null) {
                    // Cancelled: back to the game.
                    startGame()
                    return
                }
                setBusy("Importing the memory card…")
                Thread({
                    val result = runCatching { SaveTransfer.import(this, uri) }
                    ui.post {
                        importing = false
                        val text = result.getOrElse { "Failed: ${it.message}" }
                        message = text to (result.isSuccess && text.startsWith("Memory card"))
                        state = State.VERIFIED
                        // The card is in: Start returns to the game.
                        heroTitle.text = "Saves imported"
                        renderSavesDone()
                    }
                }, "saves").start()
            }
        }
    }

    private fun renderSavesDone() {
        val c = this
        card.removeAllViews()
        heroTitle.text = "Saves\nimported"
        heroSub.text = ""
        message?.let { (m, good) -> card.addView(Ui.note(c, m, good)) }
        card.addView(Ui.button(c, "Start", Ui.Kind.WARM) { startGame() }.apply { textSize = 17f }, Ui.lpTop(c, 16))
    }

    // --- Play -------------------------------------------------------------------------------

    /** Start the game, or bring the running one forward (SsxActivity is singleTask), then get out of the way. */
    private fun startGame(page: String? = null) {
        // Packs copied in over USB since the packs screen was last open.
        TexturePacks.sync(this)
        val i = Intent(this, SsxActivity::class.java)
        (source() as? Source.InPlace)?.let { i.putExtra(GameHost.EXTRA_DISC_URI, it.disc.uri.toString()) }
        page?.let { i.putExtra(SsxActivity.EXTRA_PAGE, it) }
        startActivity(i)
        finish()
    }

    private fun gb(bytes: Long) = "%.2f GB".format(bytes / 1e9)

    companion object {
        const val ISO_NAME = "SSX 3 (USA).iso"
        const val ACTION_PACK = "pack"
        const val ACTION_DELETE_ORIGINAL = "delete_original"
        const val PACK_NAME = "SSX 3 (USA).pak"
        /** Development copies (the headless runner's), read when readable. */
        val DEV_ISOS = listOf("/data/local/tmp/ssx3/$ISO_NAME", "/data/local/tmp/ssx3/ssx3.iso")
        const val EXTRA_PLAY = "play"

        /** What the panel asks of the launcher: one of the `ACTION_` values. */
        const val EXTRA_ACTION = "action"
        const val ACTION_RESTART = "restart"
        const val ACTION_SETUP = "setup"
        const val ACTION_IMPORT_SAVES = "import_saves"

        private const val REQ_DISC = 1
        private const val REQ_IMPORT = 3
        private const val REQ_NOTIFY = 4
        private const val REQ_DELETE = 5
    }
}
