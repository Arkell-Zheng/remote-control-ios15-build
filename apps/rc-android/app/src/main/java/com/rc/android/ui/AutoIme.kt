package com.rc.android.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset

/** UI-thread state. A receipt can consume exactly one confirmed tap in this interaction. */
internal class AutoIme {
    data class Owner(val field: Long, val anchor: Offset, val openedBar: Boolean)
    private data class Tap(val seq: Long, val sentMs: Long, val anchor: Offset)

    var interaction = 1L
        private set
    var owner by mutableStateOf<Owner?>(null)
        private set
    private var pending: Tap? = null
    private var dismissedField = 0L

    fun invalidate() {
        interaction++
        pending = null
    }

    fun confirm(gesture: Long?, anchor: Offset, nowMs: Long, sendUp: () -> Long?): Boolean {
        if (gesture != interaction) return false
        pending = Tap(sendUp() ?: return false, nowMs, anchor)
        return true
    }

    fun receive(seq: Long, field: Long, nowMs: Long, barOpen: Boolean) {
        val tap = pending ?: return
        if (tap.seq != seq) return
        pending = null
        if (nowMs - tap.sentMs !in 0L..800L) return
        if (field == 0L) {
            dismissedField = 0
            owner = null
        } else if (field != dismissedField) {
            dismissedField = 0
            owner = Owner(field, tap.anchor, owner?.openedBar ?: !barOpen)
        }
    }

    /** User hid the IME or started using the keyboard bar. It is no longer ours. */
    fun manual() {
        invalidate()
        owner?.let { dismissedField = it.field }
        owner = null
    }

    fun reset(clearDismissed: Boolean = true) {
        invalidate()
        if (clearDismissed) dismissedField = 0
        owner = null
    }
}

internal fun imeViewportShift(y: Float, height: Float, top: Int, bottom: Int, margin: Float): Float {
    if (height <= 0 || (top <= 0 && bottom <= 0)) return 0f
    val visibleTop = top + margin
    val visibleBottom = (height - bottom - margin).coerceAtLeast(visibleTop)
    return when {
        bottom > 0 && y > visibleBottom -> visibleBottom - y
        y < visibleTop -> visibleTop - y
        else -> 0f
    }
}
