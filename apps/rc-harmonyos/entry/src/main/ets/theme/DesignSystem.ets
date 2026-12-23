import {
  AmbientBlobSpec,
  argbToCssRgba,
  DARK_GLASS_RIM_STOPS,
  DARK_PALETTE,
  FROSTED_DARK_GLASS_FILL,
  FROSTED_LIGHT_GLASS_FILL,
  getAmbientWallpaperBlobs,
  getAmbientWallpaperStops,
  getPalette,
  LIGHT_GLASS_RIM_STOPS,
  OVERLAY_DARK_GLASS_FILL,
  PLAIN_DARK_GLASS_FILL,
  PLAIN_LIGHT_GLASS_FILL,
  RC_INK,
  RC_RADII,
  RcPalette,
} from './Theme';
import {
  MotionParams,
  SCALE_PRESS_BUTTON,
  SCALE_PRESS_PILL,
  SCALE_PRESS_SHEET_BUTTON,
} from './Motion';
import { haptics } from '../core/Services';
import { t } from './Strings';

export type PillTone = 'neutral' | 'accent' | 'success' | 'warn' | 'danger';
export type BadgeTone = 'online' | 'direct' | 'relay' | 'warn' | 'danger' | 'offline' | 'neutral';
export type ActionButtonStyle = 'primary' | 'secondary' | 'danger';

export interface QualityPreset {
  value: number;
  label: string;
}

export const QualityResPresets: Array<QualityPreset> = [
  { value: 0, label: '自动' },
  { value: 1, label: '原生' },
  { value: 1440, label: '1440p' },
  { value: 1080, label: '1080p' },
  { value: 720, label: '720p' },
];

export const QualityFpsPresets: Array<QualityPreset> = [
  { value: 0, label: '自动' },
  { value: 30, label: '30' },
  { value: 60, label: '60' },
  { value: 120, label: '120' },
  { value: 144, label: '144' },
];

export const QualityMbpsPresets: Array<QualityPreset> = [
  { value: 0, label: '自动' },
  { value: 10, label: '10M' },
  { value: 20, label: '20M' },
  { value: 40, label: '40M' },
  { value: 80, label: '80M' },
];

/**
 * Curated HarmonyOS NEXT native SymbolGlyph resources (`sys.symbol.*`).
 * All names are verified against HarmonyOS SDK API 12–23.
 */
export class RcSymbols {
  static readonly BACK: Resource = $r('sys.symbol.chevron_left');
  static readonly CHEVRON_RIGHT: Resource = $r('sys.symbol.chevron_right');
  static readonly CLOSE: Resource = $r('sys.symbol.xmark');
  static readonly PLUS: Resource = $r('sys.symbol.plus');
  static readonly SETTINGS: Resource = $r('sys.symbol.gearshape');
  static readonly QR_SCAN: Resource = $r('sys.symbol.qrcode');
  static readonly DISPLAY: Resource = $r('sys.symbol.display');
  static readonly KEYBOARD: Resource = $r('sys.symbol.keyboard');
  static readonly GAMEPAD: Resource = $r('sys.symbol.gamecontroller');
  static readonly SPEAKER: Resource = $r('sys.symbol.speaker_wave_2');
  static readonly SPEAKER_MUTE: Resource = $r('sys.symbol.speaker_slash');
  static readonly LOCK: Resource = $r('sys.symbol.lock_fill');
  static readonly EYE_SLASH: Resource = $r('sys.symbol.eye_slash');
  static readonly FILE: Resource = $r('sys.symbol.doc_text');
  static readonly REFRESH: Resource = $r('sys.symbol.arrow_clockwise');
  static readonly WIFI: Resource = $r('sys.symbol.wifi');
  static readonly ROTATE: Resource = $r('sys.symbol.rectangle_rotate');
  static readonly MORE: Resource = $r('sys.symbol.dot_grid_2x1');
  static readonly COPY: Resource = $r('sys.symbol.plus_square_on_square');
  static readonly CHECK: Resource = $r('sys.symbol.checkmark');
  static readonly POWER: Resource = $r('sys.symbol.power');
  static readonly CLIPBOARD: Resource = $r('sys.symbol.doc_plaintext');
  static readonly TOUCHPAD: Resource = $r('sys.symbol.hand_tap');
  static readonly SHIELD: Resource = $r('sys.symbol.checkmark_shield');
}

// ---------------------------------------------------------------------------
// Canvas2D Geometry & Specular Drawing Helpers
// ---------------------------------------------------------------------------

function appendRoundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number,
): void {
  const r = Math.max(0, Math.min(radius, Math.min(w, h) / 2));
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + w - r, y);
  ctx.arcTo(x + w, y, x + w, y + r, r);
  ctx.lineTo(x + w, y + h - r);
  ctx.arcTo(x + w, y + h, x + w - r, y + h, r);
  ctx.lineTo(x + r, y + h);
  ctx.arcTo(x, y + h, x, y + h - r, r);
  ctx.lineTo(x, y + r);
  ctx.arcTo(x, y, x + r, y, r);
  ctx.closePath();
}

function traceRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number,
): void {
  ctx.beginPath();
  appendRoundedRectPath(ctx, x, y, w, h, radius);
}

function drawDiagonalSpecularRim(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  cornerRadius: number,
  strokeWidth: number,
  stops: Array<[number, string]>,
): void {
  if (w <= 0 || h <= 0) {
    return;
  }
  const inset = strokeWidth / 2;
  const grad = ctx.createLinearGradient(0, 0, w, h);
  for (let i = 0; i < stops.length; i++) {
    grad.addColorStop(stops[i][0], argbToCssRgba(stops[i][1]));
  }
  traceRoundedRect(ctx, inset, inset, Math.max(0, w - strokeWidth), Math.max(0, h - strokeWidth), Math.max(0, cornerRadius - inset));
  ctx.strokeStyle = grad;
  ctx.lineWidth = strokeWidth;
  ctx.stroke();
}

function drawVerticalTileRim(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  cornerRadius: number,
  strokeWidth: number,
  rimColor: string,
  ringColor: string,
): void {
  if (w <= 0 || h <= 0) {
    return;
  }
  const inset = strokeWidth / 2;
  const grad = ctx.createLinearGradient(0, 0, 0, h);
  grad.addColorStop(0.0, argbToCssRgba(rimColor));
  grad.addColorStop(0.45, argbToCssRgba(ringColor));
  grad.addColorStop(1.0, argbToCssRgba(ringColor));
  traceRoundedRect(ctx, inset, inset, Math.max(0, w - strokeWidth), Math.max(0, h - strokeWidth), Math.max(0, cornerRadius - inset));
  ctx.strokeStyle = grad;
  ctx.lineWidth = strokeWidth;
  ctx.stroke();
}

function drawTopSpecularSheen(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  cornerRadius: number,
  isDarkGlass: boolean,
): void {
  if (w <= 0 || h <= 0) {
    return;
  }
  const topAlpha = isDarkGlass ? 0.18 : 0.42;
  const grad = ctx.createLinearGradient(0, 0, 0, h);
  grad.addColorStop(0.0, `rgba(255, 255, 255, ${topAlpha.toFixed(4)})`);
  grad.addColorStop(0.22, 'rgba(255, 255, 255, 0)');
  grad.addColorStop(1.0, 'rgba(255, 255, 255, 0)');
  traceRoundedRect(ctx, 0, 0, w, h, cornerRadius);
  ctx.fillStyle = grad;
  ctx.fill();
}

function fastOutSlowIn(tVal: number): number {
  const x = Math.max(0, Math.min(1, tVal));
  // Cubic-bezier(0.4, 0.0, 0.2, 1.0) smooth approximation via Newton iteration
  let u = x;
  for (let i = 0; i < 4; i++) {
    const inv = 1 - u;
    const bx = 3 * inv * inv * u * 0.4 + 3 * inv * u * u * 0.2 + u * u * u;
    const dbx = 3 * inv * inv * 0.4 + 6 * inv * u * (0.2 - 0.4) + 3 * u * u * (1 - 0.2);
    if (Math.abs(dbx) < 1e-5) {
      break;
    }
    u = Math.max(0, Math.min(1, u - (bx - x) / dbx));
  }
  const inv = 1 - u;
  return 3 * inv * u * u + u * u * u;
}

interface HaloStrokeSpec {
  stroke: number;
  blur: number;
  alpha: number;
}

const HALO_STROKES: Array<HaloStrokeSpec> = [
  { stroke: 4, blur: 8, alpha: 0.55 },
  { stroke: 10, blur: 24, alpha: 0.36 },
  { stroke: 18, blur: 52, alpha: 0.26 },
  { stroke: 28, blur: 90, alpha: 0.16 },
];

