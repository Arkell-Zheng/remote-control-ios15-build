import { AppPrefs, LockState, MonitorInfo, StreamInfo, TouchMode } from '../core/Models';
import { remote } from '../core/Remote';
import { filePickerService, haptics, prefsService } from '../core/Services';
import { setPreferredOrientation, setSystemBarVisible } from '../entryability/EntryAbility';
import { clampPanOffset, Point2D } from '../input/TouchGestureEngine';
import { FloatingGlassBox, RcSymbols, SheetActionButton } from '../theme/DesignSystem';
import { MotionTransitions } from '../theme/Motion';
import { isEnglish, t } from '../theme/Strings';
import { DARK_PALETTE, RC_INK, RC_RADII } from '../theme/Theme';
import { DesktopView } from './DesktopView';
import { DirectIme } from './DirectIme';
import { FloatingCapsule } from './FloatingCapsule';
import { KeyBar } from './KeyBar';
import { ControlCenterSubPage, SessionControlCenter } from './SessionControlCenter';
import { StatsHud } from './StatsHud';
import { UnlockSheet } from './UnlockSheet';

interface VdPreset {
  label: string;
  w: number;
  h: number;
}

const VD_PRESETS: VdPreset[] = [
  { label: '1080p', w: 1920, h: 1080 },
  { label: '1440p', w: 2560, h: 1440 },
  { label: '1600p', w: 2560, h: 1600 },
  { label: '4K', w: 3840, h: 2160 },
];

const VD_HZ_OPTIONS: number[] = [60, 90, 120, 144];

/**
 * Bottom-Start Virtual Pan Joystick (Android FullscreenOverlays.kt parity).
 * Visible in Trackpad mode when viewport is zoomed (`zoomScale > 1.02`).
 * Idle alpha 0.36 -> active 0.88; 98vp portrait / 100vp landscape.
 */
@Component
struct VirtualPanJoystick {
  @Prop landscape: boolean = false;
  onPanDelta: (dx: number, dy: number) => void = () => {};

  @State private active: boolean = false;
  @State private knobX: number = 0;
  @State private knobY: number = 0;

  private tickTimer: number = -1;

  aboutToDisappear(): void {
    this.stopTick();
  }

  private sizeVp(): number {
    return this.landscape ? 100 : 98;
  }

  private maxRadius(): number {
    return this.sizeVp() * 0.31;
  }

  private startTick(): void {
    this.stopTick();
    this.tickTimer = setInterval(() => {
      if (!this.active) {
        return;
      }
      const r = this.maxRadius();
      if (r <= 1) {
        return;
      }
      const nx = this.knobX / r;
      const ny = this.knobY / r;
      if (Math.abs(nx) > 0.08 || Math.abs(ny) > 0.08) {
        this.onPanDelta(nx * 14, ny * 14);
      }
    }, 32);
  }

  private stopTick(): void {
    if (this.tickTimer !== -1) {
      clearInterval(this.tickTimer);
      this.tickTimer = -1;
    }
  }

  private handleTouch(ev: TouchEvent): void {
    if (ev.touches.length === 0) {
      return;
    }
    const half = this.sizeVp() / 2;
    const dx = ev.touches[0].x - half;
    const dy = ev.touches[0].y - half;
    const dist = Math.hypot(dx, dy);
    const maxR = this.maxRadius();
    const clampedX = dist > maxR && dist > 0 ? (dx / dist) * maxR : dx;
    const clampedY = dist > maxR && dist > 0 ? (dy / dist) * maxR : dy;

    if (ev.type === TouchType.Down) {
      this.active = true;
      this.knobX = clampedX;
      this.knobY = clampedY;
      this.startTick();
    } else if (ev.type === TouchType.Move) {
      this.knobX = clampedX;
      this.knobY = clampedY;
    } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
      this.active = false;
      this.knobX = 0;
      this.knobY = 0;
      this.stopTick();
    }
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      // Outer glass ring
      Row()
        .width(this.sizeVp())
        .height(this.sizeVp())
        .borderRadius(this.sizeVp() / 2)
        .backgroundColor('#5916181E')
        .border({ width: 1, color: '#38FFFFFF', radius: this.sizeVp() / 2 })

      // Center thumb knob
      Row()
        .width(34)
        .height(34)
        .borderRadius(17)
        .backgroundColor('#D9FFFFFF')
        .border({ width: 0.75, color: '#FFFFFFFF', radius: 17 })
        .translate({ x: this.knobX, y: this.knobY })
        .animation({ duration: this.active ? 0 : 180, curve: Curve.EaseOut })
    }
    .width(this.sizeVp())
    .height(this.sizeVp())
    .opacity(this.active ? 0.88 : 0.36)
    .animation({ duration: 150, curve: Curve.EaseOut })
    .onTouch((ev: TouchEvent) => {
      this.handleTouch(ev);
    })
  }
}

