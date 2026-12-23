import { curves, display } from '@kit.ArkUI';
import { image } from '@kit.ImageKit';
import { DeviceInfo, MonitorInfo, SessionStats, StreamInfo, WindowInfo } from '../core/Models';
import { remote } from '../core/Remote';
import { haptics } from '../core/Services';
import {
  AmbientHalo,
  AmbientWallpaper,
  FloatingGlassBox,
  GlassIconButton,
  NavBackButton,
  RcSymbols,
  StatusDot,
  SubtleGlassRing,
} from '../theme/DesignSystem';
import { MotionParams, MotionTransitions, SCALE_PRESS_DEFAULT, SCALE_PRESS_PILL } from '../theme/Motion';
import { isEnglish, monitorKind, monitorTitle, t, virtualMonitorOrdinal } from '../theme/Strings';
import { argbToCssRgba, getPalette, RcPalette } from '../theme/Theme';
import { AppFallbackGlyph, appVisualFor, DockAppGroup, MacOsDock } from './MacOsDock';

const HUB_PAD_H: number = 14;
const HUB_TV_RADIUS: number = 14;
const HUB_GAP: number = 12;
const HUB_CARD_GAP: number = 12;
const HUB_CARD_MIN_W: number = 150;
const HUB_CARD_MAX_W: number = 240;
const SIDE_LIST_MIN_W: number = 314;
const TV_MAX_FRACTION: number = 0.66;
const SIDE_BIAS: number = 0.9;
const MAX_VIRTUAL_DISPLAYS: number = 4;
const HINT_NO_DISPLAY: number = 1;
const HINT_ELEVATED: number = 6;
const VDRIVER_NOT_INSTALLED: number = 0;
const VDRIVER_INSTALLING: number = 1;
const VDRIVER_INSTALLED: number = 2;
const VDRIVER_FAILED: number = 3;

interface RectVp {
  x: number;
  y: number;
  w: number;
  h: number;
}

interface HubLayoutResult {
  sideBySide: boolean;
  tv: RectVp;
  list: RectVp;
  columns: number;
  compactDock: boolean;
  dockRoom: number;
}

interface HubStageFitResult {
  isStageInset: boolean;
  pad: number;
  innerX: number;
  innerY: number;
  innerW: number;
  innerH: number;
  innerR: number;
}

interface TabBounds {
  x: number;
  w: number;
}

interface GlobalRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

interface ResPreset {
  labelEn: string;
  labelZh: string;
  w: number;
  h: number;
}

const VD_RES_PRESETS: ResPreset[] = [
  { labelEn: '720p', labelZh: '720p', w: 1280, h: 720 },
  { labelEn: '1080p', labelZh: '1080p', w: 1920, h: 1080 },
  { labelEn: '2K', labelZh: '2K', w: 2560, h: 1440 },
  { labelEn: '4K', labelZh: '4K', w: 3840, h: 2160 },
  { labelEn: 'Phone', labelZh: '手机竖', w: 1080, h: 2340 },
];

const VD_HZ_PRESETS: number[] = [60, 90, 120, 144];

function cardHeightForWidth(cardW: number): number {
  return cardW * 10.8 / 16.0;
}

function cardWidthForCols(listW: number, cols: number): number {
  return (listW - (cols - 1) * HUB_CARD_GAP) / cols;
}

function columnsForLayout(listW: number): number {
  const safeW = Math.max(1, listW);
  const byMin = Math.max(1, Math.min(4, Math.floor((safeW + HUB_CARD_GAP) / (HUB_CARD_MIN_W + HUB_CARD_GAP))));
  const byMax = Math.ceil((safeW + HUB_CARD_GAP) / (HUB_CARD_MAX_W + HUB_CARD_GAP));
  return Math.max(1, Math.min(5, Math.max(byMin, byMax)));
}

/**
 * Exact 1:1 port of Android `HubLayout.compute(w, h, pcRatio, dockRoom, forceSide)`.
 * `forceSide`: -1 = auto, 1 = force side-by-side, 0 = force stacked.
 */
function computeHubLayoutCore(
  w: number,
  h: number,
  pcRatio: number,
  dockRoom: number,
  forceSide: number,
  compactDock: boolean
): HubLayoutResult {
  const ratio = Number.isFinite(pcRatio) && pcRatio > 0.1 ? pcRatio : 16.0 / 9.0;
  const aw = Math.max(w, 1);
  const ah = Math.max(h, 1);
  const sideAvailH = Math.max(1, ah - dockRoom);

  const listMin = Math.max(
    SIDE_LIST_MIN_W,
    2 * HUB_CARD_MIN_W + HUB_CARD_GAP,
    Math.min(370, Math.round(aw * 0.34))
  );
  const sideW = Math.max(0, Math.min(sideAvailH * ratio, aw - HUB_GAP - listMin));
  const sideArea = sideW * (sideW / ratio);

  const topCols = Math.max(2, columnsForLayout(aw));
  const minRow = cardHeightForWidth(cardWidthForCols(aw, topCols)) + dockRoom;
  const topH = Math.max(0, Math.min(aw / ratio, ah * TV_MAX_FRACTION, ah - HUB_GAP - minRow));
  const topArea = Math.min(aw, topH * ratio) * topH;

  const side = forceSide === 1
    ? true
    : (forceSide === 0 ? false : (sideArea >= SIDE_BIAS * topArea && sideW > 0));

  if (side) {
    const minTvW = aw * 0.35;
    const maxTvW = Math.max(minTvW, aw - HUB_GAP - listMin);
    const tvW = Math.max(minTvW, Math.min(maxTvW, sideW));
    const tvH = Math.min(sideAvailH, tvW / ratio);
    const tvY = Math.max(0, (sideAvailH - tvH) * 0.5);
    const listX = tvW + HUB_GAP;
    const listW = Math.max(1, aw - tvW - HUB_GAP);
    return {
      sideBySide: true,
      tv: { x: 0, y: tvY, w: tvW, h: tvH },
      list: { x: listX, y: 0, w: listW, h: ah },
      columns: columnsForLayout(listW),
      compactDock: compactDock,
      dockRoom: dockRoom,
    };
  }

  const tvH = Math.max(topH, 60);
  const tvW = Math.min(aw, tvH * ratio);
  const tvX = Math.max(0, (aw - tvW) * 0.5);
  const listY = tvH + HUB_GAP;
  return {
    sideBySide: false,
    tv: { x: tvX, y: 0, w: tvW, h: tvH },
    list: { x: 0, y: listY, w: aw, h: Math.max(1, ah - listY) },
    columns: topCols,
    compactDock: compactDock,
    dockRoom: dockRoom,
  };
}

/**
 * Two-pass hub layout aligned with Android `HubScreen.kt:409-414` + `HubLayout.compute()`.
 */
function computeHubLayout(
  maxW: number,
  maxH: number,
  aspect: number,
  showFloatingDock: boolean,
  showSpacesPill: boolean
): HubLayoutResult {
  const compactDock = maxW < 480 || maxH < 520;
  const dockH = compactDock ? 58 : 72;
  const dockRoom = showFloatingDock ? dockH + 14 : 0;
  const contentW = Math.max(1, maxW - HUB_PAD_H * 2);

  // Pass 1: decide side-by-side vs stacked on usable area (maxW - 28, maxH - 58)
  const pass1 = computeHubLayoutCore(contentW, Math.max(1, maxH - 58), aspect, dockRoom, -1, compactDock);

  // Pass 2: recompute with exact chrome height for chosen orientation
  if (pass1.sideBySide) {
    const topBarH = (compactDock ? 44 : 48) + 4;
    return computeHubLayoutCore(contentW, Math.max(1, maxH - topBarH), aspect, dockRoom, 1, compactDock);
  }
  const topChromeH = 48 + (showSpacesPill ? 44 : 0) + 4;
  return computeHubLayoutCore(contentW, Math.max(1, maxH - topChromeH), aspect, dockRoom, 0, compactDock);
}

/**
 * Exact 1:1 port of Android `HubStageFit.compute()` (Scheme 2 Liquid Glass Stage).
 */
function computeHubStageFit(
  fw: number,
  fh: number,
  pw: number,
  ph: number,
  outerR: number
): HubStageFitResult {
  const safeFw = Math.max(1, fw);
  const safeFh = Math.max(1, fh);
  const safePw = pw > 0 ? pw : 1920;
  const safePh = ph > 0 ? ph : 1080;

  const frameAspect = safeFw / safeFh;
  const picAspect = safePw / safePh;
  const mismatch = Math.abs(Math.log(Math.max(0.05, picAspect) / Math.max(0.05, frameAspect)));

  if (mismatch <= 0.04) {
    return {
      isStageInset: false,
      pad: 0,
      innerX: 0,
      innerY: 0,
      innerW: safeFw,
      innerH: safeFh,
      innerR: outerR,
    };
  }

  const pad = Math.max(6, Math.min(14, Math.round(Math.min(safeFw, safeFh) * 0.055)));
  const availW = Math.max(20, safeFw - pad * 2);
  const availH = Math.max(20, safeFh - pad * 2);
  let innerW = availW;
  let innerH = availW / picAspect;
  if (innerH > availH) {
    innerH = availH;
    innerW = availH * picAspect;
  }
  const innerX = (safeFw - innerW) * 0.5;
  const innerY = (safeFh - innerH) * 0.5;
  const innerR = Math.max(
    5,
    Math.min(10, Math.round(Math.min(outerR - pad * 0.38, Math.min(innerW, innerH) * 0.12)))
  );

  return {
    isStageInset: true,
    pad: pad,
    innerX: innerX,
    innerY: innerY,
    innerW: innerW,
    innerH: innerH,
    innerR: innerR,
  };
}

function buildColumnsTemplate(cols: number): string {
  const parts: string[] = [];
  for (let i = 0; i < cols; i++) {
    parts.push('1fr');
  }
  return parts.join(' ');
}

function formatMonitorShortRes(mon: MonitorInfo): string {
  const shortSide = Math.min(mon.width, mon.height);
  if (shortSide >= 2160) {
    return '4K';
  }
  if (shortSide > 0) {
    return `${shortSide}p`;
  }
  return '';
}

function cleanWindowSubtitle(rawTitle: string, appName: string): string {
  const trimmed = rawTitle.trim();
  const app = appName.trim();
  if (trimmed.length === 0 || trimmed.toLowerCase() === app.toLowerCase()) {
    return '';
  }
  const suffixes: string[] = [
    ` - ${app}`,
    ` — ${app}`,
    ` – ${app}`,
    ` | ${app}`,
    ' - Visual Studio Code',
    ' - Google Chrome',
    ' - Microsoft Edge',
    ' — Mozilla Firefox',
  ];
  let cleaned = trimmed;
  const lowerCleaned = cleaned.toLowerCase();
  for (let i = 0; i < suffixes.length; i++) {
    const suffix = suffixes[i];
    if (cleaned.length > suffix.length && lowerCleaned.endsWith(suffix.toLowerCase())) {
      cleaned = cleaned.substring(0, cleaned.length - suffix.length).trim();
      break;
    }
  }
  return cleaned.toLowerCase() === app.toLowerCase() ? '' : cleaned;
}

function keepCardOrder(shownOrder: string[], incoming: WindowInfo[]): WindowInfo[] {
  const placeMap: Map<string, number> = new Map<string, number>();
  for (let i = 0; i < shownOrder.length; i++) {
    placeMap.set(shownOrder[i], i);
  }
  const fresh: WindowInfo[] = [];
  const known: WindowInfo[] = [];
  for (let i = 0; i < incoming.length; i++) {
    const w = incoming[i];
    if (placeMap.has(w.hwnd)) {
      known.push(w);
    } else {
      fresh.push(w);
    }
  }
  known.sort((a: WindowInfo, b: WindowInfo): number => {
    const pa = placeMap.get(a.hwnd) ?? 0;
    const pb = placeMap.get(b.hwnd) ?? 0;
    return pa - pb;
  });
  const result: WindowInfo[] = [];
  for (let i = 0; i < fresh.length; i++) {
    result.push(fresh[i]);
  }
  for (let i = 0; i < known.length; i++) {
    result.push(known[i]);
  }
  return result;
}

function formatConnectionStatus(phase: string, stats: SessionStats): string {
  const p = phase.toLowerCase();
  if (p === 'connected') {
    const parts: string[] = [];
    if (stats.pathKind === 'direct') {
      parts.push(t('devices.statusDirect'));
    } else if (stats.pathKind === 'relay') {
      parts.push(t('devices.statusRelay'));
    } else if (stats.pathKind === 'public') {
      parts.push(t('devices.statusTryingDirect'));
    }
    if (stats.rttMs > 0) {
      parts.push(`${stats.rttMs} ms`);
    }
    return parts.length > 0 ? parts.join(' · ') : t('hub.connected');
  }
  if (p === 'waiting_consent' || p === 'waitingconsent') {
    return t('hub.waitingConsent');
  }
  if (p === 'connecting') {
    return t('hub.connecting');
  }
  if (p === 'paused') {
    return t('hub.waitingDirect');
  }
  if (p === 'disconnected') {
    return t('hub.disconnected');
  }
  if (p === 'error') {
    return t('hub.connFailed');
  }
  return '';
}

function rectContainsPoint(rect: GlobalRect, px: number, py: number, slop: number): boolean {
  return (
    px >= rect.x - slop &&
    px <= rect.x + rect.w + slop &&
    py >= rect.y - slop &&
    py <= rect.y + rect.h + slop
  );
}

/**
 * Crisp diagonal fullscreen expand glyph (matches Android `Icons.Rounded.OpenInFull`).
 */
@Component
struct ExpandGlyph {
  @Prop @Watch('redraw') glyphSize: number = 13;
  @Prop @Watch('redraw') tint: string = '#FFFFFFFF';

  private settings: RenderingContextSettings = new RenderingContextSettings(true);
  private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.settings);
  private ready: boolean = false;

  private redraw(): void {
    if (!this.ready) {
      return;
    }
    const w = this.ctx.width;
    const h = this.ctx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    this.ctx.clearRect(0, 0, w, h);
    const u = Math.min(w, h) / 24.0;
    const ox = (w - 24.0 * u) * 0.5;
    const oy = (h - 24.0 * u) * 0.5;
    const c = this.ctx;
    c.save();
    c.translate(ox, oy);
    c.strokeStyle = this.tint;
    c.lineWidth = Math.max(1.3, 2.2 * u);
    c.lineCap = 'round';
    c.lineJoin = 'round';

    // Top-right arrow
    c.beginPath();
    c.moveTo(14.0 * u, 4.0 * u);
    c.lineTo(20.0 * u, 4.0 * u);
    c.lineTo(20.0 * u, 10.0 * u);
    c.moveTo(20.0 * u, 4.0 * u);
    c.lineTo(13.5 * u, 10.5 * u);
    // Bottom-left arrow
    c.moveTo(10.0 * u, 20.0 * u);
    c.lineTo(4.0 * u, 20.0 * u);
    c.lineTo(4.0 * u, 14.0 * u);
    c.moveTo(4.0 * u, 20.0 * u);
    c.lineTo(10.5 * u, 13.5 * u);
    c.stroke();
    c.restore();
  }

  build() {
    Canvas(this.ctx)
      .width(this.glyphSize)
      .height(this.glyphSize)
      .onReady(() => {
        this.ready = true;
        this.redraw();
      })
  }
}

/**
 * Leaf status badge observing `rcStats` so 1Hz telemetry ticks never rebuild the HubView tree.
 */
