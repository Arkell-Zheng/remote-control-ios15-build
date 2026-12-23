import { SessionPhase, TouchMode } from '../model/Models';
import { LiveStatsStore, liveStatsStore } from '../state/LiveStatsStore';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import { Offset } from './CoordinateMapping';
import {
  FloatingGlass,
  LiquidRowPillButton,
  PillButtonStyle,
  RcSymbols,
  StatusDot,
} from './DesignSystem';
import { GlassBackdrop } from './GlassBackdrop';
import { MotionParams } from './Motion';
import { argbToCssRgba, DarkRcPalette, RcRadii } from './Theme';
import { GESTURE_LONG_PRESS_RING_DELAY_MS } from './TouchGestureLogic';
import { holdRingRadiusDp } from './TouchHaptics';
import { NoDisplayHintContent } from './VirtualDisplayUi';

export interface TapRippleEvent {
  readonly id: number;
  readonly pos: Offset;
  readonly isRight: boolean;
  readonly createdMs: number;
}

const RIPPLE_DURATION_MS: number = 320;
const RIPPLE_FRAME_MS: number = 16;

function clampNumber(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

/**
 * Non-interactive visual feedback overlay for Fullscreen touch gestures:
 * - Tap ripples (left click white, right click amber)
 * - Long-press charging ring arc
 * - Direct hold-armed ring (amber) and direct drag ring (cyan/blue)
 *
 * Uses a single Canvas driven by a 60 fps timer that runs ONLY while animations
 * or rings are active.
 */
@ComponentV2
export struct FullscreenTapRippleOverlay {
  @Param ripples: ReadonlyArray<TapRippleEvent> = [];
  @Param touchMode: TouchMode = TouchMode.Trackpad;
  @Param longPressPos: Offset | null = null;
  @Param longPressDurationMs: number = 300;
  @Param longPressSeq: number = 0;
  @Param directHoldArmedPos: Offset | null = null;
  @Param directDragPos: Offset | null = null;

  @Local private env: WindowEnvStore = windowEnv;
  private readonly settings: RenderingContextSettings = new RenderingContextSettings(true);
  private readonly ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.settings);
  private ready: boolean = false;
  private timerId: number = -1;
  private longPressStartMs: number = 0;

  @Monitor('longPressSeq', 'longPressPos')
  onLongPressChanged(): void {
    if (this.longPressPos !== null) {
      this.longPressStartMs = Date.now();
    }
    this.syncAnimationLoop();
  }

  @Monitor('ripples', 'directHoldArmedPos', 'directDragPos', 'touchMode', 'env.pageVisible')
  onVisualStateChanged(): void {
    this.syncAnimationLoop();
  }

  aboutToDisappear(): void {
    this.stopLoop();
  }

  private hasActiveRipples(nowMs: number): boolean {
    for (let i = 0; i < this.ripples.length; i++) {
      if (nowMs - this.ripples[i].createdMs < RIPPLE_DURATION_MS) {
        return true;
      }
    }
    return false;
  }

  private needsLoop(nowMs: number): boolean {
    if (!this.env.pageVisible) {
      return false;
    }
    return this.longPressPos !== null || this.hasActiveRipples(nowMs);
  }

  private syncAnimationLoop(): void {
    this.drawFrame();
    if (this.needsLoop(Date.now())) {
      this.startLoop();
    } else {
      this.stopLoop();
    }
  }

  private startLoop(): void {
    if (this.timerId >= 0 || !this.ready) {
      return;
    }
    this.timerId = setInterval(() => {
      const now: number = Date.now();
      this.drawFrame(now);
      if (!this.needsLoop(now)) {
        this.stopLoop();
      }
    }, RIPPLE_FRAME_MS);
  }

  private stopLoop(): void {
    if (this.timerId >= 0) {
      clearInterval(this.timerId);
      this.timerId = -1;
    }
  }

  private drawFrame(nowMs: number = Date.now()): void {
    if (!this.ready) {
      return;
    }
    const w: number = this.ctx.width;
    const h: number = this.ctx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const ctx = this.ctx;
    ctx.clearRect(0, 0, w, h);

    // 1. Expanding tap ripples
    for (let i = 0; i < this.ripples.length; i++) {
      const r: TapRippleEvent = this.ripples[i];
      const elapsed: number = nowMs - r.createdMs;
      if (elapsed < 0 || elapsed >= RIPPLE_DURATION_MS) {
        continue;
      }
      const t: number = elapsed / RIPPLE_DURATION_MS;
      const easeOut: number = 1 - (1 - t) * (1 - t);
      const radius: number = 8 + easeOut * 28;
      const alpha: number = (1 - t) * 0.85;
      const colorHex: string = r.isRight ? '#FFFFD60A' : '#FFFFFFFF';

      ctx.beginPath();
      ctx.arc(r.pos.x, r.pos.y, radius, 0, Math.PI * 2);
      ctx.strokeStyle = argbToCssRgba(colorHex, alpha);
      ctx.lineWidth = 2.2 * (1 - t * 0.45);
      ctx.stroke();

      ctx.beginPath();
      ctx.arc(r.pos.x, r.pos.y, radius * 0.62, 0, Math.PI * 2);
      ctx.fillStyle = argbToCssRgba(colorHex, alpha * 0.22);
      ctx.fill();
    }

    const ringR: number = holdRingRadiusDp(this.touchMode);

    // 2. Long-press charging arc (matching Android: 100ms delay before showing, amber arc)
    if (this.longPressPos !== null) {
      const elapsed: number = nowMs - this.longPressStartMs;
      if (elapsed >= GESTURE_LONG_PRESS_RING_DELAY_MS) {
        const dur: number = Math.max(this.longPressDurationMs - GESTURE_LONG_PRESS_RING_DELAY_MS, 1);
        const prog: number = clampNumber((elapsed - GESTURE_LONG_PRESS_RING_DELAY_MS) / dur, 0, 1);
        ctx.beginPath();
        ctx.arc(this.longPressPos.x, this.longPressPos.y, ringR, 0, Math.PI * 2);
        ctx.strokeStyle = 'rgba(255, 214, 10, 0.22)';
        ctx.lineWidth = 2.5;
        ctx.stroke();

        ctx.beginPath();
        ctx.arc(
          this.longPressPos.x,
          this.longPressPos.y,
          ringR,
          -Math.PI / 2,
          -Math.PI / 2 + Math.PI * 2 * prog,
        );
        ctx.strokeStyle = 'rgba(255, 214, 10, 0.90)';
        ctx.lineWidth = 2.75;
        ctx.lineCap = 'round';
        ctx.stroke();
      }
    }

    // 3. Hold-armed ring (amber — release for right-click, or drag out for left-drag)
    if (this.directHoldArmedPos !== null) {
      ctx.beginPath();
      ctx.arc(this.directHoldArmedPos.x, this.directHoldArmedPos.y, ringR, 0, Math.PI * 2);
      ctx.fillStyle = 'rgba(255, 214, 10, 0.16)';
      ctx.fill();
      ctx.strokeStyle = 'rgba(255, 214, 10, 0.92)';
      ctx.lineWidth = 2.8;
      ctx.stroke();
    }

    // 4. Direct left-drag active ring (blue)
    if (this.directDragPos !== null) {
      ctx.beginPath();
      ctx.arc(this.directDragPos.x, this.directDragPos.y, ringR, 0, Math.PI * 2);
      ctx.fillStyle = 'rgba(56, 189, 248, 0.18)';
      ctx.fill();
      ctx.strokeStyle = 'rgba(56, 189, 248, 0.95)';
      ctx.lineWidth = 2.8;
      ctx.stroke();
    }
  }

  build() {
    Canvas(this.ctx)
      .width('100%')
      .height('100%')
      .hitTestBehavior(HitTestMode.None)
      .onReady(() => {
        this.ready = true;
        this.syncAnimationLoop();
      })
      .onAreaChange(() => {
        this.drawFrame();
      })
  }
}

