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
import { deviceQualityPrefix, parsePrefsJson, sanitizeQualityPrefs, serializePrefsJson } from '../../entry/src/main/ets/v2/state/PrefsModel.ts';

describe('state/UserPrefsMemoryTest', () => {
  it('migrates legacy code without stale fields resurrecting it on an ordinary save', () => {
    const code = 'rcet1:' + Buffer.from(JSON.stringify({
      n: 'test', s: 'not-a-credential', p: ['tcp://127.0.0.1:11010'],
    })).toString('base64url');
    const before = parsePrefsJson(JSON.stringify({ easyTierCode: code, easyTierEnabled: false, sibling: { count: 7 } }));
    assert.equal(before.legacyEasyTierCode, code);
    assert.equal(before.rawFields.has('easyTierCode'), false);
    const pending = JSON.parse(serializePrefsJson(before.snapshot, before.rawFields, before.legacyEasyTierCode));
    assert.equal(pending.easyTierCode, code);
    before.rawFields.set('easyTierCode', code);
    before.rawFields.set('easyTierCodeEnc', 'test-envelope');
    const after = parsePrefsJson(serializePrefsJson(before.snapshot, before.rawFields));
    const saved = JSON.parse(serializePrefsJson(after.snapshot.copy({ deviceName: 'edited' }), after.rawFields, after.legacyEasyTierCode));
    assert.ok(!('easyTierCode' in saved));
    assert.equal(saved.easyTierCodeEnc, 'test-envelope');
    assert.equal(saved.easyTierEnabled, false);
    assert.deepEqual(saved.sibling, { count: 7 });
    assert.equal(saved.deviceName, 'edited');
  });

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

  it('restores each bitrate cap, including 2 Mbps, and rejects unlisted caps', () => {
    for (const mbps of [0, 2, 5, 10, 20, 40, 80]) {
      assert.equal(sanitizeQualityPrefs(720, 30, mbps, false, false, false).mbpsPreset, mbps);
    }
    assert.equal(sanitizeQualityPrefs(720, 30, 3, false, false, false).mbpsPreset, 0);
  });

  it('deviceQualityPrefixIsStableAndTrimmed', () => {
    assert.equal(deviceQualityPrefix('abc123'), 'dev_abc123_');
    assert.equal(deviceQualityPrefix('  abc123  '), 'dev_abc123_');
  });
});