/**
 * Bottom-End Hollow Concentric Virtual Scroll Wheel (Android FullscreenOverlays.kt parity).
 * 4 directional chevrons for vertical & horizontal scroll + center-hub long-press vertical drag.
 * 100vp portrait / 102vp landscape; idle alpha 0.36 -> active 0.88.
 */
@Component
struct VirtualScrollWheel {
  @Prop landscape: boolean = false;
  @Prop naturalScroll: boolean = true;
  @Link offsetY: number;

  @State private active: boolean = false;
  @State private draggingHub: boolean = false;

  private lastTouchY: number = 0;
  private lastTouchX: number = 0;
  private accumV: number = 0;
  private accumH: number = 0;
  private hubTimer: number = -1;
  private dragStartWinY: number = 0;
  private dragStartOffsetY: number = 0;

  aboutToDisappear(): void {
    this.clearHubTimer();
  }

  private sizeVp(): number {
    return this.landscape ? 102 : 100;
  }

  private clearHubTimer(): void {
    if (this.hubTimer !== -1) {
      clearTimeout(this.hubTimer);
      this.hubTimer = -1;
    }
  }

  private emitScroll(delta: number, horizontal: boolean): void {
    const sign = this.naturalScroll ? -1 : 1;
    remote.sendWheel(delta * sign, horizontal);
  }

  private handleTouch(ev: TouchEvent): void {
    if (ev.touches.length === 0) {
      return;
    }
    const t0 = ev.touches[0];
    const half = this.sizeVp() / 2;
    const distFromCenter = Math.hypot(t0.x - half, t0.y - half);

    if (ev.type === TouchType.Down) {
      this.active = true;
      this.draggingHub = false;
      this.lastTouchX = t0.x;
      this.lastTouchY = t0.y;
      this.accumV = 0;
      this.accumH = 0;
      this.dragStartWinY = t0.windowY;
      this.dragStartOffsetY = this.offsetY;
      this.clearHubTimer();
      if (distFromCenter <= 22) {
        this.hubTimer = setTimeout(() => {
          this.hubTimer = -1;
          this.draggingHub = true;
          haptics.heavy();
        }, 320);
      }
    } else if (ev.type === TouchType.Move) {
      if (this.draggingHub) {
        const dyWin = t0.windowY - this.dragStartWinY;
        this.offsetY = Math.max(-220, Math.min(40, this.dragStartOffsetY + dyWin));
        return;
      }
      const dx = t0.x - this.lastTouchX;
      const dy = t0.y - this.lastTouchY;
      this.lastTouchX = t0.x;
      this.lastTouchY = t0.y;

      if (Math.hypot(dx, dy) > 4) {
        this.clearHubTimer();
      }
      this.accumV += dy;
      this.accumH += dx;
      if (Math.abs(this.accumV) >= 12) {
        const steps = Math.trunc(this.accumV / 12);
        this.accumV -= steps * 12;
        this.emitScroll(steps * 40, false);
      }
      if (Math.abs(this.accumH) >= 16) {
        const steps = Math.trunc(this.accumH / 16);
        this.accumH -= steps * 16;
        this.emitScroll(steps * 40, true);
      }
    } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
      this.clearHubTimer();
      this.active = false;
      this.draggingHub = false;
    }
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      // Outer ring
      Row()
        .width(this.sizeVp())
        .height(this.sizeVp())
        .borderRadius(this.sizeVp() / 2)
        .backgroundColor('#5916181E')
        .border({
          width: this.draggingHub ? 1.5 : 1,
          color: this.draggingHub ? '#CCFFFFFF' : '#38FFFFFF',
          radius: this.sizeVp() / 2,
        })

      // Inner hollow center hub
      Row()
        .width(36)
        .height(36)
        .borderRadius(18)
        .backgroundColor('#380E1014')
        .border({ width: 0.75, color: '#33FFFFFF', radius: 18 })

      // 4 directional chevrons
      Text('▲')
        .fontSize(9)
        .fontColor('#CCFFFFFF')
        .translate({ y: -33 })
      Text('▼')
        .fontSize(9)
        .fontColor('#CCFFFFFF')
        .translate({ y: 33 })
      Text('◀')
        .fontSize(9)
        .fontColor('#CCFFFFFF')
        .translate({ x: -33 })
      Text('▶')
        .fontSize(9)
        .fontColor('#CCFFFFFF')
        .translate({ x: 33 })
    }
    .width(this.sizeVp())
    .height(this.sizeVp())
    .opacity(this.active ? 0.88 : 0.36)
    .translate({ y: this.offsetY })
    .animation({ duration: 150, curve: Curve.EaseOut })
    .onTouch((ev: TouchEvent) => {
      this.handleTouch(ev);
    })
  }
}

