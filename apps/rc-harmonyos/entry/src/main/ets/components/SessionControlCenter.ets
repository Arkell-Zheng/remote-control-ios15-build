import { curves } from '@kit.ArkUI';
import {
  AudioState,
  DeviceInfo,
  LockState,
  MonitorInfo,
  PrivacyScreenState,
  SessionStats,
  TouchMode,
} from '../core/Models';
import { remote } from '../core/Remote';
import { clipboardService, haptics } from '../core/Services';
import { FloatingGlassBox, RcSymbols } from '../theme/DesignSystem';
import { MotionParams, MotionTransitions, SCALE_PRESS_BUTTON } from '../theme/Motion';
import { isEnglish, monitorKind, monitorTitle, t, virtualMonitorOrdinal } from '../theme/Strings';
import { RC_RADII } from '../theme/Theme';

export type ControlCenterSubPage =
  | 'root'
  | 'display'
  | 'quality'
  | 'audio'
  | 'security'
  | 'gamepad'
  | 'kbm'
  | 'shortcuts'
  | 'touchFeedback'
  | 'guide';

interface SegOption {
  value: number;
  label: string;
}

interface ShortcutDef {
  id: string;
  label: string;
  scans: number[];
}

// PC AT/PS2 scan codes matching Rust core / Android Scan constants
const SCAN_ESC: number = 0x01;
const SCAN_TAB: number = 0x0F;
const SCAN_Q: number = 0x10;
const SCAN_CTRL: number = 0x1D;
const SCAN_C: number = 0x2E;
const SCAN_V: number = 0x2F;
const SCAN_D: number = 0x20;
const SCAN_H: number = 0x23;
const SCAN_L: number = 0x26;
const SCAN_SHIFT: number = 0x2A;
const SCAN_ALT: number = 0x38;
const SCAN_DELETE: number = 0xE053;
const SCAN_WIN: number = 0xE05B;

function clamp01(v: number): number {
  if (v < 0) {
    return 0;
  }
  if (v > 1) {
    return 1;
  }
  return v;
}

/**
 * Monochrome Apple Control Center Switch (36x20vp, 2vp pad, 16vp knob).
 */
@Component
struct P2Switch {
  @Prop checked: boolean = false;
  @Prop disabled: boolean = false;
  onToggle: (next: boolean) => void = () => {};

  build() {
    Row() {
      Row()
        .width(16)
        .height(16)
        .borderRadius(8)
        .backgroundColor(this.checked ? '#FF18191D' : '#B8FFFFFF')
        .translate({ x: this.checked ? 16 : 0 })
        .animation({
          duration: 240,
          curve: curves.springMotion(0.32, 0.72),
        })
    }
    .width(36)
    .height(20)
    .padding(2)
    .borderRadius(10)
    .alignItems(VerticalAlign.Center)
    .backgroundColor(this.checked ? '#E8FFFFFF' : '#22FFFFFF')
    .border({
      width: 0.75,
      color: this.checked ? Color.Transparent : '#2AFFFFFF',
      radius: 10,
    })
    .opacity(this.disabled ? 0.42 : 1.0)
    .animation(MotionParams.switchTrack(true))
    .onClick(() => {
      if (this.disabled) {
        this.onToggle(this.checked);
        return;
      }
      haptics.tap();
      this.onToggle(!this.checked);
    })
  }
}

/**
 * Monochrome Apple Control Center Slider (28vp touch height, 4vp track, 17vp white thumb).
 */
@Component
struct P2Slider {
  @Prop value: number = 0.5;
  @Prop muted: boolean = false;
  @Prop mutedColor: string = '#9EEBEBF5';
  onChange: (value: number, commit: boolean) => void = () => {};

  @State private trackWidth: number = 140;
  @State private dragging: boolean = false;
  @State private localVal: number = 0.5;

  private activeRatio(): number {
    return clamp01(this.dragging ? this.localVal : this.value);
  }

  private handleTouch(ev: TouchEvent): void {
    if (ev.touches.length === 0) {
      return;
    }
    const w = Math.max(1, this.trackWidth);
    const ratio = clamp01(ev.touches[0].x / w);
    if (ev.type === TouchType.Down) {
      this.dragging = true;
      this.localVal = ratio;
      this.onChange(ratio, false);
    } else if (ev.type === TouchType.Move) {
      this.localVal = ratio;
      this.onChange(ratio, false);
    } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
      this.dragging = false;
      this.localVal = ratio;
      this.onChange(ratio, true);
    }
  }

  build() {
    Stack({ alignContent: Alignment.Start }) {
      // Base track
      Row()
        .width('100%')
        .height(4)
        .borderRadius(2)
        .backgroundColor('#1EFFFFFF')

      // Active fill
      Row()
        .width(`${Math.round(this.activeRatio() * 100)}%`)
        .height(4)
        .borderRadius(2)
        .backgroundColor(this.muted ? this.mutedColor : '#FFF5F5F7')

      // White thumb
      Row()
        .width(17)
        .height(17)
        .borderRadius(8.5)
        .backgroundColor('#FFFFFFFF')
        .shadow({
          radius: 3,
          color: '#45000000',
          offsetX: 0,
          offsetY: 1,
        })
        .scale({
          x: this.dragging ? 1.12 : 1.0,
          y: this.dragging ? 1.12 : 1.0,
        })
        .translate({
          x: Math.max(0, Math.min(Math.max(0, this.trackWidth - 17), this.activeRatio() * Math.max(0, this.trackWidth - 17))),
        })
        .animation({ duration: 90, curve: Curve.EaseOut })
    }
    .width('100%')
    .height(28)
    .onAreaChange((_oldVal: Area, newVal: Area) => {
      const w = Number(newVal.width);
      if (w > 10) {
        this.trackWidth = w;
      }
    })
    .onTouch((ev: TouchEvent) => {
      this.handleTouch(ev);
    })
  }
}

/**
 * Monochrome spring-sliding Segmented Bar (34vp height, 3vp pad, single sliding pill thumb).
 */
@Component
struct P2SegmentedBar {
  @Prop options: SegOption[] = [];
  @Prop selectedValue: number = 0;
  @Prop compact: boolean = false;
  onSelect: (value: number) => void = () => {};

  @State private barWidth: number = 240;

  private selectedIndex(): number {
    for (let i = 0; i < this.options.length; i++) {
      if (this.options[i].value === this.selectedValue) {
        return i;
      }
    }
    return 0;
  }

  private segWidth(): number {
    const count = Math.max(1, this.options.length);
    return Math.max(20, (this.barWidth - 6) / count);
  }

  build() {
    Stack({ alignContent: Alignment.Start }) {
      // Spring-sliding pill thumb
      if (this.options.length > 0) {
        Row()
          .width(this.segWidth())
          .height(28)
          .borderRadius(7.5)
          .linearGradient({
            direction: GradientDirection.Bottom,
            colors: [
              ['#42FFFFFF', 0.0],
              ['#24FFFFFF', 1.0],
            ],
          })
          .border({
            width: 0.75,
            color: '#38FFFFFF',
            radius: 7.5,
          })
          .translate({ x: this.selectedIndex() * this.segWidth() })
          .animation({
            duration: 240,
            curve: curves.springMotion(0.30, 0.78),
          })
      }

      // Labels & inter-item hairlines
      Row() {
        ForEach(this.options, (opt: SegOption, idx: number) => {
          Row() {
            if (idx > 0) {
              Row()
                .width(0.75)
                .height(14)
                .backgroundColor(
                  idx === this.selectedIndex() || idx - 1 === this.selectedIndex()
                    ? Color.Transparent
                    : '#1FFFFFFF'
                )
            }
            Text(opt.label)
              .fontSize(this.compact ? 11 : 12)
              .fontWeight(opt.value === this.selectedValue ? 600 : FontWeight.Medium)
              .fontColor(opt.value === this.selectedValue ? '#FFFFFFFF' : '#A8EBEBF5')
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .textAlign(TextAlign.Center)
              .layoutWeight(1)
          }
          .layoutWeight(1)
          .height('100%')
          .alignItems(VerticalAlign.Center)
          .onClick(() => {
            if (opt.value !== this.selectedValue) {
              haptics.tap();
              this.onSelect(opt.value);
            }
          })
        }, (opt: SegOption, idx: number) => `${idx}_${opt.value}_${opt.label}`)
      }
      .width('100%')
      .height('100%')
    }
    .width('100%')
    .height(34)
    .padding(3)
    .borderRadius(10)
    .backgroundColor('#13FFFFFF')
    .border({
      width: 0.75,
      color: '#17FFFFFF',
      radius: 10,
    })
    .onAreaChange((_oldVal: Area, newVal: Area) => {
      const w = Number(newVal.width);
      if (w > 20) {
        this.barWidth = w;
      }
    })
  }
}

