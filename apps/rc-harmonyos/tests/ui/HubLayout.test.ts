import test from 'node:test';
import assert from 'node:assert/strict';
import { HubLayout, HubStageFit, computeDockMetrics } from '../../entry/src/main/ets/v2/ui/HubLayout';

const r169: number = 16 / 9;
function near(actual: number, expected: number, tolerance: number): void {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected} ± ${tolerance}`);
}

test('ui/HubLayoutTest.phonePortraitStacksWithTwoColumns', () => {
  const l = HubLayout.compute(384, 790, r169);
  assert.equal(l.sideBySide, false);
  assert.equal(l.columns, 2);
  near(l.tv.h, 384 / r169, 0.5);
});

test('ui/HubLayoutTest.phoneLandscapeGoesSideBySideWithTwoCardColumnsAndDockClearance', () => {
  const l = HubLayout.compute(887, 344, r169);
  assert.equal(l.sideBySide, true);
  assert.equal(l.columns, 2);
  assert.ok(l.tv.y >= 0);
  assert.ok(l.tv.y + l.tv.h <= 344 - HubLayout.DOCK_ROOM + 0.5);
});

test('ui/HubLayoutTest.unfoldedFoldableStacksEvenWhenHeldSideways', () => {
  assert.equal(HubLayout.compute(813, 560, r169).sideBySide, false);
  assert.equal(HubLayout.compute(645, 740, r169).sideBySide, false);
});

test('ui/HubLayoutTest.tabletLandscapeDependsOnPcShape', () => {
  const wide = HubLayout.compute(1252, 690, r169);
  assert.equal(wide.sideBySide, true);
  assert.ok(wide.tv.y > 20);
  assert.ok(wide.tv.y + wide.tv.h <= 690 - HubLayout.DOCK_ROOM + 0.5);
  const ultrawide = HubLayout.compute(1252, 690, 21 / 9);
  assert.equal(ultrawide.sideBySide, false);
  assert.ok(ultrawide.tv.h > 690 * 0.55);
});

test('ui/HubLayoutTest.tabletPortraitUsesFourColumns', () => {
  const l = HubLayout.compute(772, 1170, r169);
  assert.equal(l.sideBySide, false);
  assert.equal(l.columns, 4);
});

test('ui/HubLayoutTest.portraitMonitorOnLandscapePhoneLeavesWideCardArea', () => {
  const l = HubLayout.compute(887, 344, 9 / 16);
  assert.equal(l.sideBySide, true);
  assert.ok(l.columns >= 3);
});

test('ui/HubLayoutTest.stackedAlwaysShowsOneFullCardRowAboveTheDock', () => {
  for (const [w, h] of [[384, 790], [813, 560], [996, 640], [384, 360], [772, 1170]]) {
    for (const ratio of [r169, 1.6, 21 / 9, 32 / 9, 4 / 3, 1, 9 / 16]) {
      const l = HubLayout.compute(w, h, ratio);
      if (l.sideBySide) continue;
      const cw = (l.list.w - (l.columns - 1) * HubLayout.CARD_GAP) / l.columns;
      assert.ok(l.list.h + 0.5 >= HubLayout.cardHeight(cw) + HubLayout.DOCK_ROOM || l.tv.h <= 60.5,
        `w=${w} h=${h} r=${ratio}`);
    }
  }
});

test('ui/HubLayoutTest.frameNeverLeavesStripsAroundAWidePicture', () => {
  for (const [w, h] of [[887, 344], [887, 360], [1252, 690], [384, 790], [813, 560]]) {
    for (const ratio of [r169, 1.6, 21 / 9, 32 / 9]) {
      const l = HubLayout.compute(w, h, ratio);
      assert.ok(l.tv.h <= l.tv.w / ratio + 0.5, `w=${w} h=${h} r=${ratio}`);
    }
  }
});

test('ui/HubLayoutTest.forcedDecisionIsKept', () => {
  assert.equal(HubLayout.compute(384, 790, r169, HubLayout.DOCK_ROOM, true).sideBySide, true);
  assert.equal(HubLayout.compute(887, 344, r169, HubLayout.DOCK_ROOM, false).sideBySide, false);
});

test('ui/HubLayoutTest.compactTabletLandscapeEntersSideBySideWhenStackedTopBarAccountedFor', () => {
  // MatePad Mini 2560x1600 @ 2.375 density: body ≈ 1044.2x673.7vp, aw = 1016.2, wideAh = 621.7, stackedAh = 577.7
  const withDock = HubLayout.compute(1016.2, 621.7, r169, 86, null, 577.7);
  assert.equal(withDock.sideBySide, true);
  assert.equal(withDock.columns, 2);
  assert.ok(withDock.tv.y + withDock.tv.h <= 621.7 - 86 + 0.5);

  const noDock = HubLayout.compute(1016.2, 621.7, r169, 0, null, 577.7);
  assert.equal(noDock.sideBySide, true);
  assert.equal(noDock.columns, 2);

  // Ultrawide 21:9 still stacks on compact tablet, and unfolded foldable still stacks.
  assert.equal(HubLayout.compute(1016.2, 621.7, 21 / 9, 86, null, 577.7).sideBySide, false);
  assert.equal(HubLayout.compute(813, 560, r169, 72, null, 514).sideBySide, false);
});

test('ui/HubLayoutTest.stageFitMatchesHtmlRules', () => {
  const exact = HubStageFit.compute(364, 205, 2560, 1440);
  assert.equal(exact.tray, false);
  near(exact.w, 364, 0.01);
  near(exact.h, 205, 0.01);
  near(exact.radius, 14, 0.01);
  const portrait = HubStageFit.compute(364, 205, 1080, 1920);
  assert.equal(portrait.tray, true);
  assert.ok(portrait.pad >= 6 && portrait.pad <= 14);
  assert.ok(portrait.radius >= 5 && portrait.radius <= 10);
  near(portrait.w / portrait.h, 1080 / 1920, 0.01);
  const ultrawide = HubStageFit.compute(364, 205, 3440, 1440);
  assert.equal(ultrawide.tray, true);
  near(ultrawide.w / ultrawide.h, 3440 / 1440, 0.01);
  // A log-ratio test would incorrectly accept a 4.05% difference.
  for (const [fw, pw] of [[100, 104], [104, 100]]) {
    assert.equal(HubStageFit.compute(fw, 100, pw, 100).tray, false);
  }
  for (const [fw, pw] of [[100, 104.05], [104.05, 100]]) {
    assert.equal(HubStageFit.compute(fw, 100, pw, 100).tray, true);
  }
});

test('ui/HubLayoutTest.dockMetricsNeverOverflowWidthAndScrollWhenBelowMin', () => {
  for (const compact of [true, false]) {
    const baseTile = compact ? 42 : 48;
    const minTile = compact ? 34 : 38;
    const baseGap = compact ? 6 : 8;
    const padH = compact ? 8 : 10;
    const fixed = padH * 2 + 5;
    for (let appCount = 2; appCount <= 12; appCount++) {
      const totalIcons = 1 + appCount;
      const fullNeed = fixed + totalIcons * (baseTile + baseGap);
      const minNeed = fixed + totalIcons * (minTile + 4);
      let prevTile = 0;
      let prevGap = 0;
      for (let availW = 300; availW <= 600; availW++) {
        const m = computeDockMetrics(availW, totalIcons, compact);
        assert.ok(m.tileDp >= minTile && m.tileDp <= baseTile);
        assert.ok(m.gapDp >= 4 && m.gapDp <= baseGap);
        assert.ok(m.tileDp + 1e-4 >= prevTile);
        assert.ok(m.gapDp + 1e-4 >= prevGap);
        prevTile = m.tileDp;
        prevGap = m.gapDp;
        if (minNeed > availW) {
          assert.equal(m.needsScroll, true);
          near(m.tileDp, minTile, 0.001);
          near(m.gapDp, 4, 0.001);
        } else {
          assert.equal(m.needsScroll, false);
          assert.ok(2 * padH + 3 + totalIcons * (m.tileDp + m.gapDp) <= availW);
          if (fullNeed <= availW) {
            near(m.tileDp, baseTile, 0.001);
            near(m.gapDp, baseGap, 0.001);
          }
        }
      }
    }
  }
});

test('ui/HubLayoutTest.dockMetricsBoundaryAndNonPositiveWidth', () => {
  for (const compact of [true, false]) {
    const baseTile = compact ? 42 : 48;
    const minTile = compact ? 34 : 38;
    const baseGap = compact ? 6 : 8;
    const fixed = (compact ? 8 : 10) * 2 + 5;
    const minNeed = fixed + 8 * (minTile + 4);
    const fullNeed = fixed + 8 * (baseTile + baseGap);
    const zero = computeDockMetrics(0, 8, compact);
    assert.equal(zero.needsScroll, false);
    near(zero.tileDp, baseTile, 0.001);
    near(zero.gapDp, baseGap, 0.001);
    const atMin = computeDockMetrics(minNeed, 8, compact);
    assert.equal(atMin.needsScroll, false);
    near(atMin.tileDp, minTile, 0.001);
    near(atMin.gapDp, 4, 0.001);
    const belowMin = computeDockMetrics(minNeed - 0.1, 8, compact);
    assert.equal(belowMin.needsScroll, true);
    near(belowMin.tileDp, minTile, 0.001);
    near(belowMin.gapDp, 4, 0.001);
    const atFull = computeDockMetrics(fullNeed, 8, compact);
    assert.equal(atFull.needsScroll, false);
    near(atFull.tileDp, baseTile, 0.001);
    near(atFull.gapDp, baseGap, 0.001);
  }
});