/**
 * Isolated telemetry leaf component subscribing ONLY to `liveStatsStore`.
 * High-frequency stats pushes never re-render `FullscreenScreen`.
 */
@ComponentV2
export struct StatsHudBadge {
  @Param visible: boolean = false;
  @Param pathOverride: string = '';
  @Param vpnDegraded: boolean = false;
  @Param backdrop: GlassBackdrop | undefined = undefined;

  private readonly stats: LiveStatsStore = liveStatsStore;
  private readonly env: WindowEnvStore = windowEnv;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get rttColor(): string {
    const rtt: number = this.stats.rttMs;
    if (rtt <= 0 || rtt < 35) {
      return DarkRcPalette.green;
    }
    if (rtt < 90) {
      return DarkRcPalette.warn;
    }
    return DarkRcPalette.red;
  }

  @Computed
  get bitrateLabel(): string {
    const kbps: number = this.stats.kbps;
    if (kbps >= 1000) {
      return `${(kbps / 1000).toFixed(1)} Mbps`;
    }
    return `${Math.max(0, Math.round(kbps))} kbps`;
  }

  @Computed
  get pathLabel(): string {
    const raw: string = (this.pathOverride.length > 0 ? this.pathOverride : this.stats.pathKind).toLowerCase();
    const s: RcStrings = this.strings;
    if (raw === 'lan' || raw === 'lan_direct') {
      return s.statusLanDirect;
    }
    if (raw === 'direct' || raw === 'p2p') {
      return s.statusDirect;
    }
    if (raw === 'relay') {
      return s.statusRelay;
    }
    return raw.length > 0 ? raw.toUpperCase() : '';
  }

  build() {
    if (this.visible) {
      Column({ space: 4 }) {
        FloatingGlass({
          cornerRadius: RcRadii.pill,
          darkOverlay: true,
          elevation: 6,
          backdrop: this.backdrop,
        }) {
          Row({ space: 7 }) {
            StatusDot({
              color: this.rttColor,
              breathing: false,
              dotSize: 6,
            })

            Text(`${Math.max(0, Math.round(this.stats.fps))} FPS`)
              .fontSize(11)
              .fontWeight(FontWeight.Medium)
              .fontColor(DarkRcPalette.label)
              .fontFamily('monospace')
              .maxLines(1)

            Text('·')
              .fontSize(11)
              .fontColor(DarkRcPalette.label3)

            Text(this.bitrateLabel)
              .fontSize(11)
              .fontWeight(FontWeight.Medium)
              .fontColor(DarkRcPalette.label2)
              .fontFamily('monospace')
              .maxLines(1)

            Text('·')
              .fontSize(11)
              .fontColor(DarkRcPalette.label3)

            Text(`${Math.max(0, Math.round(this.stats.rttMs))} ms`)
              .fontSize(11)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.rttColor)
              .fontFamily('monospace')
              .maxLines(1)

            if (this.pathLabel.length > 0) {
              Text('·')
                .fontSize(11)
                .fontColor(DarkRcPalette.label3)

              Text(this.pathLabel)
                .fontSize(10.5)
                .fontWeight(FontWeight.Medium)
                .fontColor(DarkRcPalette.label2)
                .maxLines(1)
            }
          }
          .padding({ left: 10, right: 10, top: 5, bottom: 5 })
          .alignItems(VerticalAlign.Center)
        }

        if (this.vpnDegraded) {
          Text(this.strings.fsVpnDegradeHint)
            .fontSize(10.5)
            .fontColor(DarkRcPalette.warnText)
            .backgroundColor('#CC1A1405')
            .padding({ left: 8, right: 8, top: 3, bottom: 3 })
            .borderRadius(8)
            .maxLines(2)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .hitTestBehavior(HitTestMode.None)
    }
  }
}

/**
 * Non-interactive floating zoom scale indicator pill shown briefly while zooming.
 */
@ComponentV2
export struct FullscreenZoomPill {
  @Param visible: boolean = false;
  @Param zoomScale: number = 1;
  @Param backdrop: GlassBackdrop | undefined = undefined;

