import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { AudioState } from '../../entry/src/main/ets/v2/model/Models.ts';

describe('model/AudioStateTest', () => {
  it('model/AudioStateTest.defaultAudioStateSummaryAndVolume', () => {
    const state = new AudioState();
    assert.equal(state.displayVolume, 100);
    assert.equal(state.displayHostVolume, 100);
    assert.equal(state.statusSummary, 'Opus · 立体声 · 48 kHz');
  });

  it('model/AudioStateTest.displayHostVolumeHandlesNormalZeroAndClamped', () => {
    const normal = new AudioState({ hostVolume: 42 });
    assert.equal(normal.displayHostVolume, 42);
    assert.equal(normal.statusSummary, 'Opus · 立体声 · 48 kHz');

    const zeroHostVol = new AudioState({ hostVolume: 0 });
    assert.equal(zeroHostVol.displayHostVolume, 0);
    assert.equal(zeroHostVol.statusSummary, 'Opus · 立体声 · 48 kHz · 对方已静音');

    const disabledWithZeroHost = new AudioState({ enabled: false, volume: 80, hostVolume: 0 });
    assert.equal(disabledWithZeroHost.displayHostVolume, 0);

    const clampedHigh = new AudioState({ hostVolume: 150 });
    assert.equal(clampedHigh.displayHostVolume, 100);
    assert.equal(clampedHigh.statusSummary, 'Opus · 立体声 · 48 kHz');

    const clampedLow = new AudioState({ hostVolume: -10 });
    assert.equal(clampedLow.displayHostVolume, 0);
    assert.equal(clampedLow.statusSummary, 'Opus · 立体声 · 48 kHz · 对方已静音');
  });

  it('model/AudioStateTest.disabledAudioShowsMutedSummaryAndZeroDisplayVolume', () => {
    const muted = new AudioState({ enabled: false, volume: 80 });
    assert.equal(muted.displayVolume, 0);
    assert.equal(muted.statusSummary, '未传回本机');

    const mutedWithHost = new AudioState({ enabled: false, volume: 80, hostVolume: 0 });
    assert.equal(mutedWithHost.displayVolume, 0);
    assert.equal(mutedWithHost.statusSummary, '未传回本机 · 对方已静音');
  });

  it('model/AudioStateTest.zeroVolumeTreatsAudioAsMuted', () => {
    const zero = new AudioState({ enabled: true, volume: 0 });
    assert.equal(zero.displayVolume, 0);
    assert.equal(zero.statusSummary, '未传回本机');

    const zeroWithHost = new AudioState({ enabled: true, volume: 0, hostVolume: 0 });
    assert.equal(zeroWithHost.displayVolume, 0);
    assert.equal(zeroWithHost.statusSummary, '未传回本机 · 对方已静音');
  });

  it('model/AudioStateTest.losslessMonoFractionalRateAndHostMuted', () => {
    const state = new AudioState({
      enabled: true,
      volume: 65,
      channels: 1,
      hostVolume: 0,
      lossless: true,
      activeRateHz: 44_100,
    });
    assert.equal(state.displayVolume, 65);
    assert.equal(state.statusSummary, '无损 PCM · 单声道 · 44.1 kHz · 对方已静音');
  });

  it('model/AudioStateTest.highIntegerRateAndZeroRateFormatting', () => {
    const hiRes = new AudioState({
      enabled: true,
      volume: 90,
      channels: 2,
      lossless: true,
      activeRateHz: 192_000,
    });
    assert.equal(hiRes.statusSummary, '无损 PCM · 立体声 · 192 kHz');

    const noRate = new AudioState({
      enabled: true,
      volume: 50,
      channels: 1,
      lossless: false,
      activeRateHz: 0,
    });
    assert.equal(noRate.statusSummary, 'Opus · 单声道');
  });
});