/**
 * Fullscreen Remote Session Container matching Android `FullscreenScreen.kt`.
 * Composes:
 * - `DesktopView` (edge-to-edge remote video canvas & gesture surface)
 * - `StatsHud` (minimal flat 2-field telemetry pill, persisted off by default)
 * - `VirtualPanJoystick` (BottomStart, Trackpad zoomed) & `VirtualScrollWheel` (BottomEnd)
 * - `FloatingCapsule` (draggable 4-edge snapping pill + Edge Auto-Hide + STANDALONE Rotate button)
 * - `SessionControlCenter` (transparent-scrim anchored monochrome Apple Control Center popover)
 * - `KeyBar` & `DirectIme` (topSafe bar replacing capsule when keyboard is open)
 * - Full-screen blocking overlays (No-Display / Host Permission) & non-blocking `HINT_ELEVATED` pill
 * - Create Virtual Display modal & explicit-only `UnlockSheet`
 */
@Component
export struct SessionView {
  @StorageProp('rcLockState') @Watch('onLockStateChanged') lockState: LockState | undefined = undefined;
  @StorageProp('rcStreamInfo') streamInfo: StreamInfo | undefined = undefined;
  @StorageProp('rcActivePeerId') activePeerId: string = '';
  @StorageProp('rcSessionToken') sessionToken: number = 0;
  @StorageProp('rcMonitors') monitors: MonitorInfo[] = [];
  @StorageProp('rcHostMac') hostMac: boolean = false;
  @StorageProp('rcNotice') notice: string = '';
  @StorageProp('rcHint') hint: string = '';
  @StorageProp('rcSafeTop') safeTop: number = 0;
  @StorageProp('rcSafeBottom') safeBottom: number = 0;
  @StorageProp('rcSafeLeft') safeLeft: number = 0;
  @StorageProp('rcSafeRight') safeRight: number = 0;
  @StorageProp('rcWindowWidthVp') windowWidthVp: number = 390;
  @StorageProp('rcWindowHeightVp') windowHeightVp: number = 844;

  onExitToHub: () => void = () => {};
  onDisconnect: () => void = () => {};

  @State private touchMode: TouchMode = 'trackpad';
  @State private trackpadSensitivity: number = 1.0;
  @State private naturalScroll: boolean = true;
  @State private showStatsHud: boolean = false;
  @State private edgeAutoHide: boolean = false;
  @State private showScrollWheel: boolean = true;
  @State private showPanJoystick: boolean = true;
  @State private scrollWheelOffsetY: number = 0;
  @State private zoomScale: number = 1.0;
  @State private desktopPanX: number = 0;
  @State private desktopPanY: number = 0;
  @State private joystickPanX: number = 0;
  @State private joystickPanY: number = 0;
  @State private desktopViewportEpoch: number = 0;

  @State private keyboardOpen: boolean = false;
  @StorageLink('rcControlCenterOpen') controlCenterOpen: boolean = false;
  @State private controlCenterPage: ControlCenterSubPage = 'root';
  @State private popoverTopPad: number = 58;

  @State private virtualGamepadOpen: boolean = false;
  @State private virtualKbmOpen: boolean = false;
  @State private manualUnlockOpen: boolean = false;
  @State private createVdModalOpen: boolean = false;
  @State private vdModeAuto: boolean = true;
  @State private vdPresetIdx: number = 0;
  @State private vdHzIdx: number = 0;
  @State private toastText: string = '';

  private toastTimer: number = -1;

  aboutToAppear(): void {
    setSystemBarVisible(false);
    const saved: AppPrefs = prefsService.get();
    this.touchMode = saved.touchMode;
    this.trackpadSensitivity = saved.trackpadSensitivity;
    this.naturalScroll = saved.naturalScroll;
    this.showStatsHud = saved.showStatsHud;
  }

  aboutToDisappear(): void {
    this.clearToastTimer();
    this.controlCenterOpen = false;
    setSystemBarVisible(true);
    setPreferredOrientation('auto');
  }

  private clearToastTimer(): void {
    if (this.toastTimer !== -1) {
      clearTimeout(this.toastTimer);
      this.toastTimer = -1;
    }
  }

  private showToast(msg: string): void {
    if (msg.length === 0) {
      return;
    }
    this.toastText = msg;
    this.clearToastTimer();
    this.toastTimer = setTimeout(() => {
      this.toastTimer = -1;
      this.toastText = '';
    }, 2400);
  }