  build() {
    if (this.visible && this.zoomScale > 1.01) {
      Stack() {
        FloatingGlass({
          cornerRadius: RcRadii.pill,
          darkOverlay: true,
          elevation: 8,
          backdrop: this.backdrop,
        }) {
          Text(`${this.zoomScale.toFixed(1)}×`)
            .fontSize(12)
            .fontWeight(FontWeight.Medium)
            .fontColor(DarkRcPalette.label)
            .fontFamily('monospace')
            .padding({ left: 12, right: 12, top: 5, bottom: 5 })
            .maxLines(1)
        }
      }
      .hitTestBehavior(HitTestMode.None)
    }
  }
}

/**
 * Fullscreen session state overlays:
 * - Connecting / WaitingConsent spinner scrim
 * - Disconnected / Error reconnect overlay
 * - No-Display virtual display prompt (`NoDisplayHintContent`)
 * - Remote host locked vault-unlock banner
 * - Privacy Screen active subtle status pill (non-interactive)
 */
@ComponentV2
export struct FullscreenStatusOverlay {
  @Param phase: SessionPhase = SessionPhase.Connected;
  @Param errorMessage: string = '';
  @Param macPermissionMessage: string = '';
  @Param noDisplay: boolean = false;
  @Param vdriverStatus: number = 0;
  @Param vdriverError: string = '';
  @Param hostMac: boolean = false;
  @Param privacyActive: boolean = false;
  @Param hostLocked: boolean = false;
  @Param canUnlock: boolean = false;
  @Param canVaultUnlock: boolean = false;
  @Param hideBottomBanners: boolean = false;
  @Param backdrop: GlassBackdrop | undefined = undefined;

  @Event onReconnect: () => void = () => {};
  @Event onReturnHub: () => void = () => {};
  @Event onInstallVirtualDriver: () => void = () => {};
  @Event onCreateVirtualDisplay: () => void = () => {};
  @Event onUnlockWithVault: () => void = () => {};
  @Event onOpenUnlockDialog: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  private readonly env: WindowEnvStore = windowEnv;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get isConnectingState(): boolean {
    return this.phase === SessionPhase.Connecting || this.phase === SessionPhase.WaitingConsent;
  }

  @Computed
  get isDisconnectedState(): boolean {
    return this.phase === SessionPhase.Disconnected || this.phase === SessionPhase.Error;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      // Privacy screen active subtle non-blocking pill at bottom-center
      if (!this.hideBottomBanners && this.privacyActive && this.phase === SessionPhase.Connected && !this.noDisplay) {
        Stack({ alignContent: Alignment.Bottom }) {
          FloatingGlass({
            cornerRadius: RcRadii.pill,
            darkOverlay: true,
            elevation: 6,
            backdrop: this.backdrop,
          }) {
            Row({ space: 6 }) {
              SymbolGlyph(RcSymbols.EYE_SLASH)
                .fontSize(13)
                .fontColor([DarkRcPalette.greenText])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)

              Text(this.strings.privacyActive)
                .fontSize(11.5)
                .fontWeight(FontWeight.Medium)
                .fontColor(DarkRcPalette.label)
                .maxLines(1)
            }
            .padding({ left: 12, right: 12, top: 6, bottom: 6 })
            .alignItems(VerticalAlign.Center)
          }
        }
        .width('100%')
        .height('100%')
        .padding({ bottom: this.env.safeBottom + 14 })
        .hitTestBehavior(HitTestMode.None)
      }