/**
 * 36vp sliding Privacy Mode selector (Black Overlay vs Physical Off).
 */
@Component
struct P2PrivacyModeSelector {
  @Prop physical: boolean = false;
  @Prop locked: boolean = false;
  onSelect: (physical: boolean) => void = () => {};

  @State private barWidth: number = 240;

  private halfWidth(): number {
    return Math.max(40, (this.barWidth - 6) / 2);
  }

  build() {
    Stack({ alignContent: Alignment.Start }) {
      Row()
        .width(this.halfWidth())
        .height(30)
        .borderRadius(8)
        .linearGradient({
          direction: GradientDirection.Bottom,
          colors: [
            ['#42FFFFFF', 0.0],
            ['#24FFFFFF', 1.0],
          ],
        })
        .border({
          width: 0.75,
          color: '#38FFFFFF',
          radius: 8,
        })
        .translate({ x: this.physical ? this.halfWidth() : 0 })
        .animation({
          duration: 240,
          curve: curves.springMotion(0.30, 0.78),
        })

      Row() {
        Row() {
          Text(t('hub.privacyModeOverlay'))
            .fontSize(12)
            .fontWeight(!this.physical ? 600 : FontWeight.Medium)
            .fontColor(!this.physical ? '#FFFFFFFF' : '#A8EBEBF5')
            .maxLines(1)
        }
        .layoutWeight(1)
        .height('100%')
        .justifyContent(FlexAlign.Center)
        .alignItems(VerticalAlign.Center)
        .onClick(() => {
          if (this.locked) {
            this.onSelect(false);
            return;
          }
          if (this.physical) {
            haptics.tap();
            this.onSelect(false);
          }
        })

        Row() {
          Text(t('hub.privacyModePhysical'))
            .fontSize(12)
            .fontWeight(this.physical ? 600 : FontWeight.Medium)
            .fontColor(this.physical ? '#FFFFFFFF' : '#A8EBEBF5')
            .maxLines(1)
        }
        .layoutWeight(1)
        .height('100%')
        .justifyContent(FlexAlign.Center)
        .alignItems(VerticalAlign.Center)
        .onClick(() => {
          if (this.locked) {
            this.onSelect(true);
            return;
          }
          if (!this.physical) {
            haptics.tap();
            this.onSelect(true);
          }
        })
      }
      .width('100%')
      .height('100%')
    }
    .width('100%')
    .height(36)
    .padding(3)
    .borderRadius(10.5)
    .backgroundColor('#13FFFFFF')
    .border({
      width: 0.75,
      color: '#17FFFFFF',
      radius: 10.5,
    })
    .opacity(this.locked ? 0.55 : 1.0)
    .onAreaChange((_oldVal: Area, newVal: Area) => {
      const w = Number(newVal.width);
      if (w > 20) {
        this.barWidth = w;
      }
    })
  }
}

@Component
struct P2SubHeaderLinkRow {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop leftLabel: string = '';
  @Prop rightLabel: string = '';
  onTap: () => void = () => {};

  build() {
    Row() {
      Text(this.leftLabel)
        .fontSize(11.5)
        .lineHeight(14)
        .fontWeight(FontWeight.Normal)
        .fontColor('#8FEBEBF5')
        .layoutWeight(1)

      Row({ space: 2 }) {
        Text(this.rightLabel)
          .fontSize(11.5)
          .fontWeight(FontWeight.Medium)
          .fontColor('#B8EBEBF5')
          .maxLines(1)
        SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
          .fontSize(12)
          .fontColor(['#8FEBEBF5'])
      }
      .padding({ left: 6, right: 2, top: 2, bottom: 2 })
      .alignItems(VerticalAlign.Center)
      .onClick(() => {
        this.onTap();
      })
    }
    .width('100%')
    .alignItems(VerticalAlign.Center)
    .padding({ left: 2, bottom: 5 })
  }
}

@Component
struct P2NavRow {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop title: string = '';
  @Prop trailing: string = '';
  @Prop highlightBadge: boolean = false;
  onTap: () => void = () => {};

  @State private pressed: boolean = false;

  build() {
    Row({ space: 8 }) {
      Text(this.title)
        .fontSize(13.5)
        .fontWeight(FontWeight.Medium)
        .fontColor('#FFFFFFFF')
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .layoutWeight(1)

      if (this.trailing.length > 0) {
        if (this.highlightBadge) {
          Text(this.trailing)
            .fontSize(10.5)
            .fontWeight(600)
            .fontColor('#FF30D158')
            .padding({ left: 6, right: 6, top: 2, bottom: 2 })
            .borderRadius(6)
            .backgroundColor('#1F30D158')
        } else {
          Text(this.trailing)
            .fontSize(11.5)
            .fontWeight(FontWeight.Normal)
            .fontColor('#8FEBEBF5')
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .constraintSize({ maxWidth: 132 })
        }
      }

      SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
        .fontSize(13)
        .fontColor(['#75EBEBF5'])
    }
    .width('100%')
    .constraintSize({ minHeight: 36 })
    .padding({ left: 4, right: 2, top: 5, bottom: 5 })
    .borderRadius(10)
    .backgroundColor(this.pressed ? '#14FFFFFF' : Color.Transparent)
    .alignItems(VerticalAlign.Center)
    .onTouch((ev: TouchEvent) => {
      if (ev.type === TouchType.Down) {
        this.pressed = true;
      } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      this.onTap();
    })
  }
}

@Component
struct P2ToggleRow {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop title: string = '';
  @Prop subtitle: string = '';
  @Prop checked: boolean = false;
  @Prop disabled: boolean = false;
  @Prop badge: string = '';
  onToggle: (next: boolean) => void = () => {};

  build() {
    Row({ space: 10 }) {
      Column({ space: 2 }) {
        Row({ space: 6 }) {
          Text(this.title)
            .fontSize(13)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.disabled ? '#8FEBEBF5' : '#FFFFFFFF')
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })

          if (this.badge.length > 0) {
            Text(this.badge)
              .fontSize(10)
              .fontWeight(600)
              .fontColor('#B8EBEBF5')
              .padding({ left: 5, right: 5, top: 1, bottom: 1 })
              .borderRadius(5)
              .backgroundColor('#1FFFFFFF')
          }
        }
        .alignItems(VerticalAlign.Center)

        if (this.subtitle.length > 0) {
          Text(this.subtitle)
            .fontSize(11)
            .lineHeight(14.5)
            .fontColor('#8FEBEBF5')
            .maxLines(2)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
        }
      }
      .layoutWeight(1)
      .alignItems(HorizontalAlign.Start)

      P2Switch({
        checked: this.checked,
        disabled: this.disabled,
        onToggle: (next: boolean) => {
          this.onToggle(next);
        },
      })
    }
    .width('100%')
    .constraintSize({ minHeight: 36 })
    .padding({ left: 2, right: 2, top: 4, bottom: 4 })
    .alignItems(VerticalAlign.Center)
  }
}

@Component
struct P2AudioSliderRow {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop label: string = '';
  @Prop volPercent: number = 100;
  @Prop muted: boolean = false;
  @Prop mutedColor: string = '#9EEBEBF5';
  onToggleMute: () => void = () => {};
  onVolumeChange: (val: number, commit: boolean) => void = () => {};

