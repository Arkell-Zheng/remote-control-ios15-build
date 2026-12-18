package com.rc.android.ui

internal enum class ThreeFingerKeyboardAction { ToggleBar, OpenBarAndDirectIme, NoOp }

internal fun resolveThreeFingerKeyboardAction(
    autoImeEnabled: Boolean,
    inputBarOpen: Boolean,
    morphImeMode: MorphImeMode,
    imeVisible: Boolean,
    imeTargetVisible: Boolean,
): ThreeFingerKeyboardAction = when {
    !autoImeEnabled -> ThreeFingerKeyboardAction.ToggleBar
    inputBarOpen && morphImeMode == MorphImeMode.Direct && (imeVisible || imeTargetVisible) ->
        ThreeFingerKeyboardAction.NoOp
    else -> ThreeFingerKeyboardAction.OpenBarAndDirectIme
}