      // Remote host locked unlock banner (non-blocking so passwordless screensavers can be tapped directly)
      if (!this.hideBottomBanners && this.hostLocked && this.canUnlock && this.phase === SessionPhase.Connected && !this.noDisplay) {
        Stack({ alignContent: Alignment.Bottom }) {
          FloatingGlass({
            cornerRadius: RcRadii.card,
            darkOverlay: true,
            elevation: 12,
            backdrop: this.backdrop,
          }) {
            Row({ space: 10 }) {
              SymbolGlyph(RcSymbols.LOCK)
                .fontSize(16)
                .fontColor([DarkRcPalette.warnText])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)

              Text(this.strings.isEn ? 'Remote screen is locked' : '远端电脑已锁屏或屏保')
                .fontSize(13)
                .fontWeight(FontWeight.Medium)
                .fontColor(DarkRcPalette.label)
                .maxLines(1)

              LiquidRowPillButton({
                text: this.canVaultUnlock
                  ? (this.strings.isEn ? 'Unlock' : '一键解锁')
                  : (this.strings.isEn ? 'Unlock' : '输入密码'),
                pillStyle: PillButtonStyle.Primary,
                darkOverlay: true,
                onAction: () => {
                  if (this.canVaultUnlock) {
                    this.onUnlockWithVault();
                  } else {
                    this.onOpenUnlockDialog();
                  }
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .padding({ left: 14, right: 12, top: 8, bottom: 8 })
            .alignItems(VerticalAlign.Center)
          }
        }
        .width('100%')
        .height('100%')
        .padding({ bottom: this.env.safeBottom + (this.privacyActive ? 54 : 18) })
        .hitTestBehavior(HitTestMode.None)
      }

      if (this.phase === SessionPhase.Connected && !this.noDisplay && this.macPermissionMessage.length > 0) {
        Text(this.macPermissionMessage)
          .fontSize(14)
          .fontColor(DarkRcPalette.label)
          .textAlign(TextAlign.Center)
          .padding(16)
          .backgroundColor('#EE17191D')
          .borderRadius(RcRadii.card)
          .margin({ left: 24, right: 24 })
          .hitTestBehavior(HitTestMode.None)
      }

      // No-display state on connected session
      if (this.phase === SessionPhase.Connected && this.noDisplay) {
        Stack({ alignContent: Alignment.Center }) {
          NoDisplayHintContent({
            vdriverStatus: this.vdriverStatus,
            vdriverError: this.vdriverError,
            hostMac: this.hostMac,
            compact: false,
            onInstallDriver: () => this.onInstallVirtualDriver(),
            onCreateDisplay: () => this.onCreateVirtualDisplay(),
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('100%')
        .height('100%')
        .backgroundColor('#CC05060A')
        .padding(24)
      }

      // Connecting / Waiting for consent overlay
      if (this.isConnectingState) {
        Stack({ alignContent: Alignment.Center }) {
          FloatingGlass({
            cornerRadius: RcRadii.card,
            darkOverlay: true,
            elevation: 16,
            backdrop: this.backdrop,
          }) {
            Column({ space: 12 }) {
              LoadingProgress()
                .width(34)
                .height(34)
                .color(DarkRcPalette.accent)

              Text(
                this.phase === SessionPhase.WaitingConsent
                  ? this.strings.hubWaitingConsent
                  : this.strings.hubConnecting,
              )
                .fontSize(14)
                .fontWeight(FontWeight.Medium)
                .fontColor(DarkRcPalette.label)
                .textAlign(TextAlign.Center)
            }
            .padding({ left: 26, right: 26, top: 22, bottom: 22 })
            .alignItems(HorizontalAlign.Center)
          }
        }
        .width('100%')
        .height('100%')
        .backgroundColor('#9905060A')
        .hitTestBehavior(HitTestMode.None)
      }

      // Disconnected / Error overlay with reconnect & return to hub actions
      if (this.isDisconnectedState) {
        Stack({ alignContent: Alignment.Center }) {
          FloatingGlass({
            cornerRadius: RcRadii.sheet,
            darkOverlay: true,
            elevation: 18,
            backdrop: this.backdrop,
          }) {
            Column({ space: 12 }) {
              SymbolGlyph(RcSymbols.WIFI)
                .fontSize(26)
                .fontColor([this.phase === SessionPhase.Error ? DarkRcPalette.redText : DarkRcPalette.label2])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)

              Text(
                this.phase === SessionPhase.Error
                  ? this.strings.hubConnFailed
                  : this.strings.hubDisconnected,
              )
                .fontSize(16)
                .fontWeight(FontWeight.Medium)
                .fontColor(DarkRcPalette.label)
                .textAlign(TextAlign.Center)

              if (this.errorMessage.length > 0) {
                Text(this.strings.localizeNativeMessage(this.errorMessage))
                  .fontSize(12.5)
                  .fontColor(DarkRcPalette.label2)
                  .textAlign(TextAlign.Center)
                  .lineHeight(18)
                  .maxLines(3)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
              }

              Row({ space: 10 }) {
                LiquidRowPillButton({
                  text: this.strings.fsReturnHub,
                  pillStyle: PillButtonStyle.Secondary,
                  darkOverlay: true,
                  onAction: () => this.onReturnHub(),
                  onHaptic: () => this.onHaptic(),
                })

                LiquidRowPillButton({
                  text: this.strings.hubReconnect,
                  pillStyle: PillButtonStyle.Primary,
                  darkOverlay: true,
                  onAction: () => this.onReconnect(),
                  onHaptic: () => this.onHaptic(),
                })
              }
              .padding({ top: 4 })
            }
            .width(280)
            .padding({ left: 20, right: 20, top: 20, bottom: 18 })
            .alignItems(HorizontalAlign.Center)
          }
        }
        .width('100%')
        .height('100%')
        .backgroundColor('#B305060A')
      }
    }
    .width('100%')
    .height('100%')
    .hitTestBehavior(HitTestMode.None)
  }
}

const PAN_DEFAULT_SIZE_VP: number = 98;
const PAN_KNOB_RATIO: number = 0.39;
const PAN_TRAVEL_RATIO: number = 0.48;
const PAN_DEADZONE: number = 0.06;
const PAN_CURVE_EXP: number = 1.4;
const PAN_ALPHA_IDLE: number = 0.36;
const PAN_ALPHA_ACTIVE: number = 0.88;
const PAN_KNOB_ACTIVE_SCALE: number = 1.07;
const PAN_TICK_MS: number = 16;

function drawLiquidGlassDisc(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  drawDefaultRim: boolean,
): void {
  const cx: number = w * 0.5;
  const cy: number = h * 0.5;
  const r: number = Math.min(cx, cy);

  // Airy light-gray translucent glass fill matching Android `panGlassFill`
  const fill: CanvasGradient = ctx.createLinearGradient(0, 0, 0, h);
  fill.addColorStop(0.0, 'rgba(76, 80, 94, 0.361)');
  fill.addColorStop(1.0, 'rgba(43, 46, 56, 0.290)');
  ctx.beginPath();
  ctx.arc(cx, cy, r, 0, Math.PI * 2);
  ctx.fillStyle = fill;
  ctx.fill();

  // Top specular sheen matching Android `panSheen` (0x24FFFFFF -> transparent over 26%)
  const sheen: CanvasGradient = ctx.createLinearGradient(0, 0, 0, h * 0.26);
  sheen.addColorStop(0.0, 'rgba(255, 255, 255, 0.141)');
  sheen.addColorStop(1.0, 'rgba(255, 255, 255, 0.0)');
  ctx.beginPath();
  ctx.arc(cx, cy, r, 0, Math.PI * 2);
  ctx.fillStyle = sheen;
  ctx.fill();

  if (drawDefaultRim) {
    // Diagonal rim matching Android `panGlassRim` (0.85dp)
    const rim: CanvasGradient = ctx.createLinearGradient(0, 0, w, h);
    rim.addColorStop(0.0, 'rgba(255, 255, 255, 0.361)');
    rim.addColorStop(0.35, 'rgba(255, 255, 255, 0.118)');
    rim.addColorStop(0.65, 'rgba(255, 255, 255, 0.051)');
    rim.addColorStop(1.0, 'rgba(255, 255, 255, 0.169)');
    ctx.beginPath();
    ctx.arc(cx, cy, Math.max(r - 0.45, 1), 0, Math.PI * 2);
    ctx.strokeStyle = rim;
    ctx.lineWidth = 0.85;
    ctx.stroke();
  }
}

/**
 * Bottom-left Apple Liquid Glass pan joystick shown when zoomed in.
 * 1:1 V2 port of Android `VirtualPanJoystick`.
 */
@ComponentV2
export struct VirtualPanJoystick {
  @Param visible: boolean = false;
  @Param outerSizeVp: number = PAN_DEFAULT_SIZE_VP;
  @Param backdrop: GlassBackdrop | undefined = undefined;
  @Event onPanVelocity: (nx: number, ny: number, dtSec: number) => void = () => {};
  @Event onRelease: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private thumbX: number = 0;
  @Local private thumbY: number = 0;
  @Local private active: boolean = false;

  private activePointerId: number = -1;
  private centerWindowX: number = 0;
  private centerWindowY: number = 0;
  private tickTimerId: number = -1;
  private lastTickMs: number = 0;
  private bodySettings: RenderingContextSettings = new RenderingContextSettings(true);
  private bodyCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.bodySettings);
  private knobSettings: RenderingContextSettings = new RenderingContextSettings(true);
  private knobCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.knobSettings);

  @Computed
  get knobSizeVp(): number {
    return this.outerSizeVp * PAN_KNOB_RATIO;
  }

  @Computed
  get maxTravelVp(): number {
    return Math.max(1, (this.outerSizeVp - this.knobSizeVp) * PAN_TRAVEL_RATIO);
  }

  aboutToDisappear(): void {
    this.stopTick();
  }

  private drawBody(): void {
    const w: number = this.bodyCtx.width;
    const h: number = this.bodyCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    this.bodyCtx.clearRect(0, 0, w, h);
    drawLiquidGlassDisc(this.bodyCtx, w, h, true);
  }

  private drawKnobRim(): void {
    const w: number = this.knobCtx.width;
    const h: number = this.knobCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const ctx: CanvasRenderingContext2D = this.knobCtx;
    ctx.clearRect(0, 0, w, h);
    const cx: number = w * 0.5;
    const cy: number = h * 0.5;
    const r: number = Math.min(cx, cy);
    // Vertical gradient rim matching Android `panKnobRim` (0.85dp)
    const rim: CanvasGradient = ctx.createLinearGradient(0, 0, 0, h);
    rim.addColorStop(0.0, 'rgba(255, 255, 255, 0.541)');
    rim.addColorStop(0.5, 'rgba(255, 255, 255, 0.157)');
    rim.addColorStop(1.0, 'rgba(255, 255, 255, 0.078)');
    ctx.beginPath();
    ctx.arc(cx, cy, Math.max(r - 0.45, 1), 0, Math.PI * 2);
    ctx.strokeStyle = rim;
    ctx.lineWidth = 0.85;
    ctx.stroke();
  }

  private startTick(): void {
    if (this.tickTimerId >= 0) {
      return;
    }
    this.lastTickMs = Date.now();
    this.tickTimerId = setInterval(() => {
      if (!this.active) {
        this.stopTick();
        return;
      }
      const now: number = Date.now();
      const dtSec: number = Math.max(0, Math.min(0.05, (now - this.lastTickMs) / 1000));
      this.lastTickMs = now;
      const travel: number = this.maxTravelVp;
      const rawNx: number = Math.max(-1, Math.min(1, this.thumbX / travel));
      const rawNy: number = Math.max(-1, Math.min(1, this.thumbY / travel));
      const mag: number = Math.min(1, Math.hypot(rawNx, rawNy));
      if (mag > PAN_DEADZONE) {
        const remapped: number = Math.max(0, Math.min(1, (mag - PAN_DEADZONE) / (1 - PAN_DEADZONE)));
        const curved: number = Math.pow(remapped, PAN_CURVE_EXP);
        const scale: number = curved / mag;
        this.onPanVelocity(rawNx * scale, rawNy * scale, dtSec);
      }
    }, PAN_TICK_MS);
  }

  private stopTick(): void {
    if (this.tickTimerId >= 0) {
      clearInterval(this.tickTimerId);
      this.tickTimerId = -1;
    }
  }

  private hasChangedTouch(event: TouchEvent, id: number): boolean {
    for (let i = 0; i < event.changedTouches.length; i++) {
      if (event.changedTouches[i].id === id) {
        return true;
      }
    }
    return false;
  }

  private findTouch(event: TouchEvent, id: number): TouchObject | null {
    for (let i = 0; i < event.changedTouches.length; i++) {
      if (event.changedTouches[i].id === id) {
        return event.changedTouches[i];
      }
    }
    for (let i = 0; i < event.touches.length; i++) {
      if (event.touches[i].id === id) {
        return event.touches[i];
      }
    }
    return null;
  }

  private handleTouch(event: TouchEvent): void {
    if (event.type === TouchType.Down) {
      if (this.activePointerId !== -1) {
        return;
      }
      const first: TouchObject | null =
        event.changedTouches.length > 0
          ? event.changedTouches[0]
          : (event.touches.length > 0 ? event.touches[0] : null);
      if (first === null) {
        return;
      }
      this.activePointerId = first.id;
      this.centerWindowX = first.windowX - (first.x - this.outerSizeVp * 0.5);
      this.centerWindowY = first.windowY - (first.y - this.outerSizeVp * 0.5);
      this.active = true;
      this.updateThumb(first.windowX - this.centerWindowX, first.windowY - this.centerWindowY);
      this.onHaptic();
      this.startTick();
      return;
    }

    if (this.activePointerId === -1) {
      return;
    }
    const pt: TouchObject | null = this.findTouch(event, this.activePointerId);
    if (event.type === TouchType.Move) {
      if (pt !== null) {
        this.updateThumb(pt.windowX - this.centerWindowX, pt.windowY - this.centerWindowY);
      }
      return;
    }

    if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      if (event.type === TouchType.Up && !this.hasChangedTouch(event, this.activePointerId)) {
        return;
      }
      this.activePointerId = -1;
      this.active = false;
      this.stopTick();
      this.onRelease();
      try {
        this.getUIContext().animateTo(MotionParams.liquidPress(false), () => {
          this.thumbX = 0;
          this.thumbY = 0;
        });
      } catch {
        this.thumbX = 0;
        this.thumbY = 0;
      }
    }
  }