const HALO_MASK_SCALE: number = 0.5;
const HALO_TURN_MS: number = 7000;
const HALO_FRAME_MS: number = 33;

function traceRoundedRectOffscreen(
  ctx: OffscreenCanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number,
): void {
  const r = Math.max(0, Math.min(radius, Math.min(w, h) / 2));
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + w - r, y);
  ctx.arcTo(x + w, y, x + w, y + r, r);
  ctx.lineTo(x + w, y + h - r);
  ctx.arcTo(x + w, y + h, x + w - r, y + h, r);
  ctx.lineTo(x + r, y + h);
  ctx.arcTo(x, y + h, x, y + h - r, r);
  ctx.lineTo(x, y + r);
  ctx.arcTo(x, y, x + r, y, r);
  ctx.closePath();
}

// ---------------------------------------------------------------------------
// AmbientWallpaper — 1:1 parity with Android `Theme.kt:205-297`
// ---------------------------------------------------------------------------

/**
 * Ambient atmospheric wallpaper background matching Android `AmbientWallpaperBackground`:
 * - Dark mode: 3-stop obsidian vertical gradient + 3 aurora radial gradient blobs.
 * - Light mode: 3-stop morning sky/horizon vertical gradient + 4 sky-mist/sunrise radial blobs.
 */
@Component
export struct AmbientWallpaper {
  @StorageProp('rcIsDark') @Watch('onThemeChange') isDark: boolean = false;

  private settings: RenderingContextSettings = new RenderingContextSettings(true);
  private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.settings);
  private ready: boolean = false;

  private onThemeChange(): void {
    this.drawWallpaper();
  }

  private drawWallpaper(): void {
    if (!this.ready) {
      return;
    }
    const w = this.ctx.width;
    const h = this.ctx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const diag = Math.max(w, h);
    this.ctx.clearRect(0, 0, w, h);

    // Base 3-stop vertical linear gradient
    const baseStops = getAmbientWallpaperStops(this.isDark);
    const baseGrad = this.ctx.createLinearGradient(0, 0, 0, h);
    for (let i = 0; i < baseStops.length; i++) {
      baseGrad.addColorStop(baseStops[i][1], argbToCssRgba(baseStops[i][0]));
    }
    this.ctx.fillStyle = baseGrad;
    this.ctx.fillRect(0, 0, w, h);

    // Atmospheric radial glow blobs (3 dark aurora / 4 light mist & sunrise)
    const blobs: Array<AmbientBlobSpec> = getAmbientWallpaperBlobs(this.isDark);
    for (let i = 0; i < blobs.length; i++) {
      const blob = blobs[i];
      const cx = w * blob.centerX;
      const cy = h * blob.centerY;
      const r = diag * blob.radiusFactor;
      const radGrad = this.ctx.createRadialGradient(cx, cy, 0, cx, cy, r);
      for (let j = 0; j < blob.stops.length; j++) {
        radGrad.addColorStop(blob.stops[j][0], argbToCssRgba(blob.stops[j][1]));
      }
      this.ctx.fillStyle = radGrad;
      this.ctx.fillRect(0, 0, w, h);
    }
  }

  build() {
    Canvas(this.ctx)
      .width('100%')
      .height('100%')
      .hitTestBehavior(HitTestMode.None)
      .onReady(() => {
        this.ready = true;
        this.drawWallpaper();
      })
      .onAreaChange(() => {
        this.drawWallpaper();
      })
  }
}

// ---------------------------------------------------------------------------
// FloatingGlassBox — 1:1 parity with Android `DesignSystem.kt:104-178`
// ---------------------------------------------------------------------------

/**
 * Floating Liquid Glass container — reserved strictly for floating controls
 * (fullscreen capsule, floating dock, popovers, bottom sheets, HUD pills).
 * Wraps content size by default unless constrained by caller or `fillWidth: true`.
 * Draws the top 22% specular sheen and 0.9vp 4-stop diagonal specular rim OVER content.
 */
@Component
export struct FloatingGlassBox {
  @StorageProp('rcIsDark') @Watch('onVisualChange') isDark: boolean = false;
  @Prop @Watch('onVisualChange') cornerRadius: number = RC_RADII.floatingGlass;
  @Prop @Watch('onVisualChange') darkOverlay: boolean = false;
  @Prop useUltraThin: boolean = false;
  @Prop frosted: boolean = true;
  @Prop fillWidth: boolean = false;
  @Prop elevation: number = 12;
  @Prop padH: number = 0;
  @Prop padV: number = 0;
  @BuilderParam content: () => void = this.defaultEmptyBuilder;

  private overlaySettings: RenderingContextSettings = new RenderingContextSettings(true);
  private overlayCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.overlaySettings);
  private overlayReady: boolean = false;

  @Builder
  private defaultEmptyBuilder(): void {
  }

  private effectiveDark(): boolean {
    return this.darkOverlay || this.isDark;
  }

  private resolvedFillColors(): Array<[string, number]> {
    const isDarkGlass = this.effectiveDark();
    if (this.frosted && isDarkGlass) {
      return FROSTED_DARK_GLASS_FILL;
    }
    if (this.frosted) {
      return FROSTED_LIGHT_GLASS_FILL;
    }
    if (this.darkOverlay) {
      return OVERLAY_DARK_GLASS_FILL;
    }
    return this.isDark ? PLAIN_DARK_GLASS_FILL : PLAIN_LIGHT_GLASS_FILL;
  }

  private resolvedShadowColor(): string {
    return this.effectiveDark() ? '#9E000000' : '#3319243E';
  }

  private onVisualChange(): void {
    this.drawGlassOverlay();
  }

  private drawGlassOverlay(): void {
    if (!this.overlayReady) {
      return;
    }
    const w = this.overlayCtx.width;
    const h = this.overlayCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const isDarkGlass = this.effectiveDark();
    const r = Math.min(this.cornerRadius, Math.min(w, h) / 2);
    this.overlayCtx.clearRect(0, 0, w, h);
    // Top 22% specular sheen drawn OVER content
    drawTopSpecularSheen(this.overlayCtx, w, h, r, isDarkGlass);
    // 0.9vp 4-stop diagonal specular rim
    drawDiagonalSpecularRim(
      this.overlayCtx,
      w,
      h,
      r,
      0.9,
      isDarkGlass ? DARK_GLASS_RIM_STOPS : LIGHT_GLASS_RIM_STOPS,
    );
  }

  @Builder
  private buildGlassOverlay(): void {
    Canvas(this.overlayCtx)
      .width('100%')
      .height('100%')
      .hitTestBehavior(HitTestMode.None)
      .onReady(() => {
        this.overlayReady = true;
        this.drawGlassOverlay();
      })
      .onAreaChange(() => {
        this.drawGlassOverlay();
      })
  }

  build() {
    Column() {
      this.content()
    }
    .width(this.fillWidth ? '100%' : 'auto')
    .padding({ left: this.padH, right: this.padH, top: this.padV, bottom: this.padV })
    .borderRadius(this.cornerRadius)
    .clip(true)
    .backgroundBlurStyle(
      this.frosted
        ? (this.useUltraThin ? BlurStyle.COMPONENT_ULTRA_THIN : BlurStyle.BACKGROUND_THIN)
        : BlurStyle.NONE,
      {
        colorMode: this.effectiveDark() ? ThemeColorMode.DARK : ThemeColorMode.LIGHT,
        adaptiveColor: AdaptiveColor.DEFAULT,
        scale: 1.0,
      },
    )
    .linearGradient({
      angle: 180,
      colors: this.resolvedFillColors(),
    })
    .overlay(this.buildGlassOverlay())
    .shadow({
      radius: this.elevation * 1.5,
      color: this.resolvedShadowColor(),
      offsetX: 0,
      offsetY: Math.round(this.elevation * 0.4),
    })
  }
}

// ---------------------------------------------------------------------------
// GlassIconButton & NavBackButton — 1:1 parity with Android `LiquidNavCircleButton`
// ---------------------------------------------------------------------------

/**
 * Circular Liquid Glass navigation button (`36vp` circle, 0.85vp 4-stop diagonal specular rim,
 * theme-calibrated soft shadow, tactile spring press + haptic).
 * Matches Android `LiquidNavCircleButton` (`DesignSystem.kt:480-519`).
 */
