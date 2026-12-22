import { image } from '@kit.ImageKit';
import { curves, LengthMetrics } from '@kit.ArkUI';
import { remote } from '../core/Remote';
import { haptics } from '../core/Services';
import { FloatingGlassBox, RcSymbols } from '../theme/DesignSystem';
import { MotionParams } from '../theme/Motion';
import { t } from '../theme/Strings';
import { argbToCssRgba, getPalette, RcPalette } from '../theme/Theme';

export interface DockAppGroup {
  appKey: string;
  appName: string;
}

export type AppGlyphKind =
  | 'code'
  | 'globe'
  | 'shield'
  | 'chat'
  | 'send'
  | 'headset'
  | 'hashtag'
  | 'terminal'
  | 'folder'
  | 'music'
  | 'table'
  | 'slideshow'
  | 'edit_note'
  | 'gamepad'
  | 'doc'
  | 'window';

export interface AppVisualStyle {
  topColor: string;
  bottomColor: string;
  symbol: Resource;
  glyphKind: AppGlyphKind;
}

export interface DockMetrics {
  tileVp: number;
  gapVp: number;
  needsScroll: boolean;
}

const DOCK_HEADROOM_VP: number = 16;
const DOCK_DOT_GAP_VP: number = 2;
const DOCK_DOT_SIZE_VP: number = 4;

export function appVisualFor(appKey: string): AppVisualStyle {
  const key = appKey.toLowerCase();
  if (key === 'vscode' || key === 'code') {
    return { topColor: '#FF2574B8', bottomColor: '#FF195690', symbol: RcSymbols.DISPLAY, glyphKind: 'code' };
  }
  if (key === 'cursor') {
    return { topColor: '#FF2E3440', bottomColor: '#FF191D24', symbol: RcSymbols.DISPLAY, glyphKind: 'code' };
  }
  if (key === 'chrome') {
    return { topColor: '#FF3F4654', bottomColor: '#FF272C36', symbol: RcSymbols.WIFI, glyphKind: 'globe' };
  }
  if (key === 'edge' || key === 'msedge') {
    return { topColor: '#FF1D6B8A', bottomColor: '#FF154E6B', symbol: RcSymbols.WIFI, glyphKind: 'globe' };
  }
  if (key === 'firefox') {
    return { topColor: '#FFC2592B', bottomColor: '#FF8F3816', symbol: RcSymbols.WIFI, glyphKind: 'globe' };
  }
  if (key === 'brave') {
    return { topColor: '#FFB94D2B', bottomColor: '#FF873018', symbol: RcSymbols.SHIELD, glyphKind: 'shield' };
  }
  if (key === 'wechat' || key === 'weixin') {
    return { topColor: '#FF2AA259', bottomColor: '#FF1F7F44', symbol: RcSymbols.CLIPBOARD, glyphKind: 'chat' };
  }
  if (key === 'qq') {
    return { topColor: '#FF374151', bottomColor: '#FF1F2937', symbol: RcSymbols.CLIPBOARD, glyphKind: 'chat' };
  }
  if (key === 'telegram') {
    return { topColor: '#FF2A87B8', bottomColor: '#FF1B6189', symbol: RcSymbols.CLIPBOARD, glyphKind: 'send' };
  }
  if (key === 'discord') {
    return { topColor: '#FF535BB8', bottomColor: '#FF3B418B', symbol: RcSymbols.SPEAKER, glyphKind: 'headset' };
  }
  if (key === 'slack') {
    return { topColor: '#FF5A3762', bottomColor: '#FF3D2343', symbol: RcSymbols.CLIPBOARD, glyphKind: 'hashtag' };
  }
  if (key === 'feishu' || key === 'lark') {
    return { topColor: '#FF2475B8', bottomColor: '#FF185489', symbol: RcSymbols.CLIPBOARD, glyphKind: 'chat' };
  }
  if (key === 'dingtalk') {
    return { topColor: '#FF2276BA', bottomColor: '#FF16558A', symbol: RcSymbols.CLIPBOARD, glyphKind: 'chat' };
  }
  if (key === 'onenote') {
    return { topColor: '#FF6D3B8E', bottomColor: '#FF4F286A', symbol: RcSymbols.FILE, glyphKind: 'doc' };
  }
  if (key === 'notion') {
    return { topColor: '#FF383A40', bottomColor: '#FF202226', symbol: RcSymbols.FILE, glyphKind: 'doc' };
  }
  if (key === 'obsidian') {
    return { topColor: '#FF60439B', bottomColor: '#FF412B70', symbol: RcSymbols.FILE, glyphKind: 'doc' };
  }
  if (
    key === 'term' ||
    key === 'terminal' ||
    key === 'windowsterminal' ||
    key === 'wt' ||
    key === 'pwsh' ||
    key === 'powershell' ||
    key === 'cmd'
  ) {
    return { topColor: '#FF2C2D31', bottomColor: '#FF191A1D', symbol: RcSymbols.KEYBOARD, glyphKind: 'terminal' };
  }
  if (key === 'folder' || key === 'explorer') {
    return { topColor: '#FF4B89D8', bottomColor: '#FF3068B5', symbol: RcSymbols.FILE, glyphKind: 'folder' };
  }
  if (key === 'music' || key === 'cloudmusic') {
    return { topColor: '#FFB83B3B', bottomColor: '#FF8B2828', symbol: RcSymbols.SPEAKER, glyphKind: 'music' };
  }
  if (key === 'spotify') {
    return { topColor: '#FF26934B', bottomColor: '#FF196834', symbol: RcSymbols.SPEAKER, glyphKind: 'music' };
  }
  if (key === 'qqmusic') {
    return { topColor: '#FF2B8C59', bottomColor: '#FF1C663F', symbol: RcSymbols.SPEAKER, glyphKind: 'music' };
  }
  if (key === 'winword') {
    return { topColor: '#FF285EA8', bottomColor: '#FF1B427A', symbol: RcSymbols.FILE, glyphKind: 'doc' };
  }
  if (key === 'excel') {
    return { topColor: '#FF277B4A', bottomColor: '#FF1A5733', symbol: RcSymbols.FILE, glyphKind: 'table' };
  }
  if (key === 'powerpnt') {
    return { topColor: '#FFB84E32', bottomColor: '#FF87331D', symbol: RcSymbols.DISPLAY, glyphKind: 'slideshow' };
  }
  if (key === 'notepad' || key === 'notepad++') {
    return { topColor: '#FF3B6682', bottomColor: '#FF26475D', symbol: RcSymbols.FILE, glyphKind: 'edit_note' };
  }
  if (key === 'steam') {
    return { topColor: '#FF2A3E59', bottomColor: '#FF192638', symbol: RcSymbols.GAMEPAD, glyphKind: 'gamepad' };
  }
  if (key === 'v2rayn' || key === 'clash') {
    return { topColor: '#FF34567A', bottomColor: '#FF213A55', symbol: RcSymbols.WIFI, glyphKind: 'globe' };
  }
  if (key === 'remote-control') {
    return { topColor: '#FF2F5E9E', bottomColor: '#FF1E4172', symbol: RcSymbols.DISPLAY, glyphKind: 'window' };
  }
  return { topColor: '#FF434752', bottomColor: '#FF2A2D35', symbol: RcSymbols.DISPLAY, glyphKind: 'window' };
}