  private updateThumb(dx: number, dy: number): void {
    const travel: number = this.maxTravelVp;
    const dist: number = Math.hypot(dx, dy);
    if (dist > travel && dist > 0) {
      const k: number = travel / dist;
      this.thumbX = dx * k;
      this.thumbY = dy * k;
    } else {
      this.thumbX = dx;
      this.thumbY = dy;
    }
  }

  build() {
    if (this.visible) {
      Stack({ alignContent: Alignment.Center }) {
        Canvas(this.bodyCtx)
          .width(this.outerSizeVp)
          .height(this.outerSizeVp)
          .onReady(() => {
            this.drawBody();
          })

        // Frosted glass inner thumb knob (zero-lag translate on outer box, animated scale on inner)
        Stack({ alignContent: Alignment.Center }) {
          Stack({ alignContent: Alignment.Center }) {
            Canvas(this.knobCtx)
              .width(this.knobSizeVp)
              .height(this.knobSizeVp)
              .onReady(() => {
                this.drawKnobRim();
              })
          }
          .width(this.knobSizeVp)
          .height(this.knobSizeVp)
          .borderRadius(RcRadii.pill)
          .clip(true)
          .backgroundColor(this.active ? '#78FFFFFF' : '#52FFFFFF')
          .scale({
            x: this.active ? PAN_KNOB_ACTIVE_SCALE : 1.0,
            y: this.active ? PAN_KNOB_ACTIVE_SCALE : 1.0,
          })
          .animation({ duration: 150, curve: Curve.EaseOut })
        }
        .translate({ x: this.thumbX, y: this.thumbY })
      }
      .width(this.outerSizeVp)
      .height(this.outerSizeVp)
      .borderRadius(RcRadii.pill)
      .clip(true)
      .opacity(this.active ? PAN_ALPHA_ACTIVE : PAN_ALPHA_IDLE)
      .animation({ duration: 160, curve: Curve.EaseOut })
      .hitTestBehavior(HitTestMode.Block)
      .onTouch((event: TouchEvent) => {
        event.stopPropagation();
        this.handleTouch(event);
      })
    }
  }
}

enum ScrollWheelDir {
  Up = 0,
  Down = 1,
  Left = 2,
  Right = 3,
}

enum ScrollWheelTouchMode {
  None = 0,
  Ring = 1,
  HubPending = 2,
  HubDragging = 3,
  Dead = 4,
}

const WHEEL_DEFAULT_SIZE_VP: number = 100;
const WHEEL_INNER_RADIUS_RATIO: number = 0.42;
const WHEEL_RING_MIN_RATIO: number = 0.62;
const WHEEL_RING_MAX_RATIO: number = 1.18;
const WHEEL_HUB_HIT_RATIO: number = 0.92;
const WHEEL_REPEAT_DELAY_MS: number = 260;
const WHEEL_REPEAT_INTERVAL_MS: number = 75;
const WHEEL_HUB_LONG_PRESS_MS: number = 260;
const WHEEL_HUB_DRAG_SLOP_VP: number = 10;
const WHEEL_STEP_DELTA: number = 120;
const WHEEL_ALPHA_IDLE: number = 0.36;
const WHEEL_ALPHA_ACTIVE: number = 0.90;
const WHEEL_ALPHA_DRAGGING: number = 0.95;
const WHEEL_DRAG_SCALE: number = 1.06;

/**
 * Circular 4-way frosted-glass scroll wheel (bottom-right) with recessed draggable center hub.
 * 1:1 V2 port of Android `VirtualScrollWheel` geometry and gesture behavior.
 */
@ComponentV2
export struct VirtualScrollWheel {
  @Param visible: boolean = false;
  @Param outerSizeVp: number = WHEEL_DEFAULT_SIZE_VP;
  @Param dragging: boolean = false;
  @Param backdrop: GlassBackdrop | undefined = undefined;
  @Event onScrollStart: () => void = () => {};
  @Event onWheel: (delta: number, horizontal: boolean) => void = () => {};
  @Event onHaptic: () => void = () => {};
  @Event onCenterDragStart: (windowX: number, windowY: number) => void = () => {};
  @Event onCenterDrag: (windowX: number, windowY: number) => void = () => {};
  @Event onCenterDragEnd: () => void = () => {};