@Component
export struct GlassIconButton {
  @StorageProp('rcIsDark') @Watch('onVisualChange') isDark: boolean = false;
  @Prop symbol: Resource = RcSymbols.CLOSE;
  @Prop @Watch('onVisualChange') btnSize: number = 36;
  @Prop iconSize: number = 18;
  @Prop @Watch('onVisualChange') darkOverlay: boolean = false;
  @Prop @Watch('onVisualChange') active: boolean = false;
  @Prop frosted: boolean = false;
  @Prop enabledState: boolean = true;
  @Prop haptic: boolean = true;
  @Prop iconTint: string = '';
  @Prop accessibilityLabel: string = '';
  onTap: () => void = () => {};

  @State private pressed: boolean = false;

  private rimSettings: RenderingContextSettings = new RenderingContextSettings(true);
  private rimCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.rimSettings);
  private rimReady: boolean = false;

  private palette(): RcPalette {
    return this.darkOverlay ? DARK_PALETTE : getPalette(this.isDark);
  }

  private effectiveDark(): boolean {
    return this.darkOverlay || this.isDark;
  }

  private resolvedIconColor(): string {
    if (this.iconTint.length > 0) {
      return this.iconTint;
    }
    if (this.active) {
      return this.darkOverlay ? RC_INK.onAccent : this.palette().onPrimary;
    }
    return this.darkOverlay ? RC_INK.primary : this.palette().label;
  }

  private resolvedBgColor(): string {
    if (this.active) {
      return this.darkOverlay ? RC_INK.accent : this.palette().accent;
    }
    return this.darkOverlay ? RC_INK.fill : this.palette().navBtnBg;
  }

  private onVisualChange(): void {
    this.drawRim();
  }

  private drawRim(): void {
    if (!this.rimReady) {
      return;
    }
    const w = this.rimCtx.width;
    const h = this.rimCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    this.rimCtx.clearRect(0, 0, w, h);
    if (this.active) {
      return;
    }
    const p = this.palette();
    const stops: Array<[number, string]> = [
      [0.0, p.rimHi],
      [0.36, p.rimMid],
      [0.66, '#00FFFFFF'],
      [1.0, p.rimLo],
    ];
    drawDiagonalSpecularRim(this.rimCtx, w, h, Math.min(w, h) / 2, 0.85, stops);
  }

  @Builder
  private buildRimOverlay(): void {
    Canvas(this.rimCtx)
      .width('100%')
      .height('100%')
      .hitTestBehavior(HitTestMode.None)
      .onReady(() => {
        this.rimReady = true;
        this.drawRim();
      })
      .onAreaChange(() => {
        this.drawRim();
      })
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      SymbolGlyph(this.symbol)
        .fontSize(this.iconSize)
        .fontColor([this.resolvedIconColor()])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
    }
    .width(this.btnSize)
    .height(this.btnSize)
    .borderRadius(this.btnSize / 2)
    .clip(true)
    .backgroundColor(this.resolvedBgColor())
    .backgroundBlurStyle(
      (this.darkOverlay || this.frosted) ? BlurStyle.COMPONENT_ULTRA_THIN : BlurStyle.NONE,
      {
        colorMode: this.effectiveDark() ? ThemeColorMode.DARK : ThemeColorMode.LIGHT,
        adaptiveColor: AdaptiveColor.DEFAULT,
        scale: 0.9,
      },
    )
    .overlay(this.buildRimOverlay())
    .shadow({
      radius: this.effectiveDark() ? 12 : 10,
      color: this.effectiveDark() ? '#66000000' : '#2619233A',
      offsetX: 0,
      offsetY: this.effectiveDark() ? 3 : 2.5,
    })
    .opacity(this.enabledState ? 1.0 : 0.42)
    .scale({
      x: this.pressed && this.enabledState ? SCALE_PRESS_BUTTON : 1.0,
      y: this.pressed && this.enabledState ? SCALE_PRESS_BUTTON : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .accessibilityText(this.accessibilityLabel)
    .enabled(this.enabledState)
    .onTouch((event: TouchEvent) => {
      if (!this.enabledState) {
        return;
      }
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      if (this.enabledState) {
        if (this.haptic) {
          haptics.tap();
        }
        this.onTap();
      }
    })
  }
}

/**
 * Circular Liquid Glass top-bar back button (`<` inside frosted circle).
 * Matches Android `NavBackButton` (`DesignSystem.kt:1019-1038`) including compact 34vp/17vp variant.
 */
@Component
export struct NavBackButton {
  @Prop compact: boolean = false;
  @Prop darkOverlay: boolean = false;
  onTap: () => void = () => {};

  build() {
    GlassIconButton({
      symbol: RcSymbols.BACK,
      btnSize: this.compact ? 34 : 36,
      iconSize: this.compact ? 17 : 18,
      darkOverlay: this.darkOverlay,
      accessibilityLabel: t('common.back'),
      onTap: () => {
        this.onTap();
      },
    })
  }
}

// ---------------------------------------------------------------------------
// GlassPill
// ---------------------------------------------------------------------------

/**
 * Floating Liquid Glass pill — used for HUD badges, floating mode toggles, and compact capsule chips.
 */
@Component
export struct GlassPill {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop text: string = '';
  @Prop symbol: Resource | undefined = undefined;
  @Prop tone: PillTone = 'neutral';
  @Prop darkOverlay: boolean = false;
  @Prop interactive: boolean = false;
  @Prop haptic: boolean = true;
  @Prop pillHeight: number = 32;
  @Prop padH: number = 12;
  onTap: () => void = () => {};

  @State private pressed: boolean = false;

  private palette(): RcPalette {
    return this.darkOverlay ? DARK_PALETTE : getPalette(this.isDark);
  }

  private resolvedFill(): string {
    const p = this.palette();
    switch (this.tone) {
      case 'accent':
        return p.accent;
      case 'success':
        return p.greenTint;
      case 'warn':
        return p.warnTint;
      case 'danger':
        return p.redTint;
      default:
        return this.darkOverlay ? DARK_PALETTE.dockBg : p.dockBg;
    }
  }

  private resolvedFg(): string {
    const p = this.palette();
    switch (this.tone) {
      case 'accent':
        return p.onPrimary;
      case 'success':
        return p.greenText;
      case 'warn':
        return p.warnText;
      case 'danger':
        return p.redText;
      default:
        return this.darkOverlay ? RC_INK.primary : p.label;
    }
  }

  build() {
    Row({ space: 6 }) {
      if (this.symbol !== undefined) {
        SymbolGlyph(this.symbol)
          .fontSize(14)
          .fontColor([this.resolvedFg()])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      }
      if (this.text.length > 0) {
        Text(this.text)
          .fontSize(12)
          .fontWeight(600)
          .fontColor(this.resolvedFg())
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }
    }
    .height(this.pillHeight)
    .padding({ left: this.padH, right: this.padH })
    .alignItems(VerticalAlign.Center)
    .justifyContent(FlexAlign.Center)
    .borderRadius(RC_RADII.pill)
    .clip(true)
    .backgroundColor(this.resolvedFill())
    .backgroundBlurStyle(BlurStyle.COMPONENT_ULTRA_THIN, {
      colorMode: (this.darkOverlay || this.isDark) ? ThemeColorMode.DARK : ThemeColorMode.LIGHT,
      adaptiveColor: AdaptiveColor.DEFAULT,
      scale: 0.9,
    })
    .border({
      width: 0.9,
      color: this.tone === 'accent' ? '#00000000' : this.palette().glassRimColor,
      radius: RC_RADII.pill,
    })
    .scale({
      x: this.interactive && this.pressed ? SCALE_PRESS_PILL : 1.0,
      y: this.interactive && this.pressed ? SCALE_PRESS_PILL : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .onTouch((event: TouchEvent) => {
      if (!this.interactive) {
        return;
      }
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      if (this.interactive) {
        if (this.haptic) {
          haptics.tap();
        }
        this.onTap();
      }
    })
  }
}

// ---------------------------------------------------------------------------
// SectionCard — 1:1 parity with Android `LiquidGlassGroup` (`DesignSystem.kt:434-474`)
// ---------------------------------------------------------------------------

/**
 * Frosted Apple Liquid Glass grouped container (`22vp` radius, 1vp 4-stop diagonal specular rim,
 * soft light-mode card elevation: 8vp normal / 2vp muted, 0vp dark).
 */
@Component
export struct SectionCard {
  @StorageProp('rcIsDark') @Watch('onVisualChange') isDark: boolean = false;
  @Prop title: string = '';
  @Prop trailingText: string = '';
  @Prop footnote: string = '';
  @Prop muted: boolean = false;
  @Prop @Watch('onVisualChange') cornerRadius: number = RC_RADII.card;
  @Prop padH: number = 0;
  @Prop padV: number = 0;
  @BuilderParam content: () => void = this.defaultEmptyBuilder;

  private rimSettings: RenderingContextSettings = new RenderingContextSettings(true);
  private rimCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.rimSettings);
  private rimReady: boolean = false;

  @Builder
  private defaultEmptyBuilder(): void {
  }

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private cardElevation(): number {
    if (this.isDark) {
      return 0;
    }
    return this.muted ? 2 : 8;
  }

  private onVisualChange(): void {
    this.drawRim();
  }

  private drawRim(): void {
    if (!this.rimReady) {
      return;
    }
    const w = this.rimCtx.width;
    const h = this.rimCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    this.rimCtx.clearRect(0, 0, w, h);
    const p = this.palette();
    const stops: Array<[number, string]> = [
      [0.0, p.rimHi],
      [0.32, p.rimMid],
      [0.62, '#00FFFFFF'],
      [1.0, p.rimLo],
    ];
    drawDiagonalSpecularRim(this.rimCtx, w, h, this.cornerRadius, 1.0, stops);
  }

  @Builder
  private buildRimOverlay(): void {
    Canvas(this.rimCtx)
      .width('100%')
      .height('100%')
      .hitTestBehavior(HitTestMode.None)
      .onReady(() => {
        this.rimReady = true;
        this.drawRim();
      })
      .onAreaChange(() => {
        this.drawRim();
      })
  }

  build() {
    Column({ space: 8 }) {
      if (this.title.length > 0 || this.trailingText.length > 0) {
        Row() {
          if (this.title.length > 0) {
            Text(this.title)
              .fontSize(13)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.palette().label2)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)
          }
          if (this.trailingText.length > 0) {
            Text(this.trailingText)
              .fontSize(12)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.palette().label3)
              .maxLines(1)
          }
        }
        .width('100%')
        .padding({ left: 14, right: 14 })
      }

