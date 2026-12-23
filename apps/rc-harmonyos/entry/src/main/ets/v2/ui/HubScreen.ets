import { componentUtils, curves, LengthMetrics, UIContext } from '@kit.ArkUI';
import { image } from '@kit.ImageKit';
import { getActiveAbilityContext } from '../../entryability/EntryAbility';
import {
  AppLayer,
  DeviceItem,
  HINT_NO_DISPLAY,
  keepCardOrder,
  MAX_VIRTUAL_DISPLAYS,
  MonitorInfo,
  RunningWindowItem,
  SessionPhase,
  StreamMeta,
} from '../model/Models';
import { LiveStatsStore, liveStatsStore } from '../state/LiveStatsStore';
import { RcAppStore, rcAppStore } from '../state/RcAppStore';
import { WindowEnvStore, windowEnv } from '../state/WindowEnvStore';
import { RcStrings, stringsFor, virtualMonitorOrdinal } from './AppStrings';
import {
  AmbientHalo,
  AmbientWallpaperBackground,
  LiquidNavCircleButton,
  LiquidRowPillButton,
  NavBackButton,
  RcMediaIcons,
  RcSymbols,
  StatusDot,
  SubtleGlassRing,
} from './DesignSystem';
import type { DockIconAsset } from './DockIconNormalizer';
import {
  computeDockMetrics,
  DockMetrics,
  HubLayout,
  HubLayoutResult,
} from './HubLayout';
import { MacNoDisplayHintContent } from './MacHostUi';
import {
  animateMonitorPill,
  animateScale,
  SCALE_PRESS_BUTTON,
  SCALE_PRESS_PILL,
} from './Motion';
import { HubFlingTutorialOverlay, OnboardingModule, OnboardingStore } from './OnboardingGuide';
import { getRcPalette, RcPalette } from './Theme';
import { HubStageVideoSurface } from './VideoSurface';
import { NoDisplayHintContent } from './VirtualDisplayUi';

const HUB_PAD_H: number = 14;
const HUB_TV_CORNER_RADIUS: number = 14;
const HUB_WIDE_TOP_BAR_H: number = 48;
const HUB_WIDE_TOP_BAR_COMPACT_H: number = 44;
const HUB_TOP_BAR_GAP: number = 4;
const DOCK_BOUNCE_HEADROOM: number = 14;
const HUB_MONITOR_PILL_VIEWPORT_ID: string = 'rc_hub_monitor_pill_viewport';
const HUB_TV_STAGE_ID: string = 'rc_hub_tv_stage';
const HUB_FLING_TAB_EXPAND_VP: number = 10;

function monitorStableKey(m: MonitorInfo): string {
  return `${m.index}_${m.id}_${m.width}x${m.height}_${m.hz}_${m.primary ? 1 : 0}_${m.isVirtual ? 1 : 0}_${m.slot}`;
}

function monitorTabElementId(index: number): string {
  return `rc_hub_monitor_tab_${index}`;
}

interface WindowRectVp {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

interface TabLocalBounds {
  x: number;
  w: number;
}

export interface DockAppEntry {
  appKey: string;
  appName: string;
  count: number;
}

interface AppVisual {
  bg: string;
  fg: string;
  monogram: string;
}

const APP_VISUAL_PALETTE: ReadonlyArray<string> = [
  '#FF3B82F6',
  '#FF8B5CF6',
  '#FF10B981',
  '#FFF59E0B',
  '#FFEF4444',
  '#FF06B6D4',
  '#FFEC4899',
  '#FF6366F1',
];

function hashString(input: string): number {
  let h: number = 0;
  for (let i = 0; i < input.length; i++) {
    h = ((h << 5) - h + input.charCodeAt(i)) | 0;
  }
  return Math.abs(h);
}

function appVisualFor(appKey: string, appName: string): AppVisual {
  const label: string = (appName.length > 0 ? appName : appKey).trim();
  const seed: string = appKey.length > 0 ? appKey : label;
  const bg: string = APP_VISUAL_PALETTE[hashString(seed) % APP_VISUAL_PALETTE.length];
  const monogram: string = label.length > 0 ? label.substring(0, 1).toUpperCase() : '?';
  return {
    bg: bg,
    fg: '#FFFFFFFF',
    monogram: monogram,
  };
}

export function showHubNoDisplay(
  phase: SessionPhase,
  hasFirstFrame: boolean,
  hintCode: number,
  monitorCount: number,
  dismissed: boolean,
): boolean {
  if (dismissed || phase !== SessionPhase.Connected) {
    return false;
  }
  if (hintCode === HINT_NO_DISPLAY) {
    return true;
  }
  return !hasFirstFrame && monitorCount === 0 && hintCode === HINT_NO_DISPLAY;
}

export function formatConnectionStatus(
  phase: SessionPhase,
  sessionMessage: string,
  pathKind: string,
  rttMs: number,
  fps: number,
  strings: RcStrings,
): string {
  if (phase === SessionPhase.Connecting) {
    return sessionMessage.length > 0 ? sessionMessage : strings.hubConnecting;
  }
  if (phase === SessionPhase.WaitingConsent) {
    return strings.hubWaitingConsent;
  }
  if (phase === SessionPhase.Disconnected) {
    return sessionMessage.length > 0 ? sessionMessage : strings.hubDisconnected;
  }
  if (phase === SessionPhase.Error) {
    return sessionMessage.length > 0 ? sessionMessage : strings.hubConnFailed;
  }
  if (phase === SessionPhase.Connected) {
    const parts: string[] = [];
    if (pathKind === 'lan' || pathKind === 'lan_direct') {
      parts.push(strings.statusLanDirect);
    } else if (pathKind === 'direct' || pathKind === 'p2p') {
      parts.push(strings.statusDirect);
    } else if (pathKind === 'relay') {
      parts.push(strings.statusRelay);
    } else {
      parts.push(strings.hubConnected);
    }
    if (rttMs > 0) {
      parts.push(`${Math.round(rttMs)}ms`);
    }
    if (fps > 0) {
      parts.push(`${Math.round(fps)}fps`);
    }
    return parts.join(' · ');
  }
  return sessionMessage;
}

export function cleanWindowSubtitle(win: RunningWindowItem, strings: RcStrings): string {
  if (win.minimized) {
    return strings.hubMinimized;
  }
  const app: string = win.appName.trim();
  const title: string = win.title.trim();
  if (app.length === 0) {
    return '';
  }
  if (title.toLowerCase() === app.toLowerCase()) {
    return '';
  }
  return app;
}

function isRemoteControlApp(appKey: string): boolean {
  const k: string = appKey.toLowerCase();
  return k === 'remote-control' || k.startsWith('remote-control.exe');
}

function queryWindowRectVp(uiContext: UIContext, elementId: string): WindowRectVp | null {
  try {
    const info: componentUtils.ComponentInfo = uiContext.getComponentUtils().getRectangleById(elementId);
    if (!info || !info.size || !info.windowOffset) {
      return null;
    }
    const w: number = uiContext.px2vp(info.size.width);
    const h: number = uiContext.px2vp(info.size.height);
    if (w <= 0 || h <= 0) {
      return null;
    }
    const left: number = uiContext.px2vp(info.windowOffset.x);
    const top: number = uiContext.px2vp(info.windowOffset.y);
    return {
      left: left,
      top: top,
      right: left + w,
      bottom: top + h,
    };
  } catch {
    return null;
  }
}

function intersectRect(a: WindowRectVp, b: WindowRectVp): WindowRectVp | null {
  const left: number = Math.max(a.left, b.left);
  const top: number = Math.max(a.top, b.top);
  const right: number = Math.min(a.right, b.right);
  const bottom: number = Math.min(a.bottom, b.bottom);
  if (right <= left || bottom <= top) {
    return null;
  }
  return { left: left, top: top, right: right, bottom: bottom };
}

function expandRect(r: WindowRectVp, pad: number): WindowRectVp {
  return {
    left: r.left - pad,
    top: r.top - pad,
    right: r.right + pad,
    bottom: r.bottom + pad,
  };
}

function pointInRect(x: number, y: number, r: WindowRectVp): boolean {
  return x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
}

function extractFingerWindowPos(event: GestureEvent): [number, number] | null {
  if (event.fingerList && event.fingerList.length > 0) {
    const f = event.fingerList[0];
    return [f.globalX, f.globalY];
  }
  return null;
}

/**
 * Monitor spaces switcher pill with a single spring-animated sliding thumb
 * in horizontal Scroll content coordinates.
 */
@ComponentV2
export struct MonitorSpacesPill {
  @Param monitors: MonitorInfo[] = [];
  @Param currentIndex: number = 0;
  @Param hostMac: boolean = false;
  @Param compact: boolean = false;
  @Param hotTargetMonitorIndex: number | null = null;
  @Event onSelectMonitor: (index: number) => void = () => {};
  @Event onCreateDisplay: () => void = () => {};
  @Event onCloseVirtualDisplay: (id: string) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private thumbX: number = 0;
  @Local private thumbW: number = 0;
  @Local private thumbReady: boolean = false;

  private readonly scroller: Scroller = new Scroller();
  private readonly tabBounds: Map<string, TabLocalBounds> = new Map<string, TabLocalBounds>();
  private env: WindowEnvStore = windowEnv;
  private mounted: boolean = true;
  private thumbSyncTimer: number = -1;
  private pendingThumbAnimated: boolean = false;

  aboutToAppear(): void {
    this.mounted = true;
  }

  aboutToDisappear(): void {
    this.mounted = false;
    if (this.thumbSyncTimer !== -1) {
      clearTimeout(this.thumbSyncTimer);
      this.thumbSyncTimer = -1;
    }
  }

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get virtualCount(): number {
    let count: number = 0;
    for (let i = 0; i < this.monitors.length; i++) {
      if (this.monitors[i].isVirtual) {
        count++;
      }
    }
    return count;
  }