  build() {
    Column({ space: 2 }) {
      Row() {
        Text(this.label)
          .fontSize(11.5)
          .fontWeight(FontWeight.Medium)
          .fontColor('#C8EBEBF5')
          .layoutWeight(1)
        Text(`${Math.round(this.volPercent)}%`)
          .fontSize(11)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.muted ? this.mutedColor : '#8FEBEBF5')
          .fontFeature('"tnum" 1')
      }
      .width('100%')
      .padding({ left: 2, right: 2 })

      Row({ space: 8 }) {
        Row() {
          SymbolGlyph(this.muted ? RcSymbols.SPEAKER_MUTE : RcSymbols.SPEAKER)
            .fontSize(15)
            .fontColor([this.muted ? this.mutedColor : '#E6FFFFFF'])
        }
        .width(26)
        .height(26)
        .borderRadius(13)
        .justifyContent(FlexAlign.Center)
        .alignItems(VerticalAlign.Center)
        .backgroundColor('#14FFFFFF')
        .onClick(() => {
          haptics.tap();
          this.onToggleMute();
        })

        Column() {
          P2Slider({
            value: clamp01(this.volPercent / 100),
            muted: this.muted,
            mutedColor: this.mutedColor,
            onChange: (val: number, commit: boolean) => {
              this.onVolumeChange(val, commit);
            },
          })
        }
        .layoutWeight(1)
      }
      .width('100%')
      .alignItems(VerticalAlign.Center)
    }
    .width('100%')
  }
}

/**
 * Anchored Apple Control Center Popover matching Android `FullscreenControlCenter.kt`.
 * Monochrome frosted dark surface (`#D618191D`, radius 26vp, max 334vp wide) with
 * inline Display & Audio controls on Root and clean subpages.
 */
@Component
export struct SessionControlCenter {
  @StorageProp('rcDevices') devices: DeviceInfo[] = [];
  @StorageProp('rcActivePeerId') activePeerId: string = '';
  @StorageProp('rcSessionToken') sessionToken: number = 0;
  @StorageProp('rcMonitors') monitors: MonitorInfo[] = [];
  @StorageProp('rcCurrentMonitor') currentMonitor: number = 0;
  @StorageProp('rcStats') stats: SessionStats | undefined = undefined;
  @StorageProp('rcAudio') audio: AudioState | undefined = undefined;
  @StorageProp('rcPrivacy') privacy: PrivacyScreenState | undefined = undefined;
  @StorageProp('rcLockState') lockState: LockState | undefined = undefined;
  @StorageProp('rcHostMac') hostMac: boolean = false;
  @StorageProp('rcRelayOnly') relayOnly: boolean = false;
  @StorageProp('rcRelativeMouse') relativeMouse: boolean = false;
  @StorageProp('rcTouchSupported') touchSupported: boolean = false;
  @StorageProp('rcWindowWidthVp') windowWidthVp: number = 390;
  @StorageProp('rcWindowHeightVp') windowHeightVp: number = 844;

  @Link page: ControlCenterSubPage;
  @Prop touchMode: TouchMode = 'trackpad';
  @Prop showStatsHud: boolean = false;
  @Prop edgeAutoHide: boolean = false;
  @Prop showScrollWheel: boolean = true;
  @Prop showPanJoystick: boolean = true;
  @Prop trackpadSensitivity: number = 1.0;
  @Prop naturalScroll: boolean = true;
  @Prop virtualGamepadOpen: boolean = false;
  @Prop virtualKbmOpen: boolean = false;

  onSetTouchMode: (mode: TouchMode) => void = () => {};
  onSetSensitivity: (value: number) => void = () => {};
  onToggleNaturalScroll: (enabled: boolean) => void = () => {};
  onToggleStatsHud: (enabled: boolean) => void = () => {};
  onToggleEdgeAutoHide: (enabled: boolean) => void = () => {};
  onToggleScrollWheel: (enabled: boolean) => void = () => {};
  onTogglePanJoystick: (enabled: boolean) => void = () => {};
  onToggleVirtualGamepad: (enabled: boolean) => void = () => {};
  onToggleVirtualKbm: (enabled: boolean) => void = () => {};
  onOpenCreateVirtualDisplay: () => void = () => {};
  onPickFiles: () => void = () => {};
  onOpenUnlock: () => void = () => {};
  onShowToast: (msg: string) => void = () => {};
  onDisconnect: () => void = () => {};
  onClose: () => void = () => {};

  @State private selectedRes: number = 0;
  @State private selectedFps: number = 0;
  @State private selectedKbps: number = 0;
  @State private selectedYuv444: boolean = false;
  @State private rememberDpi: boolean = false;
  @State private pressedId: string = '';
  @State private navigatingForward: boolean = true;

  private popoverWidth(): number {
    return Math.min(334, Math.max(240, this.windowWidthVp - 20));
  }

  private popoverMaxHeight(): number {
    return Math.max(180, this.windowHeightVp - 88);
  }

  private activeDeviceName(): string {
    for (let i = 0; i < this.devices.length; i++) {
      if (this.devices[i].id === this.activePeerId && this.devices[i].name.length > 0) {
        return this.devices[i].name;
      }
    }
    return isEnglish() ? 'Remote PC' : '远程电脑';
  }

  private headerTelemetryText(): string {
    const s = this.stats;
    if (!s) {
      return '';
    }
    const fps = Math.round(s.fps);
    const rtt = Math.round(s.rttMs);
    if (fps > 0 && rtt > 0) {
      return `${fps} fps · ${rtt} ms`;
    }
    if (fps > 0) {
      return `${fps} fps`;
    }
    if (rtt > 0) {
      return `${rtt} ms`;
    }
    return '';
  }

  private monitorOptions(): SegOption[] {
    const out: SegOption[] = [];
    let virtN = 0;
    for (let i = 0; i < this.monitors.length; i++) {
      const m = this.monitors[i];
      if (m.isVirtual) {
        virtN++;
      }
      out.push({
        value: m.index,
        label: m.isVirtual ? `V${virtN}` : `${m.index + 1}`,
      });
    }
    return out;
  }

  private currentMonitorInfo(): MonitorInfo | undefined {
    for (let i = 0; i < this.monitors.length; i++) {
      if (this.monitors[i].index === this.currentMonitor) {
        return this.monitors[i];
      }
    }
    return this.monitors.length > 0 ? this.monitors[0] : undefined;
  }

  private audioSummaryText(): string {
    const codec = (this.audio?.lossless ?? false) ? t('cc.audioLosslessShort') : t('cc.audioStd');
    const ch = (this.audio?.channels ?? 2) === 1 ? t('cc.audioMono') : t('cc.audioStereo');
    return `${codec} · ${ch}`;
  }

  private qualitySummaryText(): string {
    const resLabel = this.selectedRes === 0
      ? (isEnglish() ? 'Auto' : '自动')
      : (this.selectedRes === -1 ? (isEnglish() ? 'Native' : '原生') : `${this.selectedRes}p`);
    const fpsLabel = this.selectedFps === 0 ? (isEnglish() ? 'Auto' : '自动') : `${this.selectedFps}fps`;
    return `${resLabel} · ${fpsLabel}`;
  }

  private pathLabel(): string {
    const raw = (this.stats?.pathKind ?? '').toLowerCase();
    if (raw.includes('lan') || raw.includes('local')) {
      return isEnglish() ? 'LAN' : '局域网';
    }
    if (raw.includes('p2p') || raw.includes('direct')) {
      return isEnglish() ? 'Direct' : '直连';
    }
    if (raw.includes('relay')) {
      return isEnglish() ? 'Relay' : '中继';
    }
    return this.stats?.pathKind ?? '';
  }