@Component
struct HubStatusBadge {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @StorageProp('rcSessionState') sessionState: string = 'idle';
  @StorageProp('rcStats') @Watch('onStatsChanged') stats: SessionStats = {
    fps: 0,
    kbps: 0,
    rttMs: 0,
    pathKind: '',
  };
  onFirstFrameObserved: () => void = () => {};

  private onStatsChanged(): void {
    if (this.stats.fps > 0) {
      this.onFirstFrameObserved();
    }
  }

  build() {
    if (formatConnectionStatus(this.sessionState, this.stats).length > 0) {
      Text(formatConnectionStatus(this.sessionState, this.stats))
        .fontSize(12.5)
        .lineHeight(15)
        .fontWeight(FontWeight.Medium)
        .fontFeature('"tnum" 1')
        .fontColor(getPalette(this.isDark).label2)
        .maxLines(1)
    }
  }
}

/**
 * Scheme 2 Liquid Glass Stage ambient prism edge + elliptical frosted edge mask.
 * Drawn once per geometry/theme change via OffscreenCanvas (zero 30fps CPU timer loop).
 */
@Component
struct StagePrismEdge {
  @Prop @Watch('onGeometryChanged') isDark: boolean = false;
  @Prop @Watch('onGeometryChanged') innerW: number = 100;
  @Prop @Watch('onGeometryChanged') innerH: number = 60;
  @Prop @Watch('onGeometryChanged') innerR: number = 8;

  private settings: RenderingContextSettings = new RenderingContextSettings(true);
  private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.settings);
  private ready: boolean = false;

  private onGeometryChanged(): void {
    this.draw();
  }

  private draw(): void {
    if (!this.ready) {
      return;
    }
    const w = this.ctx.width;
    const h = this.ctx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const c = this.ctx;
    c.clearRect(0, 0, w, h);

    const innerX = (w - this.innerW) * 0.5;
    const innerY = (h - this.innerH) * 0.5;
    const cx = innerX + this.innerW * 0.5;
    const cy = innerY + this.innerH * 0.5;

    // Soft radial ambient wash behind inset video
    const washR = Math.max(this.innerW, this.innerH) * 0.72;
    const washGrad = c.createRadialGradient(cx, cy, Math.min(this.innerW, this.innerH) * 0.2, cx, cy, washR);
    washGrad.addColorStop(0.0, this.isDark ? 'rgba(90, 200, 250, 0.14)' : 'rgba(10, 132, 255, 0.10)');
    washGrad.addColorStop(0.55, this.isDark ? 'rgba(191, 90, 242, 0.08)' : 'rgba(191, 90, 242, 0.05)');
    washGrad.addColorStop(1.0, 'rgba(0, 0, 0, 0.0)');
    c.fillStyle = washGrad;
    c.fillRect(0, 0, w, h);

    // Pre-baked OffscreenCanvas elliptical frosted edge mask with Android 5-color conic stops
    const edgeAlpha = this.isDark ? 0.17 : 0.13;
    const bw = Math.max(1, Math.round(w));
    const bh = Math.max(1, Math.round(h));
    const off = new OffscreenCanvas(bw, bh);
    const offCtx = off.getContext('2d', this.settings);
    const conic = offCtx.createConicGradient(0, w * 0.5, h * 0.5);
    conic.addColorStop(0.0, `rgba(90, 200, 250, ${edgeAlpha})`);
    conic.addColorStop(0.2, `rgba(10, 132, 255, ${edgeAlpha})`);
    conic.addColorStop(0.4, `rgba(191, 90, 242, ${edgeAlpha})`);
    conic.addColorStop(0.6, `rgba(255, 55, 95, ${edgeAlpha})`);
    conic.addColorStop(0.8, `rgba(255, 159, 10, ${edgeAlpha})`);
    conic.addColorStop(1.0, `rgba(90, 200, 250, ${edgeAlpha})`);
    offCtx.fillStyle = conic;
    offCtx.fillRect(0, 0, w, h);

    // Elliptical radial mask (stops 0..0.42: 0, 0.72: 0.35, 0.90: 0.90, 1.0: 1.0)
    offCtx.save();
    offCtx.globalCompositeOperation = 'destination-in';
    offCtx.translate(w * 0.5, h * 0.5);
    offCtx.scale(w * 0.56, h * 0.56);
    const radMask = offCtx.createRadialGradient(0, 0, 0, 0, 0, 1);
    radMask.addColorStop(0.0, 'rgba(0, 0, 0, 0.0)');
    radMask.addColorStop(0.42, 'rgba(0, 0, 0, 0.0)');
    radMask.addColorStop(0.72, 'rgba(0, 0, 0, 0.35)');
    radMask.addColorStop(0.90, 'rgba(0, 0, 0, 0.90)');
    radMask.addColorStop(1.0, 'rgba(0, 0, 0, 1.0)');
    offCtx.fillStyle = radMask;
    offCtx.fillRect(-2, -2, 4, 4);
    offCtx.restore();

    const maskBmp = off.transferToImageBitmap();
    c.drawImage(maskBmp, 0, 0, w, h);
    maskBmp.close();

    // Crisp prism stroke around inset video frame
    const sweep = c.createConicGradient(0, cx, cy);
    sweep.addColorStop(0.0, `rgba(90, 200, 250, ${edgeAlpha})`);
    sweep.addColorStop(0.2, `rgba(10, 132, 255, ${edgeAlpha})`);
    sweep.addColorStop(0.4, `rgba(191, 90, 242, ${edgeAlpha})`);
    sweep.addColorStop(0.6, `rgba(255, 55, 95, ${edgeAlpha})`);
    sweep.addColorStop(0.8, `rgba(255, 159, 10, ${edgeAlpha})`);
    sweep.addColorStop(1.0, `rgba(90, 200, 250, ${edgeAlpha})`);

    const rx = innerX - 0.75;
    const ry = innerY - 0.75;
    const rw = this.innerW + 1.5;
    const rh = this.innerH + 1.5;
    const r = Math.min(this.innerR + 0.75, rw * 0.5, rh * 0.5);

    c.beginPath();
    c.moveTo(rx + r, ry);
    c.lineTo(rx + rw - r, ry);
    c.arcTo(rx + rw, ry, rx + rw, ry + r, r);
    c.lineTo(rx + rw, ry + rh - r);
    c.arcTo(rx + rw, ry + rh, rx + rw - r, ry + rh, r);
    c.lineTo(rx + r, ry + rh);
    c.arcTo(rx, ry + rh, rx, ry + rh - r, r);
    c.lineTo(rx, ry + r);
    c.arcTo(rx, ry, rx + r, ry, r);
    c.closePath();

    c.strokeStyle = sweep;
    c.lineWidth = 1.6;
    c.stroke();
  }

  build() {
    Canvas(this.ctx)
      .width('100%')
      .height('100%')
      .hitTestBehavior(HitTestMode.None)
      .onReady(() => {
        this.ready = true;
        this.draw();
      })
      .onAreaChange(() => {
        this.draw();
      })
  }
}

/**
 * Reactive monitor tab item for `MonitorSpacesPill` (eliminates `@Builder` by-value freezes).
 */
@Component
struct MonitorTabItem {
  @Prop isDark: boolean = false;
  @Prop mon: MonitorInfo = {
    index: 0,
    id: '',
    width: 1920,
    height: 1080,
    hz: 60,
    primary: true,
    isVirtual: false,
    slot: 0,
    kind: 0,
    scalePercent: 100,
  };
  @Prop virtualOrdinal: number = 0;
  @Prop isCurrent: boolean = false;
  @Prop isDropHot: boolean = false;
  @Prop hostMac: boolean = false;
  onSelect: (index: number) => void = (_index: number) => {};
  onCloseVirtual: (id: string) => void = (_id: string) => {};
  onTabBounds: (index: number, bounds: TabBounds) => void = (_idx: number, _b: TabBounds) => {};
  onTabGlobalRect: (index: number, rect: GlobalRect) => void = (_idx: number, _r: GlobalRect) => {};

  @State private pressed: boolean = false;
  @State private pressedClose: boolean = false;
  @State private tabW: number = 0;

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private textColor(): string {
    return (this.isCurrent || this.isDropHot) ? this.palette().label : this.palette().label2;
  }

  private showClose(): boolean {
    return !this.hostMac && this.mon.isVirtual && this.mon.id.length > 0;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      // Outward 3vp drop-hot halo when dragging a window card onto this monitor tab
      if (this.isDropHot) {
        Column()
          .width(this.tabW > 0 ? this.tabW + 6 : '100%')
          .height(36)
          .borderRadius(18)
          .backgroundColor(this.isDark ? '#2EFFFFFF' : '#330A84FF')
          .hitTestBehavior(HitTestMode.None)
      }

      Row({ space: 5 }) {
        Text(monitorTitle(this.mon.index, this.mon.primary, this.mon.isVirtual, this.virtualOrdinal))
          .fontSize(12.5)
          .lineHeight(15)
          .fontWeight(600)
          .fontColor(this.textColor())
          .animation(MotionParams.fade(180))
          .maxLines(1)

        if (this.mon.isVirtual && monitorKind(this.mon.kind).length > 0) {
          Text(monitorKind(this.mon.kind))
            .fontSize(10)
            .lineHeight(12)
            .fontWeight(600)
            .fontColor(this.palette().label2)
            .padding({ left: 6, right: 6, top: 1, bottom: 1 })
            .borderRadius(999)
            .backgroundColor(this.palette().bgField)
            .maxLines(1)
        }

        if (formatMonitorShortRes(this.mon).length > 0) {
          Text(formatMonitorShortRes(this.mon))
            .fontSize(11)
            .lineHeight(13)
            .fontWeight(FontWeight.Medium)
            .fontColor(argbToCssRgba(this.textColor(), 0.58))
            .animation(MotionParams.fade(180))
            .maxLines(1)
        }

        if (this.showClose()) {
          Stack({ alignContent: Alignment.Center }) {
            SymbolGlyph(RcSymbols.CLOSE)
              .fontSize(10)
              .fontColor([argbToCssRgba(this.textColor(), 0.82)])
              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
          }
          .width(17)
          .height(17)
          .borderRadius(8.5)
          .backgroundColor(this.isDark ? '#1CFFFFFF' : '#14000000')
          .scale({
            x: this.pressedClose ? 0.86 : 1.0,
            y: this.pressedClose ? 0.86 : 1.0,
          })
          .animation(MotionParams.liquidPress(this.pressedClose))
          .accessibilityText(t('hub.closeVirtualDisplay'))
          .onTouch((ev: TouchEvent) => {
            if (ev.type === TouchType.Down) {
              this.pressedClose = true;
            } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
              this.pressedClose = false;
            }
          })
          .onClick(() => {
            haptics.tap();
            this.onCloseVirtual(this.mon.id);
          })
        }
      }
      .padding({
        left: 12,
        right: this.showClose() ? 8 : 12,
      })
      .height(30)
      .borderRadius(15)
      .backgroundColor(this.isDropHot ? (this.isDark ? '#24FFFFFF' : '#1F0A84FF') : '#00000000')
      .border(
        this.isDropHot
          ? { width: 2, color: this.isDark ? '#EBFFFFFF' : '#FF0A84FF', radius: 15 }
          : { width: 0, color: '#00000000', radius: 15 }
      )
      .alignItems(VerticalAlign.Center)
      .scale({
        x: this.pressed ? SCALE_PRESS_PILL : 1.0,
        y: this.pressed ? SCALE_PRESS_PILL : 1.0,
      })
      .animation(MotionParams.liquidPress(this.pressed))
      .onTouch((ev: TouchEvent) => {
        if (ev.type === TouchType.Down) {
          this.pressed = true;
        } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
          this.pressed = false;
        }
      })
    }
    .height(30)
    .clip(false)
    .scale({
      x: this.isDropHot ? 1.05 : 1.0,
      y: this.isDropHot ? 1.05 : 1.0,
    })
    // dampingRatio = 0.72, stiffness = 500 -> damping = 2 * 0.72 * sqrt(500) = 32.2
    .animation({ curve: curves.interpolatingSpring(0, 1, 500, 32.2) })
    .onAreaChange((_oldArea: Area, newArea: Area) => {
      const localX = typeof newArea.position.x === 'number' ? newArea.position.x : 0;
      const w = typeof newArea.width === 'number' ? newArea.width : 0;
      const h = typeof newArea.height === 'number' ? newArea.height : 30;
      if (w > 0) {
        if (Math.abs(w - this.tabW) > 0.5) {
          this.tabW = w;
        }
        this.onTabBounds(this.mon.index, { x: localX, w: w });
      }
      const gx = typeof newArea.globalPosition.x === 'number' ? newArea.globalPosition.x : 0;
      const gy = typeof newArea.globalPosition.y === 'number' ? newArea.globalPosition.y : 0;
      if (w > 0 && h > 0) {
        this.onTabGlobalRect(this.mon.index, { x: gx, y: gy, w: w, h: h });
      }
    })
    .onClick(() => {
      if (!this.isCurrent) {
        haptics.selection();
        this.onSelect(this.mon.index);
      }
    })
  }
}

/**
 * Monitor switcher segmented pill with single gliding elastic selection thumb
 * (1:1 parity with Android `MonitorSpacesPill`).
 */
@Component
struct MonitorSpacesPill {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop @Watch('onMonitorsPropChanged') monitors: MonitorInfo[] = [];
  @Prop @Watch('onCurrentMonitorPropChanged') currentMonitor: number = 0;
  @Prop hostMac: boolean = false;
  @Prop canCreateVirtual: boolean = true;
  @Prop dropHotMonitor: number = -1;
  onSelect: (index: number) => void = (_index: number) => {};
  onCreateVirtual: () => void = () => {};
  onCloseVirtual: (id: string) => void = (_id: string) => {};
  onTabGlobalRect: (monitorIndex: number, rect: GlobalRect) => void = (_idx: number, _r: GlobalRect) => {};

  @State private thumbX: number = 0;
  @State private thumbW: number = 0;
  @State private hasThumb: boolean = false;
  @State private pressedAdd: boolean = false;

  private tabBoundsMap: Map<number, TabBounds> = new Map<number, TabBounds>();
  private scrollCtrl: Scroller = new Scroller();

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private virtualCount(): number {
    let count = 0;
    for (let i = 0; i < this.monitors.length; i++) {
      if (this.monitors[i].isVirtual) {
        count++;
      }
    }
    return count;
  }

  private canCreateVirtualNow(): boolean {
    return this.canCreateVirtual && this.virtualCount() < MAX_VIRTUAL_DISPLAYS;
  }

  private onCurrentMonitorPropChanged(): void {
    this.syncThumbToCurrent(true);
  }

  private onMonitorsPropChanged(): void {
    const validIndices: Set<number> = new Set<number>();
    for (let i = 0; i < this.monitors.length; i++) {
      validIndices.add(this.monitors[i].index);
    }
    const stale: number[] = [];
    this.tabBoundsMap.forEach((_val: TabBounds, key: number) => {
      if (!validIndices.has(key)) {
        stale.push(key);
      }
    });
    for (let i = 0; i < stale.length; i++) {
      this.tabBoundsMap.delete(stale[i]);
    }
    this.syncThumbToCurrent(this.hasThumb);
  }

  private syncThumbToCurrent(animated: boolean): void {
    const b = this.tabBoundsMap.get(this.currentMonitor);
    if (b === undefined || b.w <= 0) {
      return;
    }
    if (!this.hasThumb || !animated) {
      this.thumbX = b.x;
      this.thumbW = b.w;
      this.hasThumb = true;
      return;
    }
    // dampingRatio = 1.0, stiffness = 520 -> damping = 2 * 1.0 * sqrt(520) = 45.6
    this.getUIContext().animateTo({ curve: curves.interpolatingSpring(0, 1, 520, 45.6) }, () => {
      this.thumbX = b.x;
      this.thumbW = b.w;
    });
  }