  @Computed
  get canAddVirtual(): boolean {
    return !this.hostMac && this.virtualCount < MAX_VIRTUAL_DISPLAYS;
  }

  @Monitor('monitors')
  onMonitorsChanged(): void {
    const validKeys: Set<string> = new Set<string>();
    for (let i = 0; i < this.monitors.length; i++) {
      validKeys.add(monitorStableKey(this.monitors[i]));
    }
    const staleKeys: string[] = [];
    this.tabBounds.forEach((_val: TabLocalBounds, key: string): void => {
      if (!validKeys.has(key)) {
        staleKeys.push(key);
      }
    });
    for (let i = 0; i < staleKeys.length; i++) {
      this.tabBounds.delete(staleKeys[i]);
    }
    this.scheduleSyncThumb(true);
  }

  @Monitor('currentIndex')
  onCurrentIndexChanged(): void {
    this.scheduleSyncThumb(true);
  }

  private scheduleSyncThumb(animated: boolean): void {
    this.pendingThumbAnimated = this.pendingThumbAnimated || animated;
    if (this.thumbSyncTimer !== -1) {
      return;
    }
    this.thumbSyncTimer = setTimeout((): void => {
      this.thumbSyncTimer = -1;
      const anim: boolean = this.pendingThumbAnimated;
      this.pendingThumbAnimated = false;
      if (!this.mounted) {
        return;
      }
      this.syncThumbToCurrent(anim);
    }, 16);
  }

  private findCurrentMonitor(): MonitorInfo | null {
    for (let i = 0; i < this.monitors.length; i++) {
      if (this.monitors[i].index === this.currentIndex) {
        return this.monitors[i];
      }
    }
    return this.monitors.length > 0 ? this.monitors[0] : null;
  }

  private syncThumbToCurrent(animated: boolean): void {
    const active: MonitorInfo | null = this.findCurrentMonitor();
    if (active === null) {
      this.thumbReady = false;
      this.thumbW = 0;
      return;
    }
    const bounds: TabLocalBounds | undefined = this.tabBounds.get(monitorStableKey(active));
    if (bounds === undefined || bounds.w <= 0) {
      return;
    }
    if (!animated || !this.thumbReady) {
      this.thumbX = bounds.x;
      this.thumbW = bounds.w;
      this.thumbReady = true;
    } else {
      animateMonitorPill(this.getUIContext(), (): void => {
        this.thumbX = bounds.x;
        this.thumbW = bounds.w;
      });
    }
    const scrollTarget: number = Math.max(0, bounds.x - 24);
    this.scroller.scrollTo({ xOffset: scrollTarget, yOffset: 0, animation: animated });
  }

  private onTabMeasured(m: MonitorInfo, newArea: Area): void {
    const x: number = typeof newArea.position.x === 'number' ? newArea.position.x : 0;
    const w: number = typeof newArea.width === 'number' ? newArea.width : 0;
    if (w <= 0) {
      return;
    }
    const key: string = monitorStableKey(m);
    const prev: TabLocalBounds | undefined = this.tabBounds.get(key);
    if (prev !== undefined && Math.abs(prev.x - x) < 0.5 && Math.abs(prev.w - w) < 0.5) {
      return;
    }
    this.tabBounds.set(key, { x: x, w: w });
    if (m.index === this.currentIndex) {
      this.scheduleSyncThumb(this.thumbReady);
    }
  }

  build() {
    Row() {
      Scroll(this.scroller) {
        Stack({ alignContent: Alignment.Start }) {
          if (this.thumbReady && this.thumbW > 0) {
            Column()
              .width(this.thumbW)
              .height(this.compact ? 26 : 30)
              .borderRadius(999)
              .backgroundColor(this.palette.segThumb)
              .border({ width: 0.7, color: this.palette.segThumbBorder, radius: 999 })
              .shadow({
                radius: 6,
                color: this.palette.segThumbShadow,
                offsetX: 0,
                offsetY: 2,
              })
              .translate({ x: this.thumbX })
              .hitTestBehavior(HitTestMode.None)
          }

          Row({ space: 2 }) {
            ForEach(this.monitors, (m: MonitorInfo, idx: number) => {
              Row({ space: 4 }) {
                Text(this.strings.monitorTitle(m.index, m.primary, m.isVirtual, virtualMonitorOrdinal(this.monitors, idx)))
                  .fontSize(this.compact ? 11.5 : 12.5)
                  .fontWeight(m.index === this.currentIndex ? 600 : FontWeight.Medium)
                  .fontColor(m.index === this.currentIndex ? this.palette.label : this.palette.label2)
                  .maxLines(1)

                if (m.shortRes.length > 0 && !this.compact) {
                  Text(m.shortRes)
                    .fontSize(10.5)
                    .fontColor(this.palette.label3)
                    .maxLines(1)
                }

                if (m.isVirtual && m.index === this.currentIndex && m.id.length > 0) {
                  Stack({ alignContent: Alignment.Center }) {
                    SymbolGlyph(RcSymbols.CLOSE)
                      .fontSize(10)
                      .fontColor([this.palette.label2])
                      .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                  }
                  .width(18)
                  .height(18)
                  .borderRadius(9)
                  .backgroundColor(this.palette.accentTint)
                  .accessibilityText(this.strings.closeVirtualDisplay)
                  .onClick(() => {
                    this.onHaptic();
                    this.onCloseVirtualDisplay(m.id);
                  })
                }
              }
              .id(monitorTabElementId(m.index))
              .height(this.compact ? 26 : 30)
              .padding({
                left: this.compact ? 9 : 11,
                right: (m.isVirtual && m.index === this.currentIndex && m.id.length > 0) ? 5 : (this.compact ? 9 : 11),
              })
              .borderRadius(999)
              .border({
                width: this.hotTargetMonitorIndex === m.index ? 1.5 : 0,
                color: this.hotTargetMonitorIndex === m.index ? this.palette.green : '#00000000',
                radius: 999,
              })
              .backgroundColor(this.hotTargetMonitorIndex === m.index ? this.palette.greenTint : '#00000000')
              .alignItems(VerticalAlign.Center)
              .onAreaChange((_oldArea: Area, newArea: Area) => {
                this.onTabMeasured(m, newArea);
              })
              .onClick(() => {
                if (m.index !== this.currentIndex) {
                  this.onHaptic();
                  this.onSelectMonitor(m.index);
                }
              })
            }, (m: MonitorInfo, idx: number) => `${monitorStableKey(m)}_v${virtualMonitorOrdinal(this.monitors, idx)}`)

            if (this.canAddVirtual) {
              Stack({ alignContent: Alignment.Center }) {
                SymbolGlyph(RcSymbols.PLUS)
                  .fontSize(this.compact ? 12 : 14)
                  .fontColor([this.palette.label2])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
              }
              .width(this.compact ? 26 : 30)
              .height(this.compact ? 26 : 30)
              .borderRadius(999)
              .backgroundColor(this.palette.accentTint)
              .accessibilityText(this.strings.createVirtualDisplay)
              .onClick(() => {
                this.onHaptic();
                this.onCreateDisplay();
              })
            }
          }
          .alignItems(VerticalAlign.Center)
        }
        .height(this.compact ? 26 : 30)
      }
      .id(HUB_MONITOR_PILL_VIEWPORT_ID)
      .scrollable(ScrollDirection.Horizontal)
      .scrollBar(BarState.Off)
      .edgeEffect(EdgeEffect.Spring)
      .clip(true)
    }
    .constraintSize({ maxWidth: '100%' })
    .padding({ left: 3, right: 3, top: 3, bottom: 3 })
    .borderRadius(999)
    .clip(true)
    .backgroundColor(this.palette.segTrack)
    .border({ width: 0.7, color: this.palette.chipBorder, radius: 999 })
    .alignItems(VerticalAlign.Center)
  }
}

/**
 * 3x3 Launchpad grid icon for the pinned "All" item in MacOsFloatingDock.
 */
@ComponentV2
struct LaunchpadGridIcon {
  @Param tileSize: number = 42;
  @Param active: boolean = false;

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Stack({ alignContent: Alignment.Center }) {
        Column({ space: 3 }) {
          ForEach([0, 1, 2], (row: number) => {
            Row({ space: 3 }) {
              ForEach([0, 1, 2], (col: number) => {
                Column()
                  .width(Math.max(4, Math.round(this.tileSize * 0.12)))
                  .height(Math.max(4, Math.round(this.tileSize * 0.12)))
                  .borderRadius(1.8)
                  .backgroundColor(
                    this.active
                      ? this.palette.label
                      : ((row + col) % 2 === 0 ? this.palette.label2 : this.palette.label3),
                  )
              }, (col: number) => `${row}_${col}`)
            }
          }, (row: number) => `${row}`)
        }
      }
      .width(Math.round(this.tileSize * 0.85))
      .height(Math.round(this.tileSize * 0.85))
      .borderRadius(Math.round(this.tileSize * 0.85 * 0.245))
      .backgroundColor(this.active ? this.palette.segThumb : this.palette.iconTileOff)
      .border({
        width: 0.6,
        color: this.palette.iconTileRing,
        radius: Math.round(this.tileSize * 0.85 * 0.245),
      })
    }
    .width(this.tileSize)
    .height(this.tileSize)
  }
}

/**
 * Lightweight GPU-only animated Dock icon tile.
 * Runs RenderService-side spring tap bounce + immediate neighbor sympathetic wave
 * with zero idle timers or per-frame JS work.
 */
@ComponentV2
struct DockIconTile {
  @Param entry: DockAppEntry = { appKey: '', appName: '', count: 0 };
  @Param index: number = 0;
  @Param tileSize: number = 42;
  @Param selected: boolean = false;
  @Param waveIndex: number = -99;
  @Param waveToken: number = 0;
  @Param iconBitmap: image.PixelMap | undefined = undefined;
  @Param isRemoteControl: boolean = false;
  @Event onSelect: () => void = () => {};