  @Local private activeDir: ScrollWheelDir | null = null;
  @Local private localDragging: boolean = false;

  private readonly settings: RenderingContextSettings = new RenderingContextSettings(true);
  private readonly ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.settings);
  private canvasReady: boolean = false;

  private activePointerId: number = -1;
  private touchMode: ScrollWheelTouchMode = ScrollWheelTouchMode.None;
  private hubDownWindowX: number = 0;
  private hubDownWindowY: number = 0;
  private hubLastWindowX: number = 0;
  private hubLastWindowY: number = 0;
  private hubLongPressTimerId: number = -1;
  private repeatDelayTimerId: number = -1;
  private repeatIntervalTimerId: number = -1;

  @Computed
  get isDragging(): boolean {
    return this.dragging || this.localDragging;
  }

  @Computed
  get wheelOpacity(): number {
    if (this.isDragging) {
      return WHEEL_ALPHA_DRAGGING;
    }
    if (this.activeDir !== null) {
      return WHEEL_ALPHA_ACTIVE;
    }
    return WHEEL_ALPHA_IDLE;
  }

  @Monitor('visible')
  onVisibleChanged(): void {
    if (!this.visible) {
      const wasDragging: boolean = this.touchMode === ScrollWheelTouchMode.HubDragging;
      this.canvasReady = false;
      this.resetGestureState(wasDragging);
    }
  }

  @Monitor('dragging', 'outerSizeVp')
  onAppearanceChanged(): void {
    this.drawWheel();
  }

  aboutToDisappear(): void {
    const wasDragging: boolean = this.touchMode === ScrollWheelTouchMode.HubDragging;
    this.canvasReady = false;
    this.resetGestureState(wasDragging);
  }

  private cancelHubTimer(): void {
    if (this.hubLongPressTimerId >= 0) {
      clearTimeout(this.hubLongPressTimerId);
      this.hubLongPressTimerId = -1;
    }
  }

  private stopRepeat(): void {
    if (this.repeatDelayTimerId >= 0) {
      clearTimeout(this.repeatDelayTimerId);
      this.repeatDelayTimerId = -1;
    }
    if (this.repeatIntervalTimerId >= 0) {
      clearInterval(this.repeatIntervalTimerId);
      this.repeatIntervalTimerId = -1;
    }
  }

