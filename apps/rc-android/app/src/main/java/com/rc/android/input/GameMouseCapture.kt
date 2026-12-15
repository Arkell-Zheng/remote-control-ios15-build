package com.rc.android.input

import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewTreeObserver
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.rc.android.model.AppLayer
import com.rc.android.model.SessionPhase
import com.rc.android.state.RcViewModel

/** Window-scoped mouse capture: supports both host-driven auto-capture (external mouse) and manual opt-in. */
class GameMouseCapture(private val vm: RcViewModel) {
    private var target by mutableStateOf<View?>(null)
    val armed get() = target != null
    var granted by mutableStateOf(false)
        private set
    private var onDenied: (() -> Unit)? = null
    private var returningToAbsolute = false
    private val motion = MouseDeltas(vm::sendMouseDelta)
    private val autoPolicy = AutoGameMousePolicy()
    internal val absoluteFallback get() = autoPolicy.suppressed
    private val focusChange = ViewTreeObserver.OnGlobalFocusChangeListener { old, new ->
        if (old === target && new !== target) releaseByUser()
    }
    private val releaseIfDenied = Runnable {
        val view = target ?: return@Runnable
        if (view.hasPointerCapture()) {
            onCaptureChanged(true, view)
        } else {
            val notify = onDenied
            finishCapture(keepButtons = !granted)
            notify?.invoke()
        }
    }

    fun start(root: View, unavailable: () -> Unit) {
        startCapture(root, manual = true) {
            autoPolicy.onManualRelease(vm.ui.value.remoteRelativeMouse)
            unavailable()
        }
    }

    fun syncRemote(
        root: View,
        remoteActive: Boolean,
        externalMouseActive: Boolean,
        available: Boolean,
    ) {
        when (autoPolicy.sync(remoteActive, externalMouseActive, available, armed)) {
            AutoGameMouseAction.START_AUTO -> startCapture(root, manual = false) {
                // Android declined. Keep absolute input usable; do not request again on this host hint.
                autoPolicy.onManualRelease(vm.ui.value.remoteRelativeMouse)
            }
            AutoGameMouseAction.STOP_AUTO -> {
                val view = target
                if (granted && view?.hasPointerCapture() == true) {
                    // Keep receiving physical button-up events until Android actually gives capture back.
                    returningToAbsolute = true
                    view.releasePointerCapture()
                } else finishCapture(keepButtons = true)
            }
            AutoGameMouseAction.NONE -> Unit
        }
    }

    private fun startCapture(root: View, manual: Boolean, unavailable: () -> Unit) {
        val state = vm.ui.value
        if (state.layer != AppLayer.Fullscreen || state.sessionPhase != SessionPhase.Connected ||
            !root.hasWindowFocus()) return unavailable()
        if (armed) return
        // The last hover may predate an unplug. No polling, only check on an auto request.
        if (!manual && InputDevice.getDeviceIds().none { id ->
                InputDevice.getDevice(id)?.let { it.isExternal && !it.isVirtual &&
                    (it.supportsSource(InputDevice.SOURCE_MOUSE) || it.supportsSource(InputDevice.SOURCE_MOUSE_RELATIVE))
                } == true
            }) return unavailable()
        if (!root.hasFocus() && !root.requestFocus()) return unavailable()
        val view = root.findFocus() ?: return unavailable()
        // The same button tracker serves ordinary and captured input. In particular, keep
        // the physical right button held when its press is what made the host enter mouselook.
        if (manual) autoPolicy.onManualStart()
        target = view
        onDenied = unavailable
        view.viewTreeObserver.addOnGlobalFocusChangeListener(focusChange)
        view.setOnCapturedPointerListener { _, e -> captured(e) }
        view.requestPointerCapture()
        view.postDelayed(releaseIfDenied, 1000)
    }

    fun onCaptureChanged(hasCapture: Boolean, decor: View) {
        // A grant can arrive after Back or pause cancelled a pending request.
        val validTarget = target?.let { it.hasFocus() && it.hasWindowFocus() } == true
        when (captureNotice(hasCapture, validTarget, granted)) {
            CaptureNotice.GRANT -> {
                granted = true
                target?.removeCallbacks(releaseIfDenied)
            }
            CaptureNotice.REJECT -> {
                release()
                decor.releasePointerCapture()
            }
            CaptureNotice.LOSS -> if (returningToAbsolute) finishCapture(keepButtons = true) else releaseByUser()
            CaptureNotice.IGNORE -> Unit
        }
    }

    fun releaseByUser() {
        autoPolicy.onManualRelease(vm.ui.value.remoteRelativeMouse)
        release()
    }

    fun resetSession() {
        autoPolicy.reset()
        release()
    }

    fun release() = finishCapture(keepButtons = false)

    private fun finishCapture(keepButtons: Boolean) {
        autoPolicy.onSystemRelease()
        val view = target ?: return
        target = null
        granted = false
        returningToAbsolute = false
        onDenied = null
        view.removeCallbacks(releaseIfDenied)
        if (view.viewTreeObserver.isAlive) view.viewTreeObserver.removeOnGlobalFocusChangeListener(focusChange)
        view.setOnCapturedPointerListener(null)
        view.releasePointerCapture()
        motion.reset()
        if (!keepButtons) vm.externalMouseState.releaseAll(vm::sendMouseButton)
    }