  @Local private animScaleX: number = 1.0;
  @Local private animScaleY: number = 1.0;
  @Local private animOffsetY: number = 0;

  private env: WindowEnvStore = windowEnv;
  private settleTimerId: number = -1;

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  aboutToDisappear(): void {
    this.clearSettleTimer();
  }

  private clearSettleTimer(): void {
    if (this.settleTimerId >= 0) {
      clearTimeout(this.settleTimerId);
      this.settleTimerId = -1;
    }
  }

  @Monitor('waveToken')
  onWaveTokenChanged(): void {
    if (this.waveToken <= 0) {
      return;
    }
    const dist: number = Math.abs(this.index - this.waveIndex);
    if (dist > 1) {
      return;
    }
    this.clearSettleTimer();
    const peakY: number = dist === 0 ? -10 : -4.5;
    const peakScale: number = dist === 0 ? 1.12 : 1.05;
    const upMs: number = dist === 0 ? 130 : 120;
    const settleDelayMs: number = dist === 0 ? 115 : 105;

    try {
      this.getUIContext().animateTo({ duration: upMs, curve: Curve.FastOutSlowIn }, () => {
        this.animOffsetY = peakY;
        this.animScaleX = peakScale;
        this.animScaleY = peakScale;
      });
    } catch {
      this.animOffsetY = peakY;
      this.animScaleX = peakScale;
      this.animScaleY = peakScale;
    }

    this.settleTimerId = setTimeout(() => {
      this.settleTimerId = -1;
      try {
        this.getUIContext().animateTo(
          { curve: curves.springMotion(dist === 0 ? 0.32 : 0.36, dist === 0 ? 0.72 : 0.78) },
          () => {
            this.animOffsetY = 0;
            this.animScaleX = 1.0;
            this.animScaleY = 1.0;
          },
        );
      } catch {
        this.animOffsetY = 0;
        this.animScaleX = 1.0;
        this.animScaleY = 1.0;
      }
    }, settleDelayMs);
  }

  private handleTouch(event: TouchEvent): void {
    if (event.type === TouchType.Down) {
      this.clearSettleTimer();
      try {
        this.getUIContext().animateTo({ duration: 80, curve: Curve.EaseOut }, () => {
          this.animScaleX = 1.05;
          this.animScaleY = 0.91;
          this.animOffsetY = 1.5;
        });
      } catch {
        this.animScaleX = 1.05;
        this.animScaleY = 0.91;
        this.animOffsetY = 1.5;
      }
    } else if ((event.type === TouchType.Up || event.type === TouchType.Cancel) && this.settleTimerId < 0) {
      try {
        this.getUIContext().animateTo({ curve: curves.springMotion(0.30, 0.78) }, () => {
          this.animScaleX = 1.0;
          this.animScaleY = 1.0;
          this.animOffsetY = 0;
        });
      } catch {
        this.animScaleX = 1.0;
        this.animScaleY = 1.0;
        this.animOffsetY = 0;
      }
    }
  }

  build() {
    Column({ space: 3 }) {
      Stack({ alignContent: Alignment.Center }) {
        if (this.iconBitmap !== undefined) {
          // Real Windows app icons float pure and unboxed on the glass Dock (matching Android).
          Image(this.iconBitmap)
            .width(this.tileSize)
            .height(this.tileSize)
            .objectFit(ImageFit.Contain)
            .draggable(false)
        } else if (this.isRemoteControl) {
          Image($r('app.media.app_icon'))
            .width(Math.round(this.tileSize * 0.85))
            .height(Math.round(this.tileSize * 0.85))
            .borderRadius(Math.round(this.tileSize * 0.85 * 0.245))
            .objectFit(ImageFit.Cover)
            .draggable(false)
        } else {
          Stack({ alignContent: Alignment.Center }) {
            Text(appVisualFor(this.entry.appKey, this.entry.appName).monogram)
              .fontSize(Math.round(this.tileSize * 0.38))
              .fontWeight(FontWeight.Bold)
              .fontColor(appVisualFor(this.entry.appKey, this.entry.appName).fg)
          }
          .width(Math.round(this.tileSize * 0.85))
          .height(Math.round(this.tileSize * 0.85))
          .borderRadius(Math.round(this.tileSize * 0.85 * 0.245))
          .backgroundColor(appVisualFor(this.entry.appKey, this.entry.appName).bg)
        }
      }
      .width(this.tileSize)
      .height(this.tileSize)

      Column()
        .width(this.selected ? 5 : 4)
        .height(this.selected ? 5 : 4)
        .borderRadius(2.5)
        .backgroundColor(this.selected ? this.palette.dockDot : '#00000000')
    }
    .alignItems(HorizontalAlign.Center)
    .scale({ x: this.animScaleX, y: this.animScaleY })
    .translate({ x: 0, y: this.animOffsetY })
    .accessibilityText(this.entry.appName)
    .onTouch((event: TouchEvent) => this.handleTouch(event))
    .onClick(() => this.onSelect())
  }
}

/**
 * Floating HarmonyOS Liquid Glass app filter dock.
 * - Uses native RenderService `BlurStyle.COMPONENT_ULTRA_THIN` + liquid-glass vertical sheen
 *   in both landscape and portrait for crisp glass translucency with minimal GPU overhead.
 * - Provides 14vp unclipped top headroom so icons bounce cleanly above the glass tray rim.
 */
@ComponentV2
export struct MacOsFloatingDock {
  @Param apps: DockAppEntry[] = [];
  @Param selectedAppKey: string | null = null;
  @Param availableWidth: number = 320;
  @Param sideBySide: boolean = false;
  @Param assetsRevision: number = 0;
  @Param store: RcAppStore = rcAppStore;
  @Event onSelectApp: (appKey: string | null) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private waveIndex: number = -99;
  @Local private waveToken: number = 0;
  @Local private allBounceY: number = 0;
  @Local private allScale: number = 1.0;

  private env: WindowEnvStore = windowEnv;
  private allTimerId: number = -1;

  aboutToDisappear(): void {
    if (this.allTimerId >= 0) {
      clearTimeout(this.allTimerId);
      this.allTimerId = -1;
    }
  }

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get metrics(): DockMetrics {
    return computeDockMetrics(this.availableWidth, this.apps.length + 1, this.sideBySide);
  }

  @Computed
  get trayRadius(): number {
    return this.sideBySide ? 20 : 22;
  }

  @Computed
  get padH(): number {
    return this.sideBySide ? 9 : 11;
  }

  @Computed
  get trayHeight(): number {
    return this.metrics.tileDp + 18;
  }

  @Computed
  get dockWidth(): number {
    const maxW: number = Math.max(120, this.availableWidth);
    if (this.metrics.needsScroll) {
      return maxW;
    }
    const appCount: number = this.apps.length;
    const appsRowW: number = appCount > 0
      ? appCount * this.metrics.tileDp + (appCount - 1) * this.metrics.gapDp
      : 0;
    const contentW: number = this.padH * 2
      + this.metrics.tileDp
      + this.metrics.gapDp * 2
      + 1
      + appsRowW;
    return Math.min(maxW, Math.ceil(contentW));
  }

  @Computed
  get liquidGlassStops(): Array<[string, number]> {
    if (this.env.isDark) {
      return [
        ['#3DFFFFFF', 0.0],
        ['#18FFFFFF', 0.16],
        ['#42181C26', 0.55],
        ['#5E10131C', 1.0],
      ];
    }
    return [
      ['#CCFFFFFF', 0.0],
      ['#8CFFFFFF', 0.24],
      ['#73E8EEF8', 1.0],
    ];
  }

  private resolveDockBitmap(appKey: string): image.PixelMap | undefined {
    const rev: number = this.assetsRevision;
    if (rev < 0) {
      return undefined;
    }
    const dockAsset: DockIconAsset | undefined = this.store.dockIcons.get(appKey);
    if (dockAsset !== undefined) {
      return dockAsset.bitmap;
    }
    return this.store.appIcons.get(appKey);
  }

  private triggerWave(idx: number): void {
    this.waveIndex = idx;
    this.waveToken += 1;
  }

  private triggerAllBounce(): void {
    if (this.allTimerId >= 0) {
      clearTimeout(this.allTimerId);
      this.allTimerId = -1;
    }
    try {
      this.getUIContext().animateTo({ duration: 120, curve: Curve.FastOutSlowIn }, () => {
        this.allBounceY = -8;
        this.allScale = 1.1;
      });
    } catch {
      this.allBounceY = -8;
      this.allScale = 1.1;
    }
    this.allTimerId = setTimeout(() => {
      this.allTimerId = -1;
      try {
        this.getUIContext().animateTo({ curve: curves.springMotion(0.32, 0.72) }, () => {
          this.allBounceY = 0;
          this.allScale = 1.0;
        });
      } catch {
        this.allBounceY = 0;
        this.allScale = 1.0;
      }
    }, 110);
  }