  build() {
    Row() {
      Scroll(this.scrollCtrl) {
        Stack({ alignContent: Alignment.Start }) {
          // Single gliding elastic selection thumb
          if (this.hasThumb && this.thumbW > 0) {
            Column()
              .width(this.thumbW)
              .height(30)
              .borderRadius(15)
              .backgroundColor(this.palette().segThumb)
              .border({
                width: 0.5,
                color: this.isDark ? '#2EFFFFFF' : '#59FFFFFF',
                radius: 15,
              })
              .shadow(
                this.isDark
                  ? { radius: 0, color: '#00000000', offsetX: 0, offsetY: 0 }
                  : { radius: 3, color: '#28000000', offsetX: 0, offsetY: 1 }
              )
              .translate({ x: this.thumbX })
              .hitTestBehavior(HitTestMode.None)
          }

          Row({ space: 2 }) {
            ForEach(this.monitors, (mon: MonitorInfo, idx: number) => {
              MonitorTabItem({
                isDark: this.isDark,
                mon: mon,
                virtualOrdinal: virtualMonitorOrdinal(this.monitors, idx),
                isCurrent: this.currentMonitor === mon.index,
                isDropHot: this.dropHotMonitor === mon.index,
                hostMac: this.hostMac,
                onSelect: (index: number) => {
                  const b = this.tabBoundsMap.get(index);
                  if (b !== undefined && b.w > 0) {
                    this.getUIContext().animateTo({ curve: curves.interpolatingSpring(0, 1, 520, 45.6) }, () => {
                      this.thumbX = b.x;
                      this.thumbW = b.w;
                      this.hasThumb = true;
                    });
                  }
                  this.onSelect(index);
                },
                onCloseVirtual: (id: string) => {
                  this.onCloseVirtual(id);
                },
                onTabBounds: (index: number, bounds: TabBounds) => {
                  this.tabBoundsMap.set(index, bounds);
                  if (index === this.currentMonitor) {
                    this.syncThumbToCurrent(this.hasThumb);
                  }
                },
                onTabGlobalRect: (index: number, rect: GlobalRect) => {
                  this.onTabGlobalRect(index, rect);
                },
              })
            }, (mon: MonitorInfo, idx: number) => `${mon.index}_${mon.id}_${mon.width}_${mon.height}_${mon.kind}_v${virtualMonitorOrdinal(this.monitors, idx)}`)

            if (!this.hostMac) {
              Stack({ alignContent: Alignment.Center }) {
                SymbolGlyph(RcSymbols.PLUS)
                  .fontSize(15)
                  .fontColor([this.palette().label2])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
              }
              .width(30)
              .height(30)
              .borderRadius(15)
              .opacity(this.canCreateVirtualNow() ? 1.0 : 0.35)
              .enabled(this.canCreateVirtualNow())
              .scale({
                x: this.pressedAdd && this.canCreateVirtualNow() ? 0.90 : 1.0,
                y: this.pressedAdd && this.canCreateVirtualNow() ? 0.90 : 1.0,
              })
              .animation(MotionParams.liquidPress(this.pressedAdd && this.canCreateVirtualNow()))
              .accessibilityText(t('hub.createVirtualDisplay'))
              .onTouch((ev: TouchEvent) => {
                if (!this.canCreateVirtualNow()) {
                  this.pressedAdd = false;
                  return;
                }
                if (ev.type === TouchType.Down) {
                  this.pressedAdd = true;
                } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
                  this.pressedAdd = false;
                }
              })
              .onClick(() => {
                if (!this.canCreateVirtualNow()) {
                  return;
                }
                haptics.tap();
                this.onCreateVirtual();
              })
            }
          }
          .clip(false)
          .alignItems(VerticalAlign.Center)
        }
        .height(30)
        .clip(false)
      }
      .scrollable(ScrollDirection.Horizontal)
      .scrollBar(BarState.Off)
      .edgeEffect(EdgeEffect.Spring)
      .clip(true)
    }
    .constraintSize({ maxWidth: '100%' })
    .padding(3)
    .borderRadius(18)
    .clip(true)
    .backgroundColor(this.palette().segTrack)
  }
}

/**
 * Window thumbnail card with 3vp selection halo, 2-tap selection/fullscreen flow,
 * radial fallback gradient, dock-pinned pop bounce, and P2 Card Fling long-press drag.
 */
@Component
struct WindowThumbCard {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop win: WindowInfo = {
    hwnd: '',
    id: '',
    appKey: '',
    appName: '',
    title: '',
    monitor: 0,
    minimized: false,
  };
  @Prop selected: boolean = false;
  @Prop pinned: boolean = false;
  @Prop @Watch('onPulseChanged') pulseToken: number = 0;
  @Prop mediaRevision: number = 0;
  @Prop flingEnabled: boolean = false;
  @Prop isBeingDragged: boolean = false;
  onCardTap: () => void = () => {};
  onCardDragStart: (win: WindowInfo, gx: number, gy: number) => void = (_w: WindowInfo, _x: number, _y: number) => {};
  onCardDragMove: (gx: number, gy: number) => void = (_x: number, _y: number) => {};
  onCardDragEnd: () => void = () => {};
  onCardDragCancel: () => void = () => {};

  @State private pressScale: number = 1.0;
  @State private popScale: number = 1.0;

  private cardGlobalX: number = 0;
  private cardGlobalY: number = 0;
  private popTimer1: number = -1;
  private popTimer2: number = -1;

  aboutToDisappear(): void {
    this.clearPopTimers();
  }

  private clearPopTimers(): void {
    if (this.popTimer1 !== -1) {
      clearTimeout(this.popTimer1);
      this.popTimer1 = -1;
    }
    if (this.popTimer2 !== -1) {
      clearTimeout(this.popTimer2);
      this.popTimer2 = -1;
    }
  }

  private setPressed(pressed: boolean): void {
    this.getUIContext().animateTo(MotionParams.liquidPress(pressed), () => {
      this.pressScale = pressed ? SCALE_PRESS_DEFAULT : 1.0;
    });
  }

  private onPulseChanged(): void {
    if (this.pulseToken <= 0 || !this.pinned) {
      return;
    }
    this.clearPopTimers();
    this.getUIContext().animateTo({ duration: 80, curve: Curve.FastOutSlowIn }, () => {
      this.popScale = 0.96;
    });
    this.popTimer1 = setTimeout(() => {
      this.popTimer1 = -1;
      this.getUIContext().animateTo({ duration: 120, curve: Curve.FastOutSlowIn }, () => {
        this.popScale = 1.035;
      });
      this.popTimer2 = setTimeout(() => {
        this.popTimer2 = -1;
        this.getUIContext().animateTo({ curve: curves.interpolatingSpring(0, 1, 440, 28) }, () => {
          this.popScale = 1.0;
        });
      }, 120);
    }, 80);
  }

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private resolvedThumb(): image.PixelMap | undefined {
    if (this.mediaRevision < 0 || this.win.hwnd.length === 0) {
      return undefined;
    }
    return remote.getWindowThumb(this.win.hwnd);
  }

  private resolvedAppName(): string {
    const trimmed = this.win.appName.trim();
    if (trimmed.length > 0) {
      return trimmed;
    }
    return isEnglish() ? 'Window' : '窗口';
  }

  private resolvedSubtitle(): string {
    return cleanWindowSubtitle(this.win.title, this.resolvedAppName());
  }

  @State private cardW: number = 0;
  @State private cardH: number = 0;

  private effectiveScale(): number {
    const base = this.isBeingDragged ? 0.96 : this.pressScale;
    return base * this.popScale;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      // 3vp outer selection halo expanding outside card bounds without shrinking the card
      if (this.selected) {
        Column()
          .width(this.cardW > 0 ? this.cardW + 6 : '100%')
          .height(this.cardH > 0 ? this.cardH + 6 : '100%')
          .borderRadius(19)
          .backgroundColor(this.palette().accentTint)
          .hitTestBehavior(HitTestMode.None)
      }

      Column() {
        // 16:10 thumbnail preview stage
        Stack({ alignContent: Alignment.Center }) {
          if (this.resolvedThumb() !== undefined) {
            Image(this.resolvedThumb())
              .width('100%')
              .height('100%')
              .objectFit(ImageFit.Cover)
              .align(Alignment.Top)
          } else {
            // Fallback radial gradient centered at (0.5, 0.38), radius 420
            Stack({ alignContent: Alignment.Center }) {
              Column()
                .width('100%')
                .height('100%')
                .backgroundColor(this.isDark ? '#FF14161D' : '#FFEEF2F8')
                .radialGradient({
                  center: ['50%', '38%'],
                  radius: 420,
                  colors: [
                    [argbToCssRgba(appVisualFor(this.win.appKey).topColor, this.isDark ? 0.28 : 0.16), 0.0],
                    ['#00000000', 1.0],
                  ],
                })

              Stack({ alignContent: Alignment.Center }) {
                AppFallbackGlyph({
                  glyphKind: appVisualFor(this.win.appKey).glyphKind,
                  glyphSize: 36 * 0.56,
                  tint: '#FFFFFFFF',
                })
              }
              .width(36)
              .height(36)
              .borderRadius(9)
              .linearGradient({
                angle: 180,
                colors: [
                  [appVisualFor(this.win.appKey).topColor, 0.0],
                  [appVisualFor(this.win.appKey).bottomColor, 1.0],
                ],
              })
              .shadow({
                radius: 4,
                color: '#44000000',
                offsetX: 0,
                offsetY: 2,
              })
            }
            .width('100%')
            .height('100%')
          }

          // Top-right minimized badge (7vp inset from top-end)
          if (this.win.minimized) {
            Stack({ alignContent: Alignment.TopEnd }) {
              Text(t('hub.minimized'))
                .fontSize(10)
                .lineHeight(12)
                .fontWeight(600)
                .fontColor('#FFFFFFFF')
                .padding({ left: 7, right: 7, top: 2, bottom: 2 })
                .borderRadius(8)
                .backgroundColor('#85000000')
            }
            .width('100%')
            .height('100%')
            .padding({ top: 7, right: 7 })
            .hitTestBehavior(HitTestMode.None)
          }

          // Centered "Tap for Fullscreen" cue pill on selected non-minimized card
          if (this.selected && !this.win.minimized) {
            Row({ space: 5 }) {
              ExpandGlyph({
                glyphSize: 12.5,
                tint: '#FFFFFFFF',
              })
              Text(t('hub.tapFullscreen'))
                .fontSize(11.5)
                .lineHeight(14)
                .fontWeight(600)
                .fontColor('#FFFFFFFF')
                .maxLines(1)
            }
            .padding({ left: 10, right: 10, top: 5, bottom: 5 })
            .borderRadius(14)
            .backgroundColor('#CC14161C')
            .border({
              width: 0.6,
              color: '#3DFFFFFF',
              radius: 14,
            })
            .shadow({
              radius: 8,
              color: '#66000000',
              offsetX: 0,
              offsetY: 2,
            })
            .transition(MotionTransitions.pill())
          }
        }
        .width('100%')
        .aspectRatio(1.6)
        .clip(true)

        // Bottom metadata bar
        Row({ space: 8 }) {
          Stack({ alignContent: Alignment.Center }) {
            AppFallbackGlyph({
              glyphKind: appVisualFor(this.win.appKey).glyphKind,
              glyphSize: 13,
              tint: '#FFFFFFFF',
            })
          }
          .width(22)
          .height(22)
          .borderRadius(6)
          .linearGradient({
            angle: 180,
            colors: [
              [appVisualFor(this.win.appKey).topColor, 0.0],
              [appVisualFor(this.win.appKey).bottomColor, 1.0],
            ],
          })

          Column({ space: 1 }) {
            Text(this.resolvedAppName())
              .fontSize(12.5)
              .lineHeight(15)
              .fontWeight(600)
              .fontColor(this.palette().label)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })

            if (this.resolvedSubtitle().length > 0) {
              Text(this.resolvedSubtitle())
                .fontSize(11)
                .lineHeight(13.5)
                .fontColor(this.palette().label2)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
          }
          .layoutWeight(1)
          .alignItems(HorizontalAlign.Start)
        }
        .width('100%')
        .padding({ left: 10, right: 10, top: 8, bottom: 9 })
        .backgroundColor(this.palette().bgCard)
        .alignItems(VerticalAlign.Center)
      }
      .width('100%')
      .borderRadius(16)
      .clip(true)
      .backgroundColor(this.palette().bgCard)
      .border({
        width: this.selected ? 2 : 0.75,
        color: this.selected
          ? (this.isDark ? '#EBFFFFFF' : '#FF0A84FF')
          : (this.isDark ? '#1FFFFFFF' : '#14000000'),
        radius: 16,
      })
      .animation(MotionParams.fade(200))
      .shadow(
        this.selected
          ? { radius: 11, color: '#73000000', offsetX: 0, offsetY: 4 }
          : { radius: 7, color: '#5E000000', offsetX: 0, offsetY: 2 }
      )
      .onAreaChange((_oldArea: Area, newArea: Area) => {
        const w = typeof newArea.width === 'number' ? newArea.width : 0;
        const h = typeof newArea.height === 'number' ? newArea.height : 0;
        const gx = typeof newArea.globalPosition.x === 'number' ? newArea.globalPosition.x : 0;
        const gy = typeof newArea.globalPosition.y === 'number' ? newArea.globalPosition.y : 0;
        this.cardGlobalX = gx;
        this.cardGlobalY = gy;
        if (w > 0 && h > 0 && (Math.abs(w - this.cardW) > 0.5 || Math.abs(h - this.cardH) > 0.5)) {
          this.cardW = w;
          this.cardH = h;
        }
      })
    }
    .width('100%')
    .clip(false)
    .opacity(this.isBeingDragged ? 0.55 : 1.0)
    .scale({ x: this.effectiveScale(), y: this.effectiveScale() })
    .onTouch((ev: TouchEvent) => {
      if (ev.type === TouchType.Down) {
        this.setPressed(true);
      } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
        this.setPressed(false);
      }
    })
    .onClick(() => {
      if (!this.isBeingDragged) {
        this.onCardTap();
      }
    })
    .priorityGesture(
      GestureGroup(
        GestureMode.Sequence,
        LongPressGesture({ repeat: false, duration: 280 })
          .onAction((event: GestureEvent) => {
            if (!this.flingEnabled) {
              return;
            }
            haptics.medium();
            const f = event.fingerList.length > 0 ? event.fingerList[0] : undefined;
            const gx = f !== undefined ? f.globalX : (this.cardGlobalX + this.cardW * 0.5);
            const gy = f !== undefined ? f.globalY : (this.cardGlobalY + this.cardH * 0.5);
            this.onCardDragStart(this.win, gx, gy);
          })
          .onActionCancel(() => {
            if (this.flingEnabled) {
              this.onCardDragCancel();
            }
          }),
        PanGesture({ fingers: 1, distance: 1, direction: PanDirection.All })
          .onActionUpdate((event: GestureEvent) => {
            if (!this.flingEnabled) {
              return;
            }
            const f = event.fingerList.length > 0 ? event.fingerList[0] : undefined;
            if (f !== undefined) {
              this.onCardDragMove(f.globalX, f.globalY);
            }
          })
          .onActionEnd(() => {
            if (this.flingEnabled) {
              this.onCardDragEnd();
            }
          })
          .onActionCancel(() => {
            if (this.flingEnabled) {
              this.onCardDragCancel();
            }
          })
      )
        .onCancel(() => {
          if (this.flingEnabled) {
            this.onCardDragCancel();
          }
        })
    )
  }
}