    private fun captured(e: MotionEvent): Boolean {
        if (!armed) return false
        val state = vm.ui.value
        if (state.layer != AppLayer.Fullscreen || state.sessionPhase != SessionPhase.Connected) {
            release()
            return true
        }
        // Only SOURCE_MOUSE_RELATIVE guarantees that X/Y are deltas. For an OEM
        // event marked as an ordinary mouse use its relative axes, never its screen position.
        val relative = e.isFromSource(InputDevice.SOURCE_MOUSE_RELATIVE)
        if (!relative && !e.isFromSource(InputDevice.SOURCE_MOUSE)) return false
        when (e.actionMasked) {
            MotionEvent.ACTION_MOVE, MotionEvent.ACTION_HOVER_MOVE -> {
                if (returningToAbsolute) return true
                val ax = if (relative) MotionEvent.AXIS_X else MotionEvent.AXIS_RELATIVE_X
                val ay = if (relative) MotionEvent.AXIS_Y else MotionEvent.AXIS_RELATIVE_Y
                var dx = e.getAxisValue(ax)
                var dy = e.getAxisValue(ay)
                for (i in 0 until e.historySize) {
                    dx += e.getHistoricalAxisValue(ax, i)
                    dy += e.getHistoricalAxisValue(ay, i)
                }
                motion.add(dx, dy)
            }
            MotionEvent.ACTION_SCROLL -> {
                val v = (e.getAxisValue(MotionEvent.AXIS_VSCROLL) * 120).toInt()
                val h = (e.getAxisValue(MotionEvent.AXIS_HSCROLL) * 120).toInt()
                if (v != 0) vm.sendWheel(v, false)
                if (h != 0) vm.sendWheel(h, true)
            }
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP,
            MotionEvent.ACTION_BUTTON_PRESS, MotionEvent.ACTION_BUTTON_RELEASE -> {
                val mask = e.buttonState
                fun has(bit: Int) = mask and bit != 0
                val buttons = ExternalMouseButtons.fromFlags(has(MotionEvent.BUTTON_PRIMARY),
                    has(MotionEvent.BUTTON_SECONDARY), has(MotionEvent.BUTTON_TERTIARY),
                    has(MotionEvent.BUTTON_BACK), has(MotionEvent.BUTTON_FORWARD))
                if (e.actionMasked == MotionEvent.ACTION_DOWN || e.actionMasked == MotionEvent.ACTION_BUTTON_PRESS)
                    vm.externalMouseState.onPress(buttons, e.eventTime, vm::sendMouseButton)
                else vm.externalMouseState.onRelease(buttons.isNotEmpty(), buttons, e.eventTime, vm::sendMouseButton)
            }
            MotionEvent.ACTION_CANCEL -> releaseByUser()
        }
        return true
    }
}

// Keep fractional counts between batches, and split an unusually large batch at the wire's i16 limit.
internal class MouseDeltas(private val send: (Int, Int) -> Unit) {
    private var x = 0f
    private var y = 0f
    fun reset() { x = 0f; y = 0f }

    fun add(dx: Float, dy: Float) {
        if (!dx.isFinite() || !dy.isFinite()) return
        // A broken driver must not turn one event into thousands of network messages.
        x += dx.coerceIn(-131072f, 131068f)
        y += dy.coerceIn(-131072f, 131068f)
        var ix = x.toInt()
        var iy = y.toInt()
        x -= ix
        y -= iy
        while (ix != 0 || iy != 0) {
            val a = ix.coerceIn(-32768, 32767)
            val b = iy.coerceIn(-32768, 32767)
            send(a, b)
            ix -= a
            iy -= b
        }
    }
}

internal enum class GameMouseCursor { SESSION, NATIVE, HIDDEN }

internal fun gameMouseCursor(
    armed: Boolean,
    relative: Boolean,
    absoluteFallback: Boolean,
    shapeVisible: Boolean,
    touchTrackpad: Boolean = false,
    trackpadMoved: Boolean = false,
) = when {
    armed -> GameMouseCursor.HIDDEN
    touchTrackpad -> if (shapeVisible || trackpadMoved) GameMouseCursor.SESSION else GameMouseCursor.HIDDEN
    relative && absoluteFallback -> GameMouseCursor.NATIVE
    relative || !shapeVisible -> GameMouseCursor.HIDDEN
    else -> GameMouseCursor.SESSION
}

internal enum class CaptureNotice { GRANT, REJECT, LOSS, IGNORE }

internal fun captureNotice(hasCapture: Boolean, validTarget: Boolean, previouslyGranted: Boolean) = when {
    hasCapture && validTarget -> CaptureNotice.GRANT
    hasCapture -> CaptureNotice.REJECT
    previouslyGranted -> CaptureNotice.LOSS
    else -> CaptureNotice.IGNORE // stale loss while a replacement request is still pending
}

internal enum class AutoGameMouseAction {
    NONE,
    START_AUTO,
    STOP_AUTO,
}

internal class AutoGameMousePolicy {
    var suppressed by mutableStateOf(false)
        private set
    var manual: Boolean = false
        private set

    fun reset() {
        suppressed = false
        manual = false
    }

    fun onManualStart() {
        suppressed = false
        manual = true
    }

    fun onManualRelease(remoteActive: Boolean) {
        if (remoteActive) suppressed = true
        manual = false
    }

    fun onSystemRelease() {
        manual = false
    }

    fun sync(
        remoteActive: Boolean,
        externalMouseActive: Boolean,
        available: Boolean,
        armed: Boolean,
    ): AutoGameMouseAction {
        if (!remoteActive) {
            suppressed = false
            return if (armed && !manual) AutoGameMouseAction.STOP_AUTO else AutoGameMouseAction.NONE
        }
        if (armed) return AutoGameMouseAction.NONE
        return if (externalMouseActive && available && !suppressed) {
            manual = false
            AutoGameMouseAction.START_AUTO
        } else {
            AutoGameMouseAction.NONE
        }
    }
}