export function computeDockMetrics(
  availW: number,
  totalIcons: number,
  compact: boolean
): DockMetrics {
  const baseTile = compact ? 42 : 48;
  const minTile = compact ? 34 : 38;
  const baseGap = compact ? 6 : 8;
  const minGap = 4;
  const padH = compact ? 8 : 10;
  const fixed = padH * 2 + 5;
  const fullNeed = fixed + totalIcons * (baseTile + baseGap);
  const minNeed = fixed + totalIcons * (minTile + minGap);

  if (availW <= 0 || fullNeed <= availW) {
    return { tileVp: baseTile, gapVp: baseGap, needsScroll: false };
  }
  if (minNeed <= availW) {
    const denom = Math.max(1, fullNeed - minNeed);
    const frac = Math.max(0, Math.min(1, (availW - minNeed) / denom));
    const tile = Math.max(minTile, Math.min(baseTile, minTile + frac * (baseTile - minTile)));
    const gap = Math.max(minGap, Math.min(baseGap, minGap + frac * (baseGap - minGap)));
    return { tileVp: tile, gapVp: gap, needsScroll: false };
  }
  return { tileVp: minTile, gapVp: minGap, needsScroll: true };
}

function drawRoundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
): void {
  const cr = Math.min(r, w * 0.5, h * 0.5);
  ctx.beginPath();
  ctx.moveTo(x + cr, y);
  ctx.lineTo(x + w - cr, y);
  ctx.arcTo(x + w, y, x + w, y + cr, cr);
  ctx.lineTo(x + w, y + h - cr);
  ctx.arcTo(x + w, y + h, x + w - cr, y + h, cr);
  ctx.lineTo(x + cr, y + h);
  ctx.arcTo(x, y + h, x, y + h - cr, cr);
  ctx.lineTo(x, y + cr);
  ctx.arcTo(x, y, x + cr, y, cr);
  ctx.closePath();
}