      Column() {
        this.content()
      }
      .width('100%')
      .padding({ left: this.padH, right: this.padH, top: this.padV, bottom: this.padV })
      .borderRadius(this.cornerRadius)
      .clip(true)
      .backgroundColor(this.muted ? this.palette().bgGroupedMuted : this.palette().bgGrouped)
      .overlay(this.buildRimOverlay())
      .shadow(
        this.cardElevation() > 0
          ? {
            radius: this.cardElevation() * 1.6,
            color: this.isDark ? '#7A000000' : '#28192644',
            offsetX: 0,
            offsetY: Math.round(this.cardElevation() * 0.4),
          }
          : {
            radius: 0,
            color: '#00000000',
            offsetX: 0,
            offsetY: 0,
          },
      )

      if (this.footnote.length > 0) {
        Text(this.footnote)
          .fontSize(12)
          .lineHeight(17)
          .fontColor(this.palette().label3)
          .width('100%')
          .padding({ left: 14, right: 14 })
      }
    }
    .width('100%')
  }
}

// ---------------------------------------------------------------------------
// LiquidGlassSheetContent — 1:1 parity with Android `DesignSystem.kt:526-621`
// ---------------------------------------------------------------------------

/**
 * Floating Liquid Glass sheet surface (`30vp` radius, `maxWidth: 500vp`, top grabber pill,
 * 18sp Bold header + 30vp circular close button, 1vp diagonal specular rim, backdrop blur when `!darkOverlay`).
 */
@Component
export struct LiquidGlassSheetContent {
  @StorageProp('rcIsDark') @Watch('onVisualChange') isDark: boolean = false;
  @Prop title: string = '';
  @Prop @Watch('onVisualChange') darkOverlay: boolean = false;
  @Prop @Watch('onVisualChange') cornerRadius: number = RC_RADII.sheet;
  onDismiss: () => void = () => {};
  @BuilderParam content: () => void = this.defaultEmptyBuilder;

  @State private closePressed: boolean = false;

  private rimSettings: RenderingContextSettings = new RenderingContextSettings(true);
  private rimCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.rimSettings);
  private rimReady: boolean = false;

  @Builder
  private defaultEmptyBuilder(): void {
  }

  private palette(): RcPalette {
    return this.darkOverlay ? DARK_PALETTE : getPalette(this.isDark);
  }

  private onVisualChange(): void {
    this.drawRim();
  }

  private drawRim(): void {
    if (!this.rimReady) {
      return;
    }
    const w = this.rimCtx.width;
    const h = this.rimCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    this.rimCtx.clearRect(0, 0, w, h);
    const p = this.palette();
    const stops: Array<[number, string]> = [
      [0.0, p.rimHi],
      [0.35, p.rimMid],
      [0.65, '#00FFFFFF'],
      [1.0, p.rimLo],
    ];
    drawDiagonalSpecularRim(this.rimCtx, w, h, this.cornerRadius, 1.0, stops);
  }

  @Builder
  private buildRimOverlay(): void {
    Canvas(this.rimCtx)
      .width('100%')
      .height('100%')
      .hitTestBehavior(HitTestMode.None)
      .onReady(() => {
        this.rimReady = true;
        this.drawRim();
      })
      .onAreaChange(() => {
        this.drawRim();
      })
  }

  build() {
    Column({ space: 12 }) {
      // Top grabber pill (36vp x 4.5vp, radius 3vp, bottom spacing 2vp)
      Row() {
        Column()
          .width(36)
          .height(4.5)
          .borderRadius(3)
          .backgroundColor(this.palette().label3)
          .opacity(0.55)
      }
      .width('100%')
      .justifyContent(FlexAlign.Center)
      .padding({ bottom: 2 })

      // Header row: title + 30vp circular close button
      Row({ space: 12 }) {
        Text(this.title)
          .fontSize(18)
          .fontWeight(FontWeight.Bold)
          .letterSpacing(-0.2)
          .fontColor(this.palette().label)
          .maxLines(2)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)

        Stack({ alignContent: Alignment.Center }) {
          SymbolGlyph(RcSymbols.CLOSE)
            .fontSize(15)
            .fontColor([this.palette().label2])
            .renderingStrategy(SymbolRenderingStrategy.SINGLE)
        }
        .width(30)
        .height(30)
        .borderRadius(15)
        .clip(true)
        .backgroundColor(this.palette().bgField)
        .scale({
          x: this.closePressed ? SCALE_PRESS_BUTTON : 1.0,
          y: this.closePressed ? SCALE_PRESS_BUTTON : 1.0,
        })
        .animation(MotionParams.liquidPress(this.closePressed))
        .accessibilityText(t('common.close'))
        .onTouch((event: TouchEvent) => {
          if (event.type === TouchType.Down) {
            this.closePressed = true;
          } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
            this.closePressed = false;
          }
        })
        .onClick(() => {
          haptics.tap();
          this.onDismiss();
        })
      }
      .width('100%')
      .alignItems(VerticalAlign.Center)

      this.content()
    }
    .width('100%')
    .constraintSize({ maxWidth: 500 })
    .padding(18)
    .borderRadius(this.cornerRadius)
    .clip(true)
    .backgroundBlurStyle(
      this.darkOverlay ? BlurStyle.NONE : BlurStyle.BACKGROUND_THIN,
      {
        colorMode: (this.darkOverlay || this.isDark) ? ThemeColorMode.DARK : ThemeColorMode.LIGHT,
        adaptiveColor: AdaptiveColor.DEFAULT,
        scale: 1.0,
      },
    )
    .backgroundColor(this.palette().sheetBg)
    .overlay(this.buildRimOverlay())
    .shadow({
      radius: 36,
      color: '#5A000000',
      offsetX: 0,
      offsetY: 10,
    })
    .onClick(() => {
      // Absorb taps inside sheet so backdrop dismiss does not fire.
    })
  }
}

// ---------------------------------------------------------------------------
// LiquidIconTile & DeviceFormIcon — 1:1 parity with Android `DesignSystem.kt:774-1013`
// ---------------------------------------------------------------------------

/**
 * Monochrome Apple Liquid Glass icon tile (`40vp`, `11vp` radius, `iconTileTop`/`iconTileBottom`
 * gradient + 0.6vp vertical specular border).
 */
@Component
export struct LiquidIconTile {
  @StorageProp('rcIsDark') @Watch('onVisualChange') isDark: boolean = false;
  @Prop symbol: Resource = RcSymbols.DISPLAY;
  @Prop tint: string = '';
  @Prop containerTint: string = '';
  @Prop @Watch('onVisualChange') tileSize: number = 40;
  @Prop @Watch('onVisualChange') cornerRadius: number = RC_RADII.tile;

