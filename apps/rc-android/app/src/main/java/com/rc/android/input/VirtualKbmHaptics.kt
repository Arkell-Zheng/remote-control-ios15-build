package com.rc.android.input

import android.content.Context
import android.os.Build
import android.os.SystemClock
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import android.provider.Settings
import android.util.Log
import java.util.concurrent.atomic.AtomicLong

enum class KbmHapticCue {
    KEY_CLICK,
    TRIGGER_HEAVY,
    WHEEL_OPEN,
    WHEEL_TICK,
    STICK_EDGE,
    TURBO_PULSE,
    LOOK_TOUCH,
}

data class ResolvedHaptic(
    val role: HapticRole,
    val strength: Float,
    val style: HapticStyle,
)

internal const val KBM_HAPTIC_MIN_INTERVAL_MS = 18L

fun resolveKbmHaptic(
    level: KbmControlHaptic,
    cue: KbmHapticCue,
): ResolvedHaptic? {
    val style: HapticStyle
    val strength: Float
    when (level) {
        KbmControlHaptic.OFF -> return null
        KbmControlHaptic.LIGHT -> {
            style = HapticStyle.SOFT
            strength = 0.35f
        }
        KbmControlHaptic.MEDIUM -> {
            style = HapticStyle.CRISP
            strength = 0.60f
        }
        KbmControlHaptic.STRONG -> {
            style = HapticStyle.HEAVY
            strength = 1.00f
        }
    }
    val role = when (cue) {
        KbmHapticCue.TRIGGER_HEAVY -> HapticRole.SHOULDER
        KbmHapticCue.KEY_CLICK,
        KbmHapticCue.WHEEL_OPEN -> HapticRole.FACE
        KbmHapticCue.WHEEL_TICK,
        KbmHapticCue.STICK_EDGE,
        KbmHapticCue.TURBO_PULSE,
        KbmHapticCue.LOOK_TOUCH -> HapticRole.STICK_EDGE
    }
    return ResolvedHaptic(
        role = role,
        strength = strength,
        style = style,
    )
}

internal fun Vibrator.vibrateTouch(context: Context, effect: VibrationEffect) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        vibrate(effect, VibrationAttributes.createForUsage(VibrationAttributes.USAGE_TOUCH))
    } else {
        @Suppress("DEPRECATION")
        val enabled = Settings.System.getInt(context.contentResolver, Settings.System.HAPTIC_FEEDBACK_ENABLED, 1)
        if (enabled != 0) vibrate(effect)
    }
}

class VirtualKbmHapticsPlayer(
    context: Context,
    private val clockMs: () -> Long = SystemClock::elapsedRealtime,
) {
    private val appContext = context.applicationContext
    private val lastPlayedMs = AtomicLong(Long.MIN_VALUE)

    fun play(level: KbmControlHaptic, cue: KbmHapticCue) {
        val resolved = resolveKbmHaptic(level, cue) ?: return
        if (!tryAcquireThrottle()) return
        dispatch(level, resolved)
    }

    fun playPreview(level: KbmControlHaptic, cue: KbmHapticCue = KbmHapticCue.KEY_CLICK) {
        val resolved = resolveKbmHaptic(level, cue) ?: return
        lastPlayedMs.set(clockMs())
        dispatch(level, resolved)
    }

    private fun dispatch(level: KbmControlHaptic, resolved: ResolvedHaptic) {
        try {
            val vib = VirtualGamepadHaptics.getVibrator(appContext) ?: return
            val supportsPrimitives = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                vib.areAllPrimitivesSupported(VibrationEffect.Composition.PRIMITIVE_CLICK)
            if (supportsPrimitives || vib.hasAmplitudeControl()) {
                VirtualGamepadHaptics.playKeyHaptic(
                    context = appContext,
                    role = resolved.role,
                    strength = resolved.strength,
                    style = resolved.style,
                    preview = true,
                )
                return
            }
            // Devices without primitive or amplitude control (e.g. ColorOS/Oplus) bucket OneShot
            // durations >= ~14ms into the same heavy prebaked waveform. Map the 3 levels to 3
            // distinct hardware effects so LIGHT / MEDIUM / STRONG step smoothly.
            val effect = when (level) {
                KbmControlHaptic.OFF -> return
                KbmControlHaptic.LIGHT ->
                    VibrationEffect.createOneShot(8L, VibrationEffect.DEFAULT_AMPLITUDE)
                KbmControlHaptic.MEDIUM ->
                    VibrationEffect.createPredefined(VibrationEffect.EFFECT_CLICK)
                KbmControlHaptic.STRONG ->
                    VibrationEffect.createOneShot(30L, VibrationEffect.DEFAULT_AMPLITUDE)
            }
            vib.vibrateTouch(appContext, effect)
        } catch (e: SecurityException) {
            Log.w("VirtualKbmHaptics", "Touch feedback rejected", e)
        }
    }

    private fun tryAcquireThrottle(): Boolean {
        while (true) {
            val prev = lastPlayedMs.get()
            val now = clockMs()
            if (prev != Long.MIN_VALUE && now - prev < KBM_HAPTIC_MIN_INTERVAL_MS) {
                return false
            }
            if (lastPlayedMs.compareAndSet(prev, now)) {
                return true
            }
        }
    }
}
