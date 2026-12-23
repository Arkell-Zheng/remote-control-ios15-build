import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  FullscreenOrientation,
  fullscreenOrientationFromPref,
  QualityPrefs,
  RcUiState,
  TouchMode,
  touchModeFromPref,
  VdisplayPref,
} from '../../entry/src/main/ets/v2/model/Models.ts';
import { deviceQualityPrefix } from '../../entry/src/main/ets/v2/state/PrefsModel.ts';

describe('state/UserPrefsMemoryTest', () => {
  it('touchModePrefRoundTrips', () => {
    assert.equal(touchModeFromPref(TouchMode.Direct), TouchMode.Direct);
    assert.equal(touchModeFromPref(TouchMode.Trackpad), TouchMode.Trackpad);
    assert.equal(touchModeFromPref(null), TouchMode.Trackpad);
    assert.equal(touchModeFromPref('unknown'), TouchMode.Trackpad);
  });

  it('fullscreenOrientationPrefRoundTrips', () => {
    assert.equal(
      fullscreenOrientationFromPref(FullscreenOrientation.Landscape),
      FullscreenOrientation.Landscape,
    );
    assert.equal(
      fullscreenOrientationFromPref(FullscreenOrientation.Portrait),
      FullscreenOrientation.Portrait,
    );
    assert.equal(
      fullscreenOrientationFromPref(FullscreenOrientation.Auto),
      FullscreenOrientation.Auto,
    );
    assert.equal(fullscreenOrientationFromPref(null), FullscreenOrientation.Auto);
    assert.equal(fullscreenOrientationFromPref('bogus'), FullscreenOrientation.Auto);
  });

  it('withoutSessionPreservesGlobalUserPreferencesAndClearsPerHostQuality', () => {
    const state = new RcUiState({
      touchMode: TouchMode.Direct,
      fullscreenOrientation: FullscreenOrientation.Landscape,
      quality: new QualityPrefs({
        resPreset: 720,
        fpsPreset: 30,
        mbpsPreset: 5,
        yuv444: true,
        relayOnly: true,
        showStatsHud: true,
      }),
    });

    const cleared = state.withoutSession();

    // Global preferences survive disconnect / reconnect
    assert.equal(cleared.touchMode, TouchMode.Direct);
    assert.equal(cleared.fullscreenOrientation, FullscreenOrientation.Landscape);
    assert.equal(cleared.quality.showStatsHud, true);

    // Per-host quality overrides clear until next device loads its own
    assert.equal(cleared.quality.resPreset, 0);
    assert.equal(cleared.quality.fpsPreset, 0);
    assert.equal(cleared.quality.mbpsPreset, 0);
    assert.equal(cleared.quality.yuv444, false);
    assert.equal(cleared.quality.relayOnly, false);
  });

  it('privacyPermissionAndNoticeNeverCarryOverToAnotherHost', () => {
    assert.equal(new RcUiState().privacyAllowed, false);
    assert.equal(new RcUiState().vdisplayPref.privacyOverlay, true);
    const next = new RcUiState({
      privacyAllowed: true,
      privacyScreen: true,
      privacyPhysical: true,
      pendingPrivacy: false,
      privacyNotice: 'host notice',
      vdisplayPref: new VdisplayPref({ privacyOverlay: false }),
    }).withoutSession();

    assert.equal(next.privacyAllowed, false);
    assert.equal(next.privacyScreen, false);
    assert.equal(next.privacyPhysical, false);
    assert.equal(next.vdisplayPref.privacyOverlay, true);
    assert.equal(next.pendingPrivacy, null);
    assert.equal(next.privacyNotice, '');
  });

  it('deviceQualityPrefixIsStableAndTrimmed', () => {
    assert.equal(deviceQualityPrefix('abc123'), 'dev_abc123_');
    assert.equal(deviceQualityPrefix('  abc123  '), 'dev_abc123_');
  });
});