  private rimSettings: RenderingContextSettings = new RenderingContextSettings(true);
  private rimCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.rimSettings);
  private rimReady: boolean = false;

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private onVisualChange(): void {
    this.drawRim();
  }

  private drawRim(): void {
    if (!this.rimReady) {
      return;
    }
    const w = this.rimCtx.width;
    const h = this.rimCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    this.rimCtx.clearRect(0, 0, w, h);
    const p = this.palette();
    drawVerticalTileRim(this.rimCtx, w, h, this.cornerRadius, 0.6, p.iconTileRim, p.iconTileRing);
  }

  @Builder
  private buildRimOverlay(): void {
    Canvas(this.rimCtx)
      .width('100%')
      .height('100%')
      .hitTestBehavior(HitTestMode.None)
      .onReady(() => {
        this.rimReady = true;
        this.drawRim();
      })
      .onAreaChange(() => {
        this.drawRim();
      })
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      SymbolGlyph(this.symbol)
        .fontSize(Math.round(this.tileSize * 0.52))
        .fontColor([this.tint.length > 0 ? this.tint : this.palette().label])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
    }
    .width(this.tileSize)
    .height(this.tileSize)
    .borderRadius(this.cornerRadius)
    .clip(true)
    .backgroundColor(this.containerTint.length > 0 ? this.containerTint : '#00000000')
    .linearGradient(
      this.containerTint.length > 0
        ? { angle: 180, colors: [[this.containerTint, 0.0], [this.containerTint, 1.0]] }
        : {
          angle: 180,
          colors: [
            [this.palette().iconTileTop, 0.0],
            [this.palette().iconTileBottom, 1.0],
          ],
        },
    )
    .overlay(this.buildRimOverlay())
  }
}

/**
 * Monochrome Apple Liquid Glass device hardware tile (`40vp`, `11vp` radius) supporting
 * all 4 protocol forms (`desktop`, `laptop`, `phone`, `tablet`), asking amber gradient,
 * and bottom-end trust checkmark cutout badge (`已记住`).
 */
@Component
export struct DeviceFormIcon {
  @StorageProp('rcIsDark') @Watch('onVisualChange') isDark: boolean = false;
  @Prop @Watch('onVisualChange') form: string = 'desktop';
  @Prop @Watch('onVisualChange') offline: boolean = false;
  @Prop @Watch('onVisualChange') asking: boolean = false;
  @Prop @Watch('onVisualChange') remembered: boolean = false;

  private iconSettings: RenderingContextSettings = new RenderingContextSettings(true);
  private iconCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.iconSettings);
  private iconReady: boolean = false;

  private rimSettings: RenderingContextSettings = new RenderingContextSettings(true);
  private rimCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.rimSettings);
  private rimReady: boolean = false;

  private checkSettings: RenderingContextSettings = new RenderingContextSettings(true);
  private checkCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.checkSettings);
  private checkReady: boolean = false;

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private showTrust(): boolean {
    return this.remembered && !this.offline && !this.asking;
  }

  private onVisualChange(): void {
    this.drawVectorIcon();
    this.drawTileRim();
    this.drawTrustCheck();
  }

  private drawTileRim(): void {
    if (!this.rimReady) {
      return;
    }
    const w = this.rimCtx.width;
    const h = this.rimCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    this.rimCtx.clearRect(0, 0, w, h);
    if (this.asking || this.offline) {
      return;
    }
    const p = this.palette();
    drawVerticalTileRim(this.rimCtx, w, h, RC_RADII.tile, 0.6, p.iconTileRim, p.iconTileRing);
  }

  private drawVectorIcon(): void {
    if (!this.iconReady) {
      return;
    }
    const w = this.iconCtx.width;
    const h = this.iconCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const ctx = this.iconCtx;
    ctx.clearRect(0, 0, w, h);

    const p = this.palette();
    const tintArgb = this.asking ? '#FFFFFFFF' : (this.offline ? p.label2 : p.label);
    const strokeCss = argbToCssRgba(tintArgb, 1.0);
    const fillCss = argbToCssRgba(tintArgb, this.asking ? 0.16 : 0.10);
    const u = Math.min(w, h) / 24;

    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    ctx.strokeStyle = strokeCss;
    ctx.fillStyle = fillCss;
    ctx.lineWidth = 1.65 * u;

    const kind = this.form.toLowerCase();
    if (kind === 'laptop') {
      traceRoundedRect(ctx, 4.5 * u, 5 * u, 15 * u, 10.5 * u, 1.8 * u);
      ctx.fill();
      ctx.stroke();
      ctx.beginPath();
      ctx.lineWidth = 2.05 * u;
      ctx.moveTo(2.5 * u, 18.2 * u);
      ctx.lineTo(21.5 * u, 18.2 * u);
      ctx.stroke();
    } else if (kind === 'phone') {
      traceRoundedRect(ctx, 7 * u, 2.5 * u, 10 * u, 19 * u, 2.4 * u);
      ctx.fill();
      ctx.stroke();
      ctx.beginPath();
      ctx.lineWidth = 1.6 * u;
      ctx.moveTo(10.2 * u, 18.4 * u);
      ctx.lineTo(13.8 * u, 18.4 * u);
      ctx.stroke();
    } else if (kind === 'tablet') {
      traceRoundedRect(ctx, 3.5 * u, 5 * u, 17 * u, 14 * u, 2.4 * u);
      ctx.fill();
      ctx.stroke();
      ctx.beginPath();
      ctx.lineWidth = 1.6 * u;
      ctx.moveTo(10 * u, 16.4 * u);
      ctx.lineTo(14 * u, 16.4 * u);
      ctx.stroke();
    } else {
      // Desktop monitor
      traceRoundedRect(ctx, 3 * u, 4 * u, 18 * u, 12.5 * u, 2.4 * u);
      ctx.fill();
      ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(12 * u, 16.5 * u);
      ctx.lineTo(12 * u, 20 * u);
      ctx.moveTo(9 * u, 20 * u);
      ctx.lineTo(15 * u, 20 * u);
      ctx.stroke();
    }
  }

  private drawTrustCheck(): void {
    if (!this.checkReady) {
      return;
    }
    const w = this.checkCtx.width;
    const h = this.checkCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const ctx = this.checkCtx;
    ctx.clearRect(0, 0, w, h);
    const u = Math.min(w, h) / 12;
    ctx.beginPath();
    ctx.moveTo(2.4 * u, 6.3 * u);
    ctx.lineTo(4.8 * u, 8.7 * u);
    ctx.lineTo(9.6 * u, 3.6 * u);
    ctx.strokeStyle = argbToCssRgba(this.palette().trustFg);
    ctx.lineWidth = 2.4 * u;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    ctx.stroke();
  }

  @Builder
  private buildRimOverlay(): void {
    Canvas(this.rimCtx)
      .width('100%')
      .height('100%')
      .hitTestBehavior(HitTestMode.None)
      .onReady(() => {
        this.rimReady = true;
        this.drawTileRim();
      })
      .onAreaChange(() => {
        this.drawTileRim();
      })
  }

  build() {
    Stack({ alignContent: Alignment.BottomEnd }) {
      Stack({ alignContent: Alignment.Center }) {
        Canvas(this.iconCtx)
          .width(22)
          .height(22)
          .hitTestBehavior(HitTestMode.None)
          .onReady(() => {
            this.iconReady = true;
            this.drawVectorIcon();
          })
          .onAreaChange(() => {
            this.drawVectorIcon();
          })
      }
      .width(40)
      .height(40)
      .borderRadius(RC_RADII.tile)
      .clip(true)
      .backgroundColor(this.offline && !this.asking ? this.palette().iconTileOff : '#00000000')
      .linearGradient(
        this.asking
          ? {
            angle: 135,
            colors: [
              ['#FFFFD166', 0.0],
              ['#FFFF9F0A', 1.0],
            ],
          }
          : (this.offline
            ? {
              angle: 180,
              colors: [
                [this.palette().iconTileOff, 0.0],
                [this.palette().iconTileOff, 1.0],
              ],
            }
            : {
              angle: 180,
              colors: [
                [this.palette().iconTileTop, 0.0],
                [this.palette().iconTileBottom, 1.0],
              ],
            }),
      )
      .overlay(this.buildRimOverlay())

      if (this.showTrust()) {
        Stack({ alignContent: Alignment.Center }) {
          Stack({ alignContent: Alignment.Center }) {
            Canvas(this.checkCtx)
              .width(8.5)
              .height(8.5)
              .hitTestBehavior(HitTestMode.None)
              .onReady(() => {
                this.checkReady = true;
                this.drawTrustCheck();
              })
              .onAreaChange(() => {
                this.drawTrustCheck();
              })
          }
          .width('100%')
          .height('100%')
          .borderRadius(999)
          .backgroundColor(this.palette().trustBg)
        }
        .width(16)
        .height(16)
        .padding(1.6)
        .borderRadius(999)
        .backgroundColor(this.palette().trustCut)
        .offset({ x: 3.5, y: 3.5 })
      }
    }
    .width(40)
    .height(40)
    .clip(false)
  }
}