/**
 * Distinct crisp 24x24 vector glyph for fallback app icons (matching Android Material Rounded icons).
 */
@Component
export struct AppFallbackGlyph {
  @Prop @Watch('redraw') glyphKind: AppGlyphKind = 'window';
  @Prop @Watch('redraw') glyphSize: number = 20;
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
    c.fillStyle = this.tint;
    c.lineWidth = Math.max(1.4, 2.0 * u);
    c.lineCap = 'round';
    c.lineJoin = 'round';

    switch (this.glyphKind) {
      case 'code': {
        // < />
        c.beginPath();
        c.moveTo(8.5 * u, 7.5 * u);
        c.lineTo(3.8 * u, 12.0 * u);
        c.lineTo(8.5 * u, 16.5 * u);
        c.moveTo(15.5 * u, 7.5 * u);
        c.lineTo(20.2 * u, 12.0 * u);
        c.lineTo(15.5 * u, 16.5 * u);
        c.moveTo(13.5 * u, 6.2 * u);
        c.lineTo(10.5 * u, 17.8 * u);
        c.stroke();
        break;
      }
      case 'globe': {
        c.beginPath();
        c.arc(12 * u, 12 * u, 8.5 * u, 0, Math.PI * 2);
        c.stroke();
        c.beginPath();
        c.ellipse(12 * u, 12 * u, 3.8 * u, 8.5 * u, 0, 0, Math.PI * 2);
        c.stroke();
        c.beginPath();
        c.moveTo(3.8 * u, 12 * u);
        c.lineTo(20.2 * u, 12 * u);
        c.moveTo(5.2 * u, 8.0 * u);
        c.lineTo(18.8 * u, 8.0 * u);
        c.moveTo(5.2 * u, 16.0 * u);
        c.lineTo(18.8 * u, 16.0 * u);
        c.stroke();
        break;
      }
      case 'shield': {
        c.beginPath();
        c.moveTo(12 * u, 3.2 * u);
        c.lineTo(19.2 * u, 6.2 * u);
        c.lineTo(19.2 * u, 11.6 * u);
        c.quadraticCurveTo(19.2 * u, 17.4 * u, 12 * u, 20.8 * u);
        c.quadraticCurveTo(4.8 * u, 17.4 * u, 4.8 * u, 11.6 * u);
        c.lineTo(4.8 * u, 6.2 * u);
        c.closePath();
        c.stroke();
        break;
      }
      case 'chat': {
        drawRoundedRectPath(c, 3.6 * u, 4.2 * u, 16.8 * u, 12.2 * u, 3.2 * u);
        c.stroke();
        c.beginPath();
        c.moveTo(7.5 * u, 16.4 * u);
        c.lineTo(5.4 * u, 20.0 * u);
        c.lineTo(11.0 * u, 16.4 * u);
        c.stroke();
        break;
      }
      case 'send': {
        c.beginPath();
        c.moveTo(3.8 * u, 11.4 * u);
        c.lineTo(20.2 * u, 4.6 * u);
        c.lineTo(14.8 * u, 20.0 * u);
        c.lineTo(11.4 * u, 13.6 * u);
        c.closePath();
        c.stroke();
        break;
      }
      case 'headset': {
        c.beginPath();
        c.arc(12 * u, 12 * u, 7.6 * u, Math.PI, Math.PI * 2);
        c.stroke();
        drawRoundedRectPath(c, 3.8 * u, 11.5 * u, 3.4 * u, 6.2 * u, 1.4 * u);
        c.stroke();
        drawRoundedRectPath(c, 16.8 * u, 11.5 * u, 3.4 * u, 6.2 * u, 1.4 * u);
        c.stroke();
        break;
      }
      case 'hashtag': {
        c.beginPath();
        c.moveTo(9.4 * u, 4.5 * u);
        c.lineTo(7.6 * u, 19.5 * u);
        c.moveTo(16.4 * u, 4.5 * u);
        c.lineTo(14.6 * u, 19.5 * u);
        c.moveTo(4.5 * u, 9.2 * u);
        c.lineTo(19.5 * u, 9.2 * u);
        c.moveTo(3.8 * u, 14.8 * u);
        c.lineTo(18.8 * u, 14.8 * u);
        c.stroke();
        break;
      }
      case 'terminal': {
        drawRoundedRectPath(c, 3.2 * u, 4.6 * u, 17.6 * u, 14.8 * u, 2.4 * u);
        c.stroke();
        c.beginPath();
        c.moveTo(7.2 * u, 9.4 * u);
        c.lineTo(10.6 * u, 12.2 * u);
        c.lineTo(7.2 * u, 15.0 * u);
        c.moveTo(12.2 * u, 15.2 * u);
        c.lineTo(16.6 * u, 15.2 * u);
        c.stroke();
        break;
      }
      case 'folder': {
        c.beginPath();
        c.moveTo(3.4 * u, 6.8 * u);
        c.lineTo(9.4 * u, 6.8 * u);
        c.lineTo(11.4 * u, 9.0 * u);
        c.lineTo(20.6 * u, 9.0 * u);
        c.lineTo(20.6 * u, 18.2 * u);
        c.lineTo(3.4 * u, 18.2 * u);
        c.closePath();
        c.stroke();
        break;
      }
      case 'music': {
        c.beginPath();
        c.moveTo(10.2 * u, 16.8 * u);
        c.lineTo(10.2 * u, 6.2 * u);
        c.lineTo(18.2 * u, 4.6 * u);
        c.lineTo(18.2 * u, 14.8 * u);
        c.stroke();
        c.beginPath();
        c.arc(8.0 * u, 17.2 * u, 2.4 * u, 0, Math.PI * 2);
        c.fill();
        c.beginPath();
        c.arc(16.0 * u, 15.2 * u, 2.4 * u, 0, Math.PI * 2);
        c.fill();
        break;
      }
      case 'table': {
        drawRoundedRectPath(c, 3.6 * u, 4.6 * u, 16.8 * u, 14.8 * u, 2.2 * u);
        c.stroke();
        c.beginPath();
        c.moveTo(3.6 * u, 9.6 * u);
        c.lineTo(20.4 * u, 9.6 * u);
        c.moveTo(3.6 * u, 14.5 * u);
        c.lineTo(20.4 * u, 14.5 * u);
        c.moveTo(9.6 * u, 9.6 * u);
        c.lineTo(9.6 * u, 19.4 * u);
        c.stroke();
        break;
      }
      case 'slideshow': {
        drawRoundedRectPath(c, 3.4 * u, 4.8 * u, 17.2 * u, 12.6 * u, 2.2 * u);
        c.stroke();
        c.beginPath();
        c.moveTo(10.2 * u, 8.6 * u);
        c.lineTo(15.2 * u, 11.1 * u);
        c.lineTo(10.2 * u, 13.6 * u);
        c.closePath();
        c.fill();
        c.beginPath();
        c.moveTo(8.5 * u, 19.8 * u);
        c.lineTo(15.5 * u, 19.8 * u);
        c.stroke();
        break;
      }
      case 'edit_note': {
        c.beginPath();
        c.moveTo(4.5 * u, 7.2 * u);
        c.lineTo(15.5 * u, 7.2 * u);
        c.moveTo(4.5 * u, 11.6 * u);
        c.lineTo(13.5 * u, 11.6 * u);
        c.moveTo(4.5 * u, 16.0 * u);
        c.lineTo(10.0 * u, 16.0 * u);
        c.moveTo(13.8 * u, 17.8 * u);
        c.lineTo(18.8 * u, 12.8 * u);
        c.stroke();
        break;
      }
      case 'gamepad': {
        drawRoundedRectPath(c, 3.2 * u, 7.2 * u, 17.6 * u, 9.8 * u, 4.6 * u);
        c.stroke();
        c.beginPath();
        c.moveTo(7.8 * u, 10.2 * u);
        c.lineTo(7.8 * u, 14.0 * u);
        c.moveTo(5.9 * u, 12.1 * u);
        c.lineTo(9.7 * u, 12.1 * u);
        c.stroke();
        c.beginPath();
        c.arc(15.4 * u, 11.0 * u, 1.0 * u, 0, Math.PI * 2);
        c.arc(17.4 * u, 13.2 * u, 1.0 * u, 0, Math.PI * 2);
        c.fill();
        break;
      }
      case 'doc': {
        drawRoundedRectPath(c, 5.2 * u, 3.6 * u, 13.6 * u, 16.8 * u, 2.0 * u);
        c.stroke();
        c.beginPath();
        c.moveTo(8.4 * u, 8.6 * u);
        c.lineTo(15.6 * u, 8.6 * u);
        c.moveTo(8.4 * u, 12.2 * u);
        c.lineTo(15.6 * u, 12.2 * u);
        c.moveTo(8.4 * u, 15.8 * u);
        c.lineTo(13.0 * u, 15.8 * u);
        c.stroke();
        break;
      }
      default: {
        // window / web asset
        drawRoundedRectPath(c, 3.4 * u, 4.6 * u, 17.2 * u, 14.8 * u, 2.4 * u);
        c.stroke();
        c.beginPath();
        c.moveTo(3.4 * u, 8.8 * u);
        c.lineTo(20.6 * u, 8.8 * u);
        c.stroke();
        break;
      }
    }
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
 * 2x2 Apple Launchpad grid icon (exact 24u Canvas port of Android `LaunchpadGridGlyph`).
 * Draws 4 rounded squares (6.5u x 6.5u, cornerRadius 1.7u) at (4,4), (13.5,4), (4,13.5), (13.5,13.5)
 * with a vertical linear gradient.
 */
@Component
struct LaunchpadGridGlyph {
  @Prop @Watch('redraw') isDark: boolean = false;
  @Prop @Watch('redraw') glyphSize: number = 20;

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
    const tileW = 6.5 * u;
    const cr = 1.7 * u;