  private persistPrefsUpdate(
    touchMode: TouchMode,
    sensitivity: number,
    naturalScroll: boolean,
    showStatsHud: boolean
  ): void {
    const cur: AppPrefs = prefsService.get();
    const next: AppPrefs = {
      themeMode: cur.themeMode,
      language: cur.language,
      deviceName: cur.deviceName,
      touchMode: touchMode,
      trackpadSensitivity: sensitivity,
      naturalScroll: naturalScroll,
      showStatsHud: showStatsHud,
      defaultQuality: cur.defaultQuality,
      defaultFps: cur.defaultFps,
      primaryRelayUrl: cur.primaryRelayUrl,
      easyTierCode: cur.easyTierCode,
      hapticsEnabled: cur.hapticsEnabled,
    };
    prefsService.save(next);
  }

  private onLockStateChanged(): void {
    if (!this.lockState?.locked) {
      this.manualUnlockOpen = false;
    }
  }

  private isLandscape(): boolean {
    return this.windowWidthVp > this.windowHeightVp;
  }

  private isElevatedHint(): boolean {
    const h = this.hint.toLowerCase();
    return this.hint.length > 0 && (
      h.includes('uac') ||
      h.includes('elevated') ||
      h.includes('administrator') ||
      h.includes('管理员') ||
      h.includes('权限')
    );
  }

  private isBlockingHostPermission(): boolean {
    const h = this.hint.toLowerCase();
    return this.hint.length > 0 && (
      h.includes('rdp') ||
      h.includes('screen recording') ||
      h.includes('accessibility') ||
      h.includes('屏幕录制') ||
      h.includes('辅助功能')
    );
  }

  private isNoDisplayBlocking(): boolean {
    return this.sessionToken > 0 && this.monitors.length === 0 && !this.isBlockingHostPermission();
  }

  private toggleOrientation(): void {
    setPreferredOrientation(this.isLandscape() ? 'portrait' : 'landscape');
  }

  private setTouchModeWithToast(next: TouchMode): void {
    this.touchMode = next;
    this.persistPrefsUpdate(next, this.trackpadSensitivity, this.naturalScroll, this.showStatsHud);
    const en = isEnglish();
    this.showToast(
      next === 'trackpad'
        ? (en ? 'Trackpad mode · 1-finger moves cursor, 2-finger scrolls' : '触控板模式 · 单指移动光标，双指滚动')
        : (en ? 'Direct touch mode · Tap directly where you touch' : '直触模式 · 指哪点哪，双指缩放')
    );
  }

  private toggleTouchMode(): void {
    const next: TouchMode = this.touchMode === 'trackpad' ? 'direct' : 'trackpad';
    this.setTouchModeWithToast(next);
  }

  private toggleKeyboard(): void {
    const next = !this.keyboardOpen;
    if (next) {
      this.controlCenterOpen = false;
    }
    this.keyboardOpen = next;
  }

  private toggleControlCenter(): void {
    const next = !this.controlCenterOpen;
    if (next) {
      this.keyboardOpen = false;
      this.controlCenterPage = 'root';
    }
    this.controlCenterOpen = next;
  }

  private handlePickFiles(): void {
    filePickerService.pickFiles().then((paths: string[]) => {
      if (paths.length > 0) {
        remote.sendFiles(this.activePeerId, paths);
        this.showToast(t('files.sendToCount', [paths.length]));
      }
    }).catch(() => {
      this.showToast(isEnglish() ? 'File picker canceled' : '未选择文件');
    });
  }

  private performDisconnect(): void {
    this.controlCenterOpen = false;
    this.keyboardOpen = false;
    this.createVdModalOpen = false;
    this.manualUnlockOpen = false;
    remote.disconnect();
    this.onDisconnect();
  }

  private submitCreateVirtualDisplay(): void {
    const preset = VD_PRESETS[this.vdPresetIdx];
    const hz = VD_HZ_OPTIONS[this.vdHzIdx];
    const w = this.vdModeAuto ? Math.round(this.windowWidthVp * 3) : preset.w;
    const h = this.vdModeAuto ? Math.round(this.windowHeightVp * 3) : preset.h;
    remote.createVirtualDisplay(
      this.activePeerId,
      this.vdModeAuto,
      w,
      h,
      hz,
      this.vdModeAuto,
      this.vdModeAuto
    );
    this.createVdModalOpen = false;
    this.showToast(isEnglish() ? 'Creating virtual display...' : '正在创建虚拟显示器...');
  }