/**
 * Reactive segmented item for `CreateVirtualDisplayOverlay` (avoids `@Builder` by-value freezes).
 */
@Component
struct LiquidSegmentItem {
  @Prop label: string = '';
  @Prop selected: boolean = false;
  onTap: () => void = () => {};

  build() {
    Text(this.label)
      .fontSize(11.5)
      .fontWeight(this.selected ? 600 : FontWeight.Medium)
      .fontColor(this.selected ? '#FFFFFFFF' : '#A6FFFFFF')
      .fontFeature('"tnum" 1')
      .textAlign(TextAlign.Center)
      .maxLines(1)
      .width('100%')
      .height(28)
      .borderRadius(999)
      .linearGradient(
        this.selected
          ? {
            angle: 180,
            colors: [
              ['#42FFFFFF', 0.0],
              ['#24FFFFFF', 1.0],
            ],
          }
          : {
            angle: 180,
            colors: [
              ['#00000000', 0.0],
              ['#00000000', 1.0],
            ],
          }
      )
      .border(
        this.selected
          ? { width: 0.75, color: '#38FFFFFF', radius: 999 }
          : { width: 0, color: '#00000000', radius: 999 }
      )
      .onClick(() => {
        this.onTap();
      })
  }
}

/**
 * Full 1:1 port of Android `CreateVirtualDisplayOverlay` (`VirtualDisplayUi.kt:203-819`).
 */
@Component
struct CreateVirtualDisplayOverlay {
  @Prop monitors: MonitorInfo[] = [];
  @Prop peerId: string = '';
  @Prop forNoDisplay: boolean = false;
  @Prop windowWidthVp: number = 390;
  @Prop windowHeightVp: number = 844;
  @Prop driverStatus: number = VDRIVER_INSTALLED;
  @Prop driverError: string = '';
  onDismiss: () => void = () => {};
  onCreate: (
    idHex: string,
    followController: boolean,
    width: number,
    height: number,
    hz: number,
    markHasAuto: boolean,
    isAutoKind: boolean
  ) => void = () => {};
  onInstallDriver: () => void = () => {};

  @State private modeAuto: boolean = true;
  @State private widthText: string = '1920';
  @State private heightText: string = '1080';
  @State private selectedHz: number = 60;
  @State private customHzMode: boolean = false;
  @State private customHzText: string = '120';
  @State private validationError: string = '';
  @State private ctaPressed: boolean = false;

  private virtualCount(): number {
    let count = 0;
    for (let i = 0; i < this.monitors.length; i++) {
      if (this.monitors[i].isVirtual) {
        count++;
      }
    }
    return count;
  }

  private selectedResPresetIndex(): number {
    for (let i = 0; i < VD_RES_PRESETS.length; i++) {
      const p = VD_RES_PRESETS[i];
      if (this.widthText === `${p.w}` && this.heightText === `${p.h}`) {
        return i;
      }
    }
    return -1;
  }

  private selectedHzSegmentIndex(): number {
    if (this.customHzMode) {
      return VD_HZ_PRESETS.length;
    }
    for (let i = 0; i < VD_HZ_PRESETS.length; i++) {
      if (VD_HZ_PRESETS[i] === this.selectedHz) {
        return i;
      }
    }
    return 0;
  }

  private submitCreate(): void {
    if (this.driverStatus !== VDRIVER_INSTALLED) {
      return;
    }
    if (this.virtualCount() >= MAX_VIRTUAL_DISPLAYS) {
      this.validationError = isEnglish()
        ? `Up to ${MAX_VIRTUAL_DISPLAYS} virtual displays are supported`
        : `最多支持同时开启 ${MAX_VIRTUAL_DISPLAYS} 个虚拟屏`;
      haptics.error();
      return;
    }

    let finalW = 1920;
    let finalH = 1080;
    let finalHz = this.customHzMode ? parseInt(this.customHzText.trim(), 10) : this.selectedHz;

    if (isNaN(finalHz) || finalHz < 60 || finalHz > 240) {
      this.validationError = isEnglish()
        ? 'Refresh rate must be between 60 and 240 Hz'
        : '刷新率需在 60 ~ 240 Hz 之间';
      haptics.error();
      return;
    }

    if (this.modeAuto) {
      let physW = Math.round(this.windowWidthVp * 2);
      let physH = Math.round(this.windowHeightVp * 2);
      try {
        const disp: display.Display = display.getDefaultDisplaySync();
        if (disp.width > 0 && disp.height > 0) {
          physW = disp.width;
          physH = disp.height;
        }
      } catch {
        // Fallback to viewport estimate if display query fails
      }
      const rawLong = Math.max(physW, physH);
      const rawShort = Math.min(physW, physH);
      const clampedLong = Math.max(1280, Math.min(3840, rawLong));
      const clampedShort = Math.max(720, Math.min(2160, rawShort));
      finalW = (physW >= physH ? clampedLong : clampedShort) & ~1;
      finalH = (physW >= physH ? clampedShort : clampedLong) & ~1;
    } else {
      const rawW = parseInt(this.widthText.trim(), 10);
      const rawH = parseInt(this.heightText.trim(), 10);
      if (isNaN(rawW) || isNaN(rawH)) {
        this.validationError = isEnglish()
          ? 'Enter valid width and height'
          : '请输入有效的宽和高';
        haptics.error();
        return;
      }
      const longSide = Math.max(rawW, rawH);
      const shortSide = Math.min(rawW, rawH);
      if (longSide < 1280 || longSide > 3840 || shortSide < 720 || shortSide > 2160) {
        this.validationError = isEnglish()
          ? 'Long side 1280–3840, short side 720–2160'
          : '长边需在 1280~3840，短边需在 720~2160';
        haptics.error();
        return;
      }
      finalW = rawW & ~1;
      finalH = rawH & ~1;
    }

    this.validationError = '';
    haptics.success();
    this.onCreate(
      this.peerId,
      this.modeAuto,
      finalW,
      finalH,
      finalHz,
      this.forNoDisplay,
      this.forNoDisplay
    );
    this.onDismiss();
  }

  @Builder
  private buildDriverGateCard(): void {
    Column({ space: 10 }) {
      if (this.driverStatus === VDRIVER_INSTALLING) {
        Row({ space: 10 }) {
          LoadingProgress()
            .width(16)
            .height(16)
            .color('#FFFFFFFF')
          Text(isEnglish() ? 'Installing virtual display driver…' : '正在安装虚拟屏驱动…')
            .fontSize(12.5)
            .fontWeight(FontWeight.Medium)
            .fontColor('#FFFFFFFF')
        }
        .width('100%')
        .alignItems(VerticalAlign.Center)
      } else if (this.driverStatus === VDRIVER_FAILED) {
        Text(
          this.driverError.length > 0
            ? this.driverError
            : (isEnglish() ? 'Virtual display driver installation failed.' : '虚拟屏驱动安装失败，请重试。')
        )
          .fontSize(12)
          .lineHeight(17)
          .fontColor('#FFFF6961')
          .width('100%')

        Row() {
          Text(isEnglish() ? 'Retry Install' : '重试安装')
            .fontSize(12)
            .fontWeight(600)
            .fontColor('#FF111111')
            .padding({ left: 14, right: 14 })
            .height(28)
            .borderRadius(14)
            .backgroundColor('#FFFFFFFF')
            .onClick(() => {
              haptics.tap();
              this.onInstallDriver();
            })
        }
        .width('100%')
      } else {
        Text(
          isEnglish()
            ? 'Install the virtual display driver on the host PC to create virtual monitors.'
            : '请先在主机安装虚拟屏驱动，安装完成后即可创建虚拟显示器。'
        )
          .fontSize(12)
          .lineHeight(17)
          .fontColor('#CCFFFFFF')
          .width('100%')

        Row() {
          Text(t('hub.vdInstallDriverBtn'))
            .fontSize(12)
            .fontWeight(600)
            .fontColor('#FF111111')
            .padding({ left: 14, right: 14 })
            .height(28)
            .borderRadius(14)
            .backgroundColor('#FFFFFFFF')
            .onClick(() => {
              haptics.tap();
              this.onInstallDriver();
            })
        }
        .width('100%')
      }
    }
    .width('100%')
    .padding(14)
    .borderRadius(16)
    .backgroundColor('#14FFFFFF')
    .border({ width: 0.75, color: '#1AFFFFFF', radius: 16 })
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      // Scrim
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor('#88000000')
        .onClick(() => {
          this.onDismiss();
        })

      // Centered liquid glass modal card (28vp radius, 24vp elevation)
      Column() {
        FloatingGlassBox({
          cornerRadius: 28,
          darkOverlay: true,
          useUltraThin: false,
          fillWidth: true,
          elevation: 24,
        }) {
          Scroll() {
            Column({ space: 10 }) {
              // Top navigation row
              Stack({ alignContent: Alignment.Center }) {
                Row() {
                  Text(isEnglish() ? '‹ Back' : '‹ 返回')
                    .fontSize(12)
                    .fontWeight(FontWeight.Medium)
                    .fontColor('#FFFFFFFF')
                    .padding({ left: 8, right: 10 })
                    .height(26)
                    .borderRadius(13)
                    .backgroundColor('#1AFFFFFF')
                    .border({ width: 0.75, color: '#1AFFFFFF', radius: 13 })
                    .onClick(() => {
                      haptics.tap();
                      this.onDismiss();
                    })
                }
                .width('100%')
                .justifyContent(FlexAlign.Start)

                Text(t('hub.vdModalTitle'))
                  .fontSize(14.5)
                  .fontWeight(600)
                  .fontColor('#FFFFFFFF')
              }
              .width('100%')
              .height(28)

              // 1vp header divider
              Column()
                .width('100%')
                .height(1)
                .backgroundColor('#17FFFFFF')

              if (this.driverStatus !== VDRIVER_INSTALLED) {
                this.buildDriverGateCard()
              } else {
                // Mode section ("规格" / "Specification")
                Text(isEnglish() ? 'Specification' : '规格')
                  .fontSize(12)
                  .fontWeight(FontWeight.Medium)
                  .fontColor('#99FFFFFF')
                  .width('100%')

                // P2LiquidSegmentedBar for Auto vs Custom (28vp height)
                Row() {
                  LiquidSegmentItem({
                    label: isEnglish() ? 'Auto (Match Device)' : '自动（按本机）',
                    selected: this.modeAuto,
                    onTap: () => {
                      haptics.selection();
                      this.modeAuto = true;
                      this.validationError = '';
                    },
                  })
                    .layoutWeight(1)

                  LiquidSegmentItem({
                    label: t('hub.vdModeCustom'),
                    selected: !this.modeAuto,
                    onTap: () => {
                      haptics.selection();
                      this.modeAuto = false;
                      this.validationError = '';
                    },
                  })
                    .layoutWeight(1)
                }
                .width('100%')
                .padding(3)
                .borderRadius(999)
                .backgroundColor('#13FFFFFF')
                .border({ width: 0.75, color: '#17FFFFFF', radius: 999 })
                .alignItems(VerticalAlign.Center)

                if (this.modeAuto) {
                  Text(
                    isEnglish()
                      ? 'Matches this device aspect ratio and resolution automatically.'
                      : '自动按本机屏幕比例与清晰度匹配，旋转时可自适应。'
                  )
                    .fontSize(12)
                    .lineHeight(17)
                    .fontColor('#A6FFFFFF')
                    .width('100%')
                } else {
                  // 5 resolution presets in P2LiquidSegmentedBar (720p / 1080p / 2K / 4K / Phone)
                  Row() {
                    ForEach(VD_RES_PRESETS, (preset: ResPreset, idx: number) => {
                      LiquidSegmentItem({
                        label: isEnglish() ? preset.labelEn : preset.labelZh,
                        selected: this.selectedResPresetIndex() === idx,
                        onTap: () => {
                          haptics.selection();
                          this.widthText = `${preset.w}`;
                          this.heightText = `${preset.h}`;
                          this.validationError = '';
                        },
                      })
                        .layoutWeight(1)

                      if (
                        idx < VD_RES_PRESETS.length - 1 &&
                        this.selectedResPresetIndex() !== idx &&
                        this.selectedResPresetIndex() !== idx + 1
                      ) {
                        Column()
                          .width(1)
                          .height(14)
                          .backgroundColor('#1FFFFFFF')
                      }
                    }, (preset: ResPreset) => preset.labelEn)
                  }
                  .width('100%')
                  .padding(3)
                  .borderRadius(999)
                  .backgroundColor('#13FFFFFF')
                  .border({ width: 0.75, color: '#17FFFFFF', radius: 999 })
                  .alignItems(VerticalAlign.Center)

                  // Custom W x H P2PillNumericField inputs (right-aligned, 0.75vp #1CFFFFFF border)
                  Row({ space: 8 }) {
                    Row({ space: 6 }) {
                      Text(isEnglish() ? 'W' : '宽')
                        .fontSize(11.5)
                        .fontColor('#8CEBEBF5')
                      TextInput({ text: this.widthText, placeholder: '1920' })
                        .type(InputType.Number)
                        .textAlign(TextAlign.End)
                        .fontSize(13)
                        .fontWeight(600)
                        .fontColor('#FFFFFFFF')
                        .placeholderColor('#66FFFFFF')
                        .backgroundColor('#00000000')
                        .padding(0)
                        .layoutWeight(1)
                        .onChange((val: string) => {
                          this.widthText = val;
                          this.validationError = '';
                        })
                    }
                    .height(36)
                    .borderRadius(18)
                    .backgroundColor('#13FFFFFF')
                    .border({ width: 0.75, color: '#1CFFFFFF', radius: 18 })
                    .padding({ left: 13, right: 13 })
                    .alignItems(VerticalAlign.Center)
                    .layoutWeight(1)

                    Text('×')
                      .fontSize(14)
                      .fontColor('#80FFFFFF')

                    Row({ space: 6 }) {
                      Text(isEnglish() ? 'H' : '高')
                        .fontSize(11.5)
                        .fontColor('#8CEBEBF5')
                      TextInput({ text: this.heightText, placeholder: '1080' })
                        .type(InputType.Number)
                        .textAlign(TextAlign.End)
                        .fontSize(13)
                        .fontWeight(600)
                        .fontColor('#FFFFFFFF')
                        .placeholderColor('#66FFFFFF')
                        .backgroundColor('#00000000')
                        .padding(0)
                        .layoutWeight(1)
                        .onChange((val: string) => {
                          this.heightText = val;
                          this.validationError = '';
                        })
                    }
                    .height(36)
                    .borderRadius(18)
                    .backgroundColor('#13FFFFFF')
                    .border({ width: 0.75, color: '#1CFFFFFF', radius: 18 })
                    .padding({ left: 13, right: 13 })
                    .alignItems(VerticalAlign.Center)
                    .layoutWeight(1)
                  }
                  .width('100%')
                  .alignItems(VerticalAlign.Center)
                }

                // Refresh rate bar
                Text(isEnglish() ? 'Refresh Rate (Hz)' : '刷新率 (Hz)')
                  .fontSize(12)
                  .fontWeight(FontWeight.Medium)
                  .fontColor('#99FFFFFF')
                  .width('100%')

                Row() {
                  ForEach(VD_HZ_PRESETS, (hzVal: number, idx: number) => {
                    LiquidSegmentItem({
                      label: `${hzVal}`,
                      selected: this.selectedHzSegmentIndex() === idx,
                      onTap: () => {
                        haptics.selection();
                        this.customHzMode = false;
                        this.selectedHz = hzVal;
                        this.validationError = '';
                      },
                    })
                      .layoutWeight(1)

                    if (
                      this.selectedHzSegmentIndex() !== idx &&
                      this.selectedHzSegmentIndex() !== idx + 1
                    ) {
                      Column()
                        .width(1)
                        .height(14)
                        .backgroundColor('#1FFFFFFF')
                    }
                  }, (hzVal: number) => `${hzVal}`)

                  LiquidSegmentItem({
                    label: t('hub.vdModeCustom'),
                    selected: this.customHzMode,
                    onTap: () => {
                      haptics.selection();
                      this.customHzMode = true;
                      this.validationError = '';
                    },
                  })
                    .layoutWeight(1)
                }
                .width('100%')
                .padding(3)
                .borderRadius(999)
                .backgroundColor('#13FFFFFF')
                .border({ width: 0.75, color: '#17FFFFFF', radius: 999 })
                .alignItems(VerticalAlign.Center)

                if (this.customHzMode) {
                  Row({ space: 6 }) {
                    Text(isEnglish() ? 'Refresh' : '刷新率')
                      .fontSize(11.5)
                      .fontColor('#8CEBEBF5')
                    TextInput({ text: this.customHzText, placeholder: '60 ~ 240' })
                      .type(InputType.Number)
                      .textAlign(TextAlign.End)
                      .fontSize(13)
                      .fontWeight(600)
                      .fontColor('#FFFFFFFF')
                      .placeholderColor('#66FFFFFF')
                      .backgroundColor('#00000000')
                      .padding(0)
                      .layoutWeight(1)
                      .onChange((val: string) => {
                        this.customHzText = val;
                        this.validationError = '';
                      })
                    Text('Hz')
                      .fontSize(11.5)
                      .fontColor('#8CEBEBF5')
                  }
                  .width('100%')
                  .height(36)
                  .borderRadius(18)
                  .backgroundColor('#13FFFFFF')
                  .border({ width: 0.75, color: '#1CFFFFFF', radius: 18 })
                  .padding({ left: 13, right: 13 })
                  .alignItems(VerticalAlign.Center)
                }

                // Limit / validation warning
                if (this.virtualCount() >= MAX_VIRTUAL_DISPLAYS) {
                  Text(
                    isEnglish()
                      ? `Limit reached (${MAX_VIRTUAL_DISPLAYS}/${MAX_VIRTUAL_DISPLAYS}). Close a virtual display first.`
                      : `已达到上限（${MAX_VIRTUAL_DISPLAYS}/${MAX_VIRTUAL_DISPLAYS}），请先关闭一个虚拟屏。`
                  )
                    .fontSize(11.5)
                    .fontColor('#FFFF9F0A')
                    .width('100%')
                } else if (this.validationError.length > 0) {
                  Text(this.validationError)
                    .fontSize(11.5)
                    .fontColor('#FFFF6961')
                    .width('100%')
                }

                // 42vp primary CTA pill (#FFF5F5F7 / #FF111111, 13.5sp 600)
                Button(isEnglish() ? 'Create Virtual Display' : '创建虚拟屏')
                  .type(ButtonType.Capsule)
                  .fontSize(13.5)
                  .fontWeight(600)
                  .fontColor('#FF111111')
                  .backgroundColor(this.virtualCount() >= MAX_VIRTUAL_DISPLAYS ? '#66F5F5F7' : '#FFF5F5F7')
                  .width('100%')
                  .height(42)
                  .enabled(this.virtualCount() < MAX_VIRTUAL_DISPLAYS)
                  .scale({
                    x: this.ctaPressed ? SCALE_PRESS_PILL : 1.0,
                    y: this.ctaPressed ? SCALE_PRESS_PILL : 1.0,
                  })
                  .animation(MotionParams.liquidPress(this.ctaPressed))
                  .onTouch((ev: TouchEvent) => {
                    if (ev.type === TouchType.Down) {
                      this.ctaPressed = true;
                    } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
                      this.ctaPressed = false;
                    }
                  })
                  .onClick(() => {
                    this.submitCreate();
                  })

                // 1vp divider above bottom driver status card
                Column()
                  .width('100%')
                  .height(1)
                  .backgroundColor('#17FFFFFF')

                // Bottom driver status card with 26vp Ready pill + 0.75vp #5230D158 border
                Row() {
                  Column({ space: 2 }) {
                    Text(isEnglish() ? 'Virtual Display Driver' : '虚拟屏驱动')
                      .fontSize(12.5)
                      .fontWeight(FontWeight.Medium)
                      .fontColor('#FFF5F5F7')
                    Text(isEnglish() ? 'Installed and ready' : '已安装，可创建虚拟屏')
                      .fontSize(11)
                      .fontColor('#80EBEBF5')
                  }
                  .alignItems(HorizontalAlign.Start)

                  Blank()

                  Text(isEnglish() ? 'Ready' : '已就绪')
                    .fontSize(11.5)
                    .fontWeight(600)
                    .fontColor('#FF30D158')
                    .height(26)
                    .padding({ left: 11, right: 11 })
                    .borderRadius(13)
                    .backgroundColor('#2230D158')
                    .border({ width: 0.75, color: '#5230D158', radius: 13 })
                }
                .width('100%')
                .alignItems(VerticalAlign.Center)
              }
            }
            .width('100%')
            .justifyContent(FlexAlign.Start)
            .padding(16)
            .backgroundColor('#E618191D')
            .border({
              width: 0.85,
              color: '#24FFFFFF',
              radius: 28,
            })
          }
          .align(Alignment.Top)
          .scrollBar(BarState.Off)
        }
      }
      .width('92%')
      .constraintSize({ maxWidth: 356, maxHeight: 580 })
      .transition(MotionTransitions.popover())
    }
    .width('100%')
    .height('100%')
  }
}

