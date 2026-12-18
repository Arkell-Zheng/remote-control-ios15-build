package com.rc.android.ui

import com.rc.android.ui.ThreeFingerKeyboardAction.NoOp
import com.rc.android.ui.ThreeFingerKeyboardAction.OpenBarAndDirectIme
import com.rc.android.ui.ThreeFingerKeyboardAction.ToggleBar
import org.junit.Assert.assertEquals
import org.junit.Test

class ThreeFingerKeyboardTest {
    @Test
    fun collapsedBarOpensWithDirectIme() {
        assertEquals(OpenBarAndDirectIme, action(barOpen = false))
    }

    @Test
    fun directImeVisibleOrAnimatingInDoesNotToggle() {
        assertEquals(NoOp, action(mode = MorphImeMode.Direct, visible = true))
        assertEquals(NoOp, action(mode = MorphImeMode.Direct, targetVisible = true))
    }

    @Test
    fun backDismissedImeReopensWithBarStillOpen() {
        assertEquals(OpenBarAndDirectIme, action(mode = MorphImeMode.None))
        assertEquals(OpenBarAndDirectIme, action(mode = MorphImeMode.Direct))
    }

    @Test
    fun toolbarOnlyOrPcKeyboardRequestsDirectImeRatherThanClosingBar() {
        // The PC keyboard is independent: both states use MorphImeMode.None.
        assertEquals(OpenBarAndDirectIme, action(barOpen = true, mode = MorphImeMode.None))
    }

    @Test
    fun visibleDraftImeSwitchesToDirect() {
        assertEquals(OpenBarAndDirectIme, action(mode = MorphImeMode.Draft, visible = true))
    }

    @Test
    fun preferenceOffAlwaysUsesLegacyBarToggle() {
        assertEquals(ToggleBar, action(enabled = false, barOpen = false))
        assertEquals(ToggleBar, action(enabled = false, mode = MorphImeMode.Direct, visible = true))
    }

    private fun action(
        enabled: Boolean = true,
        barOpen: Boolean = true,
        mode: MorphImeMode = MorphImeMode.None,
        visible: Boolean = false,
        targetVisible: Boolean = false,
    ) = resolveThreeFingerKeyboardAction(enabled, barOpen, mode, visible, targetVisible)
}