    const grad = this.ctx.createLinearGradient(0, oy + 4.0 * u, 0, oy + 20.0 * u);
    if (this.isDark) {
      grad.addColorStop(0.0, '#FFFFFFFF');
      grad.addColorStop(1.0, '#FFDDE1EB');
    } else {
      grad.addColorStop(0.0, '#FF2D2E33');
      grad.addColorStop(1.0, '#FF141518');
    }
    this.ctx.fillStyle = grad;

    const positions: Array<[number, number]> = [
      [4.0, 4.0],
      [13.5, 4.0],
      [4.0, 13.5],
      [13.5, 13.5],
    ];
    for (let i = 0; i < positions.length; i++) {
      const px = ox + positions[i][0] * u;
      const py = oy + positions[i][1] * u;
      drawRoundedRectPath(this.ctx, px, py, tileW, tileW, cr);
      this.ctx.fill();
    }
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

@Component
struct DockItemTile {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop slotSize: number = 48;
  @Prop headroomTop: number = 26;
  @Prop @Watch('refreshIcon') appKey: string = '';
  @Prop label: string = '';
  @Prop @Watch('refreshIcon') isAllButton: boolean = false;
  @Prop selected: boolean = false;
  @Prop @Watch('refreshIcon') mediaRevision: number = 0;
  @Prop itemIndex: number = 0;
  @Prop waveIndex: number = -1;
  @Prop @Watch('onWaveChanged') waveToken: number = 0;
  onTap: (index: number, appKey: string) => void = (_index: number, _appKey: string) => {};