// ---------------------------------------------------------------------------
// AmbientHalo & SubtleGlassRing — 1:1 parity with Android `DesignSystem.kt:180-350, 1139-1173`
// ---------------------------------------------------------------------------

/**
 * Apple Intelligence / visionOS rotating 5-color sweep halo drawn outside a rounded frame.
 * Rotates 360deg every 7000ms at ~30fps, with 4 layered soft outer strokes + crisp 1.5vp edge ring.
 */
@Component
export struct AmbientHalo {
  @Prop @Watch('onGeometryChange') targetX: number = 0;
  @Prop @Watch('onGeometryChange') targetY: number = 0;
  @Prop @Watch('onGeometryChange') targetW: number = 0;
  @Prop @Watch('onGeometryChange') targetH: number = 0;
  @Prop @Watch('onGeometryChange') cornerRadius: number = 14;
  @Prop @Watch('onGeometryChange') haloReach: number = 170;
  @Prop @Watch('onVisualChange') isDark: boolean = false;
  @Prop @Watch('onActiveChange') active: boolean = true;
  @StorageProp('rcPageVisible') @Watch('onActiveChange') pageVisible: boolean = true;

  private settings: RenderingContextSettings = new RenderingContextSettings(true);
  private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.settings);
  private ready: boolean = false;
  private timerId: number = -1;
  private startMs: number = 0;
  private angleFrac: number = 0;
  private maskBitmap: ImageBitmap | undefined = undefined;
  private maskKey: string = '';

  private isRunning(): boolean {
    return this.active && this.pageVisible;
  }

  private hasValidTarget(w: number, h: number): boolean {
    if (this.targetW > 0 && this.targetH > 0) {
      return true;
    }
    return this.targetW === 0 && this.targetH === 0 && w > 0 && h > 0;
  }

  private resolveTargetRect(w: number, h: number): Array<number> {
    if (this.targetW > 0 && this.targetH > 0) {
      return [this.targetX, this.targetY, this.targetW, this.targetH];
    }
    if (this.targetW === 0 && this.targetH === 0) {
      const pad = Math.min(this.haloReach, Math.min(w, h) * 0.45);
      return [pad, pad, Math.max(0, w - pad * 2), Math.max(0, h - pad * 2)];
    }
    return [0, 0, 0, 0];
  }

  private releaseMask(): void {
    if (this.maskBitmap !== undefined) {
      try {
        this.maskBitmap.close();
      } catch {
        // Ignore ImageBitmap close errors.
      }
      this.maskBitmap = undefined;
    }
    this.maskKey = '';
  }

  private ensureMask(
    fw: number,
    fh: number,
    cr: number,
  ): ImageBitmap | undefined {
    const pad = this.haloReach;
    const key = `${Math.round(fw)}:${Math.round(fh)}:${Math.round(cr)}:${Math.round(pad)}:${this.isDark ? 1 : 0}`;
    if (this.maskBitmap !== undefined && this.maskKey === key) {
      return this.maskBitmap;
    }

    const maskW = Math.max(1, Math.ceil((fw + 2 * pad) * HALO_MASK_SCALE));
    const maskH = Math.max(1, Math.ceil((fh + 2 * pad) * HALO_MASK_SCALE));
    try {
      const offscreen = new OffscreenCanvas(maskW, maskH);
      const octx = offscreen.getContext('2d', this.settings);
      octx.clearRect(0, 0, maskW, maskH);
      octx.strokeStyle = '#FFFFFFFF';
      octx.shadowColor = '#FFFFFFFF';
      octx.shadowOffsetX = 0;
      octx.shadowOffsetY = 0;

      const sPad = pad * HALO_MASK_SCALE;
      const sfw = fw * HALO_MASK_SCALE;
      const sfh = fh * HALO_MASK_SCALE;
      const scr = cr * HALO_MASK_SCALE;

      for (let i = 0; i < HALO_STROKES.length; i++) {
        const spec = HALO_STROKES[i];
        octx.lineWidth = spec.stroke * HALO_MASK_SCALE;
        octx.shadowBlur = spec.blur * HALO_MASK_SCALE;
        octx.globalAlpha = spec.alpha;
        traceRoundedRectOffscreen(octx, sPad, sPad, sfw, sfh, scr);
        octx.stroke();
      }

      const nextMask = offscreen.transferToImageBitmap();
      this.releaseMask();
      this.maskBitmap = nextMask;
      this.maskKey = key;
      return nextMask;
    } catch {
      return this.maskBitmap;
    }
  }

  private onActiveChange(): void {
    if (this.isRunning()) {
      this.drawHaloFrame();
      this.startLoop();
    } else {
      this.stopLoop();
    }
  }

  private onGeometryChange(): void {
    this.drawHaloFrame();
    if (this.isRunning()) {
      this.startLoop();
    }
  }

  private onVisualChange(): void {
    this.drawHaloFrame();
  }

  private startLoop(): void {
    if (this.timerId >= 0 || !this.isRunning() || !this.ready) {
      return;
    }
    const w = this.ctx.width;
    const h = this.ctx.height;
    if (!this.hasValidTarget(w, h)) {
      return;
    }
    this.startMs = Date.now() - Math.round(this.angleFrac * HALO_TURN_MS);
    this.timerId = setInterval(() => {
      if (!this.isRunning()) {
        this.stopLoop();
        return;
      }
      const cw = this.ctx.width;
      const ch = this.ctx.height;
      if (!this.hasValidTarget(cw, ch)) {
        return;
      }
      const elapsed = Date.now() - this.startMs;
      this.angleFrac = ((elapsed % HALO_TURN_MS) / HALO_TURN_MS);
      this.drawHaloFrame();
    }, HALO_FRAME_MS);
  }

  private stopLoop(): void {
    if (this.timerId >= 0) {
      clearInterval(this.timerId);
      this.timerId = -1;
    }
  }

  aboutToDisappear(): void {
    this.stopLoop();
    this.releaseMask();
  }

  private drawHaloFrame(): void {
    if (!this.ready) {
      return;
    }
    const w = this.ctx.width;
    const h = this.ctx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const ctx = this.ctx;
    const rect = this.resolveTargetRect(w, h);
    const fx = rect[0];
    const fy = rect[1];
    const fw = rect[2];
    const fh = rect[3];
    if (fw <= 0 || fh <= 0) {
      ctx.clearRect(0, 0, w, h);
      return;
    }

    const cr = Math.max(0, Math.min(this.cornerRadius, Math.min(fw, fh) / 2));
    const pad = this.haloReach;
    const mask = this.ensureMask(fw, fh, cr);
    if (mask === undefined) {
      return;
    }

    const cx = fw * 0.5;
    const cy = fh * 0.5;
    const angleRad = this.angleFrac * Math.PI * 2;
    const grad = ctx.createConicGradient(angleRad, cx, cy);
    grad.addColorStop(0.0, '#5AC8FA');
    grad.addColorStop(0.2, '#0A84FF');
    grad.addColorStop(0.4, '#BF5AF2');
    grad.addColorStop(0.6, '#FF375F');
    grad.addColorStop(0.8, '#FF9F0A');
    grad.addColorStop(1.0, '#5AC8FA');

    // a) Clear canvas
    ctx.clearRect(0, 0, w, h);

    ctx.save();
    ctx.translate(fx, fy);

    // b) Fill halo bounding box with rotating conic gradient in frame-local space
    ctx.globalCompositeOperation = 'source-over';
    ctx.globalAlpha = 1.0;
    ctx.fillStyle = grad;
    ctx.fillRect(-pad, -pad, fw + 2 * pad, fh + 2 * pad);

    // c) Composite pre-baked frame-local offscreen alpha mask
    ctx.globalCompositeOperation = 'destination-in';
    ctx.globalAlpha = this.isDark ? 0.58 : 0.42;
    ctx.drawImage(mask, -pad, -pad, fw + 2 * pad, fh + 2 * pad);

    // d) Cut out the inner rounded rect so live video/content stays untouched
    ctx.globalCompositeOperation = 'destination-out';
    ctx.globalAlpha = 1.0;
    ctx.fillStyle = '#FFFFFFFF';
    traceRoundedRect(ctx, 0, 0, fw, fh, cr);
    ctx.fill();

    // e) Stroke crisp 1.5vp luminous outer edge ring
    ctx.globalCompositeOperation = 'source-over';
    ctx.globalAlpha = this.isDark ? 0.74 : 0.58;
    ctx.strokeStyle = grad;
    ctx.lineWidth = 1.5;
    const ringOut = 0.8;
    traceRoundedRect(ctx, -ringOut, -ringOut, fw + ringOut * 2, fh + ringOut * 2, cr + ringOut);
    ctx.stroke();
    ctx.restore();
  }

  build() {
    Canvas(this.ctx)
      .width('100%')
      .height('100%')
      .hitTestBehavior(HitTestMode.None)
      .onReady(() => {
        this.ready = true;
        this.maskKey = '';
        this.releaseMask();
        this.drawHaloFrame();
        this.startLoop();
      })
      .onAreaChange(() => {
        this.maskKey = '';
        this.releaseMask();
        this.drawHaloFrame();
        if (this.isRunning()) {
          this.startLoop();
        }
      })
  }
}