/**
 * One-time compact tutorial overlay for P2 Mission Control Card Fling.
 */
@Component
struct HubFlingTutorialOverlay {
  onDismiss: () => void = () => {};

  build() {
    Row({ space: 10 }) {
      Column({ space: 2 }) {
        Text(isEnglish() ? 'Tip: Fling Windows Across Displays' : '小提示：长按窗口卡片可甩至其他屏幕')
          .fontSize(12.5)
          .fontWeight(600)
          .fontColor('#FFFFFFFF')
        Text(
          isEnglish()
            ? 'Long-press any card and drag it onto a monitor tab or the live preview.'
            : '长按任意窗口卡片，拖到顶部屏幕标签或实时画面即可跨屏移动。'
        )
          .fontSize(11.5)
          .fontColor('#B8FFFFFF')
      }
      .layoutWeight(1)
      .alignItems(HorizontalAlign.Start)

      Text(isEnglish() ? 'Got it' : '知道了')
        .fontSize(12)
        .fontWeight(600)
        .fontColor('#FF14161C')
        .padding({ left: 10, right: 10, top: 5, bottom: 5 })
        .borderRadius(12)
        .backgroundColor('#FFFFFFFF')
        .onClick(() => {
          haptics.tap();
          this.onDismiss();
        })
    }
    .width('92%')
    .constraintSize({ maxWidth: 420 })
    .padding({ left: 14, right: 12, top: 10, bottom: 10 })
    .borderRadius(16)
    .backgroundColor('#EB18191D')
    .border({ width: 0.8, color: '#2EFFFFFF', radius: 16 })
    .shadow({ radius: 12, color: '#66000000', offsetX: 0, offsetY: 4 })
    .transition(MotionTransitions.pill())
  }
}

@Component
export struct HubView {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @StorageProp('rcSafeTop') @Watch('onViewportChanged') safeTop: number = 0;
  @StorageProp('rcSafeBottom') @Watch('onViewportChanged') safeBottom: number = 0;
  @StorageProp('rcSafeLeft') @Watch('onViewportChanged') safeLeft: number = 0;
  @StorageProp('rcSafeRight') @Watch('onViewportChanged') safeRight: number = 0;
  @StorageProp('rcWindowWidthVp') @Watch('onViewportChanged') windowWidthVp: number = 0;
  @StorageProp('rcWindowHeightVp') @Watch('onViewportChanged') windowHeightVp: number = 0;

  @StorageProp('rcDevices') devices: DeviceInfo[] = [];
  @StorageProp('rcActivePeerId') activePeerId: string = '';
  @StorageProp('rcSessionState') @Watch('onSessionStateChanged') sessionState: string = 'idle';
  @StorageProp('rcSessionMessage') sessionMessage: string = '';
  @StorageProp('rcStreamInfo') @Watch('onStreamUpdated') streamInfo: StreamInfo = {
    width: 1920,
    height: 1080,
    fps: 60,
    encoder: '',
  };
  @StorageProp('rcMonitors') @Watch('onMonitorsChanged') monitors: MonitorInfo[] = [];
  @StorageProp('rcCurrentMonitor') @Watch('onCurrentMonitorChanged') currentMonitor: number = 0;
  @StorageProp('rcWindows') @Watch('onWindowsUpdated') windows: WindowInfo[] = [];
  @StorageProp('rcActiveWindowHwnd') @Watch('onHostActiveWindowChanged') hostActiveWindowHwnd: string = '';
  @StorageProp('rcVdriverStatus') @Watch('onVdriverStatusChanged') vdriverStatus: number = VDRIVER_INSTALLED;
  @StorageProp('rcVdriverError') vdriverError: string = '';
  @StorageProp('rcHostMac') hostMac: boolean = false;
  @StorageProp('rcHint') hint: string = '';
  @StorageProp('rcHintCode') hintCode: number = 0;
  @StorageProp('rcPageVisible') pageVisible: boolean = true;
  @StorageProp('rcMediaRevision') mediaRevision: number = 0;

  onBackToDevices: () => void = () => {};
  onEnterFullscreen: () => void = () => {};
  onFocusWindow: (win: WindowInfo) => void = (_win: WindowInfo) => {};
  onSelectMonitor: (index: number) => void = (_index: number) => {};
  onOpenCreateVirtualDisplay: () => void = () => {};
  onCloseVirtualDisplay: (id: string) => void = (_id: string) => {};
  onInstallVirtualDisplayDriver: () => void = () => {};
  onReconnect: () => void = () => {};
  onToggleOrientation: () => void = () => {};

  @State private dockPinnedApp: string = '';
  @State private dockPulseToken: number = 0;
  @State private selectedHwnd: string = '';
  @State private previewPressed: boolean = false;
  @State private reconnectPressed: boolean = false;
  @State private stableWindows: WindowInfo[] = [];
  @State private cachedDockAppGroups: DockAppGroup[] = [];
  @State private hasFirstFrame: boolean = false;
  @State private showCreateVdOverlay: boolean = false;
  @State private showFlingTutorial: boolean = false;
  @State private localDriverInstalling: boolean = false;

  // Root-level AmbientHalo & animated stage geometry
  @State private hubRootX: number = 0;
  @State private hubRootY: number = 0;
  @State private haloOriginX: number = 0;
  @State private haloOriginY: number = 0;
  @State private liveDesktopRect: GlobalRect = { x: 0, y: 0, w: 0, h: 0 };
  @State private animatedInnerW: number = 0;
  @State private animatedInnerH: number = 0;
  @State private animatedInnerR: number = HUB_TV_RADIUS;

  // P2 Card Fling state
  @State private draggingWin: WindowInfo | undefined = undefined;
  @State private dragGlobalX: number = 0;
  @State private dragGlobalY: number = 0;
  @State private ghostW: number = 140;
  @State private ghostH: number = 32;
  @State private dropHotMonitor: number = -1;
  @State private dropHotTv: boolean = false;
  @State private flingToastText: string = '';

  private cardOrderHwnds: string[] = [];
  private xController: XComponentController = new XComponentController();
  private attachedSurfaceId: string = '';
  private lastSurfacePxW: number = 0;
  private lastSurfacePxH: number = 0;
  private gridScroller: Scroller = new Scroller();
  private monitorTabRects: Map<number, GlobalRect> = new Map<number, GlobalRect>();
  private flingToastTimer: number = -1;
  private firstFrameFallbackTimer: number = -1;
  private lastSideBySide: boolean = false;

  aboutToAppear(): void {
    this.lastSideBySide = this.layoutMetrics().sideBySide;
    this.syncStableWindows();
    this.checkFirstFrame();
    this.maybeTriggerFlingTutorial();
    remote.setWatchWindows(2);
  }

  private onViewportChanged(): void {
    const nextSide = this.layoutMetrics().sideBySide;
    if (nextSide !== this.lastSideBySide) {
      this.lastSideBySide = nextSide;
      this.liveDesktopRect = { x: 0, y: 0, w: 0, h: 0 };
    }
    this.syncStageSurface(false);
  }

  aboutToDisappear(): void {
    if (this.flingToastTimer !== -1) {
      clearTimeout(this.flingToastTimer);
      this.flingToastTimer = -1;
    }
    if (this.firstFrameFallbackTimer !== -1) {
      clearTimeout(this.firstFrameFallbackTimer);
      this.firstFrameFallbackTimer = -1;
    }
    if (this.attachedSurfaceId.length > 0) {
      remote.detachSurface(this.attachedSurfaceId);
      this.attachedSurfaceId = '';
    }
  }

  private onSessionStateChanged(): void {
    if (!this.isConnected()) {
      this.hasFirstFrame = false;
      this.selectedHwnd = '';
      AppStorage.setOrCreate<string>('rcActiveWindowHwnd', '');
      this.localDriverInstalling = false;
      this.handleFlingDragCancel();
      if (this.firstFrameFallbackTimer !== -1) {
        clearTimeout(this.firstFrameFallbackTimer);
        this.firstFrameFallbackTimer = -1;
      }
    } else {
      this.checkFirstFrame();
      this.maybeTriggerFlingTutorial();
    }
  }

  private onMonitorsChanged(): void {
    const validIndices: Set<number> = new Set<number>();
    for (let i = 0; i < this.monitors.length; i++) {
      validIndices.add(this.monitors[i].index);
    }
    const stale: number[] = [];
    this.monitorTabRects.forEach((_rect: GlobalRect, idx: number) => {
      if (!validIndices.has(idx)) {
        stale.push(idx);
      }
    });
    for (let i = 0; i < stale.length; i++) {
      this.monitorTabRects.delete(stale[i]);
    }
    if (this.monitors.length < 2) {
      this.handleFlingDragCancel();
    }
    this.syncStageSurface(true);
    this.maybeTriggerFlingTutorial();
  }

  private onCurrentMonitorChanged(): void {
    this.syncStageSurface(true);
  }

  private onHostActiveWindowChanged(): void {
    if (this.hostActiveWindowHwnd !== this.selectedHwnd) {
      this.selectedHwnd = this.hostActiveWindowHwnd;
    }
  }

  private onVdriverStatusChanged(): void {
    if (this.vdriverStatus === VDRIVER_INSTALLED || this.vdriverStatus === VDRIVER_FAILED) {
      this.localDriverInstalling = false;
    }
  }

  private effectiveDriverStatus(): number {
    if (this.localDriverInstalling && this.vdriverStatus !== VDRIVER_INSTALLED && this.vdriverStatus !== VDRIVER_FAILED) {
      return VDRIVER_INSTALLING;
    }
    return this.vdriverStatus;
  }

  private handleInstallDriver(): void {
    this.localDriverInstalling = true;
    this.onInstallVirtualDisplayDriver();
  }

  private onStreamUpdated(): void {
    this.checkFirstFrame();
    this.syncStageSurface(true);
  }

  private checkFirstFrame(): void {
    if (!this.isConnected()) {
      return;
    }
    const stats = AppStorage.get<SessionStats>('rcStats');
    if ((stats !== undefined && stats.fps > 0) || this.streamInfo.encoder.length > 0) {
      this.hasFirstFrame = true;
      if (this.firstFrameFallbackTimer !== -1) {
        clearTimeout(this.firstFrameFallbackTimer);
        this.firstFrameFallbackTimer = -1;
      }
    }
  }

