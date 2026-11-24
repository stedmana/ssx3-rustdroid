package io.github.stedmana.ssx3rustdroid

import android.content.Context
import android.net.Uri
import java.io.File
import java.io.FileOutputStream
import java.io.IOException

/**
 * Exporting and importing the memory card through the system file picker.
 *
 * The game keeps its PS2 memory card as one raw image, `ssx3-mc0.ps2`, in its
 * save root (the app's internal files folder; `SSX3_MEMCARD` in settings.cfg
 * can name another file). A card image is 16384 pages of 512 bytes plus 16
 * bytes of ECC: exactly [CARD_BYTES], starting with the PS2 card
 * format's [MAGIC] (or blank, all 0xFF, until the game first formats it).
 * Imports are checked against both, the current card is kept
 * as `ssx3-mc0.ps2.bak`, and the new one is written next to it, synced and
 * renamed into place.
 */
object SaveTransfer {
    const val CARD_NAME = "ssx3-mc0.ps2"
    const val CARD_BYTES = 528 * 16384
    private val MAGIC = "Sony PS2 Memory Card Format ".toByteArray(Charsets.US_ASCII)

    /** The card file the game uses. */
    fun card(context: Context): File {
        val custom = SettingsFile.read(context)["SSX3_MEMCARD"]?.takeIf { it.isNotEmpty() && it != "none" }
        return when {
            custom == null -> File(context.filesDir, CARD_NAME)
            custom.startsWith("/") -> File(custom)
            else -> File(context.filesDir, custom)
        }
    }

    /**
     * Why [bytes] is not a memory card image, or null when it is one: a
     * formatted card, or a blank one (erased, every byte of the first page
     * 0xFF: the game formats it at its first save).
     */
    fun problem(bytes: ByteArray): String? = when {
        bytes.size != CARD_BYTES ->
            "This is not an SSX 3 Rustdroid memory card: it has ${bytes.size} bytes, a card image has " +
                "$CARD_BYTES (8 MB with ECC)."
        !formatted(bytes) && !blank(bytes) ->
            "This file is the right size but is not a PS2 memory card image."
        else -> null
    }

    fun formatted(bytes: ByteArray) = bytes.size >= MAGIC.size && bytes.copyOfRange(0, MAGIC.size).contentEquals(MAGIC)

    fun blank(bytes: ByteArray) = bytes.size >= 512 && (0 until 512).all { bytes[it] == 0xFF.toByte() }

    /** Write the card to [uri]. Returns a message for the user. */
    fun export(context: Context, uri: Uri): String {
        val card = card(context)
        if (!card.isFile) return "There is no memory card yet: play and save first."
        context.contentResolver.openOutputStream(uri, "wt")?.use { out ->
            card.inputStream().use { it.copyTo(out, 1 shl 20) }
        } ?: throw IOException("cannot write to the chosen file")
        return "Memory card exported (${card.length() / 1024} KB)."
    }

    /** Replace the card with the image at [uri] (the old one kept as `.bak`). */
    fun import(context: Context, uri: Uri): String {
        val bytes = context.contentResolver.openInputStream(uri)?.use { inp ->
            // At most one byte more than a card: enough to tell it is too big.
            val buf = ByteArray(CARD_BYTES + 1)
            var n = 0
            while (n < buf.size) {
                val r = inp.read(buf, n, buf.size - n)
                if (r < 0) break
                n += r
            }
            buf.copyOf(n)
        } ?: throw IOException("cannot read the chosen file")
        problem(bytes)?.let { return it }
        val card = card(context)
        card.parentFile?.mkdirs()
        val backup = File(card.path + ".bak")
        if (card.isFile) {
            card.copyTo(backup, overwrite = true)
        }
        val partial = File(card.path + ".partial")
        FileOutputStream(partial).use {
            it.write(bytes)
            it.fd.sync()
        }
        if (!partial.renameTo(card)) {
            partial.delete()
            throw IOException("cannot replace ${card.path}")
        }
        val what = if (formatted(bytes)) "Memory card imported." else "Memory card imported (a blank, unformatted card)."
        return if (backup.isFile) "$what The previous card was kept as ${backup.name}." else what
    }
}
