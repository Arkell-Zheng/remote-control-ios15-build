import { HINT_NO_DISPLAY, HostCursor, MonitorInfo, SessionPhase, StreamMeta } from '../model/Models';

function clampNumber(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

export class Offset {
  static readonly Zero: Offset = new Offset(0, 0);

  readonly x: number;
  readonly y: number;

  constructor(x: number, y: number) {
    this.x = x;
    this.y = y;
  }

  plus(other: Offset): Offset {
    return new Offset(this.x + other.x, this.y + other.y);
  }

  minus(other: Offset): Offset {
    return new Offset(this.x - other.x, this.y - other.y);
  }

  times(factor: number): Offset {
    return new Offset(this.x * factor, this.y * factor);
  }

  getDistance(): number {
    return Math.hypot(this.x, this.y);
  }

  equals(other: Offset): boolean {
    return this.x === other.x && this.y === other.y;
  }
}

export class IntSize {
  readonly width: number;
  readonly height: number;

  constructor(width: number, height: number) {
    this.width = width;
    this.height = height;
  }
}

export class NativeTap {
  readonly gesture: number | null;
  readonly norm: Offset;

  constructor(gesture: number | null, norm: Offset) {
    this.gesture = gesture;
    this.norm = norm;
  }
}

export class NativeTapTracker {
  private readonly touchSlopPx: number;
  private readonly maxDurationMs: number;
  private armed: boolean = false;
  private downX: number = 0;
  private downY: number = 0;
  private downTimeMs: number = 0;
  private downNorm: Offset = Offset.Zero;
  private gesture: number | null = null;

  constructor(touchSlopPx: number, maxDurationMs: number = 300) {
    this.touchSlopPx = touchSlopPx;
    this.maxDurationMs = maxDurationMs;
  }

  onDown(
    x: number,
    y: number,
    timeMs: number,
    pointerCount: number,
    isFinger: boolean,
    hasModifiers: boolean,
    norm: [number, number] | null,
    gesture: number | null,
  ): void {
    if (pointerCount !== 1 || !isFinger || hasModifiers || norm === null) {
      this.cancel();
      return;
    }
    this.armed = true;
    this.downX = x;
    this.downY = y;
    this.downTimeMs = timeMs;
    this.downNorm = new Offset(norm[0], norm[1]);
    this.gesture = gesture;
  }

  onMove(x: number, y: number, pointerCount: number): void {
    if (!this.armed) {
      return;
    }
    if (pointerCount !== 1 || Math.hypot(x - this.downX, y - this.downY) > this.touchSlopPx) {
      this.cancel();
    }
  }

  onUp(
    x: number,
    y: number,
    timeMs: number,
    pointerCount: number,
    norm: [number, number] | null,
  ): NativeTap | null {
    if (!this.armed) {
      return null;
    }
    const capturedGesture = this.gesture;
    const fallbackNorm = this.downNorm;
    const dx = x - this.downX;
    const dy = y - this.downY;
    const dt = timeMs - this.downTimeMs;
    this.cancel();
    if (pointerCount !== 1 || Math.hypot(dx, dy) > this.touchSlopPx || dt < 0 || dt >= this.maxDurationMs) {
      return null;
    }
    const finalNorm = norm !== null ? new Offset(norm[0], norm[1]) : fallbackNorm;
    return new NativeTap(capturedGesture, finalNorm);
  }

  cancel(): void {
    this.armed = false;
    this.gesture = null;
  }
}

export class AutoFocusViewport {
  readonly zoomScale: number;
  readonly panX: number;
  readonly panY: number;

  constructor(zoomScale: number, panX: number, panY: number) {
    this.zoomScale = zoomScale;
    this.panX = panX;
    this.panY = panY;
  }
}

export class CursorOverlayRect {
  readonly offX: number;
  readonly offY: number;
  readonly drawW: number;
  readonly drawH: number;

  constructor(offX: number, offY: number, drawW: number, drawH: number) {
    this.offX = offX;
    this.offY = offY;
    this.drawW = drawW;
    this.drawH = drawH;
  }
}

/**
 * Smallest on-screen side of the cursor image box. A standard 32 px Windows cursor box holds an
 * arrow about 60% of its height, so the arrow itself stays near 10dp when zoomed far out.
 */
export const MIN_CURSOR_BOX_DP: number = 16;

export function computeVideoRect(cw: number, ch: number, sw: number, sh: number): [number, number] | null {
  if (cw <= 0 || ch <= 0) {
    return null;
  }
  const streamAspect = clampNumber(Math.max(sw, 1) / Math.max(sh, 1), 0.25, 4.0);
  const viewAspect = cw / ch;
  if (viewAspect > streamAspect) {
    return [ch * streamAspect, ch];
  }
  return [cw, cw / streamAspect];
}

export function clampPanOffset(
  px: number,
  py: number,
  scale: number,
  cw: number,
  ch: number,
  sw: number,
  sh: number,
): [number, number] {
  const vr = computeVideoRect(cw, ch, sw, sh);
  if (vr === null) {
    return [0, 0];
  }
  const maxX = Math.min((scale - 1) * vr[0], Math.abs(vr[0] * scale - cw)) * 0.5;
  const maxY = Math.min((scale - 1) * vr[1], Math.abs(vr[1] * scale - ch)) * 0.5;
  return [clampNumber(px, -maxX, maxX), clampNumber(py, -maxY, maxY)];
}

export function computeWindowAutoFocus(
  rx: number,
  ry: number,
  rw: number,
  rh: number,
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  maxZoom: number = 6.0,
): AutoFocusViewport | null {
  if (cw <= 0 || ch <= 0 || rw <= 0.02 || rh <= 0.02) {
    return null;
  }
  const vr = computeVideoRect(cw, ch, sw, sh);
  if (vr === null) {
    return null;
  }
  const baseW = vr[0];
  const baseH = vr[1];
  const fitZoomX = cw / (rw * baseW);
  const fitZoomY = ch / (rh * baseH);
  const targetZoom = clampNumber(Math.min(fitZoomX, fitZoomY) * 0.98, 1, maxZoom);
  const scaledW = baseW * targetZoom;
  const scaledH = baseH * targetZoom;
  const cx = clampNumber(rx + rw * 0.5, 0, 1);
  const cy = clampNumber(ry + rh * 0.5, 0, 1);
  const rawPanX = (0.5 - cx) * scaledW;
  const rawPanY = (0.5 - cy) * scaledH;
  const clamped = clampPanOffset(rawPanX, rawPanY, targetZoom, cw, ch, sw, sh);
  return new AutoFocusViewport(targetZoom, clamped[0], clamped[1]);
}

export function computeCursorOverlayRect(
  cursorX: number,
  cursorY: number,
  rawW: number,
  rawH: number,
  dispW: number,
  dispH: number,
  hotX: number,
  hotY: number,
  hostToScreen: number,
  minCursorSidePx: number,
): CursorOverlayRect {
  const safeRawW = Math.max(rawW, 1);
  const safeRawH = Math.max(rawH, 1);
  const safeDispW = Math.max(dispW > 0 ? dispW : safeRawW, 1);
  const safeDispH = Math.max(dispH > 0 ? dispH : safeRawH, 1);
  const dispScale = Math.max(
    hostToScreen,
    minCursorSidePx / Math.max(safeDispW, safeDispH),
  );
  const drawW = Math.max(Math.round(safeDispW * dispScale), 1);
  const drawH = Math.max(Math.round(safeDispH * dispScale), 1);
  const offX = Math.round(cursorX - hotX * (drawW / safeRawW));
  const offY = Math.round(cursorY - hotY * (drawH / safeRawH));
  return new CursorOverlayRect(offX, offY, drawW, drawH);
}

/**
 * Phone pixels per host desktop pixel for the video as currently shown: displayed video width
 * (fit rect * pinch zoom) over the host monitor's width in physical pixels. Falls back to the
 * stream width when the monitor size is unknown or doesn't match the stream's aspect ratio
 * (then the stream is assumed to be at desktop resolution).
 */
export function hostDesktopToScreenScale(
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  monitor: MonitorInfo | null,
  zoom: number,
): number {
  const vr = computeVideoRect(cw, ch, sw, sh);
  if (vr === null) {
    return 1;
  }
  const baseW = vr[0];
  const streamW = Math.max(sw, 1);
  const streamAspect = streamW / Math.max(sh, 1);
  let desktopW = streamW;
  if (
    monitor !== null &&
    monitor.width > 0 &&
    monitor.height > 0 &&
    Math.abs(monitor.width / monitor.height - streamAspect) <= streamAspect * 0.03
  ) {
    desktopW = monitor.width;
  }
  return Math.max((baseW * zoom) / desktopW, 0.01);
}

/** Preserve the same stream point under a moving centroid, including both IME lift samples. */
export function computePinchPanStep(
  scale: number,
  panX: number,
  panY: number,
  prevCentroid: Offset,
  centroid: Offset,
  prevSpan: number,
  span: number,
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  densityScale: number = 1,
  prevImeLiftY: number = 0,
  imeLiftY: number = prevImeLiftY,
): AutoFocusViewport {
  const newScale = Math.min(span, prevSpan) < 24 * densityScale
    ? scale
    : clampNumber(scale * (span / prevSpan), 1, 6);
  const k = newScale / scale;
  const x = centroid.x - cw * 0.5 - k * (prevCentroid.x - cw * 0.5 - panX);
  const y = centroid.y - ch * 0.5 - imeLiftY - k * (prevCentroid.y - ch * 0.5 - panY - prevImeLiftY);
  const clamped = clampPanOffset(x, y, newScale, cw, ch, sw, sh);
  return new AutoFocusViewport(newScale, clamped[0], clamped[1]);
}

export function mapScreenToStream(
  offset: Offset,
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  scale: number,
  px: number,
  py: number,
  clamp: boolean = true,
): [number, number] | null {
  const vr = computeVideoRect(cw, ch, sw, sh);
  if (vr === null) {
    return null;
  }
  const scaledW = vr[0] * scale;
  const scaledH = vr[1] * scale;
  const left = cw * 0.5 + px - scaledW * 0.5;
  const top = ch * 0.5 + py - scaledH * 0.5;
  if (!clamp && (offset.x < left || offset.x > left + scaledW || offset.y < top || offset.y > top + scaledH)) {
    return null;
  }
  const nx = clampNumber((offset.x - left) / scaledW, 0, 1);
  const ny = clampNumber((offset.y - top) / scaledH, 0, 1);
  return [nx, ny];
}

export function mapStreamToScreen(
  nx: number,
  ny: number,
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  scale: number,
  px: number,
  py: number,
): Offset | null {
  const vr = computeVideoRect(cw, ch, sw, sh);
  if (vr === null) {
    return null;
  }
  const scaledW = vr[0] * scale;
  const scaledH = vr[1] * scale;
  const left = cw * 0.5 + px - scaledW * 0.5;
  const top = ch * 0.5 + py - scaledH * 0.5;
  return new Offset(
    left + clampNumber(nx, 0, 1) * scaledW,
    top + clampNumber(ny, 0, 1) * scaledH,
  );
}

export function offscreenCursorCenter(
  host: HostCursor,
  localX: number,
  localY: number,
  size: IntSize,
  stream: StreamMeta,
  scale: number,
  panX: number,
  panY: number,
): [number, number] | null {
  const cw = size.width;
  const ch = size.height;
  const pos = mapStreamToScreen(
    host.visible ? host.normX : localX,
    host.visible ? host.normY : localY,
    cw,
    ch,
    stream.width,
    stream.height,
    scale,
    panX,
    panY,
  );
  if (pos === null) {
    return null;
  }
  if (pos.x >= 0 && pos.x < cw && pos.y >= 0 && pos.y < ch) {
    return null;
  }
  return mapScreenToStream(new Offset(cw / 2, ch / 2), cw, ch, stream.width, stream.height, scale, panX, panY);
}

export function showHubNoDisplay(phase: SessionPhase, hintCode: number): boolean {
  return (
    hintCode === HINT_NO_DISPLAY &&
    (phase === SessionPhase.Connecting ||
      phase === SessionPhase.WaitingConsent ||
      phase === SessionPhase.Connected)
  );
}