  @Builder
  private buildDockContent(): void {
    Row({ space: this.metrics.gapDp }) {
      // Pinned "All" Launchpad tile
      Column({ space: 3 }) {
        LaunchpadGridIcon({
          tileSize: this.metrics.tileDp,
          active: this.selectedAppKey === null,
        })
        Column()
          .width(this.selectedAppKey === null ? 5 : 4)
          .height(this.selectedAppKey === null ? 5 : 4)
          .borderRadius(2.5)
          .backgroundColor(this.selectedAppKey === null ? this.palette.dockDot : '#00000000')
      }
      .alignItems(HorizontalAlign.Center)
      .scale({ x: this.allScale, y: this.allScale })
      .translate({ x: 0, y: this.allBounceY })
      .accessibilityText(this.strings.hubAllApps)
      .onClick(() => {
        this.onHaptic();
        this.triggerAllBounce();
        this.triggerWave(-1);
        if (this.selectedAppKey !== null) {
          this.onSelectApp(null);
        }
      })

      // Pinned divider
      Column()
        .width(1)
        .height(Math.round(this.metrics.tileDp * 0.62))
        .backgroundColor(this.env.isDark ? '#38FFFFFF' : '#40142038')
        .margin({ bottom: 6 })

      // Scrollable app list with unclipped bounce headroom
      if (this.metrics.needsScroll) {
        Scroll() {
          Row({ space: this.metrics.gapDp }) {
            ForEach(this.apps, (entry: DockAppEntry, index: number) => {
              DockIconTile({
                entry: entry,
                index: index,
                tileSize: this.metrics.tileDp,
                selected: this.selectedAppKey === entry.appKey,
                waveIndex: this.waveIndex,
                waveToken: this.waveToken,
                iconBitmap: this.resolveDockBitmap(entry.appKey),
                isRemoteControl: isRemoteControlApp(entry.appKey),
                onSelect: () => {
                  this.onHaptic();
                  this.triggerWave(index);
                  this.onSelectApp(this.selectedAppKey === entry.appKey ? null : entry.appKey);
                },
              })
            }, (entry: DockAppEntry) => entry.appKey)
          }
          .padding({ left: 2, right: 6, top: DOCK_BOUNCE_HEADROOM })
          .alignItems(VerticalAlign.Bottom)
        }
        .scrollable(ScrollDirection.Horizontal)
        .scrollBar(BarState.Off)
        .edgeEffect(EdgeEffect.Spring)
        .fadingEdge(true, { fadingEdgeLength: LengthMetrics.vp(16) })
        .layoutWeight(1)
        .height(this.metrics.tileDp + 8 + DOCK_BOUNCE_HEADROOM)
        .clip(false)
      } else {
        Row({ space: this.metrics.gapDp }) {
          ForEach(this.apps, (entry: DockAppEntry, index: number) => {
            DockIconTile({
              entry: entry,
              index: index,
              tileSize: this.metrics.tileDp,
              selected: this.selectedAppKey === entry.appKey,
              waveIndex: this.waveIndex,
              waveToken: this.waveToken,
              iconBitmap: this.resolveDockBitmap(entry.appKey),
              isRemoteControl: isRemoteControlApp(entry.appKey),
              onSelect: () => {
                this.onHaptic();
                this.triggerWave(index);
                this.onSelectApp(this.selectedAppKey === entry.appKey ? null : entry.appKey);
              },
            })
          }, (entry: DockAppEntry) => entry.appKey)
        }
        .padding({ top: DOCK_BOUNCE_HEADROOM })
        .alignItems(VerticalAlign.Bottom)
      }
    }
    .padding({
      left: this.padH,
      right: this.padH,
      bottom: 5,
    })
    .alignItems(VerticalAlign.Bottom)
    .clip(false)
  }

  build() {
    Stack({ alignContent: Alignment.Bottom }) {
      // Native HarmonyOS Liquid Glass tray sized tightly to the Dock icon count
      Column()
        .width(this.dockWidth)
        .height(this.trayHeight)
        .borderRadius(this.trayRadius)
        .backgroundBlurStyle(BlurStyle.COMPONENT_ULTRA_THIN, {
          colorMode: this.env.isDark ? ThemeColorMode.DARK : ThemeColorMode.LIGHT,
          adaptiveColor: AdaptiveColor.DEFAULT,
          scale: 0.85,
        })
        .linearGradient({
          angle: 180,
          colors: this.liquidGlassStops,
        })
        .border({
          width: 0.85,
          color: this.env.isDark ? '#4DFFFFFF' : '#E0FFFFFF',
          radius: this.trayRadius,
        })
        .shadow({
          radius: this.sideBySide ? 18 : 22,
          color: this.env.isDark ? '#59000000' : '#26142038',
          offsetX: 0,
          offsetY: 7,
        })
        .hitTestBehavior(HitTestMode.None)

      this.buildDockContent()
    }
    .width(this.dockWidth)
    .clip(false)
  }
}

/**
 * Single Mission Control window thumbnail card.
 * Long-press + pan fling gesture is mounted ONLY when `flingEnabled` is true.
 */
@ComponentV2
struct WindowThumbCard {
  @Param win: RunningWindowItem = new RunningWindowItem({
    hwnd: 0,
    id: '',
    appKey: '',
    appName: '',
    title: '',
  });
  @Param cardHeight: number = 112;
  @Param isActive: boolean = false;
  @Param isDraggingThis: boolean = false;
  @Param flingEnabled: boolean = false;
  @Param assetsRevision: number = 0;
  @Param store: RcAppStore = rcAppStore;
  @Event onTapCard: (win: RunningWindowItem) => void = () => {};
  @Event onFlingStart: (win: RunningWindowItem, gx: number, gy: number) => void = () => {};
  @Event onFlingMove: (gx: number, gy: number) => void = () => {};
  @Event onFlingEnd: () => void = () => {};
  @Event onFlingCancel: () => void = () => {};

  @Local private pressed: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  private resolveThumb(): image.PixelMap | undefined {
    const rev: number = this.assetsRevision;
    if (rev < 0) {
      return undefined;
    }
    return this.store.windowThumbs.get(this.win.id) ?? this.store.windowThumbs.get(String(this.win.hwnd));
  }

  private resolveAppIcon(): image.PixelMap | undefined {
    const rev: number = this.assetsRevision;
    if (rev < 0) {
      return undefined;
    }
    return this.store.appIcons.get(this.win.appKey);
  }

  private setPressed(next: boolean): void {
    if (this.pressed === next) {
      return;
    }
    animateScale(this.getUIContext(), next, (): void => {
      this.pressed = next;
    });
  }

  @Builder
  private buildCardBody(): void {
    Stack({ alignContent: Alignment.BottomStart }) {
      // Preview thumbnail or clean app fallback
      if (this.resolveThumb() !== undefined) {
        Image(this.resolveThumb()!)
          .width('100%')
          .height('100%')
          .objectFit(ImageFit.Cover)
      } else {
        Stack({ alignContent: Alignment.Center }) {
          Column()
            .width('100%')
            .height('100%')
            .linearGradient({
              angle: 180,
              colors: this.env.isDark
                ? [['#FF1B1E28', 0.0], ['#FF11131A', 1.0]]
                : [['#FFE6ECF5', 0.0], ['#FFDCE3EE', 1.0]],
            })

          if (isRemoteControlApp(this.win.appKey)) {
            Image($r('app.media.app_icon'))
              .width(34)
              .height(34)
              .borderRadius(8)
              .objectFit(ImageFit.Cover)
              .opacity(this.win.minimized ? 0.55 : 0.92)
              .margin({ bottom: 20 })
          } else if (this.resolveAppIcon() !== undefined) {
            Image(this.resolveAppIcon()!)
              .width(34)
              .height(34)
              .borderRadius(8)
              .objectFit(ImageFit.Contain)
              .opacity(this.win.minimized ? 0.55 : 0.92)
              .margin({ bottom: 20 })
          } else {
            Stack({ alignContent: Alignment.Center }) {
              Text(appVisualFor(this.win.appKey, this.win.appName).monogram)
                .fontSize(16)
                .fontWeight(FontWeight.Bold)
                .fontColor(appVisualFor(this.win.appKey, this.win.appName).fg)
            }
            .width(34)
            .height(34)
            .borderRadius(9)
            .backgroundColor(appVisualFor(this.win.appKey, this.win.appName).bg)
            .opacity(this.win.minimized ? 0.55 : 0.92)
            .margin({ bottom: 20 })
          }
        }
        .width('100%')
        .height('100%')
      }

      // Bottom gradient scrim for legible title
      Column()
        .width('100%')
        .height('54%')
        .linearGradient({
          angle: 180,
          colors: [['#00000000', 0.0], ['#B8090B10', 1.0]],
        })
        .hitTestBehavior(HitTestMode.None)

      // Title + app badge row
      Row({ space: 6 }) {
        if (isRemoteControlApp(this.win.appKey)) {
          Image($r('app.media.app_icon'))
            .width(18)
            .height(18)
            .borderRadius(4)
            .objectFit(ImageFit.Cover)
        } else if (this.resolveAppIcon() !== undefined) {
          Image(this.resolveAppIcon()!)
            .width(18)
            .height(18)
            .borderRadius(4)
            .objectFit(ImageFit.Contain)
        } else {
          Stack({ alignContent: Alignment.Center }) {
            Text(appVisualFor(this.win.appKey, this.win.appName).monogram)
              .fontSize(9.5)
              .fontWeight(FontWeight.Bold)
              .fontColor(appVisualFor(this.win.appKey, this.win.appName).fg)
          }
          .width(18)
          .height(18)
          .borderRadius(5)
          .backgroundColor(appVisualFor(this.win.appKey, this.win.appName).bg)
        }

        Column({ space: 1 }) {
          Text(this.win.title.length > 0 ? this.win.title : this.win.appName)
            .fontSize(11.5)
            .fontWeight(600)
            .fontColor('#FFF5F5F7')
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })

          if (cleanWindowSubtitle(this.win, this.strings).length > 0) {
            Text(cleanWindowSubtitle(this.win, this.strings))
              .fontSize(10)
              .fontColor(this.win.minimized ? '#FFFFD60A' : '#B3EBEBF5')
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)
      }
      .width('100%')
      .padding({ left: 8, right: 8, bottom: 7, top: 4 })
      .alignItems(VerticalAlign.Center)
    }
    .width('100%')
    .height(this.cardHeight)
    .borderRadius(12)
    .clip(true)
    .backgroundColor(this.palette.bgCard)
    .border({
      width: this.isActive ? 1.5 : 0.8,
      color: this.isActive ? this.palette.accent : this.palette.chipBorder,
      radius: 12,
    })
    .opacity(this.isDraggingThis ? 0.35 : (this.win.minimized ? 0.78 : 1.0))
    .scale({
      x: this.pressed ? SCALE_PRESS_PILL : 1.0,
      y: this.pressed ? SCALE_PRESS_PILL : 1.0,
    })
    .onTouch((ev: TouchEvent) => {
      if (ev.type === TouchType.Down) {
        this.setPressed(true);
      } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
        this.setPressed(false);
      }
    })
    .onClick(() => {
      if (!this.isDraggingThis) {
        this.onTapCard(this.win);
      }
    })
  }

  build() {
    if (this.flingEnabled) {
      Column() {
        this.buildCardBody()
      }
      .width('100%')
      .priorityGesture(
        GestureGroup(
          GestureMode.Sequence,
          LongPressGesture({ repeat: false, duration: 240 })
            .onAction((event: GestureEvent) => {
              const pos: [number, number] | null = extractFingerWindowPos(event);
              if (pos !== null) {
                this.onFlingStart(this.win, pos[0], pos[1]);
              }
            })
            .onActionCancel(() => {
              this.onFlingCancel();
            }),
          PanGesture({ fingers: 1, distance: 1, direction: PanDirection.All })
            .onActionUpdate((event: GestureEvent) => {
              const pos: [number, number] | null = extractFingerWindowPos(event);
              if (pos !== null) {
                this.onFlingMove(pos[0], pos[1]);
              }
            })
            .onActionEnd(() => {
              this.onFlingEnd();
            })
            .onActionCancel(() => {
              this.onFlingCancel();
            }),
        )
          .onCancel(() => {
            this.onFlingCancel();
          }),
      )
    } else {
      Column() {
        this.buildCardBody()
      }
      .width('100%')
    }
  }
}