  private toPhysicalPx(vpVal: number): number {
    try {
      return Math.max(1, Math.round(this.getUIContext().vp2px(vpVal)));
    } catch {
      return Math.max(1, Math.round(vpVal * 3));
    }
  }

  private syncStageSurface(animated: boolean): void {
    const fit = this.stageFit();
    if (!animated || this.animatedInnerW <= 0 || this.animatedInnerH <= 0) {
      this.animatedInnerW = fit.innerW;
      this.animatedInnerH = fit.innerH;
      this.animatedInnerR = fit.innerR;
    } else if (
      Math.abs(this.animatedInnerW - fit.innerW) > 0.5 ||
      Math.abs(this.animatedInnerH - fit.innerH) > 0.5 ||
      Math.abs(this.animatedInnerR - fit.innerR) > 0.5
    ) {
      this.getUIContext().animateTo({ duration: 220, curve: Curve.FastOutSlowIn }, () => {
        this.animatedInnerW = fit.innerW;
        this.animatedInnerH = fit.innerH;
        this.animatedInnerR = fit.innerR;
      });
    }

    if (this.attachedSurfaceId.length > 0 && fit.innerW > 0 && fit.innerH > 0) {
      const pxW = this.toPhysicalPx(fit.innerW);
      const pxH = this.toPhysicalPx(fit.innerH);
      if (pxW !== this.lastSurfacePxW || pxH !== this.lastSurfacePxH) {
        this.lastSurfacePxW = pxW;
        this.lastSurfacePxH = pxH;
        remote.setSurfaceSize(this.attachedSurfaceId, pxW, pxH);
      }
    }
  }

  private maybeTriggerFlingTutorial(): void {
    const seen = AppStorage.get<boolean>('rcHubFlingTutorialSeen') ?? false;
    if (!seen && this.isConnected() && this.monitors.length >= 2 && this.stableWindows.length > 0) {
      this.showFlingTutorial = true;
    }
  }

  private dismissFlingTutorial(): void {
    this.showFlingTutorial = false;
    AppStorage.setOrCreate<boolean>('rcHubFlingTutorialSeen', true);
  }

  private onWindowsUpdated(): void {
    this.syncStableWindows();
    this.maybeTriggerFlingTutorial();
  }

  private syncStableWindows(): void {
    const ordered = keepCardOrder(this.cardOrderHwnds, this.windows);
    const nextOrder: string[] = [];
    const groups: DockAppGroup[] = [];
    const seenApps: Set<string> = new Set<string>();
    for (let i = 0; i < ordered.length; i++) {
      const w = ordered[i];
      nextOrder.push(w.hwnd);
      const key = w.appKey.trim();
      if (key.length > 0 && !seenApps.has(key)) {
        seenApps.add(key);
        groups.push({
          appKey: key,
          appName: w.appName.trim().length > 0 ? w.appName : key,
        });
      }
    }
    this.cardOrderHwnds = nextOrder;
    this.stableWindows = ordered;
    this.cachedDockAppGroups = groups;

    // Sync selection with host activeWindow (matching Android RcViewModel.kt:2613-2618)
    const targetHwnd = this.hostActiveWindowHwnd.length > 0 ? this.hostActiveWindowHwnd : this.selectedHwnd;
    if (targetHwnd.length > 0) {
      let exists = false;
      for (let i = 0; i < ordered.length; i++) {
        if (ordered[i].hwnd === targetHwnd) {
          exists = true;
          break;
        }
      }
      const nextHwnd = exists ? targetHwnd : '';
      if (this.selectedHwnd !== nextHwnd) {
        this.selectedHwnd = nextHwnd;
      }
      if (!exists && this.hostActiveWindowHwnd.length > 0) {
        AppStorage.setOrCreate<string>('rcActiveWindowHwnd', '');
      }
    }

    // Clear pinned app if it no longer exists
    if (this.dockPinnedApp.length > 0) {
      let found = false;
      for (let i = 0; i < ordered.length; i++) {
        if (ordered[i].appKey === this.dockPinnedApp) {
          found = true;
          break;
        }
      }
      if (!found) {
        this.dockPinnedApp = '';
      }
    }
  }

  private showFloatingDock(): boolean {
    return this.cachedDockAppGroups.length >= 2;
  }

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private isConnected(): boolean {
    return this.sessionState.toLowerCase() === 'connected';
  }

  private isNoDisplay(): boolean {
    const p = this.sessionState.toLowerCase();
    return (
      this.hintCode === HINT_NO_DISPLAY &&
      (p === 'connected' || p === 'connecting' || p === 'waiting_consent' || p === 'waitingconsent')
    );
  }

  private activeDeviceName(): string {
    for (let i = 0; i < this.devices.length; i++) {
      if (this.devices[i].id === this.activePeerId) {
        return this.devices[i].name;
      }
    }
    return this.hostMac ? 'Mac' : 'Windows';
  }

  private primaryMonitorAspect(): number {
    let primaryMon: MonitorInfo | undefined = undefined;
    for (let i = 0; i < this.monitors.length; i++) {
      if (this.monitors[i].primary) {
        primaryMon = this.monitors[i];
        break;
      }
    }
    if (primaryMon === undefined && this.monitors.length > 0) {
      primaryMon = this.monitors[0];
    }
    if (primaryMon !== undefined && primaryMon.width > 0 && primaryMon.height > 0) {
      return primaryMon.width / primaryMon.height;
    }
    if (this.streamInfo.width > 0 && this.streamInfo.height > 0) {
      return this.streamInfo.width / this.streamInfo.height;
    }
    return 16.0 / 9.0;
  }

  private activeMonitorInfo(): MonitorInfo | undefined {
    for (let i = 0; i < this.monitors.length; i++) {
      if (this.monitors[i].index === this.currentMonitor) {
        return this.monitors[i];
      }
    }
    return this.monitors.length > 0 ? this.monitors[0] : undefined;
  }

  private hasMonitorIndex(index: number): boolean {
    for (let i = 0; i < this.monitors.length; i++) {
      if (this.monitors[i].index === index) {
        return true;
      }
    }
    return false;
  }

  private displayedWindows(): WindowInfo[] {
    if (this.dockPinnedApp.length === 0) {
      return this.stableWindows;
    }
    const pinned: WindowInfo[] = [];
    const rest: WindowInfo[] = [];
    for (let i = 0; i < this.stableWindows.length; i++) {
      const w = this.stableWindows[i];
      if (w.appKey === this.dockPinnedApp) {
        pinned.push(w);
      } else {
        rest.push(w);
      }
    }
    const merged: WindowInfo[] = [];
    for (let i = 0; i < pinned.length; i++) {
      merged.push(pinned[i]);
    }
    for (let i = 0; i < rest.length; i++) {
      merged.push(rest[i]);
    }
    return merged;
  }

  private showSpacesPill(): boolean {
    return this.isConnected() || this.monitors.length > 0;
  }

  private layoutMetrics(): HubLayoutResult {
    const usableW = Math.max(320, this.windowWidthVp - this.safeLeft - this.safeRight);
    const usableH = Math.max(320, this.windowHeightVp - this.safeTop - this.safeBottom);
    return computeHubLayout(
      usableW,
      usableH,
      this.primaryMonitorAspect(),
      this.showFloatingDock(),
      this.showSpacesPill()
    );
  }

  private handleToggleOrientation(): void {
    haptics.tap();
    this.onToggleOrientation();
  }

  private handleOpenCreateVirtualDisplay(): void {
    this.showCreateVdOverlay = true;
  }

  private handleSelectMonitorTab(index: number): void {
    this.selectedHwnd = '';
    AppStorage.setOrCreate<string>('rcActiveWindowHwnd', '');
    this.onSelectMonitor(index);
  }

  private handleWindowCardTap(win: WindowInfo): void {
    if (this.selectedHwnd === win.hwnd && !win.minimized) {
      haptics.click();
      this.onEnterFullscreen();
      return;
    }
    haptics.selection();
    this.selectedHwnd = win.hwnd;
    AppStorage.setOrCreate<string>('rcActiveWindowHwnd', win.hwnd);
    if (win.monitor !== this.currentMonitor && this.hasMonitorIndex(win.monitor)) {
      AppStorage.setOrCreate<number>('rcCurrentMonitor', win.monitor);
    }
    remote.focusWindow(win.hwnd);
  }

  private showFlingToast(msg: string): void {
    this.flingToastText = msg;
    if (this.flingToastTimer !== -1) {
      clearTimeout(this.flingToastTimer);
    }
    this.flingToastTimer = setTimeout(() => {
      this.flingToastText = '';
      this.flingToastTimer = -1;
    }, 2600);
  }

  private handleFlingDragCancel(): void {
    this.draggingWin = undefined;
    this.dropHotMonitor = -1;
    this.dropHotTv = false;
  }

  private updateFlingHoverTarget(gx: number, gy: number): void {
    let foundMon = -1;
    this.monitorTabRects.forEach((rect: GlobalRect, idx: number) => {
      if (rectContainsPoint(rect, gx, gy, 10)) {
        foundMon = idx;
      }
    });
    const foundTv =
      foundMon === -1 &&
      this.liveDesktopRect.w > 0 &&
      rectContainsPoint(this.liveDesktopRect, gx, gy, 6);

    const enteringNewTarget =
      (foundMon >= 0 && foundMon !== this.dropHotMonitor) ||
      (foundTv && !this.dropHotTv);
    if (enteringNewTarget) {
      haptics.selection();
    }
    this.dropHotMonitor = foundMon;
    this.dropHotTv = foundTv;
  }

  private handleFlingDragEnd(): void {
    const win = this.draggingWin;
    const targetMon = this.dropHotMonitor;
    const onTv = this.dropHotTv;

    this.draggingWin = undefined;
    this.dropHotMonitor = -1;
    this.dropHotTv = false;

    if (win === undefined) {
      return;
    }
    const targetMonIdx = targetMon >= 0 ? targetMon : (onTv ? this.currentMonitor : -1);
    if (targetMonIdx < 0 || !this.hasMonitorIndex(targetMonIdx)) {
      return;
    }

    const label = this.monitorLabelForIndex(targetMonIdx);
    if (win.monitor === targetMonIdx) {
      if (this.currentMonitor !== targetMonIdx) {
        this.onSelectMonitor(targetMonIdx);
      }
      if (this.selectedHwnd !== win.hwnd) {
        this.selectedHwnd = win.hwnd;
        AppStorage.setOrCreate<string>('rcActiveWindowHwnd', win.hwnd);
        remote.focusWindow(win.hwnd);
      }
      haptics.success();
      this.showFlingToast(
        isEnglish() ? `Focused on ${label}` : `已切到 ${label}`
      );
    } else {
      remote.moveWindowToMonitor(win.hwnd, targetMonIdx);
      haptics.success();
      this.showFlingToast(
        isEnglish() ? `Moved to ${label}` : `已移至 ${label}`
      );
    }
  }

  private monitorLabelForIndex(idx: number): string {
    let virtN = 0;
    for (let i = 0; i < this.monitors.length; i++) {
      const m = this.monitors[i];
      if (m.isVirtual) {
        virtN++;
      }
      if (m.index === idx) {
        return monitorTitle(m.index, m.primary, m.isVirtual, virtN);
      }
    }
    return `${t('hub.monScreen')} ${idx + 1}`;
  }

  private ghostPillText(): string {
    const prefix = isEnglish() ? 'Fling to Display · ' : '甩至屏幕 · ';
    if (this.dropHotMonitor >= 0) {
      return `${prefix}${this.monitorLabelForIndex(this.dropHotMonitor)}`;
    }
    if (this.dropHotTv) {
      return `${prefix}${this.monitorLabelForIndex(this.currentMonitor)}`;
    }
    if (this.draggingWin !== undefined) {
      const winLabel = this.draggingWin.appName.trim().length > 0
        ? this.draggingWin.appName.trim()
        : (this.draggingWin.title.trim().length > 0 ? this.draggingWin.title.trim() : (isEnglish() ? 'Window' : '窗口'));
      return `${prefix}${winLabel}`;
    }
    return '';
  }

