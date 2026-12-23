export enum ThreeFingerKeyboardAction {
  OpenBarOnly = 'OpenBarOnly',
  OpenBarAndDirectIme = 'OpenBarAndDirectIme',
  CloseBar = 'CloseBar',
}

export function resolveThreeFingerKeyboardAction(
  autoImeEnabled: boolean,
  inputBarOpen: boolean,
): ThreeFingerKeyboardAction {
  if (inputBarOpen) {
    return ThreeFingerKeyboardAction.CloseBar;
  }
  if (autoImeEnabled) {
    return ThreeFingerKeyboardAction.OpenBarAndDirectIme;
  }
  return ThreeFingerKeyboardAction.OpenBarOnly;
}

/**
 * Returns 0ms for normal user-initiated IME dismiss (so the top capsule closes in lockstep
 * with frame 0 of the system IME hide animation), or the remaining suppression window when
 * we are mid-way through an intentional Direct <-> Draft focus handoff.
 */
export function imeDismissDelayMs(nowMs: number, suppressUntilMs: number): number {
  const remaining = suppressUntilMs - nowMs;
  return remaining > 0 ? remaining : 0;
}