  @State private iconPm: image.PixelMap | undefined = undefined;
  @State private pressSX: number = 1.0;
  @State private pressSY: number = 1.0;
  @State private pressY: number = 0.0;
  @State private hovered: boolean = false;
  @State private bounceLift: number = 0;
  @State private bounceScaleX: number = 1.0;
  @State private bounceScaleY: number = 1.0;

  private bounceTimerId: number = -1;
  private bounceTimer2Id: number = -1;
  private disposed: boolean = false;

  aboutToAppear(): void {
    this.disposed = false;
    this.refreshIcon();
  }

  aboutToDisappear(): void {
    this.disposed = true;
    this.clearBounceTimers();
  }

  private refreshIcon(): void {
    if (this.isAllButton || this.appKey.length === 0 || this.mediaRevision < 0) {
      this.iconPm = undefined;
      return;
    }
    const dockIcon: image.PixelMap | undefined = remote.getDockIcon(this.appKey);
    this.iconPm = dockIcon !== undefined ? dockIcon : remote.getAppIcon(this.appKey);
  }

  private clearBounceTimers(): void {
    if (this.bounceTimerId !== -1) {
      clearTimeout(this.bounceTimerId);
      this.bounceTimerId = -1;
    }
    if (this.bounceTimer2Id !== -1) {
      clearTimeout(this.bounceTimer2Id);
      this.bounceTimer2Id = -1;
    }
  }

