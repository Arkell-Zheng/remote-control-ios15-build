package com.rc.android.ui

import com.rc.android.model.TouchMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TouchHapticsTest {
    @Test
    fun holdRingRadiusMatchesTouchMode() {
        assertEquals(36, holdRingRadiusDp(TouchMode.Direct))
        assertEquals(24, holdRingRadiusDp(TouchMode.Trackpad))
    }

    @Test
    fun touchFeedbackYieldsToOptOutAndRumble() {
        assertFalse(touchHapticsAllowed(enabled = false, rumbling = false))
        assertFalse(touchHapticsAllowed(enabled = true, rumbling = true))
        assertTrue(touchHapticsAllowed(enabled = true, rumbling = false))
    }

    @Test
    fun android10And11UsePulsesWithoutQueryingPrimitives() {
        for (sdk in 29..30) {
            assertFalse(useTouchHapticPrimitive(sdk) { error("unexpected probe") })
        }
    }

    @Test
    fun android12AndNewerUseExactlyOneSupportedEffect() {
        for (sdk in 31..35) {
            assertTrue(useTouchHapticPrimitive(sdk) { true })
            assertFalse(useTouchHapticPrimitive(sdk) { false })
        }
    }
}
