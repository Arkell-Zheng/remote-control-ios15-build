import { curves, UIContext } from '@kit.ArkUI';

/** Tactile scale constants matching Android `DesignSystem.kt` `.liquidPress`. */
export const SCALE_PRESS_DEFAULT: number = 0.962;
export const SCALE_PRESS_BUTTON: number = 0.90;
export const SCALE_PRESS_PILL: number = 0.94;
export const SCALE_PRESS_SHEET_BUTTON: number = 0.96;

/**
 * Reusable ArkUI spring & easing curves matching Android Liquid Glass motion feel.
 */
export class MotionCurves {
  /** Quick 70ms tactile compress on finger-down. */
  static liquidPressDown(): ICurve {
    return curves.initCurve(Curve.FastOutSlowIn);
  }

  /** Bouncy Apple spring release (matches Android dampingRatio=0.66, stiffness=460). */
  static liquidPressRelease(): ICurve {
    return curves.interpolatingSpring(0, 1, 460, 28);
  }

  /** MonitorSpacesPill critically damped spring (stiffness=520, damping=45.6). */
  static monitorSpacesPill(): ICurve {
    return curves.interpolatingSpring(0, 1, 520, 45.6);
  }

  /** Fullscreen floating capsule snap-to-edge spring. */
  static capsuleSnap(): ICurve {
    return curves.springMotion(0.36, 0.78);
  }

  /** Floating popover & menu spring reveal. */
  static popoverSpring(): ICurve {
    return curves.springMotion(0.30, 0.80);
  }

  /** Bottom sheet / Control Center slide spring. */
  static sheetSlide(): ICurve {
    return curves.springMotion(0.40, 0.86);
  }

  /** Switch thumb travel spring (matches Android dampingRatio=0.68, stiffness=440). */
  static switchSpring(): ICurve {
    return curves.interpolatingSpring(0, 1, 440, 28.5);
  }

  /** Switch thumb press-to-stretch spring (matches Android dampingRatio=0.68, stiffness=520). */
  static switchStretchSpring(): ICurve {
    return curves.interpolatingSpring(0, 1, 520, 31.0);
  }

  /** Clean ease-in-out curve for opacity fades and status indicators. */
  static fadeCurve(): ICurve {
    return curves.initCurve(Curve.EaseInOut);
  }
}

/**
 * Pre-configured AnimateParam factories for `.animation(...)` and `UIContext.animateTo(...)`.
 */
export class MotionParams {
  static liquidPress(pressed: boolean): AnimateParam {
    if (pressed) {
      return {
        duration: 70,
        curve: MotionCurves.liquidPressDown(),
      };
    }
    return {
      curve: MotionCurves.liquidPressRelease(),
    };
  }

  static monitorSpacesPill(): AnimateParam {
    return {
      curve: MotionCurves.monitorSpacesPill(),
    };
  }

  static capsuleSnap(): AnimateParam {
    return {
      curve: MotionCurves.capsuleSnap(),
    };
  }

  static popover(): AnimateParam {
    return {
      curve: MotionCurves.popoverSpring(),
    };
  }

  static sheet(): AnimateParam {
    return {
      curve: MotionCurves.sheetSlide(),
    };
  }

  static switchToggle(): AnimateParam {
    return {
      curve: MotionCurves.switchSpring(),
    };
  }

  static switchStretch(): AnimateParam {
    return {
      curve: MotionCurves.switchStretchSpring(),
    };
  }

  static switchTrack(darkOverlay: boolean): AnimateParam {
    return {
      duration: darkOverlay ? 220 : 200,
      curve: MotionCurves.fadeCurve(),
    };
  }

  static fade(durationMs: number = 180): AnimateParam {
    return {
      duration: durationMs,
      curve: MotionCurves.fadeCurve(),
    };
  }
}

/**
 * Reusable ArkUI TransitionEffect presets for floating Liquid Glass surfaces.
 */
export class MotionTransitions {
  static popover(): TransitionEffect {
    return TransitionEffect.OPACITY
      .combine(TransitionEffect.scale({ x: 0.92, y: 0.92 }))
      .animation(MotionParams.popover());
  }

  static sheet(): TransitionEffect {
    return TransitionEffect.OPACITY
      .combine(TransitionEffect.translate({ y: 48 }))
      .animation(MotionParams.sheet());
  }

  static pill(): TransitionEffect {
    return TransitionEffect.OPACITY
      .combine(TransitionEffect.scale({ x: 0.95, y: 0.95 }))
      .animation(MotionParams.capsuleSnap());
  }

  static fade(durationMs: number = 180): TransitionEffect {
    return TransitionEffect.OPACITY.animation(MotionParams.fade(durationMs));
  }
}

/**
 * Explicit UIContext-scoped animation helpers (never uses deprecated global `animateTo`).
 */
export function animateSpring(uiContext: UIContext, param: AnimateParam, updater: () => void): void {
  uiContext.animateTo(param, updater);
}

export function animateFade(uiContext: UIContext, updater: () => void, durationMs: number = 180): void {
  uiContext.animateTo(MotionParams.fade(durationMs), updater);
}

export function animateScale(uiContext: UIContext, pressed: boolean, updater: () => void): void {
  uiContext.animateTo(MotionParams.liquidPress(pressed), updater);
}

export function animateMonitorPill(uiContext: UIContext, updater: () => void): void {
  uiContext.animateTo(MotionParams.monitorSpacesPill(), updater);
}