/**
 * Hub live desktop preview stage (TV frame + video surface + status/no-display overlays).
 */
@ComponentV2
struct HubLiveDesktop {
  @Param phase: SessionPhase = SessionPhase.Idle;
  @Param sessionMessage: string = '';
  @Param hasFirstFrame: boolean = false;
  @Param streamMeta: StreamMeta = new StreamMeta();
  @Param frameWidth: number = 320;
  @Param frameHeight: number = 180;
  @Param showNoDisplay: boolean = false;
  @Param hostMac: boolean = false;
  @Param vdriverStatus: number = 0;
  @Param vdriverError: string = '';
  @Param hotDropTarget: boolean = false;
  @Param occluded: boolean = false;
  @Param store: RcAppStore = rcAppStore;
  @Event onEnterFullscreen: () => void = () => {};
  @Event onReconnect: () => void = () => {};
  @Event onInstallDriver: () => void = () => {};
  @Event onCreateDisplay: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get compactStage(): boolean {
    return this.frameHeight < 220;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      // Live video surface when connected and display is available
      if (this.phase === SessionPhase.Connected && !this.showNoDisplay) {
        HubStageVideoSurface({
          streamWidth: this.streamMeta.width,
          streamHeight: this.streamMeta.height,
          frameWidth: this.frameWidth,
          frameHeight: this.frameHeight,
          outerCornerRadius: HUB_TV_CORNER_RADIUS,
          darkTheme: this.env.isDark,
          layer: AppLayer.Hub,
          surfaceKey: 'rc_hub_stage_surface',
          onAttachSurface: (layer: AppLayer, surfaceId: string): boolean => {
            return this.store.attachSurface(layer, surfaceId);
          },
          onDetachSurface: (layer: AppLayer, surfaceId: string): void => {
            this.store.detachSurface(layer, surfaceId);
          },
          occluded: this.occluded,
        })
      }

      // Overlay states
      if (this.showNoDisplay) {
        Stack({ alignContent: Alignment.Center }) {
          if (this.hostMac) {
            MacNoDisplayHintContent({ compact: this.compactStage })
          } else {
            NoDisplayHintContent({
              vdriverStatus: this.vdriverStatus,
              vdriverError: this.vdriverError,
              hostMac: this.hostMac,
              compact: this.compactStage,
              onInstallDriver: () => this.onInstallDriver(),
              onCreateDisplay: () => this.onCreateDisplay(),
              onHaptic: () => this.onHaptic(),
            })
          }
        }
        .width('100%')
        .height('100%')
        .padding(14)
        .backgroundColor(this.env.isDark ? '#E6101219' : '#EBEDF2FA')
      } else if (
        this.phase === SessionPhase.Connecting ||
        this.phase === SessionPhase.WaitingConsent ||
        (this.phase === SessionPhase.Connected && !this.hasFirstFrame)
      ) {
        Column({ space: 10 }) {
          SubtleGlassRing({
            ringSize: this.compactStage ? 46 : 56,
            lightSurface: !this.env.isDark,
          }) {
            LoadingProgress()
              .width(this.compactStage ? 22 : 26)
              .height(this.compactStage ? 22 : 26)
              .color(this.palette.label)
          }

          Text(
            this.phase === SessionPhase.WaitingConsent
              ? this.strings.hubWaitingConsent
              : (this.phase === SessionPhase.Connected ? this.strings.hubLoadingFrame : this.strings.hubConnecting),
          )
            .fontSize(12.5)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.palette.label2)
            .maxLines(2)
            .textAlign(TextAlign.Center)
        }
        .padding(16)
        .alignItems(HorizontalAlign.Center)
        .hitTestBehavior(HitTestMode.None)
      } else if (this.phase === SessionPhase.Disconnected || this.phase === SessionPhase.Error) {
        Column({ space: 10 }) {
          Text(
            this.sessionMessage.length > 0
              ? this.sessionMessage
              : (this.phase === SessionPhase.Error ? this.strings.hubConnFailed : this.strings.hubDisconnected),
          )
            .fontSize(13)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.palette.label2)
            .maxLines(2)
            .textAlign(TextAlign.Center)

          LiquidRowPillButton({
            text: this.strings.hubReconnect,
            primary: true,
            darkOverlay: this.env.isDark,
            onAction: () => this.onReconnect(),
            onHaptic: () => this.onHaptic(),
          })
        }
        .padding(16)
        .alignItems(HorizontalAlign.Center)
      } else if (this.phase === SessionPhase.Connected && this.hasFirstFrame) {
        // Subtle bottom-right tap-for-fullscreen pill
        Stack({ alignContent: Alignment.BottomEnd }) {
          Row({ space: 4 }) {
            Text(this.strings.hubTapFullscreen)
              .fontSize(11)
              .fontWeight(FontWeight.Medium)
              .fontColor('#E6FFFFFF')
          }
          .padding({ left: 9, right: 9, top: 4, bottom: 4 })
          .borderRadius(999)
          .backgroundColor('#7A0D0E14')
          .border({ width: 0.6, color: '#2EFFFFFF', radius: 999 })
          .margin({ right: 10, bottom: 10 })
        }
        .width('100%')
        .height('100%')
        .hitTestBehavior(HitTestMode.None)
      }
    }
    .id(HUB_TV_STAGE_ID)
    .width(this.frameWidth)
    .height(this.frameHeight)
    .borderRadius(HUB_TV_CORNER_RADIUS)
    .clip(true)
    .backgroundColor(this.env.isDark ? '#FF0A0B0F' : '#FFDCE3EE')
    .border({
      width: this.hotDropTarget ? 2.0 : 0.9,
      color: this.hotDropTarget ? this.palette.green : this.palette.rimLo,
      radius: HUB_TV_CORNER_RADIUS,
    })
    .onClick(() => {
      if (this.phase === SessionPhase.Connected && !this.showNoDisplay) {
        this.onHaptic();
        this.onEnterFullscreen();
      }
    })
  }
}

/**
 * Hub screen: live desktop stage, monitor spaces switcher, Mission Control window grid
 * with multi-monitor drag-to-move fling, and floating macOS-style app filter dock.
 */
@ComponentV2
export struct HubScreen {
  @Param store: RcAppStore = rcAppStore;
  @Param stats: LiveStatsStore = liveStatsStore;
  @Param env: WindowEnvStore = windowEnv;
  @Param occluded: boolean = false;
  @Event onBack: () => void = () => {
    rcAppStore.backToDevices();
  };
  @Event onEnterFullscreen: (win?: RunningWindowItem | null) => void = (win?: RunningWindowItem | null) => {
    rcAppStore.enterFullscreen(win);
  };
  @Event onToggleOrientation: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private selectedAppKey: string | null = null;
  @Local private bodyWidth: number = 0;
  @Local private bodyHeight: number = 0;
  @Local private bodyPosX: number = 0;
  @Local private bodyPosY: number = 0;
  @Local private rootOffsetX: number = 0;
  @Local private rootOffsetY: number = 0;
  @Local private portraitTopBarH: number = 96;

  // Card fling state
  @Local private draggingWin: RunningWindowItem | null = null;
  @Local private ghostWindowX: number = 0;
  @Local private ghostWindowY: number = 0;
  @Local private hotTargetMonitorIndex: number | null = null;
  @Local private hotTargetIsTv: boolean = false;

  // Fling onboarding overlay state
  @Local private showFlingTutorial: boolean = false;

  // Stable card ordering memory across Hub session
  private shownHwndOrder: number[] = [];
  private lastTapWindowId: string = '';
  private lastTapMs: number = 0;
  private flingTutorialChecked: boolean = false;

