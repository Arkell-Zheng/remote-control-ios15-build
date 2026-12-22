import test from 'node:test';
import assert from 'node:assert/strict';
import {
  HINT_NO_DISPLAY,
  HostCursor,
  MonitorInfo,
  SessionPhase,
  StreamMeta,
} from '../../entry/src/main/ets/v2/model/Models';
import {
  AutoFocusViewport,
  IntSize,
  Offset,
  clampPanOffset,
  computeCursorOverlayRect,
  computePinchPanStep,
  computeWindowAutoFocus,
  hostDesktopToScreenScale,
  mapScreenToStream,
  mapStreamToScreen,
  offscreenCursorCenter,
  showHubNoDisplay,
} from '../../entry/src/main/ets/v2/ui/CoordinateMapping';

function near(actual: number, expected: number, tolerance: number, message?: string): void {
  assert.ok(
    Math.abs(actual - expected) <= tolerance,
    message !== undefined ? `${message}: ${actual} != ${expected} ± ${tolerance}` : `${actual} != ${expected} ± ${tolerance}`,
  );
}

test('ui/CoordinateMappingTest.zoomChecksTheDrawnCursorAndRechecksAfterImeLiftEnds', () => {
  function center(host: HostCursor, localY: number, lift: number = 0): [number, number] | null {
    return offscreenCursorCenter(host, 0.5, localY, new IntSize(1600, 900), new StreamMeta(), 2, 0, lift);
  }

  assert.equal(center(new HostCursor({ visible: true }), 0.9), null);
  assert.deepEqual(center(new HostCursor({ visible: true, normY: 0.9 }), 0.5), [0.5, 0.5]);
  assert.equal(center(new HostCursor(), 0.85, -220), null);
  assert.deepEqual(center(new HostCursor(), 0.85), [0.5, 0.5]);
  // Right/bottom container boundary (pos.x == cw or pos.y == ch) is treated as offscreen.
  assert.deepEqual(
    offscreenCursorCenter(new HostCursor(), 0.75, 0.5, new IntSize(1600, 900), new StreamMeta(), 2, 0, 0),
    [0.5, 0.5],
  );
  assert.deepEqual(
    offscreenCursorCenter(new HostCursor(), 0.5, 0.75, new IntSize(1600, 900), new StreamMeta(), 2, 0, 0),
    [0.5, 0.5],
  );
});

test('ui/CoordinateMappingTest.portraitResizeReclampsLandscapePanAndCentersOffscreenPointer', () => {
  const [x, y] = clampPanOffset(1450, 700, 3, 960, 1600, 1920, 1080);
  near(x, 960, 0.01);
  near(y, 10, 0.01);
  const center = offscreenCursorCenter(
    new HostCursor(),
    0.9,
    0.5,
    new IntSize(960, 1600),
    new StreamMeta(),
    3,
    x,
    y,
  );
  assert.notEqual(center, null);
  const point = mapStreamToScreen(center![0], center![1], 960, 1600, 1920, 1080, 3, x, y);
  assert.notEqual(point, null);
  near(point!.x, 480, 0.01);
  near(point!.y, 800, 0.01);
});

test('ui/CoordinateMappingTest.noDisplayOverridesWaitingButNotATerminalSession', () => {
  const phases: SessionPhase[] = [
    SessionPhase.Idle,
    SessionPhase.Connecting,
    SessionPhase.WaitingConsent,
    SessionPhase.Connected,
    SessionPhase.Paused,
    SessionPhase.Disconnected,
    SessionPhase.Error,
  ];
  for (const phase of phases) {
    const active =
      phase === SessionPhase.Connecting ||
      phase === SessionPhase.WaitingConsent ||
      phase === SessionPhase.Connected;
    assert.equal(showHubNoDisplay(phase, HINT_NO_DISPLAY), active);
    assert.equal(showHubNoDisplay(phase, 0), false);
  }
});