  private resetGestureState(notifyDragEnd: boolean): void {
    this.cancelHubTimer();
    this.stopRepeat();
    this.activePointerId = -1;
    this.touchMode = ScrollWheelTouchMode.None;
    this.activeDir = null;
    this.localDragging = false;
    if (notifyDragEnd) {
      this.onCenterDragEnd();
    }
    this.drawWheel();
  }

  private emitStep(dir: ScrollWheelDir): void {
    if (dir === ScrollWheelDir.Up) {
      this.onWheel(WHEEL_STEP_DELTA, false);
    } else if (dir === ScrollWheelDir.Down) {
      this.onWheel(-WHEEL_STEP_DELTA, false);
    } else if (dir === ScrollWheelDir.Left) {
      this.onWheel(-WHEEL_STEP_DELTA, true);
    } else {
      this.onWheel(WHEEL_STEP_DELTA, true);
    }
  }

  private restartRepeat(dir: ScrollWheelDir): void {
    this.stopRepeat();
    this.repeatDelayTimerId = setTimeout(() => {
      this.repeatDelayTimerId = -1;
      if (this.touchMode !== ScrollWheelTouchMode.Ring || this.activeDir !== dir) {
        return;
      }
      this.emitStep(dir);
      this.repeatIntervalTimerId = setInterval(() => {
        if (this.touchMode !== ScrollWheelTouchMode.Ring || this.activeDir !== dir) {
          this.stopRepeat();
          return;
        }
        this.emitStep(dir);
      }, WHEEL_REPEAT_INTERVAL_MS);
    }, WHEEL_REPEAT_DELAY_MS);
  }

  private resolveDir(localX: number, localY: number): ScrollWheelDir | null {
    const half: number = this.outerSizeVp * 0.5;
    const dx: number = localX - half;
    const dy: number = localY - half;
    const outerR: number = half;
    const innerR: number = outerR * WHEEL_INNER_RADIUS_RATIO;
    const dist: number = Math.hypot(dx, dy);
    if (dist < innerR * WHEEL_RING_MIN_RATIO || dist > outerR * WHEEL_RING_MAX_RATIO) {
      return null;
    }
    if (Math.abs(dy) >= Math.abs(dx)) {
      return dy < 0 ? ScrollWheelDir.Up : ScrollWheelDir.Down;
    }
    return dx < 0 ? ScrollWheelDir.Left : ScrollWheelDir.Right;
  }

  private hasChangedTouch(event: TouchEvent, id: number): boolean {
    for (let i = 0; i < event.changedTouches.length; i++) {
      if (event.changedTouches[i].id === id) {
        return true;
      }
    }
    return false;
  }

  private findTouch(event: TouchEvent, id: number): TouchObject | null {
    for (let i = 0; i < event.changedTouches.length; i++) {
      if (event.changedTouches[i].id === id) {
        return event.changedTouches[i];
      }
    }
    for (let i = 0; i < event.touches.length; i++) {
      if (event.touches[i].id === id) {
        return event.touches[i];
      }
    }
    return null;
  }