  private onWaveChanged(): void {
    if (this.disposed || this.waveToken <= 0 || this.waveIndex < 0) {
      return;
    }
    if (Math.abs(this.itemIndex - this.waveIndex) === 1) {
      this.triggerNeighborWave();
    }
  }

  private handlePressDown(): void {
    haptics.tap();
    this.getUIContext().animateTo({ duration: 65, curve: Curve.FastOutSlowIn }, () => {
      this.pressSX = 1.07;
      this.pressSY = 0.82;
      this.pressY = 2.5;
    });
  }

  private handlePressRelease(): void {
    // dampingRatio = 0.78, stiffness = 580 -> damping = 2 * 0.78 * sqrt(580) = 37.6
    this.getUIContext().animateTo({ curve: curves.interpolatingSpring(0, 1, 580, 37.6) }, () => {
      this.pressSX = 1.0;
      this.pressSY = 1.0;
      this.pressY = 0.0;
    });
  }

  private triggerSelfBounce(): void {
    this.clearBounceTimers();
    // Phase 1: 115ms lift + stretch
    this.getUIContext().animateTo({ duration: 115, curve: Curve.FastOutSlowIn }, () => {
      this.bounceLift = -10.0;
      this.bounceScaleX = 1.10;
      this.bounceScaleY = 1.18;
    });
    // Phase 2: 95ms landing squash
    this.bounceTimerId = setTimeout(() => {
      this.bounceTimerId = -1;
      if (this.disposed) {
        return;
      }
      this.getUIContext().animateTo({ duration: 95, curve: Curve.FastOutSlowIn }, () => {
        this.bounceLift = 1.5;
        this.bounceScaleX = 1.06;
        this.bounceScaleY = 0.92;
      });
      // Phase 3: spring settle (dampingRatio 0.50, stiffness 420 -> damping = 20.5)
      this.bounceTimer2Id = setTimeout(() => {
        this.bounceTimer2Id = -1;
        if (this.disposed) {
          return;
        }
        this.getUIContext().animateTo({ curve: curves.interpolatingSpring(0, 1, 420, 20.5) }, () => {
          this.bounceLift = 0.0;
          this.bounceScaleX = 1.0;
          this.bounceScaleY = 1.0;
        });
      }, 95);
    }, 115);
  }

  private triggerNeighborWave(): void {
    this.clearBounceTimers();
    this.getUIContext().animateTo({ duration: 110, curve: Curve.FastOutSlowIn }, () => {
      this.bounceLift = -3.5;
      this.bounceScaleX = 1.07;
      this.bounceScaleY = 1.07;
    });
    // Spring settle (dampingRatio 0.54, stiffness 400 -> damping = 21.6)
    this.bounceTimerId = setTimeout(() => {
      this.bounceTimerId = -1;
      if (this.disposed) {
        return;
      }
      this.getUIContext().animateTo({ curve: curves.interpolatingSpring(0, 1, 400, 21.6) }, () => {
        this.bounceLift = 0.0;
        this.bounceScaleX = 1.0;
        this.bounceScaleY = 1.0;
      });
    }, 110);
  }

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private effectiveScaleX(): number {
    const hoverSX = this.hovered ? 1.14 : 1.0;
    return this.pressSX * hoverSX * this.bounceScaleX;
  }

  private effectiveScaleY(): number {
    const hoverSY = this.hovered ? 1.14 : 1.0;
    return this.pressSY * hoverSY * this.bounceScaleY;
  }

  private effectiveTranslateY(): number {
    const hoverY = this.hovered ? -5.0 : 0.0;
    return this.pressY + hoverY + this.bounceLift;
  }

  private squircleGradient(style: AppVisualStyle): Array<[string, number]> {
    if (this.isAllButton) {
      if (this.isDark) {
        return [
          ['#FF424652', 0.0],
          ['#FF20222B', 1.0],
        ];
      }
      return [
        ['#FFFFFFFF', 0.0],
        ['#FFE4EAF4', 1.0],
      ];
    }
    return [
      [style.topColor, 0.0],
      [style.bottomColor, 1.0],
    ];
  }

  private squircleRimColor(): string {
    if (this.isAllButton) {
      return this.isDark ? '#30FFFFFF' : '#1C0F172A';
    }
    return this.isDark ? '#2EFFFFFF' : '#1F0F172A';
  }