test('ui/CoordinateMappingTest.landscapeZoomAndPanMatchesGlVideoSurfaceRect', () => {
  const cw = 2412;
  const ch = 1080;
  const sw = 2560;
  const sh = 1440;
  const scale = 2.8;
  const [px, py] = clampPanOffset(610, -430, scale, cw, ch, sw, sh);

  const points: Offset[] = [
    new Offset(120, 90),
    new Offset(640, 320),
    new Offset(1206, 540),
    new Offset(1980, 890),
    new Offset(2300, 1020),
  ];
  for (const p of points) {
    const mapped = mapScreenToStream(p, cw, ch, sw, sh, scale, px, py);
    assert.notEqual(mapped, null);
    const [nx, ny] = mapped!;
    const back = mapStreamToScreen(nx, ny, cw, ch, sw, sh, scale, px, py);
    assert.notEqual(back, null);
    near(back!.x, p.x, 0.05, `x round-trip for (${p.x},${p.y})`);
    near(back!.y, p.y, 0.05, `y round-trip for (${p.x},${p.y})`);
  }
});

test('ui/CoordinateMappingTest.workbenchTopVideoZoomAndVerticalPanExact', () => {
  const cw = 1024;
  const ch = 576;
  const sw = 2560;
  const sh = 1440;
  const scale = 3.0;
  const px = 420;
  const py = -350;
  const tap = new Offset(300, 200);
  const mapped = mapScreenToStream(tap, cw, ch, sw, sh, scale, px, py);
  assert.notEqual(mapped, null);
  const [nx, ny] = mapped!;
  near(nx, (300 - -604) / 3072, 1e-5);
  near(ny, (200 - -926) / 1728, 1e-5);
});

test('ui/CoordinateMappingTest.pinchZoomKeepsCentroidPointPinned', () => {
  const cw = 2412;
  const ch = 1080;
  const sw = 2560;
  const sh = 1440;
  let scale = 1.0;
  let panX = 0;
  let panY = 0;

  const centroid = new Offset(720, 260);
  const before = mapScreenToStream(centroid, cw, ch, sw, sh, scale, panX, panY)!;

  const dx = 40;
  const dy = -30;
  const step = computePinchPanStep(
    scale,
    panX,
    panY,
    centroid,
    centroid.plus(new Offset(dx, dy)),
    100,
    240,
    cw,
    ch,
    sw,
    sh,
  );
  scale = step.zoomScale;
  panX = step.panX;
  panY = step.panY;
  near(scale, 2.4, 0.0001);
  near(panX, 720.4, 0.01);
  near(panY, 362, 0.01);
  const pinned = mapStreamToScreen(before[0], before[1], cw, ch, sw, sh, scale, panX, panY)!;
  near(pinned.x, centroid.x + dx, 0.1);
  near(pinned.y, centroid.y + dy, 0.1);

  const after = mapScreenToStream(centroid.plus(new Offset(dx, dy)), cw, ch, sw, sh, scale, panX, panY)!;
  near(after[0], before[0], 1e-4);
  near(after[1], before[1], 1e-4);
});

test('ui/CoordinateMappingTest.pinchRetainsSubpixelAnchorAcrossImeAndLargeSpanChanges', () => {
  let step = new AutoFocusViewport(1.5, 24, -11);
  let center = new Offset(735, 465);
  let lift = -50;
  let span = 100;
  const stream = mapScreenToStream(center, 1600, 900, 1600, 900, step.zoomScale, step.panX, step.panY + lift)!;
  for (let i = 1; i <= 48; i++) {
    const next = center.plus(new Offset(1.25, -0.5));
    const nextLift = lift - 1.5;
    const nextSpan = i % 2 === 1 ? 200 : 100;
    step = computePinchPanStep(
      step.zoomScale,
      step.panX,
      step.panY,
      center,
      next,
      span,
      nextSpan,
      1600,
      900,
      1600,
      900,
      1,
      lift,
      nextLift,
    );
    near(step.zoomScale, i % 2 === 1 ? 3 : 1.5, 0.0001);
    const mapped = mapStreamToScreen(
      stream[0],
      stream[1],
      1600,
      900,
      1600,
      900,
      step.zoomScale,
      step.panX,
      step.panY + nextLift,
    )!;
    near(mapped.x, next.x, 0.1);
    near(mapped.y, next.y, 0.1);
    center = next;
    lift = nextLift;
    span = nextSpan;
  }
});