  @Builder
  private buildPortraitTopBar(): void {
    Row({ space: 8 }) {
      NavBackButton({
        compact: false,
        darkOverlay: false,
        onTap: () => {
          this.onBackToDevices();
        },
      })

      Row({ space: 6 }) {
        if (this.isConnected()) {
          StatusDot({
            color: this.palette().green,
            breathing: false,
            dotSize: 6,
          })
        }
        Text(this.activeDeviceName())
          .fontSize(16)
          .lineHeight(19)
          .fontWeight(600)
          .fontColor(this.palette().label)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .flexShrink(1)

        HubStatusBadge({
          onFirstFrameObserved: () => {
            this.hasFirstFrame = true;
          },
        })
      }
      .layoutWeight(1)
      .justifyContent(FlexAlign.Center)
      .alignItems(VerticalAlign.Center)

      GlassIconButton({
        symbol: RcSymbols.ROTATE,
        btnSize: 36,
        iconSize: 18,
        darkOverlay: false,
        accessibilityLabel: t('common.rotateScreen'),
        onTap: () => {
          this.handleToggleOrientation();
        },
      })
    }
    .width('100%')
    .constraintSize({ minHeight: 48 })
    .padding({ left: 10, right: 10, top: 4, bottom: 4 })
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  private buildWideTopBar(): void {
    Row({ space: 10 }) {
      Row({ space: 7 }) {
        NavBackButton({
          compact: this.layoutMetrics().compactDock,
          darkOverlay: false,
          onTap: () => {
            this.onBackToDevices();
          },
        })

        Row({ space: 6 }) {
          if (this.isConnected()) {
            StatusDot({
              color: this.palette().green,
              breathing: false,
              dotSize: 6,
            })
          }

          Text(this.activeDeviceName())
            .fontSize(15)
            .lineHeight(18)
            .fontWeight(600)
            .fontColor(this.palette().label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })

          HubStatusBadge({
            onFirstFrameObserved: () => {
              this.hasFirstFrame = true;
            },
          })
        }
        .alignItems(VerticalAlign.Center)
      }
      .alignItems(VerticalAlign.Center)

      Row() {
        if (this.showSpacesPill()) {
          MonitorSpacesPill({
            monitors: this.monitors,
            currentMonitor: this.currentMonitor,
            hostMac: this.hostMac,
            canCreateVirtual: this.isConnected(),
            dropHotMonitor: this.dropHotMonitor,
            onSelect: (index: number) => {
              this.handleSelectMonitorTab(index);
            },
            onCreateVirtual: () => {
              this.handleOpenCreateVirtualDisplay();
            },
            onCloseVirtual: (id: string) => {
              this.onCloseVirtualDisplay(id);
            },
            onTabGlobalRect: (monIdx: number, rect: GlobalRect) => {
              this.monitorTabRects.set(monIdx, rect);
            },
          })
        }
      }
      .layoutWeight(1)
      .justifyContent(FlexAlign.Start)
      .alignItems(VerticalAlign.Center)

      GlassIconButton({
        symbol: RcSymbols.ROTATE,
        btnSize: this.layoutMetrics().compactDock ? 34 : 36,
        iconSize: 17,
        darkOverlay: false,
        accessibilityLabel: t('common.rotateScreen'),
        onTap: () => {
          this.handleToggleOrientation();
        },
      })
    }
    .width('100%')
    .constraintSize({ minHeight: this.layoutMetrics().compactDock ? 44 : 48 })
    .padding({
      left: this.layoutMetrics().compactDock ? 14 : 16,
      right: this.layoutMetrics().compactDock ? 14 : 16,
      top: 4,
      bottom: 2,
    })
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  private buildLiveDesktopStage(): void {
    Stack({ alignContent: Alignment.Center }) {
      Stack({ alignContent: Alignment.Center }) {
        // Drop-hot 6vp halo when flinging a card onto the TV preview
        if (this.dropHotTv) {
          Column()
            .width(this.layoutMetrics().tv.w + 12)
            .height(this.layoutMetrics().tv.h + 12)
            .borderRadius(HUB_TV_RADIUS + 5)
            .backgroundColor(this.isDark ? '#2EFFFFFF' : '#330A84FF')
            .border({
              width: 2,
              color: this.isDark ? '#EBFFFFFF' : '#FF0A84FF',
              radius: HUB_TV_RADIUS + 5,
            })
            .hitTestBehavior(HitTestMode.None)
        }

        this.buildLiveDesktopFrame()
      }
      .width('100%')
      .height('100%')
      .clip(false)
      .scale({
        x: this.dropHotTv ? 1.02 : (this.previewPressed ? 0.985 : 1.0),
        y: this.dropHotTv ? 1.02 : (this.previewPressed ? 0.985 : 1.0),
      })
      .animation(
        this.dropHotTv
          ? { curve: curves.interpolatingSpring(0, 1, 460, 31.7) }
          : MotionParams.liquidPress(this.previewPressed)
      )
    }
    .width(this.layoutMetrics().tv.w)
    .height(this.layoutMetrics().tv.h)
    .clip(false)
    .onAreaChange((_oldArea: Area, newArea: Area) => {
      const gx = typeof newArea.globalPosition.x === 'number' ? newArea.globalPosition.x : 0;
      const gy = typeof newArea.globalPosition.y === 'number' ? newArea.globalPosition.y : 0;
      const w = typeof newArea.width === 'number' ? newArea.width : this.layoutMetrics().tv.w;
      const h = typeof newArea.height === 'number' ? newArea.height : this.layoutMetrics().tv.h;
      if (
        Math.abs(gx - this.liveDesktopRect.x) > 0.5 ||
        Math.abs(gy - this.liveDesktopRect.y) > 0.5 ||
        Math.abs(w - this.liveDesktopRect.w) > 0.5 ||
        Math.abs(h - this.liveDesktopRect.h) > 0.5
      ) {
        this.liveDesktopRect = { x: gx, y: gy, w: w, h: h };
        this.syncStageSurface(false);
      }
    })
  }

  @Builder
  private buildLiveDesktopFrame(): void {
    Stack({ alignContent: Alignment.Center }) {
      // Scheme 2 Liquid Glass tray backdrop (shown when active monitor aspect differs > 4% from primary TV frame)
      if (this.stageFit().isStageInset) {
        Stack({ alignContent: Alignment.Top }) {
          Column()
            .width('100%')
            .height('100%')
            .linearGradient({
              angle: 180,
              colors: this.isDark
                ? [['#A61C1E2A', 0.0], ['#C70C0D14', 1.0]]
                : [['#A6E2E9F5', 0.0], ['#8AEBF0F8', 1.0]],
            })

          // Top 16% specular sheen
          Column()
            .width('100%')
            .height('16%')
            .linearGradient({
              angle: 180,
              colors: [
                [this.isDark ? '#1CFFFFFF' : '#57FFFFFF', 0.0],
                ['#00FFFFFF', 1.0],
              ],
            })

          StagePrismEdge({
            isDark: this.isDark,
            innerW: this.stageFit().innerW,
            innerH: this.stageFit().innerH,
            innerR: this.stageFit().innerR,
          })
        }
        .width('100%')
        .height('100%')
        .transition(MotionTransitions.fade())
        .hitTestBehavior(HitTestMode.None)
      }

      // Live XComponent video surface (inset inside Liquid Glass tray when aspect differs)
      Stack({ alignContent: Alignment.Center }) {
        XComponent({
          id: 'hub_live_preview_surface',
          type: XComponentType.SURFACE,
          controller: this.xController,
        })
          .width('100%')
          .height('100%')
          .hitTestBehavior(HitTestMode.None)
          .onLoad(() => {
            const sid = this.xController.getXComponentSurfaceId();
            if (sid.length > 0 && sid !== this.attachedSurfaceId) {
              this.attachedSurfaceId = sid;
              this.lastSurfacePxW = 0;
              this.lastSurfacePxH = 0;
              remote.attachSurface(sid);
              this.syncStageSurface(false);
            }
          })
          .onDestroy(() => {
            if (this.attachedSurfaceId.length > 0) {
              remote.detachSurface(this.attachedSurfaceId);
              this.attachedSurfaceId = '';
              this.lastSurfacePxW = 0;
              this.lastSurfacePxH = 0;
            }
          })
      }
      .width(this.animatedInnerW > 0 ? this.animatedInnerW : this.stageFit().innerW)
      .height(this.animatedInnerH > 0 ? this.animatedInnerH : this.stageFit().innerH)
      .borderRadius(this.animatedInnerW > 0 ? this.animatedInnerR : this.stageFit().innerR)
      .clip(true)
      .backgroundColor('#FF0A0B0F')
      .hitTestBehavior(HitTestMode.None)

      // Blocking overlays: Connecting / WaitingConsent / LoadingFrame / Paused / Disconnected / Error / NoDisplay
      if (!this.isConnected() || !this.hasFirstFrame || this.isNoDisplay()) {
        this.buildStageOverlay()
      }

      // Elevated UAC hint banner (top 8vp padding)
      if (this.hintCode === HINT_ELEVATED && this.hint.length > 0 && this.isConnected()) {
        Row() {
          Text(this.hint)
            .fontSize(11.5)
            .lineHeight(15)
            .fontWeight(FontWeight.Medium)
            .fontColor('#FFFFFFFF')
            .padding({ left: 10, right: 10, top: 5, bottom: 5 })
            .borderRadius(12)
            .backgroundColor('#CC14161C')
            .border({ width: 0.6, color: '#33FFFFFF', radius: 12 })
        }
        .width('100%')
        .justifyContent(FlexAlign.Center)
        .position({ x: 0, y: 8 })
        .hitTestBehavior(HitTestMode.None)
      }

      // Bottom-right Enter Fullscreen pill (ONLY when live + first frame + display exists)
      if (this.isConnected() && this.hasFirstFrame && !this.isNoDisplay()) {
        Stack({ alignContent: Alignment.BottomEnd }) {
          Row({ space: 5 }) {
            ExpandGlyph({
              glyphSize: 13,
              tint: '#FFFFFFFF',
            })
            Text(t('hub.enterFullscreen'))
              .fontSize(12)
              .lineHeight(15)
              .fontWeight(600)
              .fontColor('#FFFFFFFF')
          }
          .padding({ left: 11, right: 12, top: 6, bottom: 6 })
          .borderRadius(16)
          .backgroundColor('#B814161C')
          .border({ width: 0.6, color: '#38FFFFFF', radius: 16 })
        }
        .width('100%')
        .height('100%')
        .padding({ right: 10, bottom: 10 })
        .hitTestBehavior(HitTestMode.None)
      }
    }
    .width(this.layoutMetrics().tv.w)
    .height(this.layoutMetrics().tv.h)
    .borderRadius(HUB_TV_RADIUS)
    .clip(true)
    .backgroundColor('#FF0D0E13')
    .border({
      width: this.dropHotTv ? 2 : (this.stageFit().isStageInset ? 0.95 : 0.75),
      color: this.dropHotTv
        ? (this.isDark ? '#EBFFFFFF' : '#FF0A84FF')
        : (this.stageFit().isStageInset
          ? (this.isDark ? '#2EFFFFFF' : '#47FFFFFF')
          : (this.isDark ? '#24FFFFFF' : '#1A000000')),
      radius: HUB_TV_RADIUS,
    })
    .shadow({
      radius: 16,
      color: this.isDark ? '#70000000' : '#260F172A',
      offsetX: 0,
      offsetY: 6,
    })
    .onTouch((ev: TouchEvent) => {
      if (!this.isConnected() || this.isNoDisplay()) {
        return;
      }
      if (ev.type === TouchType.Down) {
        this.previewPressed = true;
      } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
        this.previewPressed = false;
      }
    })
    .onClick(() => {
      if (this.isConnected() && !this.isNoDisplay()) {
        haptics.click();
        this.onEnterFullscreen();
      }
    })
  }

  private stageFit(): HubStageFitResult {
    const layout = this.layoutMetrics();
    const activeMon = this.activeMonitorInfo();
    const pw = this.streamInfo.width > 0 ? this.streamInfo.width : (activeMon !== undefined ? activeMon.width : 1920);
    const ph = this.streamInfo.height > 0 ? this.streamInfo.height : (activeMon !== undefined ? activeMon.height : 1080);
    return computeHubStageFit(layout.tv.w, layout.tv.h, pw, ph, HUB_TV_RADIUS);
  }