/**
 * Subtle neutral ripple ring for connecting / loading states (`58vp`, 1900ms FastOutSlowIn pulse).
 * Matches Android `SubtleGlassRing` (`DesignSystem.kt:1139-1173`).
 */
@Component
export struct SubtleGlassRing {
  @Prop ringSize: number = 58;
  @Prop lightSurface: boolean = false;
  @BuilderParam center: () => void = this.defaultEmptyBuilder;

  private settings: RenderingContextSettings = new RenderingContextSettings(true);
  private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.settings);
  private ready: boolean = false;
  private timerId: number = -1;
  private startMs: number = 0;

  @Builder
  private defaultEmptyBuilder(): void {
  }

  private startLoop(): void {
    if (this.timerId >= 0) {
      return;
    }
    this.startMs = Date.now();
    this.timerId = setInterval(() => {
      this.drawRing();
    }, 33);
  }

  private stopLoop(): void {
    if (this.timerId >= 0) {
      clearInterval(this.timerId);
      this.timerId = -1;
    }
  }

  aboutToDisappear(): void {
    this.stopLoop();
  }

  private drawRing(): void {
    if (!this.ready) {
      return;
    }
    const w = this.ctx.width;
    const h = this.ctx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const ctx = this.ctx;
    ctx.clearRect(0, 0, w, h);

    const rawT = ((Date.now() - this.startMs) % 1900) / 1900;
    const p = fastOutSlowIn(rawT);
    const cx = w / 2;
    const cy = h / 2;
    const baseR = Math.min(w, h) * 0.42;
    const r = baseR * (1 + 0.48 * p);

    const bgHex = this.lightSurface ? '#C2FFFFFF' : '#12FFFFFF';
    const lineHex = this.lightSurface ? '#140F172A' : '#29FFFFFF';
    const pulseHex = this.lightSurface ? '#290F172A' : '#47FFFFFF';

    ctx.beginPath();
    ctx.arc(cx, cy, baseR, 0, Math.PI * 2);
    ctx.fillStyle = argbToCssRgba(bgHex);
    ctx.fill();

    ctx.beginPath();
    ctx.arc(cx, cy, baseR, 0, Math.PI * 2);
    ctx.strokeStyle = argbToCssRgba(lineHex);
    ctx.lineWidth = 1;
    ctx.stroke();

    ctx.beginPath();
    ctx.arc(cx, cy, r, 0, Math.PI * 2);
    ctx.strokeStyle = argbToCssRgba(pulseHex, Math.max(0, 1 - p));
    ctx.lineWidth = 1;
    ctx.stroke();
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Canvas(this.ctx)
        .width('100%')
        .height('100%')
        .hitTestBehavior(HitTestMode.None)
        .onReady(() => {
          this.ready = true;
          this.drawRing();
          this.startLoop();
        })
        .onAreaChange(() => {
          this.drawRing();
        })

      this.center()
    }
    .width(this.ringSize)
    .height(this.ringSize)
    .clip(false)
  }
}

// ---------------------------------------------------------------------------
// StatusDot & StatusBadge — 1:1 parity with Android `DesignSystem.kt:1105-1133`
// ---------------------------------------------------------------------------

/**
 * Quiet Apple status indicator dot (`6.5vp`) with infinite 1500ms FastOutSlowIn breathing
 * between alpha 0.45 and 1.0.
 */
@Component
export struct StatusDot {
  @Prop color: string = '#FF30D158';
  @Prop @Watch('onBreathingChanged') breathing: boolean = false;
  @Prop dotSize: number = 6.5;

  @State private dotOpacity: number = 1.0;
  private mounted: boolean = false;
  private startTimer: number = -1;

  private clearStartTimer(): void {
    if (this.startTimer >= 0) {
      clearTimeout(this.startTimer);
      this.startTimer = -1;
    }
  }

  private applyBreathingAnimation(): void {
    this.clearStartTimer();
    if (!this.mounted) {
      return;
    }
    if (this.breathing) {
      this.dotOpacity = 1.0;
      this.startTimer = setTimeout(() => {
        this.startTimer = -1;
        if (!this.mounted || !this.breathing) {
          return;
        }
        try {
          this.getUIContext().animateTo(
            {
              duration: 1500,
              curve: Curve.FastOutSlowIn,
              iterations: -1,
              playMode: PlayMode.Alternate,
            },
            () => {
              this.dotOpacity = 0.45;
            },
          );
        } catch {
          this.dotOpacity = 1.0;
        }
      }, 16);
    } else {
      try {
        this.getUIContext().animateTo(
          {
            duration: 120,
            curve: Curve.EaseOut,
            iterations: 1,
          },
          () => {
            this.dotOpacity = 1.0;
          },
        );
      } catch {
        this.dotOpacity = 1.0;
      }
    }
  }

  private onBreathingChanged(): void {
    this.applyBreathingAnimation();
  }

  aboutToDisappear(): void {
    this.mounted = false;
    this.clearStartTimer();
  }

  build() {
    Circle({ width: this.dotSize, height: this.dotSize })
      .fill(this.color)
      .opacity(this.dotOpacity)
      .onAppear(() => {
        this.mounted = true;
        this.applyBreathingAnimation();
      })
  }
}

/**
 * Compact semantic status badge with quiet Apple status dot and optional SymbolGlyph.
 */
@Component
export struct StatusBadge {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop text: string = '';
  @Prop tone: BadgeTone = 'neutral';
  @Prop breathing: boolean = false;
  @Prop compact: boolean = false;
  @Prop showDot: boolean = true;
  @Prop symbol: Resource | undefined = undefined;
  @Prop darkOverlay: boolean = false;

  private palette(): RcPalette {
    return this.darkOverlay ? DARK_PALETTE : getPalette(this.isDark);
  }

  private dotColor(): string {
    const p = this.palette();
    switch (this.tone) {
      case 'online':
      case 'direct':
        return p.green;
      case 'relay':
      case 'warn':
        return p.warn;
      case 'danger':
        return p.red;
      case 'offline':
        return p.label3;
      default:
        return p.label2;
    }
  }

  private textColor(): string {
    const p = this.palette();
    switch (this.tone) {
      case 'online':
      case 'direct':
        return p.greenText;
      case 'relay':
      case 'warn':
        return p.warnText;
      case 'danger':
        return p.redText;
      case 'offline':
        return p.label3;
      default:
        return p.label2;
    }
  }

  private badgeBg(): string {
    const p = this.palette();
    switch (this.tone) {
      case 'online':
      case 'direct':
        return p.greenTint;
      case 'relay':
      case 'warn':
        return p.warnTint;
      case 'danger':
        return p.redTint;
      default:
        return p.bgField;
    }
  }

  build() {
    Row({ space: 5 }) {
      if (this.showDot) {
        StatusDot({
          color: this.dotColor(),
          breathing: this.breathing,
          dotSize: 6.5,
        })
      }
      if (this.symbol !== undefined) {
        SymbolGlyph(this.symbol)
          .fontSize(this.compact ? 11 : 12)
          .fontColor([this.textColor()])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      }
      if (this.text.length > 0) {
        Text(this.text)
          .fontSize(this.compact ? 11 : 12)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.textColor())
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }
    }
    .padding({
      left: this.compact ? 7 : 9,
      right: this.compact ? 7 : 9,
      top: this.compact ? 3 : 4,
      bottom: this.compact ? 3 : 4,
    })
    .alignItems(VerticalAlign.Center)
    .borderRadius(RC_RADII.pill)
    .backgroundColor(this.badgeBg())
  }
}

// ---------------------------------------------------------------------------
// HairlineDivider — inset via wrapper padding (no horizontal overflow)
// ---------------------------------------------------------------------------