test('ui/CoordinateMappingTest.nearUnityDoesNotSnapAndTinySpanOnlyTranslates', () => {
  const center = new Offset(800, 450);
  const nearStep = computePinchPanStep(
    1,
    0,
    0,
    center,
    center,
    100,
    101,
    1600,
    900,
    1600,
    900,
  );
  near(nearStep.zoomScale, 1.01, 0.0001);
  for (const [previous, current] of [[47, 70], [70, 47]]) {
    const step = computePinchPanStep(
      2,
      0,
      0,
      center,
      center.plus(new Offset(12, -13)),
      previous,
      current,
      1600,
      900,
      1600,
      900,
      2,
    );
    assert.deepEqual(step, new AutoFocusViewport(2, 12, -13));
  }
});

test('ui/CoordinateMappingTest.portraitLetterboxBoundsAreContinuousAndRejectBlackBarDown', () => {
  function limit(scale: number): number {
    return clampPanOffset(2000, 2000, scale, 960, 1620, 1920, 1080)[1];
  }
  near(limit(1), 0, 0.001);
  near(limit(1.01), 2.7, 0.01);
  near(limit(2), 270, 0.01);
  near(limit(2.999), 0.27, 0.01);
  near(limit(3), 0, 0.01);
  near(limit(3.001), 0.27, 0.01);
  assert.equal(mapScreenToStream(new Offset(480, 200), 960, 1620, 1920, 1080, 2, 0, -60, false), null);
  assert.notEqual(mapScreenToStream(new Offset(480, 210), 960, 1620, 1920, 1080, 2, 0, -60, false), null);
});

test('ui/CoordinateMappingTest.autoFocusZoomsAndCentersWeChatOnPortraitPhone', () => {
  const cw = 1080;
  const ch = 2412;
  const sw = 2560;
  const sh = 1440;
  const rw = 960 / 2560;
  const rh = 720 / 1440;
  const rx = 0.65 - rw * 0.5;
  const ry = 0.50 - rh * 0.5;

  const focus = computeWindowAutoFocus(rx, ry, rw, rh, cw, ch, sw, sh);
  assert.notEqual(focus, null);
  const expectedZoom = (1 / rw) * 0.98;
  near(focus!.zoomScale, expectedZoom, 0.01);

  const center = mapStreamToScreen(
    rx + rw * 0.5,
    ry + rh * 0.5,
    cw,
    ch,
    sw,
    sh,
    focus!.zoomScale,
    focus!.panX,
    focus!.panY,
  )!;
  near(center.x, cw * 0.5, 1.5);
  near(center.y, ch * 0.5, 1.5);
});

test('ui/CoordinateMappingTest.cursorOverlayScalesByHostDisplaySizeAndProportionalHotspot', () => {
  const hostToScreen = hostDesktopToScreenScale(
    2412,
    1080,
    1080,
    720,
    new MonitorInfo({
      index: 0,
      name: 'DISPLAY1',
      x: 0,
      y: 0,
      width: 2880,
      height: 1920,
      primary: true,
      rotation: 0,
    }),
    1.0,
  );
  near(hostToScreen, 1620 / 2880, 1e-4);

  const rect = computeCursorOverlayRect(
    500,
    300,
    48,
    48,
    72,
    72,
    12,
    6,
    hostToScreen,
    32,
  );
  assert.equal(rect.drawW, 41);
  assert.equal(rect.drawH, 41);
  assert.equal(rect.offX, 490);
  assert.equal(rect.offY, 295);
});