  @Builder
  private buildSquircleFallback(): void {
    Stack({ alignContent: Alignment.Center }) {
      if (this.isAllButton) {
        LaunchpadGridGlyph({
          isDark: this.isDark,
          glyphSize: this.slotSize * 0.85 * 0.54,
        })

        // Top specular sheen drawn ABOVE LaunchpadGridGlyph (matches Android)
        Column()
          .width('100%')
          .height('100%')
          .linearGradient({
            angle: 180,
            colors: [
              [this.isDark ? '#29FFFFFF' : '#B8FFFFFF', 0.0],
              ['#00FFFFFF', 0.38],
              ['#00FFFFFF', 1.0],
            ],
          })
          .hitTestBehavior(HitTestMode.None)
      } else {
        AppFallbackGlyph({
          glyphKind: appVisualFor(this.appKey).glyphKind,
          glyphSize: this.slotSize * 0.85 * 0.50,
          tint: '#FFFFFFFF',
        })
      }
    }
    .width(this.slotSize * 0.85)
    .height(this.slotSize * 0.85)
    .borderRadius(this.slotSize * 0.85 * 0.245)
    .clip(true)
    .linearGradient({
      angle: 180,
      colors: this.squircleGradient(appVisualFor(this.appKey)),
    })
    .border({
      width: 0.55,
      color: this.squircleRimColor(),
      radius: this.slotSize * 0.85 * 0.245,
    })
    .shadow({
      radius: this.isDark ? 5 : 4,
      color: this.isDark ? '#7A000000' : '#3819243E',
      offsetX: 0,
      offsetY: 2,
    })
  }

  build() {
    Column() {
      Column({ space: DOCK_DOT_GAP_VP }) {
        Stack({ alignContent: Alignment.Center }) {
          if (this.iconPm !== undefined) {
            Image(this.iconPm)
              .width('100%')
              .height('100%')
              .objectFit(ImageFit.Contain)
          } else {
            this.buildSquircleFallback()
          }
        }
        .width(this.slotSize)
        .height(this.slotSize)
        .scale({
          x: this.effectiveScaleX(),
          y: this.effectiveScaleY(),
          centerX: '50%',
          centerY: '90%',
        })
        .translate({ y: this.effectiveTranslateY() })

        // Rock-steady 4vp baseline active indicator dot (c.label at 0.95 / 0.28)
        Circle({ width: DOCK_DOT_SIZE_VP, height: DOCK_DOT_SIZE_VP })
          .fill(this.palette().label)
          .opacity(this.selected ? 0.95 : 0.28)
          .animation(MotionParams.fade(220))
      }
      .alignItems(HorizontalAlign.Center)
      .accessibilityText(this.label)
      .onHover((isHover: boolean) => {
        this.getUIContext().animateTo({ curve: curves.interpolatingSpring(0, 1, 520, 32) }, () => {
          this.hovered = isHover;
        });
      })
      .onTouch((event: TouchEvent) => {
        if (event.type === TouchType.Down) {
          this.handlePressDown();
        } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
          this.handlePressRelease();
        }
      })
      .onClick(() => {
        this.triggerSelfBounce();
        this.onTap(this.itemIndex, this.appKey);
      })
    }
    .padding({ top: this.headroomTop })
    .alignItems(HorizontalAlign.Center)
    .hitTestBehavior(HitTestMode.Transparent)
  }
}

/**
 * Liquid Glass floating macOS Dock pill (1:1 parity with Android `MacOsFloatingDock`).
 * - Bottom frosted glass tray is bound directly to the content Row via `.background(...)`
 *   with DOCK_HEADROOM_VP top offset so bouncing/hovered icons pop above the rim with zero 1-frame snap.
 * - Includes Launchpad "All Apps" tile, hairline separator (`c.label` @ 0.16), pre-normalized icons,
 *   and auto-fitting or horizontally scrollable app icons with native 22vp fading edges.
 */
@Component
export struct MacOsDock {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @StorageProp('rcMediaRevision') mediaRevision: number = 0;
  @Prop appGroups: DockAppGroup[] = [];
  @Prop selectedAppKey: string = '';
  @Prop compact: boolean = false;
  @Prop availWidthVp: number = 0;
  onSelectAll: () => void = () => {};
  onTapApp: (appKey: string) => void = (_appKey: string) => {};