  aboutToAppear(): void {
    if (this.env.windowWidthVp > 0 && this.env.windowHeightVp > 0) {
      this.bodyWidth = Math.max(0, this.env.windowWidthVp - this.env.safeLeft - this.env.safeRight);
      this.bodyHeight = Math.max(0, this.env.windowHeightVp - this.env.safeTop - this.env.safeBottom);
      this.bodyPosX = this.env.safeLeft;
      this.bodyPosY = this.env.safeTop;
    }
  }

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get pcAspectRatio(): number {
    const monitors: MonitorInfo[] = this.store.monitors;
    let fallbackMonitor: MonitorInfo | null = null;
    for (let i = 0; i < monitors.length; i++) {
      const m: MonitorInfo = monitors[i];
      if (m.width > 0 && m.height > 0) {
        if (m.primary) {
          return m.width / m.height;
        }
        if (fallbackMonitor === null) {
          fallbackMonitor = m;
        }
      }
    }
    if (fallbackMonitor !== null) {
      return fallbackMonitor.width / fallbackMonitor.height;
    }
    if (this.store.streamMeta.width > 0 && this.store.streamMeta.height > 0) {
      return this.store.streamMeta.width / this.store.streamMeta.height;
    }
    return 16 / 9;
  }

  @Computed
  get showNoDisplay(): boolean {
    return showHubNoDisplay(
      this.store.sessionPhase,
      this.store.hasFirstFrame,
      this.store.hintCode,
      this.store.monitors.length,
      this.store.noDisplayDismissed,
    );
  }

  @Computed
  get showHalo(): boolean {
    return (
      this.store.sessionPhase === SessionPhase.Connected &&
      this.store.hasFirstFrame &&
      !this.showNoDisplay
    );
  }

  @Computed
  get flingEnabled(): boolean {
    return (
      this.store.sessionPhase === SessionPhase.Connected &&
      this.store.monitors.length >= 2
    );
  }

  @Computed
  get showFloatingDock(): boolean {
    return this.dockApps.length >= 2;
  }

  @Computed
  get compactDock(): boolean {
    return this.bodyWidth < 480 || this.bodyHeight < 520;
  }

  @Computed
  get dockRoom(): number {
    if (!this.showFloatingDock) {
      return 0;
    }
    const dockH: number = this.compactDock ? 58 : 72;
    return dockH + DOCK_BOUNCE_HEADROOM;
  }

  @Computed
  get wideTopBarH(): number {
    return this.bodyHeight < 520 ? HUB_WIDE_TOP_BAR_COMPACT_H : HUB_WIDE_TOP_BAR_H;
  }

  @Computed
  get wideContentTopOffset(): number {
    return this.wideTopBarH + HUB_TOP_BAR_GAP;
  }

  @Computed
  get layout(): HubLayoutResult {
    const aw: number = Math.max(1, this.bodyWidth - HUB_PAD_H * 2);
    const wideAh: number = Math.max(1, this.bodyHeight - this.wideContentTopOffset);
    const stackedTopH: number = this.store.monitors.length > 0
      ? Math.max(96, this.portraitTopBarH)
      : this.portraitTopBarH;
    const stackedAh: number = Math.max(1, this.bodyHeight - stackedTopH);
    return HubLayout.compute(aw, wideAh, this.pcAspectRatio, this.dockRoom, null, stackedAh);
  }

  @Computed
  get topBarOffset(): number {
    return this.layout.sideBySide ? this.wideContentTopOffset : this.portraitTopBarH;
  }

  @Computed
  get monitorWindows(): RunningWindowItem[] {
    return this.store.windows;
  }

  @Computed
  get dockApps(): DockAppEntry[] {
    const source: RunningWindowItem[] = this.monitorWindows;
    const map: Map<string, DockAppEntry> = new Map<string, DockAppEntry>();
    const ordered: DockAppEntry[] = [];
    for (let i = 0; i < source.length; i++) {
      const w: RunningWindowItem = source[i];
      const key: string = w.appKey.length > 0 ? w.appKey : w.appName;
      if (key.length === 0) {
        continue;
      }
      const existing: DockAppEntry | undefined = map.get(key);
      if (existing !== undefined) {
        existing.count += 1;
      } else {
        const entry: DockAppEntry = {
          appKey: key,
          appName: w.appName.length > 0 ? w.appName : key,
          count: 1,
        };
        map.set(key, entry);
        ordered.push(entry);
      }
    }
    return ordered;
  }

  @Computed
  get visibleWindows(): RunningWindowItem[] {
    const base: RunningWindowItem[] = this.monitorWindows;
    let filtered: RunningWindowItem[] = base;
    if (this.selectedAppKey !== null) {
      const targetKey: string = this.selectedAppKey;
      filtered = [];
      for (let i = 0; i < base.length; i++) {
        const key: string = base[i].appKey.length > 0 ? base[i].appKey : base[i].appName;
        if (key === targetKey) {
          filtered.push(base[i]);
        }
      }
    }
    const ordered: RunningWindowItem[] = keepCardOrder(this.shownHwndOrder, filtered);
    const nextOrder: number[] = [];
    for (let i = 0; i < ordered.length; i++) {
      nextOrder.push(ordered[i].hwnd);
    }
    this.shownHwndOrder = nextOrder;
    return ordered;
  }

  @Computed
  get statusSubtitle(): string {
    return formatConnectionStatus(
      this.store.sessionPhase,
      this.store.sessionMessage,
      this.stats.pathKind,
      this.stats.rttMs,
      this.stats.fps,
      this.strings,
    );
  }

  @Computed
  get statusDotColor(): string {
    if (this.store.sessionPhase === SessionPhase.Connected) {
      return this.palette.green;
    }
    if (
      this.store.sessionPhase === SessionPhase.Connecting ||
      this.store.sessionPhase === SessionPhase.WaitingConsent
    ) {
      return this.palette.warn;
    }
    return this.palette.red;
  }

  @Computed
  get gridColumnsTemplate(): string {
    const cols: number = Math.max(1, this.layout.columns);
    const parts: string[] = [];
    for (let i = 0; i < cols; i++) {
      parts.push('1fr');
    }
    return parts.join(' ');
  }

  @Computed
  get gridCardHeight(): number {
    const cols: number = Math.max(1, this.layout.columns);
    const cardW: number = Math.max(
      1,
      (this.layout.list.w - (cols - 1) * HubLayout.CARD_GAP) / cols,
    );
    return HubLayout.cardHeight(cardW);
  }

  @Monitor('store.sessionPhase', 'store.monitors')
  onConnectionOrMonitorsChanged(): void {
    if (!this.flingEnabled && this.draggingWin !== null) {
      this.clearFlingState();
    }
    this.maybeTriggerFlingTutorial();
  }

  @Monitor('store.windows')
  onWindowsChanged(): void {
    if (this.selectedAppKey !== null) {
      let exists: boolean = false;
      for (let i = 0; i < this.dockApps.length; i++) {
        if (this.dockApps[i].appKey === this.selectedAppKey) {
          exists = true;
          break;
        }
      }
      if (!exists) {
        this.selectedAppKey = null;
      }
    }
    this.maybeTriggerFlingTutorial();
  }

  @Monitor('store.currentMonitorIndex')
  onMonitorSwitched(): void {
    this.selectedAppKey = null;
  }

  private maybeTriggerFlingTutorial(): void {
    if (this.flingTutorialChecked || this.showFlingTutorial) {
      return;
    }
    if (this.flingEnabled && this.store.windows.length > 0) {
      this.flingTutorialChecked = true;
      if (OnboardingStore.shouldShow(getActiveAbilityContext(), OnboardingModule.HubFling)) {
        this.showFlingTutorial = true;
      }
    }
  }

  private clearFlingState(): void {
    this.draggingWin = null;
    this.hotTargetMonitorIndex = null;
    this.hotTargetIsTv = false;
  }

  private resolveDropTarget(gx: number, gy: number): [number | null, boolean] {
    const uiContext: UIContext = this.getUIContext();
    const viewport: WindowRectVp | null = queryWindowRectVp(uiContext, HUB_MONITOR_PILL_VIEWPORT_ID);
    const monitors: MonitorInfo[] = this.store.monitors;

    if (viewport !== null) {
      for (let i = 0; i < monitors.length; i++) {
        const m: MonitorInfo = monitors[i];
        const tabRect: WindowRectVp | null = queryWindowRectVp(uiContext, monitorTabElementId(m.index));
        if (tabRect === null) {
          continue;
        }
        const clipped: WindowRectVp | null = intersectRect(tabRect, viewport);
        if (clipped === null) {
          continue;
        }
        const expanded: WindowRectVp = expandRect(clipped, HUB_FLING_TAB_EXPAND_VP);
        if (pointInRect(gx, gy, expanded)) {
          return [m.index, false];
        }
      }
    }

    // TV rect is NOT expanded
    const tvRect: WindowRectVp | null = queryWindowRectVp(uiContext, HUB_TV_STAGE_ID);
    if (tvRect !== null && pointInRect(gx, gy, tvRect)) {
      return [this.store.currentMonitorIndex, true];
    }
    return [null, false];
  }

  private handleFlingStart(win: RunningWindowItem, gx: number, gy: number): void {
    if (!this.flingEnabled) {
      return;
    }
    this.onHaptic();
    this.draggingWin = win;
    this.ghostWindowX = gx;
    this.ghostWindowY = gy;
    const hit: [number | null, boolean] = this.resolveDropTarget(gx, gy);
    this.hotTargetMonitorIndex = hit[0];
    this.hotTargetIsTv = hit[1];
  }

  private handleFlingMove(gx: number, gy: number): void {
    if (this.draggingWin === null) {
      return;
    }
    if (!this.flingEnabled) {
      this.clearFlingState();
      return;
    }
    this.ghostWindowX = gx;
    this.ghostWindowY = gy;
    const prevTarget: number | null = this.hotTargetMonitorIndex;
    const hit: [number | null, boolean] = this.resolveDropTarget(gx, gy);
    this.hotTargetMonitorIndex = hit[0];
    this.hotTargetIsTv = hit[1];
    if (hit[0] !== null && hit[0] !== prevTarget) {
      this.onHaptic();
    }
  }