  private applyQuality(): void {
    const shortSide = this.selectedRes < 0 ? 0 : this.selectedRes;
    const fitW = this.selectedRes === -1 ? 0 : Math.round(this.windowWidthVp * 3);
    const fitH = this.selectedRes === -1 ? 0 : Math.round(this.windowHeightVp * 3);
    const autoFps = this.selectedFps === 0;
    remote.setQuality(
      fitW,
      fitH,
      shortSide,
      this.selectedFps,
      this.selectedKbps,
      this.selectedYuv444,
      autoFps
    );
  }

  private sendKeyCombo(scans: number[]): void {
    for (let i = 0; i < scans.length; i++) {
      remote.sendKey(scans[i], true);
    }
    for (let i = scans.length - 1; i >= 0; i--) {
      remote.sendKey(scans[i], false);
    }
  }

  private navigateTo(target: ControlCenterSubPage): void {
    haptics.tap();
    if (this.page === target) {
      return;
    }
    this.navigatingForward = target !== 'root' && this.page === 'root';
    this.getUIContext().animateTo({ duration: 170, curve: Curve.FastOutSlowIn }, () => {
      this.page = target;
    });
  }

  private subPageTransition(): TransitionEffect {
    const w = this.popoverWidth();
    const enterX = this.navigatingForward ? w / 5 : -w / 5;
    const exitX = this.navigatingForward ? -w / 6 : w / 6;
    const appear: TransitionEffect = TransitionEffect.OPACITY
      .animation({ duration: 150, curve: Curve.FastOutSlowIn })
      .combine(
        TransitionEffect.translate({ x: enterX })
          .animation({ duration: 170, curve: Curve.FastOutSlowIn })
      );
    const disappear: TransitionEffect = TransitionEffect.OPACITY
      .animation({ duration: 110, curve: Curve.FastOutSlowIn })
      .combine(
        TransitionEffect.translate({ x: exitX })
          .animation({ duration: 150, curve: Curve.FastOutSlowIn })
      );
    return TransitionEffect.asymmetric(appear, disappear);
  }

  private shortcutItems(): ShortcutDef[] {
    const en = isEnglish();
    if (this.hostMac) {
      return [
        { id: 'sw', label: '⌘ Tab', scans: [SCAN_WIN, SCAN_TAB] },
        { id: 'hide', label: '⌘ H', scans: [SCAN_WIN, SCAN_H] },
        { id: 'lock', label: en ? 'Lock ⌃⌘Q' : '锁屏 ⌃⌘Q', scans: [SCAN_CTRL, SCAN_WIN, SCAN_Q] },
        { id: 'copy', label: '⌘ C', scans: [SCAN_WIN, SCAN_C] },
        { id: 'paste', label: '⌘ V', scans: [SCAN_WIN, SCAN_V] },
        { id: 'esc', label: 'Esc', scans: [SCAN_ESC] },
      ];
    }
    return [
      { id: 'sw', label: 'Alt + Tab', scans: [SCAN_ALT, SCAN_TAB] },
      { id: 'desk', label: 'Win + D', scans: [SCAN_WIN, SCAN_D] },
      { id: 'lock', label: en ? 'Lock Win+L' : '锁屏 Win+L', scans: [SCAN_WIN, SCAN_L] },
      { id: 'copy', label: 'Ctrl + C', scans: [SCAN_CTRL, SCAN_C] },
      { id: 'paste', label: 'Ctrl + V', scans: [SCAN_CTRL, SCAN_V] },
      { id: 'task', label: en ? 'Task Mgr' : '任务管理器', scans: [SCAN_CTRL, SCAN_SHIFT, SCAN_ESC] },
    ];
  }

  // ---- Monochrome Reusable Builders ----

  @Builder
  private P2MenuSep(tight: boolean = false) {
    Row()
      .width('100%')
      .height(0.75)
      .backgroundColor('#17FFFFFF')
      .margin({ top: tight ? 0 : 6, bottom: tight ? 0 : 6 })
  }

  @Builder
  private P2SectionLabel(label: string) {
    Text(label)
      .fontSize(11.5)
      .lineHeight(14)
      .fontWeight(FontWeight.Normal)
      .fontColor('#8FEBEBF5')
      .padding({ left: 2, bottom: 4 })
      .width('100%')
  }