  @Builder
  private CreateVirtualDisplayModal() {
    Stack({ alignContent: Alignment.Center }) {
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor(DARK_PALETTE.sheetBackdrop)
        .onClick(() => {
          this.createVdModalOpen = false;
        })

      Column() {
        FloatingGlassBox({
          cornerRadius: RC_RADII.sheet,
          darkOverlay: true,
          frosted: false,
          elevation: 22,
          padH: 18,
          padV: 18,
          fillWidth: true,
        }) {
          Column({ space: 14 }) {
            Row() {
              Text(t('hub.vdModalTitle'))
                .fontSize(16)
                .fontWeight(600)
                .fontColor(RC_INK.primary)
                .layoutWeight(1)

              Row() {
                SymbolGlyph(RcSymbols.CLOSE)
                  .fontSize(15)
                  .fontColor(['#B8EBEBF5'])
              }
              .width(28)
              .height(28)
              .borderRadius(14)
              .backgroundColor('#1AFFFFFF')
              .justifyContent(FlexAlign.Center)
              .alignItems(VerticalAlign.Center)
              .onClick(() => {
                this.createVdModalOpen = false;
              })
            }
            .width('100%')

            // Mode toggle: Auto vs Custom
            Row({ space: 8 }) {
              Row() {
                Text(t('hub.vdModeAuto'))
                  .fontSize(12.5)
                  .fontWeight(this.vdModeAuto ? 600 : FontWeight.Medium)
                  .fontColor(this.vdModeAuto ? '#FF111111' : '#C8EBEBF5')
              }
              .layoutWeight(1)
              .height(34)
              .borderRadius(10)
              .justifyContent(FlexAlign.Center)
              .backgroundColor(this.vdModeAuto ? '#FFFFFFFF' : '#14FFFFFF')
              .onClick(() => {
                haptics.tap();
                this.vdModeAuto = true;
              })

              Row() {
                Text(t('hub.vdModeCustom'))
                  .fontSize(12.5)
                  .fontWeight(!this.vdModeAuto ? 600 : FontWeight.Medium)
                  .fontColor(!this.vdModeAuto ? '#FF111111' : '#C8EBEBF5')
              }
              .layoutWeight(1)
              .height(34)
              .borderRadius(10)
              .justifyContent(FlexAlign.Center)
              .backgroundColor(!this.vdModeAuto ? '#FFFFFFFF' : '#14FFFFFF')
              .onClick(() => {
                haptics.tap();
                this.vdModeAuto = false;
              })
            }
            .width('100%')

            if (!this.vdModeAuto) {
              // Resolution presets
              Row({ space: 6 }) {
                ForEach(VD_PRESETS, (p: VdPreset, idx: number) => {
                  Row() {
                    Text(p.label)
                      .fontSize(12)
                      .fontWeight(this.vdPresetIdx === idx ? 600 : FontWeight.Medium)
                      .fontColor(this.vdPresetIdx === idx ? '#FF111111' : '#C8EBEBF5')
                  }
                  .layoutWeight(1)
                  .height(32)
                  .borderRadius(9)
                  .justifyContent(FlexAlign.Center)
                  .backgroundColor(this.vdPresetIdx === idx ? '#FFFFFFFF' : '#14FFFFFF')
                  .onClick(() => {
                    haptics.tap();
                    this.vdPresetIdx = idx;
                  })
                }, (p: VdPreset) => p.label)
              }
              .width('100%')

              // Refresh rate presets
              Row({ space: 6 }) {
                ForEach(VD_HZ_OPTIONS, (hz: number, idx: number) => {
                  Row() {
                    Text(`${hz}Hz`)
                      .fontSize(12)
                      .fontWeight(this.vdHzIdx === idx ? 600 : FontWeight.Medium)
                      .fontColor(this.vdHzIdx === idx ? '#FF111111' : '#C8EBEBF5')
                  }
                  .layoutWeight(1)
                  .height(32)
                  .borderRadius(9)
                  .justifyContent(FlexAlign.Center)
                  .backgroundColor(this.vdHzIdx === idx ? '#FFFFFFFF' : '#14FFFFFF')
                  .onClick(() => {
                    haptics.tap();
                    this.vdHzIdx = idx;
                  })
                }, (hz: number) => `${hz}`)
              }
              .width('100%')
            }

            Row({ space: 10 }) {
              Column() {
                SheetActionButton({
                  text: t('common.cancel'),
                  primary: false,
                  darkOverlay: true,
                  onTap: () => {
                    this.createVdModalOpen = false;
                  },
                })
              }
              .layoutWeight(1)

              Column() {
                SheetActionButton({
                  text: t('hub.vdCreateBtn'),
                  primary: true,
                  darkOverlay: true,
                  onTap: () => {
                    this.submitCreateVirtualDisplay();
                  },
                })
              }
              .layoutWeight(1)
            }
            .width('100%')
          }
          .width('100%')
        }
      }
      .width(Math.min(344, Math.max(268, this.windowWidthVp - 36)))
      .transition(MotionTransitions.popover())
    }
    .width('100%')
    .height('100%')
    .transition(MotionTransitions.fade(150))
  }