  private handleTouch(event: TouchEvent): void {
    if (event.type === TouchType.Down) {
      if (this.activePointerId !== -1) {
        return;
      }
      const first: TouchObject | null =
        event.changedTouches.length > 0
          ? event.changedTouches[0]
          : (event.touches.length > 0 ? event.touches[0] : null);
      if (first === null) {
        return;
      }
      this.activePointerId = first.id;
      const initialDir: ScrollWheelDir | null = this.resolveDir(first.x, first.y);
      if (initialDir === null) {
        const half: number = this.outerSizeVp * 0.5;
        const innerR: number = half * WHEEL_INNER_RADIUS_RATIO;
        const downDist: number = Math.hypot(first.x - half, first.y - half);
        if (downDist <= innerR * WHEEL_HUB_HIT_RATIO) {
          this.touchMode = ScrollWheelTouchMode.HubPending;
          this.hubDownWindowX = first.windowX;
          this.hubDownWindowY = first.windowY;
          this.hubLastWindowX = first.windowX;
          this.hubLastWindowY = first.windowY;
          this.cancelHubTimer();
          this.hubLongPressTimerId = setTimeout(() => {
            this.hubLongPressTimerId = -1;
            if (
              this.touchMode !== ScrollWheelTouchMode.HubPending ||
              this.activePointerId === -1
            ) {
              return;
            }
            this.touchMode = ScrollWheelTouchMode.HubDragging;
            this.localDragging = true;
            this.onHaptic();
            this.onCenterDragStart(this.hubLastWindowX, this.hubLastWindowY);
            this.drawWheel();
          }, WHEEL_HUB_LONG_PRESS_MS);
        } else {
          this.touchMode = ScrollWheelTouchMode.Dead;
        }
        return;
      }

      this.touchMode = ScrollWheelTouchMode.Ring;
      this.onScrollStart();
      this.onHaptic();
      this.activeDir = initialDir;
      this.emitStep(initialDir);
      this.restartRepeat(initialDir);
      this.drawWheel();
      return;
    }

    if (this.activePointerId === -1) {
      return;
    }
    const pt: TouchObject | null = this.findTouch(event, this.activePointerId);

    if (event.type === TouchType.Move) {
      if (pt === null) {
        return;
      }
      if (this.touchMode === ScrollWheelTouchMode.HubPending) {
        this.hubLastWindowX = pt.windowX;
        this.hubLastWindowY = pt.windowY;
        const moved: number = Math.hypot(
          pt.windowX - this.hubDownWindowX,
          pt.windowY - this.hubDownWindowY,
        );
        if (moved > WHEEL_HUB_DRAG_SLOP_VP) {
          this.cancelHubTimer();
          this.touchMode = ScrollWheelTouchMode.Dead;
        }
        return;
      }
      if (this.touchMode === ScrollWheelTouchMode.HubDragging) {
        this.hubLastWindowX = pt.windowX;
        this.hubLastWindowY = pt.windowY;
        this.onCenterDrag(pt.windowX, pt.windowY);
        return;
      }
      if (this.touchMode === ScrollWheelTouchMode.Ring) {
        const nextDir: ScrollWheelDir | null = this.resolveDir(pt.x, pt.y);
        if (nextDir !== this.activeDir) {
          this.activeDir = nextDir;
          this.stopRepeat();
          if (nextDir !== null) {
            this.onHaptic();
            this.emitStep(nextDir);
            this.restartRepeat(nextDir);
          }
          this.drawWheel();
        }
      }
      return;
    }

    if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      if (event.type === TouchType.Up && !this.hasChangedTouch(event, this.activePointerId)) {
        return;
      }
      const wasDragging: boolean = this.touchMode === ScrollWheelTouchMode.HubDragging;
      this.resetGestureState(wasDragging);
    }
  }

  private drawChevron(
    ctx: CanvasRenderingContext2D,
    dir: ScrollWheelDir,
    cx: number,
    cy: number,
    midR: number,
    spotR: number,
  ): void {
    let x: number = cx;
    let y: number = cy;
    if (dir === ScrollWheelDir.Up) {
      y = cy - midR;
    } else if (dir === ScrollWheelDir.Down) {
      y = cy + midR;
    } else if (dir === ScrollWheelDir.Left) {
      x = cx - midR;
    } else {
      x = cx + midR;
    }

    const pressed: boolean = this.activeDir === dir;
    if (pressed) {
      ctx.beginPath();
      ctx.arc(x, y, spotR, 0, Math.PI * 2);
      ctx.fillStyle = 'rgba(255, 255, 255, 0.22)';
      ctx.fill();
    }

    const arm: number = 3.8;
    const depth: number = 2.6;
    ctx.beginPath();
    if (dir === ScrollWheelDir.Up) {
      ctx.moveTo(x - arm, y + depth * 0.55);
      ctx.lineTo(x, y - depth * 0.95);
      ctx.lineTo(x + arm, y + depth * 0.55);
    } else if (dir === ScrollWheelDir.Down) {
      ctx.moveTo(x - arm, y - depth * 0.55);
      ctx.lineTo(x, y + depth * 0.95);
      ctx.lineTo(x + arm, y - depth * 0.55);
    } else if (dir === ScrollWheelDir.Left) {
      ctx.moveTo(x + depth * 0.55, y - arm);
      ctx.lineTo(x - depth * 0.95, y);
      ctx.lineTo(x + depth * 0.55, y + arm);
    } else {
      ctx.moveTo(x - depth * 0.55, y - arm);
      ctx.lineTo(x + depth * 0.95, y);
      ctx.lineTo(x - depth * 0.55, y + arm);
    }
    ctx.strokeStyle = pressed ? '#FFFFFF' : 'rgba(255, 255, 255, 0.91)';
    ctx.lineWidth = 2.1;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    ctx.stroke();
  }

  private drawWheel(): void {
    if (!this.canvasReady) {
      return;
    }
    const ctx: CanvasRenderingContext2D = this.ctx;
    const w: number = ctx.width;
    const h: number = ctx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    ctx.clearRect(0, 0, w, h);

    const cx: number = w * 0.5;
    const cy: number = h * 0.5;
    const outerR: number = Math.min(cx, cy);
    const innerR: number = outerR * WHEEL_INNER_RADIUS_RATIO;
    const midR: number = (outerR + innerR) * 0.5;
    const ringW: number = outerR - innerR;
    const spotR: number = ringW * 0.44;

    // Base Liquid Glass body + top specular sheen + diagonal rim (matching Android 1:1)
    drawLiquidGlassDisc(ctx, w, h, !this.isDragging);

    // Recessed center hub circle
    ctx.beginPath();
    ctx.arc(cx, cy, innerR, 0, Math.PI * 2);
    ctx.fillStyle = 'rgba(0, 0, 0, 0.141)';
    ctx.fill();
    ctx.strokeStyle = 'rgba(255, 255, 255, 0.161)';
    ctx.lineWidth = 0.9;
    ctx.stroke();

    // 4 directional chevrons with frosted press highlight
    this.drawChevron(ctx, ScrollWheelDir.Up, cx, cy, midR, spotR);
    this.drawChevron(ctx, ScrollWheelDir.Down, cx, cy, midR, spotR);
    this.drawChevron(ctx, ScrollWheelDir.Left, cx, cy, midR, spotR);
    this.drawChevron(ctx, ScrollWheelDir.Right, cx, cy, midR, spotR);

    // Brighter gradient rim while dragging (replaces diagonal rim, matching Android)
    if (this.isDragging) {
      const dragRim: CanvasGradient = ctx.createLinearGradient(0, 0, 0, h);
      dragRim.addColorStop(0.0, 'rgba(255, 255, 255, 0.651)');
      dragRim.addColorStop(1.0, 'rgba(255, 255, 255, 0.251)');
      ctx.beginPath();
      ctx.arc(cx, cy, Math.max(outerR - 0.5, 1), 0, Math.PI * 2);
      ctx.strokeStyle = dragRim;
      ctx.lineWidth = 1.0;
      ctx.stroke();
    }
  }

  build() {
    if (this.visible) {
      Stack({ alignContent: Alignment.Center }) {
        Canvas(this.ctx)
          .width(this.outerSizeVp)
          .height(this.outerSizeVp)
          .onReady(() => {
            this.canvasReady = true;
            this.drawWheel();
          })
      }
      .width(this.outerSizeVp)
      .height(this.outerSizeVp)
      .borderRadius(RcRadii.pill)
      .clip(true)
      .opacity(this.wheelOpacity)
      .scale({
        x: this.isDragging ? WHEEL_DRAG_SCALE : 1.0,
        y: this.isDragging ? WHEEL_DRAG_SCALE : 1.0,
      })
      .animation({ duration: 160, curve: Curve.EaseOut })
      .hitTestBehavior(HitTestMode.Block)
      .onTouch((event: TouchEvent) => {
        event.stopPropagation();
        this.handleTouch(event);
      })
    }
  }
}