  @Builder
  private P2SubHeader(title: string) {
    Column() {
      Row({ space: 8 }) {
        Row({ space: 2 }) {
          SymbolGlyph(RcSymbols.BACK)
            .fontSize(15)
            .fontColor(['#FFFFFFFF'])
          Text(isEnglish() ? 'Back' : '返回')
            .fontSize(12)
            .fontWeight(FontWeight.Medium)
            .fontColor('#FFFFFFFF')
        }
        .height(26)
        .padding({ left: 5, right: 10 })
        .borderRadius(13)
        .backgroundColor('#1AFFFFFF')
        .border({ width: 0.75, color: '#1AFFFFFF', radius: 13 })
        .alignItems(VerticalAlign.Center)
        .scale({
          x: this.pressedId === 'sub_back' ? SCALE_PRESS_BUTTON : 1.0,
          y: this.pressedId === 'sub_back' ? SCALE_PRESS_BUTTON : 1.0,
        })
        .animation({ duration: 90, curve: Curve.EaseOut })
        .onTouch((ev: TouchEvent) => {
          if (ev.type === TouchType.Down) {
            this.pressedId = 'sub_back';
          } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
            this.pressedId = '';
          }
        })
        .onClick(() => {
          this.navigateTo('root');
        })

        Text(title)
          .fontSize(14)
          .fontWeight(600)
          .fontColor('#FFFFFFFF')
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
      }
      .width('100%')
      .alignItems(VerticalAlign.Center)
      .padding({ bottom: 8 })

      this.P2MenuSep(true)
      Row().height(10)
    }
    .width('100%')
  }

  @Builder
  private P2PillButton(label: string, tone: 'primary' | 'secondary' | 'danger', onTap: () => void) {
    Row() {
      Text(label)
        .fontSize(11.5)
        .fontWeight(tone === 'primary' ? 600 : FontWeight.Medium)
        .fontColor(
          tone === 'primary'
            ? '#FF111111'
            : (tone === 'danger' ? '#FFFF6961' : '#FFFFFFFF')
        )
        .maxLines(1)
    }
    .height(28)
    .padding({ left: 11, right: 11 })
    .borderRadius(14)
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .backgroundColor(
      tone === 'primary'
        ? '#FFFFFFFF'
        : (tone === 'danger' ? '#1FFF453A' : '#1FFFFFFF')
    )
    .border({
      width: tone === 'primary' ? 0 : 0.75,
      color: tone === 'danger' ? '#3DFF453A' : '#24FFFFFF',
      radius: 14,
    })
    .onClick(() => {
      haptics.tap();
      onTap();
    })
  }

  @Builder
  private P2ActionRow(id: string, label: string, danger: boolean, onTap: () => void) {
    Row() {
      Text(label)
        .fontSize(13)
        .fontWeight(FontWeight.Medium)
        .fontColor(danger ? '#FFFF6961' : '#FFFFFFFF')
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
    }
    .width('100%')
    .padding({ left: 12, right: 12, top: 10, bottom: 10 })
    .borderRadius(14)
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .backgroundColor(danger ? '#14FF453A' : '#0FFFFFFF')
    .border({
      width: 0.75,
      color: danger ? '#33FF453A' : '#14FFFFFF',
      radius: 14,
    })
    .scale({
      x: this.pressedId === id ? SCALE_PRESS_BUTTON : 1.0,
      y: this.pressedId === id ? SCALE_PRESS_BUTTON : 1.0,
    })
    .animation({ duration: 90, curve: Curve.EaseOut })
    .onTouch((ev: TouchEvent) => {
      if (ev.type === TouchType.Down) {
        this.pressedId = id;
      } else if (ev.type === TouchType.Up || ev.type === TouchType.Cancel) {
        this.pressedId = '';
      }
    })
    .onClick(() => {
      haptics.tap();
      onTap();
    })
  }

  // ---- Page 1: Root ----

  @Builder
  private RootPage() {
    Column() {
      // (1) Header: 7vp green dot + Device name + fps · rtt
      Row({ space: 7 }) {
        Row()
          .width(7)
          .height(7)
          .borderRadius(3.5)
          .backgroundColor('#FF30D158')

        Text(this.activeDeviceName())
          .fontSize(14)
          .lineHeight(17)
          .fontWeight(600)
          .fontColor('#FFFFFFFF')
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)

        if (this.headerTelemetryText().length > 0) {
          Text(this.headerTelemetryText())
            .fontSize(11)
            .lineHeight(14)
            .fontWeight(FontWeight.Normal)
            .fontColor('#94EBEBF5')
            .fontFeature('"tnum" 1')
            .maxLines(1)
        }
      }
      .width('100%')
      .alignItems(VerticalAlign.Center)
      .padding({ left: 2, right: 2, bottom: 7 })

      // (2) Separator + 7vp
      this.P2MenuSep(true)
      Row().height(7)

      // (3) Display inline selector + '+' button (Windows)
      P2SubHeaderLinkRow({
        leftLabel: t('cc.currentDisplay'),
        rightLabel: t('cc.manage'),
        onTap: () => {
          this.navigateTo('display');
        },
      })

      Row({ space: 7 }) {
        if (this.monitors.length > 0) {
          Column() {
            P2SegmentedBar({
              options: this.monitorOptions(),
              selectedValue: this.currentMonitor,
              compact: this.monitors.length >= 5,
              onSelect: (idx: number) => {
                remote.selectMonitor(idx);
              },
            })
          }
          .layoutWeight(1)
        } else {
          Text(t('hub.vdNoDisplayTitle'))
            .fontSize(12)
            .fontColor('#8FEBEBF5')
            .layoutWeight(1)
            .padding({ left: 2 })
        }

        if (!this.hostMac) {
          Row() {
            SymbolGlyph(RcSymbols.PLUS)
              .fontSize(15)
              .fontColor(['#FFFFFFFF'])
          }
          .width(34)
          .height(34)
          .borderRadius(17)
          .justifyContent(FlexAlign.Center)
          .alignItems(VerticalAlign.Center)
          .backgroundColor('#1AFFFFFF')
          .border({ width: 0.75, color: '#24FFFFFF', radius: 17 })
          .onClick(() => {
            haptics.tap();
            this.onOpenCreateVirtualDisplay();
          })
        }
      }
      .width('100%')
      .alignItems(VerticalAlign.Center)

      // (4) Native multi-touch toggle (Windows only)
      if (!this.hostMac) {
        this.P2MenuSep()
        P2ToggleRow({
          title: isEnglish() ? 'Native Multi-Touch' : '原生多点触控',
          subtitle: isEnglish()
            ? (this.touchSupported ? 'Direct Windows touch injection' : 'Direct touch mode')
            : (this.touchSupported ? '向 Windows 注入原生多点触控' : '切换为直触模式'),
          checked: this.touchMode === 'direct',
          disabled: false,
          badge: '',
          onToggle: (next: boolean) => {
            this.onSetTouchMode(next ? 'direct' : 'trackpad');
          },
        })
      }

      // (5) Audio inline section (Host Speaker + Stream to Phone)
      this.P2MenuSep()
      P2SubHeaderLinkRow({
        leftLabel: t('cc.audioTitle'),
        rightLabel: this.audioSummaryText(),
        onTap: () => {
          this.navigateTo('audio');
        },
      })

      Column({ space: 6 }) {
        P2AudioSliderRow({
          label: t('cc.hostSpeaker'),
          volPercent: this.audio?.hostVolume ?? 100,
          muted: this.audio?.hostMuted ?? false,
          mutedColor: '#FFFF9F0A',
          onToggleMute: () => {
            remote.toggleHostAudioMute();
          },
          onVolumeChange: (val: number, commit: boolean) => {
            remote.setHostAudioVolume(Math.round(val * 100), commit);
          },
        })

        P2AudioSliderRow({
          label: isEnglish() ? 'Stream to Phone' : '传回手机',
          volPercent: this.audio?.volume ?? 100,
          muted: !(this.audio?.enabled ?? true),
          mutedColor: '#9EEBEBF5',
          onToggleMute: () => {
            remote.toggleAudioEnabled();
          },
          onVolumeChange: (val: number, commit: boolean) => {
            remote.setAudioVolume(Math.round(val * 100), commit);
          },
        })
      }
      .width('100%')

      // (6) Core subpage links: Quality, Security, Gamepad (Win), Virtual KBM
      this.P2MenuSep()
      P2NavRow({
        title: t('cc.qualityTitle'),
        trailing: this.qualitySummaryText(),
        highlightBadge: false,
        onTap: () => {
          this.navigateTo('quality');
        },
      })
      P2NavRow({
        title: t('cc.securityTitle'),
        trailing: (this.privacy?.active ?? false) ? t('cc.privacyOnShort') : t('cc.systemControlShort'),
        highlightBadge: this.privacy?.active ?? false,
        onTap: () => {
          this.navigateTo('security');
        },
      })
      if (!this.hostMac) {
        P2NavRow({
          title: t('cc.gamepadTitle'),
          trailing: this.virtualGamepadOpen ? t('kbm.stateOn') : t('kbm.stateOff'),
          highlightBadge: this.virtualGamepadOpen,
          onTap: () => {
            this.navigateTo('gamepad');
          },
        })
      }
      P2NavRow({
        title: t('kbm.title'),
        trailing: this.virtualKbmOpen ? t('kbm.stateOn') : t('kbm.stateOff'),
        highlightBadge: this.virtualKbmOpen,
        onTap: () => {
          this.navigateTo('kbm');
        },
      })

      // (7) Utilities: Shortcuts, Game Mouse (conditional), Edge Auto-Hide, Touch Feedback, Guide
      this.P2MenuSep()
      P2NavRow({
        title: isEnglish() ? 'Keyboard Shortcuts' : '常用快捷键',
        trailing: '',
        highlightBadge: false,
        onTap: () => {
          this.navigateTo('shortcuts');
        },
      })
      if (this.relativeMouse) {
        P2ToggleRow({
          title: isEnglish() ? 'Game Mouse (Relative)' : '游戏鼠标（相对模式）',
          subtitle: isEnglish() ? 'Active from remote 3D/FPS app' : '远程应用正在请求相对鼠标',
          checked: true,
          disabled: true,
          badge: '',
          onToggle: () => {},
        })
      }
      P2ToggleRow({
        title: isEnglish() ? 'Edge Pill Auto-Hide' : '边缘自动收纳',
        subtitle: '',
        checked: this.edgeAutoHide,
        disabled: false,
        badge: '',
        onToggle: (next: boolean) => {
          this.onToggleEdgeAutoHide(next);
        },
      })
      P2NavRow({
        title: t('settings.secTouchFeedback'),
        trailing: '',
        highlightBadge: false,
        onTap: () => {
          this.navigateTo('touchFeedback');
        },
      })
      P2NavRow({
        title: isEnglish() ? 'Gesture & UI Guide' : '手势与界面指南',
        trailing: '',
        highlightBadge: false,
        onTap: () => {
          this.navigateTo('guide');
        },
      })
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  // ---- Page 2: Display ----

  @Builder
  private DisplayPage() {
    Column() {
      this.P2SubHeader(this.hostMac ? t('cc.displayTitleMac') : t('cc.displayTitle'))

      this.P2SectionLabel(t('cc.allDisplays'))

      if (this.monitors.length === 0) {
        Text(this.hostMac ? t('hub.vdNoDisplayMacHint') : t('hub.vdNoDisplayTitle'))
          .fontSize(12)
          .lineHeight(17)
          .fontColor('#94EBEBF5')
          .padding({ left: 2, right: 2, top: 4, bottom: 8 })
      } else {
        ForEach(this.monitors, (m: MonitorInfo, idx: number) => {
          Column() {
            if (idx > 0) {
              this.P2MenuSep()
            }
            Row({ space: 8 }) {
              Column({ space: 2 }) {
                Row({ space: 6 }) {
                  Text(monitorTitle(m.index, m.primary, m.isVirtual, virtualMonitorOrdinal(this.monitors, idx)))
                    .fontSize(13)
                    .fontWeight(FontWeight.Medium)
                    .fontColor('#FFFFFFFF')
                    .maxLines(1)
                    .textOverflow({ overflow: TextOverflow.Ellipsis })
                  if (m.index === this.currentMonitor) {
                    Text(t('cc.currentBadge'))
                      .fontSize(10)
                      .fontWeight(600)
                      .fontColor('#FF30D158')
                      .padding({ left: 5, right: 5, top: 1, bottom: 1 })
                      .borderRadius(5)
                      .backgroundColor('#1F30D158')
                  }
                }
                Text(
                  `${m.width}×${m.height} · ${m.hz}Hz${m.isVirtual && monitorKind(m.kind).length > 0 ? ' · ' + monitorKind(m.kind) : ''}`
                )
                  .fontSize(11)
                  .fontColor('#8FEBEBF5')
                  .fontFeature('"tnum" 1')
                  .maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
              }
              .layoutWeight(1)
              .alignItems(HorizontalAlign.Start)

              Row({ space: 6 }) {
                if (m.index === this.currentMonitor) {
                  this.P2PillButton(t('cc.inUse'), 'primary', () => {})
                } else {
                  this.P2PillButton(t('cc.switch'), 'secondary', () => {
                    remote.selectMonitor(m.index);
                  })
                }
                if (m.isVirtual && !this.hostMac) {
                  this.P2PillButton(t('cc.remove'), 'danger', () => {
                    remote.closeVirtualDisplay(m.id);
                  })
                }
              }
            }
            .width('100%')
            .alignItems(VerticalAlign.Center)
            .padding({ top: 3, bottom: 3 })
          }
          .width('100%')
        }, (m: MonitorInfo, idx: number) => `${m.index}_${m.id}_${m.width}_${m.height}_v${virtualMonitorOrdinal(this.monitors, idx)}`)
      }

      if (!this.hostMac && this.currentMonitorInfo() !== undefined) {
        this.P2MenuSep()
        this.P2SectionLabel(isEnglish() ? 'Display Scaling (DPI)' : '显示器缩放 (DPI)')
        P2SegmentedBar({
          options: [
            { value: 100, label: '100%' },
            { value: 125, label: '125%' },
            { value: 150, label: '150%' },
            { value: 175, label: '175%' },
            { value: 200, label: '200%' },
          ],
          selectedValue: this.currentMonitorInfo()?.scalePercent ?? 100,
          compact: true,
          onSelect: (dpi: number) => {
            const cur = this.currentMonitorInfo();
            if (cur) {
              remote.setMonitorDpi(cur.id, dpi);
            }
          },
        })
        Row().height(6)
        P2ToggleRow({
          title: isEnglish() ? 'Remember DPI per Display' : '记住此显示器缩放比例',
          subtitle: '',
          checked: this.rememberDpi,
          disabled: false,
          badge: '',
          onToggle: (next: boolean) => {
            this.rememberDpi = next;
            remote.setRememberMonitorDpi(this.activePeerId, this.sessionToken, next);
          },
        })
      }

      if (!this.hostMac) {
        this.P2MenuSep()
        Row() {
          Text(isEnglish() ? '+ New Virtual Display' : '＋ 新建虚拟屏')
            .fontSize(12.5)
            .fontWeight(600)
            .fontColor('#FFFFFFFF')
        }
        .width('100%')
        .height(36)
        .borderRadius(12)
        .justifyContent(FlexAlign.Center)
        .alignItems(VerticalAlign.Center)
        .backgroundColor('#1AFFFFFF')
        .border({ width: 0.75, color: '#24FFFFFF', radius: 12 })
        .onClick(() => {
          haptics.tap();
          this.onOpenCreateVirtualDisplay();
        })
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  // ---- Page 3: Quality ----

  @Builder
  private QualityPage() {
    Column() {
      this.P2SubHeader(t('cc.qualityTitle'))

      this.P2SectionLabel(t('cc.resolution'))
      P2SegmentedBar({
        options: [
          { value: 0, label: isEnglish() ? 'Auto' : '自动' },
          { value: -1, label: isEnglish() ? 'Native' : '原生' },
          { value: 1440, label: '1440p' },
          { value: 1080, label: '1080p' },
          { value: 720, label: '720p' },
        ],
        selectedValue: this.selectedRes,
        compact: true,
        onSelect: (v: number) => {
          this.selectedRes = v;
          this.applyQuality();
        },
      })

      Row().height(10)
      this.P2SectionLabel(t('cc.fps'))
      P2SegmentedBar({
        options: [
          { value: 0, label: isEnglish() ? 'Auto' : '自动' },
          { value: 30, label: '30' },
          { value: 60, label: '60' },
          { value: 90, label: '90' },
          { value: 120, label: '120' },
          { value: 144, label: '144' },
        ],
        selectedValue: this.selectedFps,
        compact: true,
        onSelect: (v: number) => {
          this.selectedFps = v;
          this.applyQuality();
        },
      })

      Row().height(10)
      this.P2SectionLabel(t('cc.bitrate'))
      P2SegmentedBar({
        options: [
          { value: 0, label: isEnglish() ? 'Auto' : '自动' },
          { value: 5000, label: '5M' },
          { value: 10000, label: '10M' },
          { value: 20000, label: '20M' },
          { value: 40000, label: '40M' },
          { value: 80000, label: '80M' },
        ],
        selectedValue: this.selectedKbps,
        compact: true,
        onSelect: (v: number) => {
          this.selectedKbps = v;
          this.applyQuality();
        },
      })

      Row().height(10)
      this.P2SectionLabel(t('cc.chromaTitle'))
      P2SegmentedBar({
        options: [
          { value: 0, label: t('cc.chromaSave') },
          { value: 1, label: t('cc.chromaSharp') },
        ],
        selectedValue: this.selectedYuv444 ? 1 : 0,
        compact: false,
        onSelect: (v: number) => {
          this.selectedYuv444 = v === 1;
          this.applyQuality();
        },
      })

      this.P2MenuSep()
      P2ToggleRow({
        title: t('cc.relayOnlyTitle'),
        subtitle: this.pathLabel().length > 0
          ? `${t('cc.relayOnlySub')}${isEnglish() ? ' · Now: ' : ' · 当前：'}${this.pathLabel()}`
          : t('cc.relayOnlySub'),
        checked: this.relayOnly,
        disabled: false,
        badge: '',
        onToggle: (next: boolean) => {
          remote.setRelayOnly(next);
        },
      })

      this.P2MenuSep()
      P2ToggleRow({
        title: t('cc.statsHudTitle'),
        subtitle: '',
        checked: this.showStatsHud,
        disabled: false,
        badge: '',
        onToggle: (next: boolean) => {
          this.onToggleStatsHud(next);
        },
      })
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  // ---- Page 4: Audio Codec & Channels ONLY ----

  @Builder
  private AudioPage() {
    Column() {
      this.P2SubHeader(t('cc.audioSubTitle'))

      this.P2SectionLabel(t('cc.audioCodec'))
      P2SegmentedBar({
        options: [
          { value: 0, label: t('cc.audioStd') },
          { value: 1, label: t('cc.audioLosslessShort') },
        ],
        selectedValue: (this.audio?.lossless ?? false) ? 1 : 0,
        compact: false,
        onSelect: (v: number) => {
          remote.setAudioOptions(v === 1, this.audio?.channels ?? 2);
        },
      })

      Row().height(12)
      this.P2SectionLabel(t('cc.audioChannel'))
      P2SegmentedBar({
        options: [
          { value: 2, label: t('cc.audioStereo') },
          { value: 1, label: t('cc.audioMono') },
        ],
        selectedValue: this.audio?.channels ?? 2,
        compact: false,
        onSelect: (ch: number) => {
          remote.setAudioOptions(this.audio?.lossless ?? false, ch);
        },
      })
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  // ---- Page 5: Security & Privacy ----

  @Builder
  private SecurityPage() {
    Column() {
      this.P2SubHeader(t('cc.securityTitle'))

      // Card 1: Privacy Screen + Auto-Enable + Lock on Disconnect
      Column({ space: 4 }) {
        P2ToggleRow({
          title: t('hub.privacyScreen'),
          subtitle: (this.privacy?.active ?? false)
            ? t('hub.privacyOnDesc')
            : ((this.privacy?.allowed ?? true) ? t('hub.privacyOffDesc') : t('hub.privacyNoPerm')),
          checked: this.privacy?.active ?? false,
          disabled: !(this.privacy?.allowed ?? true),
          badge: '',
          onToggle: (next: boolean) => {
            if (!(this.privacy?.allowed ?? true)) {
              this.onShowToast(t('hub.privacyNoPerm'));
              return;
            }
            remote.setPrivacyScreen(next);
          },
        })

        if ((this.privacy?.error ?? '').length > 0) {
          Row() {
            Text(this.privacy?.error ?? '')
              .fontSize(11)
              .lineHeight(15)
              .fontColor('#FFFF6961')
              .width('100%')
          }
          .width('100%')
          .padding({ left: 10, right: 10, top: 7, bottom: 7 })
          .borderRadius(9)
          .backgroundColor('#1FFF453A')
          .border({ width: 0.75, color: '#4DFF453A', radius: 9 })
        }

        this.P2MenuSep()

        P2ToggleRow({
          title: t('hub.privacyAutoEnable'),
          subtitle: '',
          checked: this.privacy?.autoEnable ?? false,
          disabled: false,
          badge: '',
          onToggle: (next: boolean) => {
            remote.setAutoPrivacy(this.activePeerId, this.sessionToken, next);
          },
        })

        this.P2MenuSep()

        P2ToggleRow({
          title: t('hub.lockOnDisconnect'),
          subtitle: this.hostMac ? t('cc.lockOnDiscMacSub') : t('cc.lockOnDiscNormalSub'),
          checked: (this.privacy?.active ?? false) ? true : (this.privacy?.lockOnDisconnect ?? false),
          disabled: this.privacy?.active ?? false,
          badge: (this.privacy?.active ?? false) ? t('cc.privacyLockedBadge') : '',
          onToggle: (next: boolean) => {
            if (this.privacy?.active ?? false) {
              this.onShowToast(t('cc.privacyForcedLockSub'));
              return;
            }
            remote.setLockOnDisconnect(this.activePeerId, this.sessionToken, next);
          },
        })
      }
      .width('100%')
      .padding(11)
      .borderRadius(14)
      .backgroundColor('#0DFFFFFF')
      .border({ width: 0.75, color: '#14FFFFFF', radius: 14 })

      // Card 2: Privacy Mode (Windows only)
      if (!this.hostMac) {
        Row().height(8)
        Column({ space: 7 }) {
          Row({ space: 6 }) {
            Text(t('hub.privacyModeLabel'))
              .fontSize(12.5)
              .fontWeight(FontWeight.Medium)
              .fontColor('#FFFFFFFF')
              .layoutWeight(1)

            if (this.privacy?.active ?? false) {
              Text(t('hub.privacyModeSwitchHint'))
                .fontSize(10)
                .fontColor('#9EEBEBF5')
                .padding({ left: 6, right: 6, top: 2, bottom: 2 })
                .borderRadius(6)
                .backgroundColor('#1AFFFFFF')
            }
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)

          P2PrivacyModeSelector({
            physical: this.privacy?.physical ?? false,
            locked: this.privacy?.active ?? false,
            onSelect: (physical: boolean) => {
              if (this.privacy?.active ?? false) {
                this.onShowToast(t('hub.privacyModeSwitchHint'));
                return;
              }
              remote.setPrivacyOverlay(this.activePeerId, this.sessionToken, !physical);
            },
          })

          Text(
            (this.privacy?.physical ?? false)
              ? t('hub.privacyModePhysicalDesc')
              : t('hub.privacyModeOverlayDesc')
          )
            .fontSize(10.5)
            .lineHeight(14.5)
            .fontColor('#8FEBEBF5')
            .width('100%')
        }
        .width('100%')
        .padding(11)
        .borderRadius(14)
        .backgroundColor('#0DFFFFFF')
        .border({ width: 0.75, color: '#14FFFFFF', radius: 14 })
      }

      // Action buttons
      Row().height(10)
      this.P2MenuSep(true)
      Row().height(10)

      Column({ space: 8 }) {
        if ((this.lockState?.locked ?? false) && (this.lockState?.canUnlock ?? false)) {
          this.P2ActionRow(
            'act_unlock',
            isEnglish() ? 'Unlock Remote PC' : '一键解锁电脑',
            false,
            () => {
              this.onClose();
              this.onOpenUnlock();
            }
          )
        }

        if (this.hostMac) {
          this.P2ActionRow('act_cad_mac', t('cc.forceQuitMac'), false, () => {
            this.sendKeyCombo([SCAN_ALT, SCAN_WIN, SCAN_ESC]);
            this.onShowToast(t('cc.sentForceQuitMac'));
          })
        } else {
          this.P2ActionRow('act_cad_win', t('cc.sendCtrlAltDel'), false, () => {
            this.sendKeyCombo([SCAN_CTRL, SCAN_ALT, SCAN_DELETE]);
            this.onShowToast(t('cc.sentCtrlAltDel'));
          })
        }

        this.P2ActionRow('act_disconnect', t('cc.disconnectRemote'), true, () => {
          this.onDisconnect();
        })
      }
      .width('100%')
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  // ---- Page 6: Gamepad ----

  @Builder
  private GamepadPage() {
    Column({ space: 8 }) {
      this.P2SubHeader(t('cc.gamepadTitle'))

      P2ToggleRow({
        title: t('cc.gamepadTitle'),
        subtitle: t('cc.gamepadSub'),
        checked: this.virtualGamepadOpen,
        disabled: false,
        badge: '',
        onToggle: (next: boolean) => {
          this.onToggleVirtualGamepad(next);
        },
      })

      this.P2MenuSep()

      this.P2ActionRow(
        'act_gp_driver',
        isEnglish() ? 'Install Virtual Gamepad Driver' : '安装虚拟手柄驱动',
        false,
        () => {
          remote.installGamepadDriver();
          this.onShowToast(isEnglish() ? 'Requested gamepad driver install' : '已请求安装虚拟手柄驱动');
        }
      )
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  // ---- Page 7: Virtual KBM ----

  @Builder
  private KbmPage() {
    Column({ space: 8 }) {
      this.P2SubHeader(t('kbm.title'))

      P2ToggleRow({
        title: t('kbm.title'),
        subtitle: t('kbm.subtitle'),
        checked: this.virtualKbmOpen,
        disabled: false,
        badge: '',
        onToggle: (next: boolean) => {
          this.onToggleVirtualKbm(next);
        },
      })
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  // ---- Page 8: Shortcuts & Clipboard / Files ----

  @Builder
  private ShortcutsPage() {
    Column({ space: 8 }) {
      this.P2SubHeader(isEnglish() ? 'Keyboard Shortcuts' : '常用快捷键')

      Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.SpaceBetween }) {
        ForEach(this.shortcutItems(), (item: ShortcutDef) => {
          Row() {
            Text(item.label)
              .fontSize(12)
              .fontWeight(FontWeight.Medium)
              .fontColor('#FFFFFFFF')
              .maxLines(1)
          }
          .width('48.5%')
          .height(34)
          .margin({ bottom: 7 })
          .borderRadius(10)
          .justifyContent(FlexAlign.Center)
          .alignItems(VerticalAlign.Center)
          .backgroundColor('#14FFFFFF')
          .border({ width: 0.75, color: '#1EFFFFFF', radius: 10 })
          .onClick(() => {
            haptics.tap();
            this.sendKeyCombo(item.scans);
            this.onShowToast(item.label);
          })
        }, (item: ShortcutDef) => item.id)
      }
      .width('100%')

      this.P2MenuSep()

      Row({ space: 8 }) {
        Column() {
          this.P2ActionRow(
            'act_clip',
            isEnglish() ? 'Send Clipboard' : '发送剪贴板',
            false,
            () => {
              clipboardService.readText().then((txt: string) => {
                if (txt.length > 0) {
                  remote.sendClipboardText(txt);
                  this.onShowToast(isEnglish() ? 'Clipboard sent' : '已发送剪贴板');
                } else {
                  this.onShowToast(isEnglish() ? 'Clipboard is empty' : '剪贴板为空');
                }
              }).catch(() => {
                this.onShowToast(isEnglish() ? 'Clipboard unavailable' : '无法读取剪贴板');
              });
            }
          )
        }
        .layoutWeight(1)

        Column() {
          this.P2ActionRow(
            'act_files',
            isEnglish() ? 'Send Files' : '发送文件',
            false,
            () => {
              this.onClose();
              this.onPickFiles();
            }
          )
        }
        .layoutWeight(1)
      }
      .width('100%')
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  // ---- Page 9: Touch & Feedback ----

  @Builder
  private TouchFeedbackPage() {
    Column({ space: 6 }) {
      this.P2SubHeader(t('settings.secTouchFeedback'))

      P2ToggleRow({
        title: t('fb.scrollWheelTitle'),
        subtitle: t('fb.scrollWheelSubtitle'),
        checked: this.showScrollWheel,
        disabled: false,
        badge: '',
        onToggle: (next: boolean) => {
          this.onToggleScrollWheel(next);
        },
      })

      this.P2MenuSep()

      P2ToggleRow({
        title: t('fb.panWheelTitle'),
        subtitle: t('fb.panWheelSubtitle'),
        checked: this.showPanJoystick,
        disabled: false,
        badge: '',
        onToggle: (next: boolean) => {
          this.onTogglePanJoystick(next);
        },
      })

      this.P2MenuSep()

      P2ToggleRow({
        title: isEnglish() ? 'Natural Scroll' : '自然滚动',
        subtitle: '',
        checked: this.naturalScroll,
        disabled: false,
        badge: '',
        onToggle: (next: boolean) => {
          this.onToggleNaturalScroll(next);
        },
      })

      this.P2MenuSep()

      Row() {
        Text(isEnglish() ? 'Trackpad Speed' : '触控板灵敏度')
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor('#C8EBEBF5')
          .layoutWeight(1)
        Text(`${this.trackpadSensitivity.toFixed(1)}x`)
          .fontSize(11.5)
          .fontColor('#8FEBEBF5')
          .fontFeature('"tnum" 1')
      }
      .width('100%')
      .padding({ left: 2, right: 2 })

      P2Slider({
        value: clamp01((this.trackpadSensitivity - 0.4) / 2.1),
        muted: false,
        onChange: (ratio: number, _commit: boolean) => {
          const v = Math.round((0.4 + ratio * 2.1) * 10) / 10;
          this.onSetSensitivity(v);
        },
      })
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  // ---- Page 10: Gesture & UI Guide ----

  @Builder
  private GuidePage() {
    Column({ space: 8 }) {
      this.P2SubHeader(isEnglish() ? 'Gesture & UI Guide' : '手势与界面指南')

      Column({ space: 5 }) {
        Text(isEnglish() ? 'Trackpad Mode' : '触控板模式')
          .fontSize(12.5)
          .fontWeight(600)
          .fontColor('#FFFFFFFF')
        Text(
          isEnglish()
            ? '• 1-finger drag: move cursor\n• 1-finger tap: left click · 2-finger tap: right click\n• 2-finger drag: scroll · pinch: zoom viewport'
            : '• 单指滑动：移动光标\n• 单指轻点：左键 · 双指轻点：右键\n• 双指滑动：滚轮 · 双指捏合：缩放画面'
        )
          .fontSize(11.5)
          .lineHeight(17)
          .fontColor('#B8EBEBF5')
      }
      .width('100%')
      .padding(10)
      .borderRadius(12)
      .backgroundColor('#0DFFFFFF')
      .border({ width: 0.75, color: '#14FFFFFF', radius: 12 })
      .alignItems(HorizontalAlign.Start)

      Column({ space: 5 }) {
        Text(isEnglish() ? 'Floating Capsule' : '悬浮胶囊')
          .fontSize(12.5)
          .fontWeight(600)
          .fontColor('#FFFFFFFF')
        Text(
          isEnglish()
            ? '• Long-press (0.35s) anywhere on the capsule to drag\n• Drop near any screen edge to dock cleanly\n• Enable Edge Pill Auto-Hide to collapse into a slim bezel tab'
            : '• 长按胶囊任意位置 0.35 秒即可拖动\n• 靠近四边释放可自动贴边吸附\n• 开启「边缘自动收纳」后，闲置自动收窄为贴边细条'
        )
          .fontSize(11.5)
          .lineHeight(17)
          .fontColor('#B8EBEBF5')
      }
      .width('100%')
      .padding(10)
      .borderRadius(12)
      .backgroundColor('#0DFFFFFF')
      .border({ width: 0.75, color: '#14FFFFFF', radius: 12 })
      .alignItems(HorizontalAlign.Start)
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  build() {
    Column() {
      FloatingGlassBox({
        cornerRadius: 26,
        darkOverlay: true,
        frosted: false,
        elevation: 20,
        padH: 0,
        padV: 0,
        fillWidth: true,
      }) {
        Column() {
          Scroll() {
            Stack({ alignContent: Alignment.TopStart }) {
              if (this.page === 'root') {
                Column() {
                  this.RootPage()
                }
                .width('100%')
                .alignItems(HorizontalAlign.Start)
                .transition(this.subPageTransition())
              } else if (this.page === 'display') {
                Column() {
                  this.DisplayPage()
                }
                .width('100%')
                .alignItems(HorizontalAlign.Start)
                .transition(this.subPageTransition())
              } else if (this.page === 'quality') {
                Column() {
                  this.QualityPage()
                }
                .width('100%')
                .alignItems(HorizontalAlign.Start)
                .transition(this.subPageTransition())
              } else if (this.page === 'audio') {
                Column() {
                  this.AudioPage()
                }
                .width('100%')
                .alignItems(HorizontalAlign.Start)
                .transition(this.subPageTransition())
              } else if (this.page === 'security') {
                Column() {
                  this.SecurityPage()
                }
                .width('100%')
                .alignItems(HorizontalAlign.Start)
                .transition(this.subPageTransition())
              } else if (this.page === 'gamepad') {
                Column() {
                  this.GamepadPage()
                }
                .width('100%')
                .alignItems(HorizontalAlign.Start)
                .transition(this.subPageTransition())
              } else if (this.page === 'kbm') {
                Column() {
                  this.KbmPage()
                }
                .width('100%')
                .alignItems(HorizontalAlign.Start)
                .transition(this.subPageTransition())
              } else if (this.page === 'shortcuts') {
                Column() {
                  this.ShortcutsPage()
                }
                .width('100%')
                .alignItems(HorizontalAlign.Start)
                .transition(this.subPageTransition())
              } else if (this.page === 'touchFeedback') {
                Column() {
                  this.TouchFeedbackPage()
                }
                .width('100%')
                .alignItems(HorizontalAlign.Start)
                .transition(this.subPageTransition())
              } else {
                Column() {
                  this.GuidePage()
                }
                .width('100%')
                .alignItems(HorizontalAlign.Start)
                .transition(this.subPageTransition())
              }
            }
            .width('100%')
            .clip(true)
          }
          .align(Alignment.Top)
          .width('100%')
          .scrollBar(BarState.Off)
          .edgeEffect(EdgeEffect.Spring)
        }
        .width('100%')
        .padding({ left: 13, right: 13, top: 11, bottom: 10 })
        .borderRadius(26)
        .backgroundColor('#D618191D')
      }
    }
    .width(this.popoverWidth())
    .constraintSize({ maxHeight: this.popoverMaxHeight() })
    .transition(MotionTransitions.popover())
  }
}
