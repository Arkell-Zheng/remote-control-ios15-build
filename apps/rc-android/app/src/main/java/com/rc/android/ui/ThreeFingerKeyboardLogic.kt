package com.rc.android.ui

internal enum class ThreeFingerKeyboardAction { OpenBarOnly, OpenBarAndDirectIme, CloseBar }

internal fun resolveThreeFingerKeyboardAction(
    autoImeEnabled: Boolean,
    inputBarOpen: Boolean,
): ThreeFingerKeyboardAction = when {
    inputBarOpen -> ThreeFingerKeyboardAction.CloseBar
    autoImeEnabled -> ThreeFingerKeyboardAction.OpenBarAndDirectIme
    else -> ThreeFingerKeyboardAction.OpenBarOnly
}

/**
 * Returns 0ms for normal user-initiated IME dismiss (so the top capsule closes in lockstep
 * with frame 0 of the system IME hide animation), or the remaining suppression window when
 * we are mid-way through an intentional Direct <-> Draft focus handoff.
 */
internal fun imeDismissDelayMs(nowMs: Long, suppressUntilMs: Long): Long =
    (suppressUntilMs - nowMs).coerceAtLeast(0L)
