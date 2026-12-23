import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  FeedbackPrefs,
  HapticLevel,
  hapticLevelFromPref,
  hapticLevelNext,
} from '../../entry/src/main/ets/v2/model/Models.ts';

describe('model/FeedbackPrefsTest', () => {
  it('model/FeedbackPrefsTest.defaultsMatchSpec', () => {
    const prefs = new FeedbackPrefs();
    assert.equal(prefs.trackpadRipple, true);
    assert.equal(prefs.trackpadHoldRing, true);
    assert.equal(prefs.trackpadHaptic, HapticLevel.MEDIUM);
    assert.equal(prefs.directRipple, true);
    assert.equal(prefs.directHoldRing, true);
    assert.equal(prefs.directHaptic, HapticLevel.MEDIUM);
    assert.equal(prefs.nativeTouchHaptic, HapticLevel.MEDIUM);
    assert.equal(prefs.keyboardWheelHaptic, HapticLevel.MEDIUM);
    assert.equal(prefs.uiHaptic, HapticLevel.MEDIUM);
    assert.equal(prefs.showScrollWheel, true);
    assert.equal(prefs.showPanWheel, true);
    assert.equal(prefs.threeFingerAutoIme, true);
    assert.equal(prefs.tapTextAutoIme, false);
    assert.equal(prefs.hasHoldCueWarning(), false);
  });

  it('model/FeedbackPrefsTest.hapticLevelCyclesInExpectedRing', () => {
    assert.equal(hapticLevelNext(HapticLevel.OFF), HapticLevel.LIGHT);
    assert.equal(hapticLevelNext(HapticLevel.LIGHT), HapticLevel.MEDIUM);
    assert.equal(hapticLevelNext(HapticLevel.MEDIUM), HapticLevel.STRONG);
    assert.equal(hapticLevelNext(HapticLevel.STRONG), HapticLevel.OFF);
  });

  it('model/FeedbackPrefsTest.hapticLevelParsesValidAndUnknownPrefs', () => {
    assert.equal(hapticLevelFromPref('off'), HapticLevel.OFF);
    assert.equal(hapticLevelFromPref('light'), HapticLevel.LIGHT);
    assert.equal(hapticLevelFromPref('medium'), HapticLevel.MEDIUM);
    assert.equal(hapticLevelFromPref('strong'), HapticLevel.STRONG);
    assert.equal(hapticLevelFromPref(null), HapticLevel.MEDIUM);
    assert.equal(hapticLevelFromPref('unexpected'), HapticLevel.MEDIUM);
  });

  it('model/FeedbackPrefsTest.prefMapRoundTripsAllFields', () => {
    const custom = new FeedbackPrefs({
      trackpadRipple: false,
      trackpadHoldRing: false,
      trackpadHaptic: HapticLevel.OFF,
      directRipple: false,
      directHoldRing: true,
      directHaptic: HapticLevel.LIGHT,
      nativeTouchHaptic: HapticLevel.STRONG,
      keyboardWheelHaptic: HapticLevel.OFF,
      uiHaptic: HapticLevel.LIGHT,
      showScrollWheel: false,
      showPanWheel: false,
      threeFingerAutoIme: false,
      tapTextAutoIme: true,
    });
    const restored = FeedbackPrefs.fromPrefMap(custom.toPrefMap());
    assert.deepEqual(restored, custom);
  });

  it('model/FeedbackPrefsTest.wheelVisibilityTogglesRoundTripAndReset', () => {
    const scrollOff = new FeedbackPrefs({ showScrollWheel: false });
    assert.notDeepEqual(scrollOff, new FeedbackPrefs());
    assert.deepEqual(FeedbackPrefs.fromPrefMap(scrollOff.toPrefMap()), scrollOff);

    const panOff = new FeedbackPrefs({ showPanWheel: false });
    assert.notDeepEqual(panOff, new FeedbackPrefs());
    assert.deepEqual(FeedbackPrefs.fromPrefMap(panOff.toPrefMap()), panOff);

    const reset = new FeedbackPrefs();
    assert.equal(reset.showScrollWheel, true);
    assert.equal(reset.showPanWheel, true);
    assert.deepEqual(FeedbackPrefs.fromPrefMap(reset.toPrefMap()), reset);
  });

  it('model/FeedbackPrefsTest.threeFingerAutoImeToggleRoundTripsAndResets', () => {
    const defaults = new FeedbackPrefs();
    const off = defaults.copy({ threeFingerAutoIme: false });
    const saved = off.toPrefMap();
    assert.equal(saved.get(FeedbackPrefs.KEY_THREE_FINGER_AUTO_IME), 'false');
    assert.deepEqual(FeedbackPrefs.fromPrefMap(saved), off);
    const withoutKey = new Map<string, string>(saved);
    withoutKey.delete(FeedbackPrefs.KEY_THREE_FINGER_AUTO_IME);
    assert.deepEqual(FeedbackPrefs.fromPrefMap(withoutKey), defaults);
  });

  it('model/FeedbackPrefsTest.tapTextAutoImeToggleRoundTripsAndResets', () => {
    const defaults = new FeedbackPrefs();
    assert.equal(defaults.tapTextAutoIme, false);
    const on = defaults.copy({ tapTextAutoIme: true });
    const saved = on.toPrefMap();
    assert.equal(saved.get(FeedbackPrefs.KEY_TAP_TEXT_AUTO_IME), 'true');
    assert.deepEqual(FeedbackPrefs.fromPrefMap(saved), on);
    const withoutKey = new Map<string, string>(saved);
    withoutKey.delete(FeedbackPrefs.KEY_TAP_TEXT_AUTO_IME);
    assert.deepEqual(FeedbackPrefs.fromPrefMap(withoutKey), defaults);
  });

  it('model/FeedbackPrefsTest.emptyPrefMapFallsBackToDefaults', () => {
    assert.deepEqual(FeedbackPrefs.fromPrefMap(new Map<string, string>()), new FeedbackPrefs());
  });

  it('model/FeedbackPrefsTest.holdCueWarningTriggersOnlyWhenBothRingAndHapticAreOff', () => {
    assert.equal(new FeedbackPrefs({ trackpadHoldRing: false, trackpadHaptic: HapticLevel.LIGHT }).hasHoldCueWarning(), false);
    assert.equal(new FeedbackPrefs({ trackpadHoldRing: true, trackpadHaptic: HapticLevel.OFF }).hasHoldCueWarning(), false);
    assert.equal(new FeedbackPrefs({ trackpadHoldRing: false, trackpadHaptic: HapticLevel.OFF }).hasHoldCueWarning(), true);
    assert.equal(new FeedbackPrefs({ directHoldRing: false, directHaptic: HapticLevel.MEDIUM }).hasHoldCueWarning(), false);
    assert.equal(new FeedbackPrefs({ directHoldRing: true, directHaptic: HapticLevel.OFF }).hasHoldCueWarning(), false);
    assert.equal(new FeedbackPrefs({ directHoldRing: false, directHaptic: HapticLevel.OFF }).hasHoldCueWarning(), true);
  });
});