/**
 * Hairline separator inside Apple Inset Grouped Lists (`0.5vp`).
 */
@Component
export struct HairlineDivider {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop insetStart: number = 0;
  @Prop insetEnd: number = 0;
  @Prop darkOverlay: boolean = false;

  build() {
    Column() {
      Row()
        .width('100%')
        .height(0.5)
        .backgroundColor(this.darkOverlay ? RC_INK.hairline : getPalette(this.isDark).separator)
    }
    .width('100%')
    .padding({ left: this.insetStart, right: this.insetEnd })
  }
}

// ---------------------------------------------------------------------------
// ActionPillButton & SheetActionButton — 1:1 parity with Android `DesignSystem.kt:627-767`
// ---------------------------------------------------------------------------

/**
 * Compact inline capsule action button matching Android `LiquidRowPillButton`
 * (`32vp` visual height, `>= 44vp` vertical touch target via responseRegion, SemiBold `600`, haptic).
 */
@Component
export struct ActionPillButton {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop text: string = '';
  @Prop btnStyle: ActionButtonStyle = 'secondary';
  @Prop enabledState: boolean = true;
  @Prop darkOverlay: boolean = false;
  @Prop haptic: boolean = true;
  onTap: () => void = () => {};

  @State private pressed: boolean = false;

  private palette(): RcPalette {
    return this.darkOverlay ? DARK_PALETTE : getPalette(this.isDark);
  }

  private fgColor(): string {
    const p = this.palette();
    if (this.btnStyle === 'primary') {
      return p.onPrimary;
    }
    if (this.btnStyle === 'danger') {
      return p.redText;
    }
    return p.label;
  }

  build() {
    Row() {
      Text(this.text)
        .fontSize(12)
        .fontWeight(600)
        .fontColor(this.fgColor())
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
    }
    .height(32)
    .padding({ left: 14, right: 14 })
    .alignItems(VerticalAlign.Center)
    .justifyContent(FlexAlign.Center)
    .borderRadius(RC_RADII.pill)
    .clip(true)
    .linearGradient({
      angle: 180,
      colors: this.btnStyle === 'primary'
        ? [
          [this.palette().primaryTop, 0.0],
          [this.palette().primaryBottom, 1.0],
        ]
        : (this.btnStyle === 'danger'
          ? [
            [this.palette().redTint, 0.0],
            [this.palette().redTint, 1.0],
          ]
          : [
            [this.palette().bgField, 0.0],
            [this.palette().bgField, 1.0],
          ]),
    })
    .opacity(this.enabledState ? 1.0 : 0.45)
    .scale({
      x: this.pressed && this.enabledState ? SCALE_PRESS_PILL : 1.0,
      y: this.pressed && this.enabledState ? SCALE_PRESS_PILL : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .responseRegion({ x: 0, y: -6, width: '100%', height: 44 })
    .enabled(this.enabledState)
    .onTouch((event: TouchEvent) => {
      if (!this.enabledState) {
        return;
      }
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      if (this.enabledState) {
        if (this.haptic) {
          haptics.tap();
        }
        this.onTap();
      }
    })
  }
}

/**
 * Sheet action button (`46vp` height, `15vp` radius, SemiBold `600`, `18vp` busy spinner, haptic)
 * matching Android `LiquidSheetButton`. Width defaults to `'100%'` and can be customized via `btnWidth`.
 */
@Component
export struct SheetActionButton {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop text: string = '';
  @Prop primary: boolean = true;
  @Prop enabledState: boolean = true;
  @Prop busy: boolean = false;
  @Prop darkOverlay: boolean = false;
  @Prop haptic: boolean = true;
  @Prop btnWidth: Length = '100%';
  onTap: () => void = () => {};

  @State private pressed: boolean = false;

  private palette(): RcPalette {
    return this.darkOverlay ? DARK_PALETTE : getPalette(this.isDark);
  }

  private interactive(): boolean {
    return this.enabledState && !this.busy;
  }

  build() {
    Row() {
      if (this.busy) {
        LoadingProgress()
          .width(18)
          .height(18)
          .color(this.primary ? this.palette().onPrimary : this.palette().label)
      } else {
        Text(this.text)
          .fontSize(15)
          .fontWeight(600)
          .fontColor(this.primary ? this.palette().onPrimary : this.palette().label)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }
    }
    .width(this.btnWidth)
    .height(46)
    .padding({ left: 14, right: 14 })
    .alignItems(VerticalAlign.Center)
    .justifyContent(FlexAlign.Center)
    .borderRadius(RC_RADII.button)
    .clip(true)
    .linearGradient({
      angle: 180,
      colors: this.primary
        ? [
          [this.palette().primaryTop, 0.0],
          [this.palette().primaryBottom, 1.0],
        ]
        : [
          [this.palette().bgField, 0.0],
          [this.palette().bgField, 1.0],
        ],
    })
    .opacity(this.busy ? 0.65 : (this.enabledState ? 1.0 : 0.45))
    .scale({
      x: this.pressed && this.interactive() ? SCALE_PRESS_SHEET_BUTTON : 1.0,
      y: this.pressed && this.interactive() ? SCALE_PRESS_SHEET_BUTTON : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .enabled(this.interactive())
    .onTouch((event: TouchEvent) => {
      if (!this.interactive()) {
        return;
      }
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      if (this.interactive()) {
        if (this.haptic) {
          haptics.tap();
        }
        this.onTap();
      }
    })
  }
}

// ---------------------------------------------------------------------------
// RcSwitch — 1:1 parity with Android `DesignSystem.kt:1219-1305`
// ---------------------------------------------------------------------------

/**
 * Apple Liquid Glass custom switch with press-to-stretch thumb and `>= 44vp` vertical touch target:
 * - `darkOverlay = true`: `46vp x 26vp` translucent track (`#66FFFFFF` / `#24FFFFFF`, `0.65vp` border),
 *   `22vp` white thumb stretching to `27vp` on press, `3vp` shadow.
 * - `darkOverlay = false`: `44vp x 26vp` iOS track (`c.green` / `c.segTrack`, no border),
 *   `22vp` white thumb stretching to `26vp` on press, `2vp` shadow.
 */
@Component
export struct RcSwitch {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop checked: boolean = false;
  @Prop darkOverlay: boolean = true;
  @Prop enabledState: boolean = true;
  onCheckedChange: (checked: boolean) => void = () => {};

  @State private pressed: boolean = false;

  private trackWidth(): number {
    return this.darkOverlay ? 46 : 44;
  }

  private knobWidth(): number {
    if (this.pressed && this.enabledState) {
      return this.darkOverlay ? 27 : 26;
    }
    return 22;
  }

  private knobOffsetX(): number {
    if (!this.checked) {
      return 0;
    }
    return Math.max(0, this.trackWidth() - 4 - this.knobWidth());
  }

  private trackColor(): string {
    if (this.darkOverlay) {
      return this.checked ? '#66FFFFFF' : '#24FFFFFF';
    }
    const p = getPalette(this.isDark);
    return this.checked ? p.green : p.segTrack;
  }

  private thumbShadowColor(): string {
    return this.darkOverlay ? '#47000000' : getPalette(this.isDark).segThumbShadow;
  }

  build() {
    Stack({ alignContent: Alignment.Start }) {
      Row()
        .width(this.knobWidth())
        .height(22)
        .borderRadius(11)
        .backgroundColor('#FFFFFFFF')
        .translate({ x: this.knobOffsetX() })
        .shadow({
          radius: this.darkOverlay ? 6 : 4,
          color: this.thumbShadowColor(),
          offsetX: 0,
          offsetY: 1,
        })
        .animation(MotionParams.switchToggle())
    }
    .width(this.trackWidth())
    .height(26)
    .padding(2)
    .borderRadius(13)
    .backgroundColor(this.trackColor())
    .animation(MotionParams.switchTrack(this.darkOverlay))
    .border(
      this.darkOverlay
        ? {
          width: 0.65,
          color: this.checked ? '#5EFFFFFF' : '#1CFFFFFF',
          radius: 13,
        }
        : {
          width: 0,
          color: '#00000000',
          radius: 13,
        },
    )
    .opacity(this.enabledState ? 1.0 : 0.45)
    .responseRegion({ x: 0, y: -9, width: '100%', height: 44 })
    .enabled(this.enabledState)
    .onTouch((event: TouchEvent) => {
      if (!this.enabledState) {
        return;
      }
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      if (this.enabledState) {
        haptics.tap();
        this.onCheckedChange(!this.checked);
      }
    })
  }
}