  @State private waveIndex: number = -1;
  @State private waveToken: number = 0;
  private dockScroller: Scroller = new Scroller();

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private metrics(): DockMetrics {
    return computeDockMetrics(this.availWidthVp, 1 + this.appGroups.length, this.compact);
  }

  private padV(): number {
    return this.compact ? 9 : 10;
  }

  private rowBottomPadVp(): number {
    return this.padV() - DOCK_DOT_GAP_VP - DOCK_DOT_SIZE_VP;
  }

  private trayHeightVp(): number {
    return this.metrics().tileVp + this.padV() * 2;
  }

  private tileHeadroomTopVp(): number {
    return DOCK_HEADROOM_VP + this.padV();
  }

  private separatorHeightVp(): number {
    return this.metrics().tileVp * 0.85 * 0.72;
  }

  private separatorBottomMarginVp(): number {
    return DOCK_DOT_GAP_VP + DOCK_DOT_SIZE_VP + (this.metrics().tileVp - this.separatorHeightVp()) * 0.5;
  }

  @Builder
  private buildDockTrayBackground(): void {
    Column() {
      FloatingGlassBox({
        cornerRadius: this.compact ? 22 : 26,
        darkOverlay: false,
        useUltraThin: false,
        fillWidth: true,
        elevation: 14,
      }) {
        Column()
          .width('100%')
          .height(this.trayHeightVp())
      }
    }
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.End)
    .hitTestBehavior(HitTestMode.None)
  }

  @Builder
  private buildAppIconRow(): void {
    Row({ space: this.metrics().gapVp }) {
      ForEach(this.appGroups, (group: DockAppGroup, idx: number) => {
        DockItemTile({
          slotSize: this.metrics().tileVp,
          headroomTop: this.tileHeadroomTopVp(),
          appKey: group.appKey,
          label: group.appName,
          isAllButton: false,
          selected: this.selectedAppKey === group.appKey,
          mediaRevision: this.mediaRevision,
          itemIndex: idx + 1,
          waveIndex: this.waveIndex,
          waveToken: this.waveToken,
          onTap: (index: number, appKey: string) => {
            this.waveIndex = index;
            this.waveToken += 1;
            this.onTapApp(appKey);
          },
        })
      }, (group: DockAppGroup) => group.appKey)
    }
    .padding({ left: 2, right: 2 })
    .alignItems(VerticalAlign.Bottom)
  }

  build() {
    Row() {
      DockItemTile({
        slotSize: this.metrics().tileVp,
        headroomTop: this.tileHeadroomTopVp(),
        appKey: '',
        label: t('hub.allApps'),
        isAllButton: true,
        selected: this.selectedAppKey.length === 0,
        mediaRevision: this.mediaRevision,
        itemIndex: 0,
        waveIndex: this.waveIndex,
        waveToken: this.waveToken,
        onTap: (index: number, _appKey: string) => {
          this.waveIndex = index;
          this.waveToken += 1;
          this.onSelectAll();
        },
      })

      if (this.appGroups.length > 0) {
        // Hairline vertical separator aligned with the glass tray (c.label @ 0.16)
        Column()
          .width(1)
          .height(this.separatorHeightVp())
          .backgroundColor(argbToCssRgba(this.palette().label, 0.16))
          .margin({
            left: this.metrics().gapVp,
            right: Math.max(1, this.metrics().gapVp - 2),
            bottom: this.separatorBottomMarginVp(),
          })

        if (this.metrics().needsScroll) {
          Scroll(this.dockScroller) {
            this.buildAppIconRow()
          }
          .scrollable(ScrollDirection.Horizontal)
          .scrollBar(BarState.Off)
          .edgeEffect(EdgeEffect.Spring)
          .fadingEdge(true, { fadingEdgeLength: LengthMetrics.vp(22) })
          .constraintSize({
            maxWidth: Math.max(
              80,
              this.availWidthVp - (this.compact ? 16 : 20) - this.metrics().tileVp - this.metrics().gapVp * 2 - 8
            ),
          })
        } else {
          this.buildAppIconRow()
        }
      }
    }
    .padding({
      left: this.compact ? 8 : 10,
      right: this.compact ? 8 : 10,
      bottom: this.rowBottomPadVp(),
    })
    .alignItems(VerticalAlign.Bottom)
    .background(this.buildDockTrayBackground(), { align: Alignment.Bottom })
  }
}
