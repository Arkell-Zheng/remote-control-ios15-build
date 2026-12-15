package com.rc.android.ui

import android.content.Context
import android.os.Build
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.provider.Settings
import android.util.Log
import com.rc.android.input.VirtualGamepadHaptics
import com.rc.android.model.TouchMode

internal fun holdRingRadiusDp(mode: TouchMode): Int = if (mode == TouchMode.Direct) 36 else 24

internal fun touchHapticsAllowed(enabled: Boolean, rumbling: Boolean): Boolean = enabled && !rumbling

// Android 11 reports composition support, not support for the requested primitive.
internal fun useTouchHapticPrimitive(sdk: Int, primitiveSupported: () -> Boolean): Boolean =
    sdk >= 31 && primitiveSupported()

internal fun playTouchHaptic(context: Context, heavy: Boolean = false) {
    // Retain the explicit touch opt-out for the custom vibrator fallback.
    @Suppress("DEPRECATION")
    val enabled = Settings.System.getInt(
        context.contentResolver, Settings.System.HAPTIC_FEEDBACK_ENABLED, 1,
    ) != 0

    // Serialize the idle check and playback with incoming gamepad rumble.
    synchronized(VirtualGamepadHaptics) {
        if (!touchHapticsAllowed(enabled, VirtualGamepadHaptics.isRumbleActive())) return
        val vibrator = VirtualGamepadHaptics.getVibrator(context) ?: return
        val sdk = Build.VERSION.SDK_INT
        val primitive = if (heavy) VibrationEffect.Composition.PRIMITIVE_CLICK
            else VibrationEffect.Composition.PRIMITIVE_TICK
        val effect = if (useTouchHapticPrimitive(sdk) { vibrator.areAllPrimitivesSupported(primitive) }) {
            VibrationEffect.startComposition()
                .addPrimitive(primitive, if (heavy) 0.85f else 0.55f)
                .compose()
        } else {
            val amplitude = if (vibrator.hasAmplitudeControl()) {
                if (heavy) 185 else 105
            } else VibrationEffect.DEFAULT_AMPLITUDE
            VibrationEffect.createOneShot(if (heavy) 17L else 9L, amplitude)
        }
        try {
            if (sdk >= 33) {
                vibrator.vibrate(effect, VibrationAttributes.createForUsage(VibrationAttributes.USAGE_TOUCH))
            } else {
                vibrator.vibrate(effect)
            }
        } catch (e: SecurityException) {
            Log.w("TouchHaptics", "Touch feedback rejected", e)
        }
    }
}
