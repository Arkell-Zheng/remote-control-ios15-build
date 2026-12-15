package com.rc.android.state

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.util.Log
import androidx.core.content.FileProvider
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Owns one listener; system clipboard access and sync state stay on the main thread. */
internal class ClipboardSyncManager(
    private val context: Context,
    private val scope: CoroutineScope,
    private val canSend: (Long) -> Boolean,
    private val send: (Long, ClipboardPayload, Boolean) -> Unit,
    private val unavailable: () -> Unit,
) {
    private val clipboard = context.getSystemService(ClipboardManager::class.java)
    private val logic = ClipboardSyncLogic()
    private val cache = File(context.cacheDir, "clipboard")
    private var token: Long? = null
    private var focused = false
    private var applying = false
    private var baseline: Long? = null
    private var baselined = false
    private var job: Job? = null
    private var readAgain = false
    private var manual = false
    private var lastPublishedImage: String? = null
    private val listener = ClipboardManager.OnPrimaryClipChangedListener {
        if (focused && !applying) refresh()
    }

    init { clipboard.addPrimaryClipChangedListener(listener) }

    fun session(value: Long?) {
        if (token == value) return
        token = value
        logic.reset()
        baselined = false
        manual = false
        readAgain = false
        if (focused && value != null) captureBaseline()
    }

    fun enabled(value: Boolean) {
        logic.enabled = value
        if (focused) captureBaseline()
    }

    fun focus(value: Boolean) {
        focused = value
        if (value) refresh()
    }

    fun remote(session: Long, format: Int, bytes: ByteArray) {
        if (token != session || !logic.enabled) return
        val payload = ClipboardPayload.decode(format, bytes) ?: return
        logic.receive(payload)
        if (focused) refresh()
    }

    fun resume() { if (focused) refresh() }

    fun sendNow() {
        if (!focused || token?.let(canSend) != true) { unavailable(); return }
        manual = true
        refresh()
    }

    private fun captureBaseline() {
        baseline = clipboard.primaryClipDescription?.timestamp
        baselined = true
    }

    private fun refresh() {
        val id = token ?: return
        if (!focused || (!logic.enabled && !manual)) return
        if (job?.isActive == true) { readAgain = true; return }
        job = scope.launch {
            var explicit = false
            try {
                val remote = if (manual || !canSend(id)) null else logic.pendingRemote
                if (remote != null) {
                    val clip = try {
                        if (remote.text != null) ClipData.newPlainText("Remote Control", remote.text)
                        else {
                            val protectedName = lastPublishedImage
                            withContext(Dispatchers.IO) { cacheImage(remote.bytes, protectedName) }
                        }
                    } catch (e: IOException) {
                        Log.w("ClipboardSync", "Cannot cache incoming picture", e)
                        logic.discard(remote)
                        null
                    }
                    if (clip != null && focused && token == id && canSend(id) && logic.enabled && logic.pendingRemote === remote) {
                        applying = true
                        try {
                            clipboard.setPrimaryClip(clip)
                            lastPublishedImage = clip.getItemAt(0).uri?.lastPathSegment
                            captureBaseline()
                            logic.applied(remote)
                        } finally { applying = false }
                    }
                }
                if (!focused || token != id || !canSend(id)) return@launch
                explicit = manual
                manual = false
                val timestamp = clipboard.primaryClipDescription?.timestamp
                if (!explicit && (!logic.enabled || !baselined || baseline == timestamp)) {
                    if (!baselined) captureBaseline()
                    return@launch
                }
                baseline = timestamp
                baselined = true
                val clip = clipboard.primaryClip
                val item = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)
                val text = item?.text
                val uri = item?.uri
                val payload = when {
                    text != null && text.length in 1..ClipboardPayload.MAX_TEXT ->
                        ClipboardPayload.decode(ClipboardPayload.TEXT, text.toString().toByteArray(Charsets.UTF_8))
                    uri?.scheme == "content" -> withContext(Dispatchers.IO) { readImage(uri) }
                    else -> null
                }
                if (focused && token == id && canSend(id) && clipboard.primaryClipDescription?.timestamp == timestamp) {
                    if (payload != null && logic.outgoing(payload, explicit)) send(id, payload, explicit)
                    else if (explicit) unavailable()
                }
            } catch (e: SecurityException) {
                Log.w("ClipboardSync", "Clipboard access denied", e)
                if (explicit || manual) unavailable()
                manual = false
            } catch (e: IOException) {
                Log.w("ClipboardSync", "Clipboard image unavailable", e)
                if (explicit) unavailable()
            } finally {
                job = null
                if (readAgain) { readAgain = false; refresh() }
            }
        }
    }

    private fun cacheImage(bytes: ByteArray, protectedName: String?): ClipData {
        if (!cache.isDirectory && !cache.mkdirs()) throw IOException("Cannot create clipboard cache")
        val file = File(cache, UUID.randomUUID().toString() + ".png")
        file.writeBytes(bytes)
        cache.listFiles()?.filter { it.isFile && it != file && it.name != protectedName }
            ?.sortedByDescending { it.lastModified() }?.drop(2)?.forEach {
                if (!it.delete()) Log.w("ClipboardSync", "Cannot prune clipboard cache")
            }
        val uri = FileProvider.getUriForFile(context, context.packageName + ".update", file)
        return ClipData.newUri(context.contentResolver, "Remote Control image", uri)
    }

    private fun readImage(uri: Uri): ClipboardPayload? {
        val resolver = context.contentResolver
        if (resolver.getType(uri)?.startsWith("image/") != true) return null
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
        val opts = BitmapFactory.Options()
        var sample = 1
        while ((bounds.outWidth.toLong() + sample - 1) / sample *
            ((bounds.outHeight.toLong() + sample - 1) / sample) > ClipboardPayload.MAX_PIXELS) {
            sample *= 2
        }
        opts.inSampleSize = sample
        val bitmap = resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, opts) } ?: return null
        try {
            if (bitmap.width.toLong() * bitmap.height > ClipboardPayload.MAX_PIXELS) return null
            val bytes = ByteArrayOutputStream()
            val output = object : OutputStream() {
                override fun write(value: Int) {
                    if (bytes.size() >= ClipboardPayload.MAX_PNG) throw IOException("Clipboard image exceeds limit")
                    bytes.write(value)
                }
                override fun write(data: ByteArray, off: Int, len: Int) {
                    if (len > ClipboardPayload.MAX_PNG - bytes.size()) throw IOException("Clipboard image exceeds limit")
                    bytes.write(data, off, len)
                }
            }
            return if (bitmap.compress(Bitmap.CompressFormat.PNG, 100, output))
                ClipboardPayload.decode(ClipboardPayload.PNG, bytes.toByteArray()) else null
        } finally {
            bitmap.recycle()
        }
    }

    fun close() {
        token = null
        job?.cancel()
        clipboard.removePrimaryClipChangedListener(listener)
        logic.reset()
    }
}