  private clampTotalPan(panX: number, panY: number, zoom: number): Point2D {
    const sw = this.streamInfo !== undefined && this.streamInfo.width > 0 ? this.streamInfo.width : 1920;
    const sh = this.streamInfo !== undefined && this.streamInfo.height > 0 ? this.streamInfo.height : 1080;
    return clampPanOffset(
      panX,
      panY,
      zoom,
      Math.max(1, this.windowWidthVp),
      Math.max(1, this.windowHeightVp),
      sw,
      sh
    );
  }

  private applyJoystickPan(dx: number, dy: number): void {
    if (this.zoomScale <= 1.02) {
      return;
    }
    const targetTotalX = this.desktopPanX + this.joystickPanX - dx;
    const targetTotalY = this.desktopPanY + this.joystickPanY - dy;
    const clamped = this.clampTotalPan(targetTotalX, targetTotalY, this.zoomScale);
    this.joystickPanX = clamped.x - this.desktopPanX;
    this.joystickPanY = clamped.y - this.desktopPanY;
  }

  private resetDesktopViewport(): void {
    this.zoomScale = 1.0;
    this.desktopPanX = 0;
    this.desktopPanY = 0;
    this.joystickPanX = 0;
    this.joystickPanY = 0;
    this.desktopViewportEpoch += 1;
  }