  private handleFlingEnd(): void {
    const win: RunningWindowItem | null = this.draggingWin;
    const targetIndex: number | null = this.hotTargetMonitorIndex;
    this.clearFlingState();
    if (win === null || targetIndex === null || !this.flingEnabled) {
      return;
    }
    let targetStillExists: boolean = false;
    const monitors: MonitorInfo[] = this.store.monitors;
    for (let i = 0; i < monitors.length; i++) {
      if (monitors[i].index === targetIndex) {
        targetStillExists = true;
        break;
      }
    }
    if (!targetStillExists) {
      return;
    }
    this.onHaptic();
    if (targetIndex === win.monitor) {
      if (this.store.currentMonitorIndex !== targetIndex) {
        this.store.selectMonitor(targetIndex);
      }
      if (this.store.activeWindow === null || this.store.activeWindow.id !== win.id) {
        this.store.focusWindowForPreview(win.id);
      }
    } else {
      this.store.moveWindowToMonitor(win.id, targetIndex);
    }
  }

  private handleFlingCancel(): void {
    if (this.draggingWin !== null) {
      this.clearFlingState();
    }
  }

  private handleWindowCardTap(win: RunningWindowItem): void {
    this.onHaptic();
    const now: number = Date.now();
    const isDoubleTap: boolean = this.lastTapWindowId === win.id && (now - this.lastTapMs) < 420;
    this.lastTapWindowId = win.id;
    this.lastTapMs = now;
    if (isDoubleTap || (this.store.activeWindow !== null && this.store.activeWindow.id === win.id)) {
      this.onEnterFullscreen(win);
    } else {
      this.store.focusWindowForPreview(win.id);
    }
  }

  private handleReconnect(): void {
    const dev: DeviceItem | null = this.store.activeDevice;
    if (dev !== null) {
      this.store.connectDevice(dev);
    }
  }