  @Builder
  private buildStageOverlay(): void {
    Stack({ alignContent: Alignment.Center }) {
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor('#CC0C0D12')

      if (this.isNoDisplay()) {
        // NoDisplayHintContent / MacNoDisplayHintContent
        Column({ space: 10 }) {
          Column() {
            SubtleGlassRing({ ringSize: 58, lightSurface: false }) {
              SymbolGlyph(RcSymbols.DISPLAY)
                .fontSize(22)
                .fontColor(['#D9FFFFFF'])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)
            }
          }

          Text(t('hub.vdNoDisplayTitle'))
            .fontSize(13.5)
            .fontWeight(600)
            .fontColor('#FFFFFFFF')
            .textAlign(TextAlign.Center)

          if (this.hostMac) {
            Text(t('hub.vdNoDisplayMacHint'))
              .fontSize(12)
              .lineHeight(17)
              .fontColor('#B8FFFFFF')
              .textAlign(TextAlign.Center)
              .constraintSize({ maxWidth: 280 })
          } else if (this.effectiveDriverStatus() === VDRIVER_INSTALLING) {
            Row({ space: 8 }) {
              LoadingProgress()
                .width(16)
                .height(16)
                .color('#FFFFFFFF')
              Text(isEnglish() ? 'Installing virtual display driver…' : '正在安装虚拟屏驱动…')
                .fontSize(12)
                .fontWeight(FontWeight.Medium)
                .fontColor('#FFFFFFFF')
            }
            .alignItems(VerticalAlign.Center)
          } else if (this.effectiveDriverStatus() === VDRIVER_FAILED) {
            Column({ space: 8 }) {
              Text(
                this.vdriverError.length > 0
                  ? this.vdriverError
                  : (isEnglish() ? 'Driver installation failed' : '虚拟屏驱动安装失败')
              )
                .fontSize(12)
                .fontColor('#FFFF6961')
                .textAlign(TextAlign.Center)
              Text(isEnglish() ? 'Retry Install' : '重试安装')
                .fontSize(12.5)
                .fontWeight(600)
                .fontColor('#FF111111')
                .padding({ left: 14, right: 14 })
                .height(32)
                .borderRadius(16)
                .backgroundColor('#FFF5F5F7')
                .onClick(() => {
                  haptics.tap();
                  this.handleInstallDriver();
                })
            }
            .alignItems(HorizontalAlign.Center)
          } else if (this.effectiveDriverStatus() === VDRIVER_NOT_INSTALLED) {
            Text(t('hub.vdInstallDriverBtn'))
              .fontSize(12.5)
              .fontWeight(600)
              .fontColor('#FF111111')
              .padding({ left: 14, right: 14 })
              .height(32)
              .borderRadius(16)
              .backgroundColor('#FFF5F5F7')
              .onClick(() => {
                haptics.tap();
                this.handleInstallDriver();
              })
          } else {
            Text(t('hub.createVirtualDisplay'))
              .fontSize(12.5)
              .fontWeight(600)
              .fontColor('#FF111111')
              .padding({ left: 14, right: 14 })
              .height(32)
              .borderRadius(16)
              .backgroundColor('#FFF5F5F7')
              .onClick(() => {
                haptics.tap();
                this.handleOpenCreateVirtualDisplay();
              })
          }
        }
        .padding({ left: 16, right: 16 })
        .alignItems(HorizontalAlign.Center)
      } else if (this.isConnected() && !this.hasFirstFrame) {
        // Connected, waiting for first decoded frame
        Column({ space: 10 }) {
          Column() {
            SubtleGlassRing({ ringSize: 58, lightSurface: false }) {
              StatusDot({
                color: this.palette().green,
                breathing: true,
                dotSize: 11,
              })
            }
          }

          Text(t('hub.loadingFrame'))
            .fontSize(13)
            .fontWeight(FontWeight.Medium)
            .fontColor('#C7FFFFFF')
        }
        .alignItems(HorizontalAlign.Center)
      } else if (this.sessionState.toLowerCase() === 'paused') {
        Text(this.sessionMessage.length > 0 ? this.sessionMessage : t('hub.waitingDirect'))
          .fontSize(13.5)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette().warnText)
          .textAlign(TextAlign.Center)
          .padding({ left: 20, right: 20 })
      } else if (
        this.sessionState.toLowerCase() === 'disconnected' ||
        this.sessionState.toLowerCase() === 'error'
      ) {
        // Disconnected / Error: text only (no circle/Wi-Fi icon) + Reconnect pill
        Column({ space: 12 }) {
          Text(
            this.sessionMessage.length > 0
              ? this.sessionMessage
              : (this.sessionState.toLowerCase() === 'error' ? t('hub.connFailed') : t('hub.disconnected'))
          )
            .fontSize(13.5)
            .fontWeight(600)
            .fontColor(this.palette().redText)
            .textAlign(TextAlign.Center)
            .padding({ left: 20, right: 20 })

          Text(t('hub.reconnect'))
            .fontSize(13)
            .fontWeight(600)
            .fontColor('#FF14161C')
            .padding({ left: 18, right: 18 })
            .height(32)
            .borderRadius(16)
            .backgroundColor('#FFFFFFFF')
            .shadow({
              radius: 6,
              color: '#2E141E3C',
              offsetX: 0,
              offsetY: 2,
            })
            .scale({
              x: this.reconnectPressed ? 0.93 : 1.0,
              y: this.reconnectPressed ? 0.93 : 1.0,
            })
            .animation(MotionParams.liquidPress(this.reconnectPressed))
            .onTouch((ev: TouchEvent) => {
              if (ev.type === TouchType.Down) {
                this.reconnectPressed = true;
              } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
                this.reconnectPressed = false;
              }
            })
            .onClick(() => {
              haptics.click();
              this.onReconnect();
            })
        }
        .alignItems(HorizontalAlign.Center)
      } else {
        // Connecting / WaitingConsent
        Column({ space: 10 }) {
          Column() {
            SubtleGlassRing({ ringSize: 58, lightSurface: false }) {
              SymbolGlyph(RcSymbols.DISPLAY)
                .fontSize(22)
                .fontColor(['#D9FFFFFF'])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)
            }
          }

          Text(
            this.sessionState.toLowerCase() === 'waiting_consent' ||
            this.sessionState.toLowerCase() === 'waitingconsent'
              ? t('hub.waitingConsent')
              : t('hub.connecting')
          )
            .fontSize(13.5)
            .fontWeight(FontWeight.Medium)
            .fontColor('#EBFFFFFF')
        }
        .alignItems(HorizontalAlign.Center)
      }
    }
    .width('100%')
    .height('100%')
  }

  @Builder
  private buildWindowsGrid(): void {
    Stack({ alignContent: Alignment.Top }) {
      if (this.displayedWindows().length === 0) {
        Column() {
          Column() {
            Text(t('hub.waitingWindows'))
              .fontSize(13)
              .lineHeight(18)
              .fontColor(this.palette().label2)
              .textAlign(TextAlign.Center)
          }
          .width('100%')
          .borderRadius(15)
          .backgroundColor(this.palette().bgCard)
          .padding({ left: 16, right: 16, top: 22, bottom: 22 })
        }
        .width('100%')
        .padding({
          top: this.layoutMetrics().sideBySide
            ? ((this.layoutMetrics().compactDock ? 44 : 48) + 4)
            : (this.layoutMetrics().list.y + 6),
          bottom: this.layoutMetrics().sideBySide
            ? 24
            : (this.showFloatingDock() ? this.layoutMetrics().dockRoom + 24 : 20),
        })
      } else {
        Grid(this.gridScroller) {
          ForEach(this.displayedWindows(), (win: WindowInfo) => {
            GridItem() {
              WindowThumbCard({
                win: win,
                selected: this.selectedHwnd === win.hwnd,
                pinned: this.dockPinnedApp.length > 0 && win.appKey === this.dockPinnedApp,
                pulseToken: this.dockPulseToken,
                mediaRevision: this.mediaRevision,
                flingEnabled: this.isConnected() && this.monitors.length >= 2,
                isBeingDragged: this.draggingWin !== undefined && this.draggingWin.hwnd === win.hwnd,
                onCardTap: () => {
                  this.handleWindowCardTap(win);
                },
                onCardDragStart: (w: WindowInfo, gx: number, gy: number) => {
                  this.draggingWin = w;
                  this.dragGlobalX = gx;
                  this.dragGlobalY = gy;
                  this.updateFlingHoverTarget(gx, gy);
                },
                onCardDragMove: (gx: number, gy: number) => {
                  this.dragGlobalX = gx;
                  this.dragGlobalY = gy;
                  this.updateFlingHoverTarget(gx, gy);
                },
                onCardDragEnd: () => {
                  this.handleFlingDragEnd();
                },
                onCardDragCancel: () => {
                  this.handleFlingDragCancel();
                },
              })
            }
            .clip(false)
            .animation({ curve: curves.interpolatingSpring(0, 1, 200, 23.2) })
          }, (win: WindowInfo) => `${win.hwnd}_${win.minimized ? 1 : 0}_${win.monitor}_${this.selectedHwnd === win.hwnd ? 1 : 0}_${this.dockPinnedApp === win.appKey ? 1 : 0}_${this.isConnected() && this.monitors.length >= 2 ? 1 : 0}`)
        }
        .columnsTemplate(buildColumnsTemplate(this.layoutMetrics().columns))
        .columnsGap(HUB_CARD_GAP)
        .rowsGap(HUB_CARD_GAP)
        .width('100%')
        .height('100%')
        .padding({
          top: this.layoutMetrics().sideBySide
            ? ((this.layoutMetrics().compactDock ? 44 : 48) + 4)
            : (this.layoutMetrics().list.y + 6),
          bottom: this.layoutMetrics().sideBySide
            ? 24
            : (this.showFloatingDock() ? this.layoutMetrics().dockRoom + 24 : 20),
        })
        .enableScrollInteraction(this.draggingWin === undefined)
        .scrollBar(BarState.Off)
        .edgeEffect(EdgeEffect.Spring)
      }

      // 28vp vertical top-edge feather fade mask (side-by-side only; matches Android topFeather = false in stacked mode)
      if (this.layoutMetrics().sideBySide) {
        Column()
          .width('100%')
          .height(28)
          .linearGradient({
            angle: 180,
            colors: [
              ['#FF000000', 0.0],
              ['#66000000', 0.5],
              ['#00000000', 1.0],
            ],
          })
          .blendMode(BlendMode.DST_OUT, BlendApplyType.FAST)
          .position({
            x: 0,
            y: this.layoutMetrics().compactDock ? 40 : 44,
          })
          .hitTestBehavior(HitTestMode.None)
      }
    }
    .width('100%')
    .height('100%')
    .blendMode(BlendMode.SRC_OVER, BlendApplyType.OFFSCREEN)
  }

  @Builder
  private buildDockBar(): void {
    MacOsDock({
      appGroups: this.cachedDockAppGroups,
      selectedAppKey: this.dockPinnedApp,
      compact: this.layoutMetrics().compactDock,
      availWidthVp: this.layoutMetrics().sideBySide
        ? this.layoutMetrics().tv.w
        : Math.max(240, this.windowWidthVp - this.safeLeft - this.safeRight - 28),
      onSelectAll: () => {
        this.dockPinnedApp = '';
        this.gridScroller.scrollToIndex(0, true);
      },
      onTapApp: (appKey: string) => {
        if (this.dockPinnedApp === appKey) {
          this.dockPinnedApp = '';
        } else {
          this.dockPinnedApp = appKey;
          this.dockPulseToken += 1;
          this.gridScroller.scrollToIndex(0, true);
        }
      },
    })
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      AmbientWallpaper()

      if (this.layoutMetrics().sideBySide) {
        this.buildWideHubBody()
      } else {
        this.buildStackedHubBody()
      }

      // Root-level AmbientHalo rainbow outer glow above Hub body (before modals/toasts)
      if (
        this.isConnected() &&
        this.monitors.length > 0 &&
        this.liveDesktopRect.w > 0 &&
        this.liveDesktopRect.h > 0
      ) {
        Stack() {
          AmbientHalo({
            targetX: this.liveDesktopRect.x - this.haloOriginX,
            targetY: this.liveDesktopRect.y - this.haloOriginY,
            targetW: this.liveDesktopRect.w,
            targetH: this.liveDesktopRect.h,
            cornerRadius: HUB_TV_RADIUS,
            haloReach: 170,
            isDark: this.isDark,
            active: this.pageVisible && this.isConnected(),
          })
            .width('100%')
            .height('100%')
            .hitTestBehavior(HitTestMode.None)
        }
        .width('100%')
        .height('100%')
        .hitTestBehavior(HitTestMode.None)
        .onAreaChange((_oldArea: Area, newArea: Area) => {
          const hx = typeof newArea.globalPosition.x === 'number' ? newArea.globalPosition.x : 0;
          const hy = typeof newArea.globalPosition.y === 'number' ? newArea.globalPosition.y : 0;
          if (Math.abs(hx - this.haloOriginX) > 0.5 || Math.abs(hy - this.haloOriginY) > 0.5) {
            this.haloOriginX = hx;
            this.haloOriginY = hy;
          }
        })
      }

      // Floating glass ghost pill during P2 Card Fling (lifted 34vp above finger)
      if (this.draggingWin !== undefined) {
        Row() {
          Text(this.ghostPillText())
            .fontSize(12)
            .lineHeight(15)
            .fontWeight(600)
            .fontColor('#FFFFFFFF')
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
        }
        .constraintSize({ maxWidth: 260 })
        .padding({ left: 12, right: 12, top: 7, bottom: 7 })
        .borderRadius(16)
        .backgroundColor('#E01C1E24')
        .border({
          width: 1,
          color: this.dropHotMonitor >= 0 || this.dropHotTv ? '#EBFFFFFF' : '#42FFFFFF',
          radius: 16,
        })
        .shadow({ radius: 12, color: '#78000000', offsetX: 0, offsetY: 4 })
        .onAreaChange((_oldArea: Area, newArea: Area) => {
          const w = typeof newArea.width === 'number' ? newArea.width : 0;
          const h = typeof newArea.height === 'number' ? newArea.height : 0;
          if (w > 0 && h > 0 && (Math.abs(w - this.ghostW) > 0.5 || Math.abs(h - this.ghostH) > 0.5)) {
            this.ghostW = w;
            this.ghostH = h;
          }
        })
        .position({
          x: (this.dragGlobalX - this.hubRootX) - this.ghostW * 0.5,
          y: (this.dragGlobalY - this.hubRootY) - this.ghostH * 0.5 - 34,
        })
        .hitTestBehavior(HitTestMode.None)
      }

      // Fling confirmation toast pill (bottom 92vp when dock shown else 24vp)
      if (this.flingToastText.length > 0) {
        Row() {
          Text(this.flingToastText)
            .fontSize(12.5)
            .fontWeight(FontWeight.Medium)
            .fontColor('#FFFFFFFF')
            .padding({ left: 14, right: 14, top: 8, bottom: 8 })
            .borderRadius(18)
            .backgroundColor('#E618191D')
            .border({ width: 0.75, color: '#2EFFFFFF', radius: 18 })
            .shadow({ radius: 10, color: '#66000000', offsetX: 0, offsetY: 3 })
        }
        .width('100%')
        .justifyContent(FlexAlign.Center)
        .position({
          x: 0,
          y: Math.max(
            48,
            this.windowHeightVp - this.safeBottom - (this.showFloatingDock() ? 92 : 24) - 34
          ),
        })
        .hitTestBehavior(HitTestMode.None)
        .transition(MotionTransitions.pill())
      }

      // One-time fling tutorial banner
      if (this.showFlingTutorial && this.draggingWin === undefined && !this.showCreateVdOverlay) {
        Row() {
          HubFlingTutorialOverlay({
            onDismiss: () => {
              this.dismissFlingTutorial();
            },
          })
        }
        .width('100%')
        .justifyContent(FlexAlign.Center)
        .position({
          x: 0,
          y: Math.max(
            64,
            this.windowHeightVp - this.safeBottom - (this.showFloatingDock() ? 104 : 32) - 68
          ),
        })
      }

      // Create Virtual Display modal overlay
      if (this.showCreateVdOverlay) {
        CreateVirtualDisplayOverlay({
          monitors: this.monitors,
          peerId: this.activePeerId,
          forNoDisplay: this.isNoDisplay(),
          windowWidthVp: this.windowWidthVp,
          windowHeightVp: this.windowHeightVp,
          driverStatus: this.effectiveDriverStatus(),
          driverError: this.vdriverError,
          onDismiss: () => {
            this.showCreateVdOverlay = false;
          },
          onCreate: (
            idHex: string,
            followController: boolean,
            width: number,
            height: number,
            hz: number,
            markHasAuto: boolean,
            isAutoKind: boolean
          ) => {
            remote.createVirtualDisplay(idHex, followController, width, height, hz, markHasAuto, isAutoKind);
          },
          onInstallDriver: () => {
            this.handleInstallDriver();
          },
        })
      }
    }
    .width('100%')
    .height('100%')
    .onAreaChange((_oldArea: Area, newArea: Area) => {
      const rx = typeof newArea.globalPosition.x === 'number' ? newArea.globalPosition.x : 0;
      const ry = typeof newArea.globalPosition.y === 'number' ? newArea.globalPosition.y : 0;
      if (Math.abs(rx - this.hubRootX) > 0.5 || Math.abs(ry - this.hubRootY) > 0.5) {
        this.hubRootX = rx;
        this.hubRootY = ry;
      }
    })
    .onTouch((ev: TouchEvent) => {
      if (this.draggingWin === undefined) {
        return;
      }
      if (ev.type === TouchType.Move) {
        if (ev.touches.length > 0) {
          const t0 = ev.touches[0];
          this.dragGlobalX = t0.windowX;
          this.dragGlobalY = t0.windowY;
          this.updateFlingHoverTarget(t0.windowX, t0.windowY);
        }
      } else if (ev.type === TouchType.Up) {
        this.handleFlingDragEnd();
      } else if (ev.type === TouchType.Cancel) {
        this.handleFlingDragCancel();
      }
    })
  }

  @Builder
  private buildWideHubBody(): void {
    Stack() {
      Stack({ alignContent: Alignment.TopStart }) {
        // Layer 1: Right window grid spanning full height for scroll-underflow beneath WideHubTopBar
        Column() {
          this.buildWindowsGrid()
        }
        .width(this.layoutMetrics().list.w)
        .height('100%')
        .position({ x: HUB_PAD_H + this.layoutMetrics().list.x, y: 0 })

        // Layer 2: Left live desktop TV stage
        Column() {
          this.buildLiveDesktopStage()
        }
        .position({
          x: HUB_PAD_H + this.layoutMetrics().tv.x,
          y: (this.layoutMetrics().compactDock ? 44 : 48) + 4 + this.layoutMetrics().tv.y,
        })

        // Layer 3: Overlaid WideHubTopBar
        this.buildWideTopBar()

        // Layer 4: Floating MacOsDock declaratively anchored at bottom of left TV column (bottom 10vp)
        if (this.showFloatingDock()) {
          Row() {
            this.buildDockBar()
          }
          .width(this.layoutMetrics().tv.w)
          .justifyContent(FlexAlign.Center)
          .position({ x: HUB_PAD_H + this.layoutMetrics().tv.x, y: '100%' })
          .markAnchor({ x: 0, y: '100%' })
          .padding({ bottom: 10 })
          .transition(
            TransitionEffect.OPACITY
              .combine(TransitionEffect.translate({ y: 40 }))
              .combine(TransitionEffect.scale({ x: 0.92, y: 0.92 }))
              .animation({ curve: curves.interpolatingSpring(0, 1, 360, 28.8) })
          )
        }
      }
      .width('100%')
      .height('100%')
    }
    .width('100%')
    .height('100%')
    .padding({
      top: this.safeTop,
      bottom: this.safeBottom,
      left: this.safeLeft,
      right: this.safeRight,
    })
  }

  @Builder
  private buildStackedHubBody(): void {
    Column() {
      this.buildPortraitTopBar()

      if (this.showSpacesPill()) {
        Column() {
          MonitorSpacesPill({
            monitors: this.monitors,
            currentMonitor: this.currentMonitor,
            hostMac: this.hostMac,
            canCreateVirtual: this.isConnected(),
            dropHotMonitor: this.dropHotMonitor,
            onSelect: (index: number) => {
              this.handleSelectMonitorTab(index);
            },
            onCreateVirtual: () => {
              this.handleOpenCreateVirtualDisplay();
            },
            onCloseVirtual: (id: string) => {
              this.onCloseVirtualDisplay(id);
            },
            onTabGlobalRect: (monIdx: number, rect: GlobalRect) => {
              this.monitorTabRects.set(monIdx, rect);
            },
          })
        }
        .width('100%')
        .padding({ top: 2, bottom: 6 })
        .alignItems(HorizontalAlign.Center)
      }

      Stack({ alignContent: Alignment.Top }) {
        // Layer 1: Window grid behind TV stage with scroll-underflow
        Column() {
          this.buildWindowsGrid()
        }
        .width('100%')
        .height('100%')
        .padding({ left: HUB_PAD_H, right: HUB_PAD_H })

        // Layer 2: Live desktop TV stage pinned at top
        this.buildLiveDesktopStage()

        // Layer 3: Floating MacOsDock declaratively anchored at bottom center (bottom 14vp)
        if (this.showFloatingDock()) {
          Column() {
            this.buildDockBar()
          }
          .width('100%')
          .alignItems(HorizontalAlign.Center)
          .position({ x: 0, y: '100%' })
          .markAnchor({ x: 0, y: '100%' })
          .padding({ bottom: 14 })
          .transition(
            TransitionEffect.OPACITY
              .combine(TransitionEffect.translate({ y: 40 }))
              .combine(TransitionEffect.scale({ x: 0.92, y: 0.92 }))
              .animation({ curve: curves.interpolatingSpring(0, 1, 360, 28.8) })
          )
        }
      }
      .width('100%')
      .layoutWeight(1)
      .padding({ top: 4 })
    }
    .width('100%')
    .height('100%')
    .padding({
      top: this.safeTop,
      bottom: this.safeBottom,
      left: this.safeLeft,
      right: this.safeRight,
    })
  }
}