  @Builder
  private desktopSurface(): void {
    DesktopView({
      touchMode: this.touchMode,
      imeActive: this.keyboardOpen,
      onViewportChanged: (zoom: number, panX: number, panY: number) => {
        this.zoomScale = zoom;
        this.desktopPanX = panX;
        this.desktopPanY = panY;
        if (zoom <= 1.02) {
          this.joystickPanX = 0;
          this.joystickPanY = 0;
        } else {
          const clamped = this.clampTotalPan(panX + this.joystickPanX, panY + this.joystickPanY, zoom);
          this.joystickPanX = clamped.x - panX;
          this.joystickPanY = clamped.y - panY;
        }
      },
      onUserInteract: () => {
        if (this.controlCenterOpen) {
          this.controlCenterOpen = false;
        }
      },
    })
      .width('100%')
      .height('100%')
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      // 1. Edge-to-Edge Remote Desktop Surface
      Stack() {
        Stack() {
          ForEach(
            [this.desktopViewportEpoch],
            (_epoch: number) => {
              this.desktopSurface()
            },
            (epoch: number) => `${epoch}`
          )
        }
        .width('100%')
        .height('100%')
        .translate({ x: this.joystickPanX, y: this.joystickPanY })
      }
      .width('100%')
      .height('100%')
      .clip(true)

      // 2. Minimal Floating Telemetry HUD (top-left, persisted off by default)
      if (this.showStatsHud) {
        StatsHud()
      }

      // 3. Virtual Pan Joystick (BottomStart, Trackpad mode when zoomed)
      if (
        this.showPanJoystick &&
        this.touchMode === 'trackpad' &&
        this.zoomScale > 1.02 &&
        !this.keyboardOpen
      ) {
        Column() {
          VirtualPanJoystick({
            landscape: this.isLandscape(),
            onPanDelta: (dx: number, dy: number) => {
              this.applyJoystickPan(dx, dy);
            },
          })
        }
        .position({
          x: this.safeLeft + 16,
          y: Math.max(80, this.windowHeightVp - this.safeBottom - (this.isLandscape() ? 116 : 124)),
        })
      }

      // 4. Virtual Scroll Wheel (BottomEnd, hollow concentric wheel)
      if (this.showScrollWheel && !this.keyboardOpen) {
        Column() {
          VirtualScrollWheel({
            landscape: this.isLandscape(),
            naturalScroll: this.naturalScroll,
            offsetY: $scrollWheelOffsetY,
          })
        }
        .position({
          x: Math.max(16, this.windowWidthVp - this.safeRight - (this.isLandscape() ? 118 : 116)),
          y: Math.max(80, this.windowHeightVp - this.safeBottom - (this.isLandscape() ? 118 : 126)),
        })
      }

      // 5. Full-screen Blocking Overlay: No Display / Host Permission / RDP
      if (this.isNoDisplayBlocking() || this.isBlockingHostPermission()) {
        Column({ space: 14 }) {
          SymbolGlyph(RcSymbols.DISPLAY)
            .fontSize(36)
            .fontColor(['#D9FFFFFF'])

          Text(
            this.isBlockingHostPermission()
              ? (isEnglish() ? 'Host Permission Required' : '需要远程主机权限')
              : t('hub.vdNoDisplayTitle')
          )
            .fontSize(17)
            .fontWeight(600)
            .fontColor('#FFFFFFFF')
            .textAlign(TextAlign.Center)

          Text(
            this.isBlockingHostPermission()
              ? this.hint
              : (this.hostMac
                ? t('hub.vdNoDisplayMacHint')
                : (isEnglish()
                  ? 'No active display detected on the remote PC. Create a virtual display to continue.'
                  : '未检测到远程电脑的可用显示器，可立即创建虚拟屏继续控制。'))
          )
            .fontSize(13)
            .lineHeight(19)
            .fontColor('#B8EBEBF5')
            .textAlign(TextAlign.Center)
            .constraintSize({ maxWidth: 320 })

          Row({ space: 10 }) {
            if (!this.hostMac && this.isNoDisplayBlocking()) {
              Column() {
                SheetActionButton({
                  text: t('hub.createVirtualDisplay'),
                  primary: true,
                  darkOverlay: true,
                  onTap: () => {
                    this.createVdModalOpen = true;
                  },
                })
              }
              .width(156)
            }

            Column() {
              SheetActionButton({
                text: isEnglish() ? 'Return to Hub' : '返回设备列表',
                primary: this.hostMac || this.isBlockingHostPermission(),
                darkOverlay: true,
                onTap: () => {
                  this.onExitToHub();
                },
              })
            }
            .width(136)
          }
          .justifyContent(FlexAlign.Center)
          .margin({ top: 4 })
        }
        .width('100%')
        .height('100%')
        .padding({ left: 24, right: 24 })
        .justifyContent(FlexAlign.Center)
        .alignItems(HorizontalAlign.Center)
        .backgroundColor('#CC0B0C10')
      }

      // 6. Non-blocking Elevated-Window Warning Pill (Android FullscreenScreen.kt:2101-2128)
      if (
        this.isElevatedHint() &&
        !this.controlCenterOpen &&
        !this.keyboardOpen &&
        this.toastText.length === 0
      ) {
        Column() {
          Row() {
            Text(this.hint)
              .fontSize(12)
              .lineHeight(16)
              .fontWeight(FontWeight.Medium)
              .fontColor('#FFFFD480')
              .maxLines(2)
              .textAlign(TextAlign.Center)
          }
          .padding({ left: 14, right: 14, top: 7, bottom: 7 })
          .borderRadius(RC_RADII.pill)
          .backgroundColor('#D91A1610')
          .border({ width: 0.75, color: '#80FFC865', radius: RC_RADII.pill })
          .constraintSize({ maxWidth: Math.min(460, Math.max(240, this.windowWidthVp - 32)) })
        }
        .width('100%')
        .alignItems(HorizontalAlign.Center)
        .padding({ top: this.popoverTopPad, left: 16, right: 16 })
        .hitTestBehavior(HitTestMode.None)
        .transition(MotionTransitions.fade(160))
      }

      // 7. Local Toast / Notice Pill
      if (this.toastText.length > 0 || (this.notice.length > 0 && !this.isElevatedHint())) {
        Column() {
          Row() {
            Text(this.toastText.length > 0 ? this.toastText : this.notice)
              .fontSize(12)
              .lineHeight(16)
              .fontWeight(FontWeight.Medium)
              .fontColor(RC_INK.primary)
              .maxLines(2)
              .textAlign(TextAlign.Center)
          }
          .padding({ left: 14, right: 14, top: 7, bottom: 7 })
          .borderRadius(RC_RADII.pill)
          .backgroundColor('#CC14161D')
          .border({ width: 0.75, color: '#33FFFFFF', radius: RC_RADII.pill })
          .constraintSize({ maxWidth: Math.min(420, Math.max(240, this.windowWidthVp - 32)) })
        }
        .width('100%')
        .alignItems(HorizontalAlign.Center)
        .padding({ top: this.popoverTopPad, left: 16, right: 16 })
        .hitTestBehavior(HitTestMode.None)
        .transition(MotionTransitions.fade(160))
      }

      // 8. Transparent Tap-Outside Scrim when Control Center Popover is open (no dark dim)
      if (this.controlCenterOpen) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(Color.Transparent)
          .onClick(() => {
            this.controlCenterOpen = false;
          })
      }

      // 9. Draggable 4-Edge-Snapping Liquid Glass Floating Capsule (with STANDALONE Rotate button)
      FloatingCapsule({
        touchMode: this.touchMode,
        keyboardOpen: this.keyboardOpen,
        controlCenterOpen: this.controlCenterOpen,
        edgeAutoHide: this.edgeAutoHide,
        zoomScale: this.zoomScale,
        hasUnsentDraft: false,
        virtualGamepadOpen: this.virtualGamepadOpen,
        virtualKbmOpen: this.virtualKbmOpen,
        activeSubPage: this.controlCenterPage,
        onReturnToHub: () => {
          this.controlCenterOpen = false;
          this.keyboardOpen = false;
          this.onExitToHub();
        },
        onToggleTouchMode: () => {
          this.toggleTouchMode();
        },
        onToggleKeyboard: () => {
          this.toggleKeyboard();
        },
        onToggleOrientation: () => {
          this.toggleOrientation();
        },
        onToggleControlCenter: () => {
          this.toggleControlCenter();
        },
        onOpenGamepadPage: () => {
          this.keyboardOpen = false;
          this.controlCenterPage = 'gamepad';
          this.controlCenterOpen = true;
        },
        onOpenKbmPage: () => {
          this.keyboardOpen = false;
          this.controlCenterPage = 'kbm';
          this.controlCenterOpen = true;
        },
        onResetZoom: () => {
          this.resetDesktopViewport();
        },
        onPopoverTopPadChange: (padVp: number) => {
          this.popoverTopPad = padVp;
        },
      })