  @Builder
  private buildTopBar(): void {
    if (this.layout.sideBySide) {
      // Wide / split single-row top bar
      Row({ space: 10 }) {
        NavBackButton({
          compact: true,
          accessibilityLabel: this.strings.back,
          onAction: () => this.onBack(),
          onHaptic: () => this.onHaptic(),
        })

        Column({ space: 1 }) {
          Text(this.store.activeDevice !== null ? this.store.activeDevice.name : '')
            .fontSize(14)
            .fontWeight(600)
            .fontColor(this.palette.label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })

          Row({ space: 5 }) {
            StatusDot({
              color: this.statusDotColor,
              breathing: this.store.sessionPhase === SessionPhase.Connecting ||
                this.store.sessionPhase === SessionPhase.WaitingConsent,
              dotSize: 6,
            })
            Text(this.statusSubtitle)
              .fontSize(11)
              .fontColor(this.palette.label2)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
          .alignItems(VerticalAlign.Center)
        }
        .alignItems(HorizontalAlign.Start)
        .constraintSize({ maxWidth: 190 })

        Row() {
          if (this.store.monitors.length > 0) {
            MonitorSpacesPill({
              monitors: this.store.monitors,
              currentIndex: this.store.currentMonitorIndex,
              hostMac: this.store.hostMac,
              compact: true,
              hotTargetMonitorIndex: this.hotTargetIsTv ? null : this.hotTargetMonitorIndex,
              onSelectMonitor: (index: number) => this.store.selectMonitor(index),
              onCreateDisplay: () => this.store.openCreateDisplay(false),
              onCloseVirtualDisplay: (id: string) => this.store.closeVirtualDisplay(id),
              onHaptic: () => this.onHaptic(),
            })
          }
        }
        .layoutWeight(1)
        .justifyContent(FlexAlign.Start)
        .alignItems(VerticalAlign.Center)

        LiquidNavCircleButton({
          btnSize: 32,
          accessibilityLabel: this.strings.rotateScreen,
          onAction: () => this.onToggleOrientation(),
          onHaptic: () => this.onHaptic(),
        }) {
          Image(RcMediaIcons.ROTATE_SCREEN)
            .width(15)
            .height(15)
            .objectFit(ImageFit.Contain)
            .fillColor(this.palette.label)
            .draggable(false)
        }
      }
      .width('100%')
      .height(this.wideTopBarH)
      .padding({ left: HUB_PAD_H, right: HUB_PAD_H, top: 4, bottom: 2 })
      .alignItems(VerticalAlign.Center)
      .hitTestBehavior(HitTestMode.Transparent)
    } else {
      // Portrait / stacked two-row top bar
      Column({ space: 8 }) {
        Row({ space: 10 }) {
          NavBackButton({
            compact: false,
            accessibilityLabel: this.strings.back,
            onAction: () => this.onBack(),
            onHaptic: () => this.onHaptic(),
          })

          Column({ space: 2 }) {
            Text(this.store.activeDevice !== null ? this.store.activeDevice.name : '')
              .fontSize(15.5)
              .fontWeight(600)
              .fontColor(this.palette.label)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })

            Row({ space: 5 }) {
              StatusDot({
                color: this.statusDotColor,
                breathing: this.store.sessionPhase === SessionPhase.Connecting ||
                  this.store.sessionPhase === SessionPhase.WaitingConsent,
                dotSize: 6.5,
              })
              Text(this.statusSubtitle)
                .fontSize(11.5)
                .fontColor(this.palette.label2)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
            .alignItems(VerticalAlign.Center)
          }
          .alignItems(HorizontalAlign.Start)
          .layoutWeight(1)

          LiquidNavCircleButton({
            btnSize: 36,
            accessibilityLabel: this.strings.rotateScreen,
            onAction: () => this.onToggleOrientation(),
            onHaptic: () => this.onHaptic(),
          }) {
            Image(RcMediaIcons.ROTATE_SCREEN)
              .width(17)
              .height(17)
              .objectFit(ImageFit.Contain)
              .fillColor(this.palette.label)
              .draggable(false)
          }
        }
        .width('100%')
        .alignItems(VerticalAlign.Center)

        if (this.store.monitors.length > 0) {
          Row() {
            MonitorSpacesPill({
              monitors: this.store.monitors,
              currentIndex: this.store.currentMonitorIndex,
              hostMac: this.store.hostMac,
              compact: false,
              hotTargetMonitorIndex: this.hotTargetIsTv ? null : this.hotTargetMonitorIndex,
              onSelectMonitor: (index: number) => this.store.selectMonitor(index),
              onCreateDisplay: () => this.store.openCreateDisplay(false),
              onCloseVirtualDisplay: (id: string) => this.store.closeVirtualDisplay(id),
              onHaptic: () => this.onHaptic(),
            })
          }
          .width('100%')
          .justifyContent(FlexAlign.Center)
          .alignItems(VerticalAlign.Center)
        }
      }
      .width('100%')
      .padding({ left: HUB_PAD_H, right: HUB_PAD_H, top: 8, bottom: 10 })
      .onAreaChange((_oldArea: Area, newArea: Area) => {
        const h: number = typeof newArea.height === 'number' ? newArea.height : 0;
        if (h > 40 && Math.abs(h - this.portraitTopBarH) > 0.5) {
          this.portraitTopBarH = h;
        }
      })
    }
  }

  @Builder
  private buildWindowsGrid(): void {
    if (this.visibleWindows.length === 0) {
      Stack({ alignContent: Alignment.Center }) {
        Text(this.strings.hubWaitingWindows)
          .fontSize(12.5)
          .fontColor(this.palette.label3)
          .textAlign(TextAlign.Center)
          .padding({ left: 20, right: 20, bottom: this.layout.sideBySide ? 0 : this.dockRoom })
      }
      .width('100%')
      .height('100%')
    } else {
      Stack({ alignContent: Alignment.TopStart }) {
        List({ space: HubLayout.CARD_GAP }) {
          ForEach(this.visibleWindows, (win: RunningWindowItem) => {
            ListItem() {
              WindowThumbCard({
                win: win,
                cardHeight: this.gridCardHeight,
                isActive: this.store.activeWindow !== null && this.store.activeWindow.id === win.id,
                isDraggingThis: this.draggingWin !== null && this.draggingWin.id === win.id,
                flingEnabled: this.flingEnabled,
                assetsRevision: this.store.hubAssetsRevision,
                store: this.store,
                onTapCard: (item: RunningWindowItem) => this.handleWindowCardTap(item),
                onFlingStart: (item: RunningWindowItem, gx: number, gy: number) => {
                  this.handleFlingStart(item, gx, gy);
                },
                onFlingMove: (gx: number, gy: number) => this.handleFlingMove(gx, gy),
                onFlingEnd: () => this.handleFlingEnd(),
                onFlingCancel: () => this.handleFlingCancel(),
              })
            }
          }, (win: RunningWindowItem) => `${win.id}_${win.hwnd}_${win.title}_${win.appName}_${win.minimized ? 1 : 0}_${win.monitor}`)
        }
        .lanes(this.layout.columns, HubLayout.CARD_GAP)
        .contentStartOffset(this.layout.sideBySide ? this.wideContentTopOffset : 0)
        .contentEndOffset(this.layout.sideBySide ? 24 : (this.showFloatingDock ? this.dockRoom : 20))
        .width('100%')
        .height('100%')
        .scrollBar(BarState.Off)
        .edgeEffect(EdgeEffect.Spring)
        .enableScrollInteraction(this.draggingWin === null)

        // Top-only 28vp feather fade in landscape so cards scroll smoothly under the floating top bar
        // without fading the bottom edge.
        if (this.layout.sideBySide) {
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
            .hitTestBehavior(HitTestMode.None)
        }
      }
      .width('100%')
      .height('100%')
      .blendMode(this.layout.sideBySide ? BlendMode.SRC_OVER : BlendMode.NONE,
        this.layout.sideBySide ? BlendApplyType.OFFSCREEN : BlendApplyType.FAST)
    }
  }

  @Builder
  private buildFlingGhost(): void {
    if (this.draggingWin !== null) {
      Row({ space: 8 }) {
        if (isRemoteControlApp(this.draggingWin.appKey)) {
          Image($r('app.media.app_icon'))
            .width(20)
            .height(20)
            .borderRadius(5)
            .objectFit(ImageFit.Cover)
        } else if (this.store.hubAssetsRevision >= 0 && this.store.appIcons.get(this.draggingWin.appKey) !== undefined) {
          Image(this.store.appIcons.get(this.draggingWin.appKey)!)
            .width(20)
            .height(20)
            .borderRadius(5)
            .objectFit(ImageFit.Contain)
        } else {
          Stack({ alignContent: Alignment.Center }) {
            Text(appVisualFor(this.draggingWin.appKey, this.draggingWin.appName).monogram)
              .fontSize(10)
              .fontWeight(FontWeight.Bold)
              .fontColor(appVisualFor(this.draggingWin.appKey, this.draggingWin.appName).fg)
          }
          .width(20)
          .height(20)
          .borderRadius(5)
          .backgroundColor(appVisualFor(this.draggingWin.appKey, this.draggingWin.appName).bg)
        }

        Text(this.draggingWin.title.length > 0 ? this.draggingWin.title : this.draggingWin.appName)
          .fontSize(12.5)
          .fontWeight(600)
          .fontColor('#FFF5F5F7')
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .constraintSize({ maxWidth: 160 })
      }
      .padding({ left: 12, right: 14, top: 8, bottom: 8 })
      .borderRadius(999)
      .backgroundColor('#E61C1E26')
      .border({
        width: 1.2,
        color: this.hotTargetMonitorIndex !== null ? this.palette.green : '#52FFFFFF',
        radius: 999,
      })
      .shadow({
        radius: 18,
        color: '#80000000',
        offsetX: 0,
        offsetY: 8,
      })
      .scale({ x: SCALE_PRESS_BUTTON + 0.14, y: SCALE_PRESS_BUTTON + 0.14 })
      .position({
        x: Math.max(8, this.ghostWindowX - this.rootOffsetX - 88),
        y: Math.max(8, this.ghostWindowY - this.rootOffsetY - 46),
      })
      .hitTestBehavior(HitTestMode.None)
    }
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      // 1. Edge-to-edge ambient wallpaper
      AmbientWallpaperBackground()

      // 1b. Edge-to-edge AmbientHalo mounted at root level so top glow above the TV
      //     (where layout.tv.y === 0 in stacked mode) is never clipped by the body Stack.
      if (this.bodyWidth > 0 && this.bodyHeight > 0) {
        AmbientHalo({
          targetX: this.bodyPosX + HUB_PAD_H + this.layout.tv.x,
          targetY: this.bodyPosY + this.topBarOffset + this.layout.tv.y,
          targetW: this.layout.tv.w,
          targetH: this.layout.tv.h,
          cornerRadius: HUB_TV_CORNER_RADIUS,
          haloReach: 170,
          isDark: this.env.isDark,
          active: this.showHalo && this.env.pageVisible,
        })
          .width('100%')
          .height('100%')
          .hitTestBehavior(HitTestMode.None)
      }

      // 2. Outer safe-area padding container with full-height positioned Stack
      //    In landscape (sideBySide), the top bar floats above y=0 so right-side window cards
      //    scroll all the way to the top edge with a smooth fadingEdge exit.
      Stack({ alignContent: Alignment.TopStart }) {
        Stack({ alignContent: Alignment.TopStart }) {
          if (this.bodyWidth > 0 && this.bodyHeight > 0) {
            // Live desktop preview stage
            Column() {
              HubLiveDesktop({
                phase: this.store.sessionPhase,
                sessionMessage: this.store.sessionMessage,
                hasFirstFrame: this.store.hasFirstFrame,
                streamMeta: this.store.streamMeta,
                frameWidth: this.layout.tv.w,
                frameHeight: this.layout.tv.h,
                showNoDisplay: this.showNoDisplay,
                hostMac: this.store.hostMac,
                vdriverStatus: this.store.vdriverStatus,
                vdriverError: this.store.vdriverError,
                hotDropTarget: this.hotTargetIsTv && this.hotTargetMonitorIndex !== null,
                occluded: this.occluded,
                store: this.store,
                onEnterFullscreen: () => this.onEnterFullscreen(null),
                onReconnect: () => this.handleReconnect(),
                onInstallDriver: () => this.store.installVirtualDisplayDriver(),
                onCreateDisplay: () => this.store.openCreateDisplay(true),
                onHaptic: () => this.onHaptic(),
              })
            }
            .position({
              x: HUB_PAD_H + this.layout.tv.x,
              y: this.topBarOffset + this.layout.tv.y,
            })

            // Mission Control running windows list (full height in landscape, below TV in portrait)
            Column() {
              this.buildWindowsGrid()
            }
            .width(this.layout.list.w)
            .height(this.layout.sideBySide ? this.bodyHeight : this.layout.list.h)
            .position({
              x: HUB_PAD_H + this.layout.list.x,
              y: this.layout.sideBySide ? 0 : (this.topBarOffset + this.layout.list.y),
            })

            // Floating HarmonyOS Liquid Glass Dock (shown only when >= 2 distinct apps, matching Android)
            if (this.showFloatingDock) {
              if (this.layout.sideBySide) {
                Row() {
                  MacOsFloatingDock({
                    apps: this.dockApps,
                    selectedAppKey: this.selectedAppKey,
                    availableWidth: this.layout.tv.w,
                    sideBySide: true,
                    assetsRevision: this.store.hubAssetsRevision,
                    store: this.store,
                    onSelectApp: (appKey: string | null) => {
                      this.selectedAppKey = appKey;
                    },
                    onHaptic: () => this.onHaptic(),
                  })
                }
                .width(this.layout.tv.w)
                .height(this.dockRoom)
                .justifyContent(FlexAlign.Center)
                .alignItems(VerticalAlign.Bottom)
                .padding({ bottom: 10 })
                .position({
                  x: HUB_PAD_H + this.layout.tv.x,
                  y: Math.max(0, this.bodyHeight - this.dockRoom),
                })
                .clip(false)
                .hitTestBehavior(HitTestMode.Transparent)
              } else {
                Row() {
                  MacOsFloatingDock({
                    apps: this.dockApps,
                    selectedAppKey: this.selectedAppKey,
                    availableWidth: Math.max(120, this.bodyWidth - HUB_PAD_H * 2),
                    sideBySide: false,
                    assetsRevision: this.store.hubAssetsRevision,
                    store: this.store,
                    onSelectApp: (appKey: string | null) => {
                      this.selectedAppKey = appKey;
                    },
                    onHaptic: () => this.onHaptic(),
                  })
                }
                .width('100%')
                .height(this.dockRoom)
                .justifyContent(FlexAlign.Center)
                .alignItems(VerticalAlign.Bottom)
                .padding({ left: HUB_PAD_H, right: HUB_PAD_H, bottom: 12 })
                .position({
                  x: 0,
                  y: Math.max(0, this.bodyHeight - this.dockRoom),
                })
                .clip(false)
                .hitTestBehavior(HitTestMode.Transparent)
              }
            }
          }

          // Top bar floats over y=0 in landscape (with Transparent hitTest over empty right area)
          this.buildTopBar()
        }
        .width('100%')
        .height('100%')
        .onAreaChange((_oldArea: Area, newArea: Area) => {
          const w: number = typeof newArea.width === 'number' ? newArea.width : 0;
          const h: number = typeof newArea.height === 'number' ? newArea.height : 0;
          const px: number = typeof newArea.globalPosition.x === 'number'
            ? (newArea.globalPosition.x - this.rootOffsetX)
            : this.env.safeLeft;
          const py: number = typeof newArea.globalPosition.y === 'number'
            ? (newArea.globalPosition.y - this.rootOffsetY)
            : this.env.safeTop;
          if (
            Math.abs(w - this.bodyWidth) > 0.5 ||
            Math.abs(h - this.bodyHeight) > 0.5 ||
            Math.abs(px - this.bodyPosX) > 0.5 ||
            Math.abs(py - this.bodyPosY) > 0.5
          ) {
            this.bodyWidth = w;
            this.bodyHeight = h;
            this.bodyPosX = px;
            this.bodyPosY = py;
          }
        })
      }
      .width('100%')
      .height('100%')
      .padding({
        top: this.env.safeTop,
        bottom: this.env.safeBottom,
        left: this.env.safeLeft,
        right: this.env.safeRight,
      })

      // 3. Root-level fling ghost pill (non-interactive)
      this.buildFlingGhost()

      // 4. First-time fling gesture onboarding overlay
      HubFlingTutorialOverlay({
        visible: this.showFlingTutorial,
        onDismiss: () => {
          this.showFlingTutorial = false;
          OnboardingStore.markSeen(getActiveAbilityContext(), OnboardingModule.HubFling);
        },
        onHaptic: () => this.onHaptic(),
      })
    }
    .width('100%')
    .height('100%')
    .onAreaChange((_oldArea: Area, newArea: Area) => {
      const gx: number = typeof newArea.globalPosition.x === 'number' ? newArea.globalPosition.x : 0;
      const gy: number = typeof newArea.globalPosition.y === 'number' ? newArea.globalPosition.y : 0;
      if (Math.abs(gx - this.rootOffsetX) > 0.5 || Math.abs(gy - this.rootOffsetY) > 0.5) {
        this.rootOffsetX = gx;
        this.rootOffsetY = gy;
      }
    })
  }
}