      // 10. Anchored Monochrome Apple Control Center Popover
      if (this.controlCenterOpen) {
        Column() {
          SessionControlCenter({
            page: $controlCenterPage,
            touchMode: this.touchMode,
            showStatsHud: this.showStatsHud,
            edgeAutoHide: this.edgeAutoHide,
            showScrollWheel: this.showScrollWheel,
            showPanJoystick: this.showPanJoystick,
            trackpadSensitivity: this.trackpadSensitivity,
            naturalScroll: this.naturalScroll,
            virtualGamepadOpen: this.virtualGamepadOpen,
            virtualKbmOpen: this.virtualKbmOpen,
            onSetTouchMode: (mode: TouchMode) => {
              this.setTouchModeWithToast(mode);
            },
            onSetSensitivity: (value: number) => {
              this.trackpadSensitivity = value;
              this.persistPrefsUpdate(this.touchMode, value, this.naturalScroll, this.showStatsHud);
            },
            onToggleNaturalScroll: (enabled: boolean) => {
              this.naturalScroll = enabled;
              this.persistPrefsUpdate(this.touchMode, this.trackpadSensitivity, enabled, this.showStatsHud);
            },
            onToggleStatsHud: (enabled: boolean) => {
              this.showStatsHud = enabled;
              this.persistPrefsUpdate(this.touchMode, this.trackpadSensitivity, this.naturalScroll, enabled);
            },
            onToggleEdgeAutoHide: (enabled: boolean) => {
              this.edgeAutoHide = enabled;
            },
            onToggleScrollWheel: (enabled: boolean) => {
              this.showScrollWheel = enabled;
            },
            onTogglePanJoystick: (enabled: boolean) => {
              this.showPanJoystick = enabled;
            },
            onToggleVirtualGamepad: (enabled: boolean) => {
              this.virtualGamepadOpen = enabled;
            },
            onToggleVirtualKbm: (enabled: boolean) => {
              this.virtualKbmOpen = enabled;
            },
            onOpenCreateVirtualDisplay: () => {
              this.controlCenterOpen = false;
              this.createVdModalOpen = true;
            },
            onPickFiles: () => {
              this.handlePickFiles();
            },
            onOpenUnlock: () => {
              this.manualUnlockOpen = true;
            },
            onShowToast: (msg: string) => {
              this.showToast(msg);
            },
            onDisconnect: () => {
              this.performDisconnect();
            },
            onClose: () => {
              this.controlCenterOpen = false;
            },
          })
        }
        .width('100%')
        .alignItems(HorizontalAlign.Center)
        .padding({
          top: this.popoverTopPad,
          left: 10,
          right: 10,
          bottom: Math.max(12, this.safeBottom + 12),
        })
        .hitTestBehavior(HitTestMode.Transparent)
      }

      // 11. Keyboard Shortcut Bar & Direct IME Bridge (replaces capsule at topSafe)
      if (this.keyboardOpen) {
        Column() {
          DirectIme({
            active: this.keyboardOpen,
            onFocusChange: (focused: boolean) => {
              if (!focused) {
                this.keyboardOpen = false;
              }
            },
          })

          KeyBar({
            directImeActive: this.keyboardOpen,
            onToggleDirectIme: () => {
              this.keyboardOpen = !this.keyboardOpen;
            },
            onBackToCapsule: () => {
              this.keyboardOpen = false;
            },
          })
        }
        .width('100%')
        .alignItems(HorizontalAlign.Center)
        .position({ x: 0, y: Math.max(8, this.safeTop + 8) })
        .hitTestBehavior(HitTestMode.Transparent)
      }

      // 12. Create Virtual Display Modal
      if (this.createVdModalOpen) {
        this.CreateVirtualDisplayModal()
      }

      // 13. Explicit-Only Remote Unlock Modal Sheet (never auto-popped)
      if (this.manualUnlockOpen) {
        UnlockSheet({
          onDismiss: () => {
            this.manualUnlockOpen = false;
          },
        })
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#FF000000')
  }
}
