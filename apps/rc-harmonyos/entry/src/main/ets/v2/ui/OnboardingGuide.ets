import { common } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import { TouchMode } from '../model/Models';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import {
  HairlineDivider,
  LiquidGlassGroup,
  LiquidIconTile,
  LiquidRowPillButton,
  LiquidSheetButton,
  RcSymbols,
  StatusBadge,
} from './DesignSystem';
import { GuideRowItem, GuideSection, macGuideSections } from './MacHostUi';
import { argbToCssRgba, DarkRcPalette, getRcPalette, RcPalette, RcRadii } from './Theme';

export enum OnboardingModule {
  HubFling = 'hub_fling_v2',
  FullscreenTouch = 'fs_touch_v2',
  MorphKeyboard = 'morph_kb_v2',
  VirtualGamepad = 'gamepad_v2',
}

const ONBOARDING_PREF_NAME: string = 'rc_onboarding_v2';

export class OnboardingStore {
  private static seenCache: Set<string> = new Set<string>();

  private static getPrefs(context: common.Context | undefined): preferences.Preferences | null {
    if (context === undefined) {
      return null;
    }
    try {
      return preferences.getPreferencesSync(context, { name: ONBOARDING_PREF_NAME });
    } catch {
      return null;
    }
  }

  static shouldShow(context: common.Context | undefined, mod: OnboardingModule): boolean {
    if (OnboardingStore.seenCache.has(mod)) {
      return false;
    }
    const prefs = OnboardingStore.getPrefs(context);
    if (prefs === null) {
      return true;
    }
    try {
      const seen = prefs.getSync(mod, false) as boolean;
      if (seen) {
        OnboardingStore.seenCache.add(mod);
      }
      return !seen;
    } catch {
      return true;
    }
  }

  static markSeen(context: common.Context | undefined, mod: OnboardingModule): void {
    OnboardingStore.seenCache.add(mod);
    const prefs = OnboardingStore.getPrefs(context);
    if (prefs === null) {
      return;
    }
    try {
      prefs.putSync(mod, true);
      prefs.flush();
    } catch {
      // Ignore persistence errors; in-memory cache still suppresses repeats.
    }
  }

  static resetAll(context: common.Context | undefined): void {
    OnboardingStore.seenCache.clear();
    const prefs = OnboardingStore.getPrefs(context);
    if (prefs === null) {
      return;
    }
    try {
      prefs.clearSync();
      prefs.flush();
    } catch {
      // Ignore persistence errors.
    }
  }
}

function guideRow(action: string, detail: string): GuideRowItem {
  return { action: action, detail: detail };
}

export class GuideCatalog {
  static sections(activeMode: TouchMode, isEn: boolean, hostMac: boolean = false): GuideSection[] {
    if (hostMac) {
      return macGuideSections(activeMode, isEn);
    }
    const active: string = isEn ? 'Active' : '当前';
    const scroll: GuideRowItem = isEn
      ? guideRow('Two-finger drag', 'Scroll the remote page, or use the bottom-right wheel')
      : guideRow('双指同向滑', '滚动远端页面，也可用右下角轮盘');
    const zoom: GuideRowItem = isEn
      ? guideRow('Pinch / spread', 'Zoom local view; keep both fingers down and drag to pan')
      : guideRow('双指张合', '缩放本地画面，捏住不松手可平移');
    const threeFinger: GuideRowItem = isEn
      ? guideRow('3 or 4-finger tap', 'Open keyboard bar and system keyboard')
      : guideRow('三指 / 四指轻点', '展开键盘工具栏并弹出系统键盘');

    const direct: GuideSection = {
      title: isEn ? 'Direct Touch' : '直触模式',
      icon: RcSymbols.TOUCHPAD,
      badge: activeMode === TouchMode.Direct ? active : undefined,
      items: isEn
        ? [
          guideRow('Single tap', 'Instant left-click; tap twice to double-click'),
          guideRow('One-finger swipe', 'After zooming in, drag to pan without moving files'),
          guideRow('Hold 0.3s', 'Release in place for right-click, or drag out for left-drag & text selection'),
          guideRow('Two-finger tap', 'Right-click'),
          scroll,
          zoom,
          threeFinger,
        ]
        : [
          guideRow('单指轻点', '即时左键单击，连点即原生双击'),
          guideRow('单指滑动', '放大后可拖动画布，不会误拖文件'),
          guideRow('按住 0.3 秒', '震动后原地松手右键，拖走切蓝环左键划选或拖拽'),
          guideRow('双指轻点', '点击右键'),
          scroll,
          zoom,
          threeFinger,
        ],
    };

    const trackpad: GuideSection = {
      title: isEn ? 'Trackpad Mode' : '触控板模式',
      icon: RcSymbols.TOUCHPAD,
      badge: activeMode === TouchMode.Trackpad ? active : undefined,
      items: isEn
        ? [
          guideRow('Move & tap', 'Slide to move cursor; single tap for left-click'),
          guideRow('Double-tap & drag', 'Double-tap and hold to lock left button for dragging or text selection'),
          guideRow('2-finger tap / hold', '2-finger tap or hold-and-release for right-click'),
          scroll,
          zoom,
          threeFinger,
        ]
        : [
          guideRow('单指滑动 / 轻点', '移动远程光标，轻点即左键单击'),
          guideRow('双击并拖拽', '双击按住不放锁定左键，拖动窗口、文件或划选文字'),
          guideRow('双指轻点 / 长按松手', '呼出右键菜单'),
          scroll,
          zoom,
          threeFinger,
        ],
    };

    const mouse: GuideSection = {
      title: isEn ? 'External Mouse & Game Mode' : '外接键鼠与游戏鼠标',
      icon: RcSymbols.DISPLAY,
      items: isEn
        ? [
          guideRow('Auto by default', 'Most 3D games switch automatically; menus restore the cursor'),
          guideRow('Camera stuck', 'Enable Game mouse in Control Center (⋯) or press Ctrl+Alt+Shift+G'),
          guideRow('Esc & force release', 'Tap Esc to send to the game; hold Esc 1s to release the mouse'),
        ]
        : [
          guideRow('默认全自动', '大部分 3D 游戏自动切视角，按 M / Esc 开菜单自动恢复指针'),
          guideRow('视角转不动', '在控制中心（⋯）点「游戏鼠标」或按 Ctrl+Alt+Shift+G 手动开启'),
          guideRow('短按 / 长按 Esc', '短按 Esc 直接发给电脑游戏；长按 Esc 1 秒强制释放鼠标'),
        ],
    };

    const hub: GuideSection = {
      title: isEn ? 'Hub, Capsule & Keyboard' : '导播台、悬浮胶囊与键盘',
      icon: RcSymbols.KEYBOARD,
      items: isEn
        ? [
          guideRow('Fling window to display', 'In Hub, long-press any window card and drag it into a top display to move it'),
          guideRow('Floating capsule', 'Switches Touch/Trackpad, Keyboard, Gamepad, Rotate & Control Center; drag to snap edges'),
          guideRow('Dual input & 6-dot grip', 'Draft edits multiline text; Aa streams live; drag right 6-dot grip to move bar'),
          guideRow('Custom keys & width', 'Landscape bar defaults to 80% width; reorder keys & preview width in Control Center'),
        ]
        : [
          guideRow('甩卡片投屏', '导播台首页长按窗口卡片，直接拖进顶部显示器即可把窗口移过去'),
          guideRow('悬浮胶囊', '切触控模式、开键盘、开手柄、旋转、进控制中心；长按拖动可贴边停靠'),
          guideRow('双输入与 6 点把手', '草稿框多行编辑再发；Aa 实时直输；拖最右侧 6 点把手移动键盘条'),
          guideRow('自定义键位与宽度', '横屏默认 80% 宽度，在控制中心可排快捷键并 1:1 实时预览宽度'),
        ],
    };

    const gamepad: GuideSection = {
      title: isEn ? 'Virtual Gamepad & KBM' : '虚拟手柄与虚拟键鼠',
      icon: RcSymbols.GAMEPAD,
      items: isEn
        ? [
          guideRow('Per-orientation layout', 'Edit button position, size & visibility independently for portrait and landscape'),
          guideRow('Trigger & stick haptics', 'Tune button haptic strength, stick edge tick & game rumble in Control Center'),
          guideRow('Virtual KBM profiles', 'Switch FPS / MMO templates or import/export custom JSON share codes'),
        ]
        : [
          guideRow('横竖屏独立布局', '可在编辑模式分别调整横屏与竖屏按键位置、大小和显隐'),
          guideRow('震动与手感调节', '在控制中心可调按键触感强度、摇杆边缘轻触与游戏震动反馈'),
          guideRow('虚拟键鼠方案', '内置 FPS / MMO 模板，支持自定义改键与 JSON 分享码导入导出'),
        ],
    };

    return activeMode === TouchMode.Direct
      ? [direct, trackpad, mouse, hub, gamepad]
      : [trackpad, direct, mouse, hub, gamepad];
  }
}

@ComponentV2
struct GestureMiniCard {
  @Param kind: number = 0; // 0: tap, 1: hold, 2: scroll, 3: zoom
  @Param title: string = '';
  @Param detail: string = '';

  private env: WindowEnvStore = windowEnv;
  private settings: RenderingContextSettings = new RenderingContextSettings(true);
  private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.settings);
  private ready: boolean = false;
  private timerId: number = -1;
  private startMs: number = 0;

  aboutToAppear(): void {
    this.startMs = Date.now();
  }

  aboutToDisappear(): void {
    this.stopAnim();
  }

  private startAnim(): void {
    if (this.timerId >= 0 || !this.ready) {
      return;
    }
    this.timerId = setInterval(() => {
      if (!this.env.pageVisible) {
        return;
      }
      this.drawFrame();
    }, 40);
  }

  private stopAnim(): void {
    if (this.timerId >= 0) {
      clearInterval(this.timerId);
      this.timerId = -1;
    }
  }

  private drawFrame(): void {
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
    const t = ((Date.now() - this.startMs) % 2000) / 2000;
    const cx = w * 0.5;
    const cy = h * 0.5;
    const accent = argbToCssRgba(DarkRcPalette.accent);
    const accentSoft = argbToCssRgba(DarkRcPalette.accent, 0.35);

    if (this.kind === 0) {
      // Tap ripple
      const r = 6 + t * 18;
      ctx.beginPath();
      ctx.arc(cx, cy, r, 0, Math.PI * 2);
      ctx.strokeStyle = argbToCssRgba(DarkRcPalette.accent, Math.max(0, 1 - t));
      ctx.lineWidth = 2;
      ctx.stroke();

      ctx.beginPath();
      ctx.arc(cx, cy, 5, 0, Math.PI * 2);
      ctx.fillStyle = accent;
      ctx.fill();
    } else if (this.kind === 1) {
      // Hold ring arc
      ctx.beginPath();
      ctx.arc(cx, cy, 15, -Math.PI / 2, -Math.PI / 2 + Math.PI * 2 * t);
      ctx.strokeStyle = accent;
      ctx.lineWidth = 2.4;
      ctx.lineCap = 'round';
      ctx.stroke();

      ctx.beginPath();
      ctx.arc(cx, cy, 5.5, 0, Math.PI * 2);
      ctx.fillStyle = accentSoft;
      ctx.fill();
    } else if (this.kind === 2) {
      // Two-finger scroll
      const dy = (t - 0.5) * 18;
      for (let i = -1; i <= 1; i += 2) {
        ctx.beginPath();
        ctx.arc(cx + i * 9, cy + dy, 4.5, 0, Math.PI * 2);
        ctx.fillStyle = accent;
        ctx.fill();
      }
    } else {
      // Pinch / spread zoom
      const spread = 8 + Math.sin(t * Math.PI) * 11;
      ctx.beginPath();
      ctx.arc(cx - spread, cy + spread * 0.4, 4.5, 0, Math.PI * 2);
      ctx.arc(cx + spread, cy - spread * 0.4, 4.5, 0, Math.PI * 2);
      ctx.fillStyle = accent;
      ctx.fill();
    }
  }

  build() {
    Column({ space: 6 }) {
      Canvas(this.ctx)
        .width('100%')
        .height(48)
        .onReady(() => {
          this.ready = true;
          this.drawFrame();
          this.startAnim();
        })
        .onAreaChange(() => {
          this.drawFrame();
        })

      Text(this.title)
        .fontSize(13)
        .fontWeight(600)
        .fontColor(DarkRcPalette.label)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
      Text(this.detail)
        .fontSize(11.5)
        .fontColor(DarkRcPalette.label2)
        .lineHeight(15.5)
        .maxLines(2)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
    }
    .alignItems(HorizontalAlign.Start)
    .padding(12)
    .borderRadius(16)
    .backgroundColor('#16FFFFFF')
    .border({ width: 0.7, color: '#24FFFFFF', radius: 16 })
    .width('100%')
  }
}

@ComponentV2
export struct HubFlingTutorialOverlay {
  @Param visible: boolean = false;
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  build() {
    if (this.visible) {
      Stack({ alignContent: Alignment.Center }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor('#B3000000')
          .onClick(() => this.onDismiss())

        Column({ space: 14 }) {
          LiquidIconTile({
            darkOverlay: true,
            symbol: RcSymbols.DISPLAY,
            tint: DarkRcPalette.accent,
            tileSize: 48,
            cornerRadius: 14,
          })

          Text(this.strings.isEn ? 'Fling Windows Across Displays' : '长按甩卡片，跨屏投送窗口')
            .fontSize(18)
            .fontWeight(FontWeight.Bold)
            .fontColor(DarkRcPalette.label)
            .textAlign(TextAlign.Center)

          Text(
            this.strings.isEn
              ? 'Long-press any window card below and drag it onto a monitor pill at the top to move that window directly to another screen.'
              : '长按下方任意窗口卡片并拖向顶部的显示器标签，即可直接把该窗口移动到对应屏幕。',
          )
            .fontSize(13.5)
            .fontColor(DarkRcPalette.label2)
            .lineHeight(20)
            .textAlign(TextAlign.Center)

          LiquidSheetButton({
            text: this.strings.isEn ? 'Got It' : '知道了',
            primary: true,
            darkOverlay: true,
            onAction: () => this.onDismiss(),
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('90%')
        .constraintSize({ maxWidth: 360 })
        .padding(20)
        .borderRadius(24)
        .backdropBlur(28)
        .backgroundColor('#F01C1D24')
        .border({ width: 1, color: DarkRcPalette.rimHi, radius: 24 })
        .alignItems(HorizontalAlign.Center)
        .onClick(() => {
          // Absorb taps inside card.
        })
      }
      .width('100%')
      .height('100%')
    }
  }
}

@ComponentV2
export struct FullscreenGestureTutorialOverlay {
  @Param visible: boolean = false;
  @Param initialMode: TouchMode = TouchMode.Trackpad;
  @Event onSelectMode: (mode: TouchMode) => void = () => {};
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private mode: TouchMode = TouchMode.Trackpad;
  private env: WindowEnvStore = windowEnv;

  aboutToAppear(): void {
    this.mode = this.initialMode;
  }

  @Monitor('visible', 'initialMode')
  onVisibleChanged(): void {
    if (this.visible) {
      this.mode = this.initialMode;
    }
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Builder
  private buildModePill(label: string, target: TouchMode): void {
    Stack({ alignContent: Alignment.Center }) {
      Text(label)
        .fontSize(13)
        .fontWeight(this.mode === target ? 600 : FontWeight.Medium)
        .fontColor(this.mode === target ? DarkRcPalette.label : DarkRcPalette.label2)
    }
    .layoutWeight(1)
    .height(32)
    .borderRadius(10)
    .backgroundColor(this.mode === target ? '#2EFFFFFF' : '#00000000')
    .onClick(() => {
      this.onHaptic();
      this.mode = target;
      this.onSelectMode(target);
    })
  }

  build() {
    if (this.visible) {
      Stack({ alignContent: Alignment.Center }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor('#B8000000')
          .onClick(() => this.onDismiss())

        Scroll() {
          Column({ space: 14 }) {
            Text(this.strings.isEn ? 'Touch Gestures' : '全屏触控手势')
              .fontSize(18)
              .fontWeight(FontWeight.Bold)
              .fontColor(DarkRcPalette.label)
              .width('100%')

            Row({ space: 4 }) {
              this.buildModePill(this.strings.fsTrackpad, TouchMode.Trackpad)
              this.buildModePill(this.strings.fsDirectTouch, TouchMode.Direct)
            }
            .width('100%')
            .padding(3)
            .borderRadius(12)
            .backgroundColor('#16FFFFFF')

            // 2x2 animated gesture cards
            Row({ space: 10 }) {
              GestureMiniCard({
                kind: 0,
                title: this.mode === TouchMode.Direct
                  ? (this.strings.isEn ? 'Tap' : '轻点')
                  : (this.strings.isEn ? 'Slide & Tap' : '滑动与轻点'),
                detail: this.mode === TouchMode.Direct
                  ? (this.strings.isEn ? 'Instant left-click at finger' : '指尖即点即左键')
                  : (this.strings.isEn ? 'Move cursor, tap to click' : '移动光标，轻点左键'),
              })
                .layoutWeight(1)
              GestureMiniCard({
                kind: 1,
                title: this.strings.isEn ? 'Hold 0.3s' : '长按 0.3 秒',
                detail: this.mode === TouchMode.Direct
                  ? (this.strings.isEn ? 'Release: right-click; drag: select' : '松手右键，拖走划选')
                  : (this.strings.isEn ? 'Release for right-click menu' : '松手呼出右键菜单'),
              })
                .layoutWeight(1)
            }
            .width('100%')

            Row({ space: 10 }) {
              GestureMiniCard({
                kind: 2,
                title: this.strings.isEn ? '2-Finger Scroll' : '双指滚动',
                detail: this.strings.isEn ? 'Drag two fingers to scroll' : '双指同向滑滚动页面',
              })
                .layoutWeight(1)
              GestureMiniCard({
                kind: 3,
                title: this.strings.isEn ? 'Pinch Zoom' : '双指缩放',
                detail: this.strings.isEn ? 'Pinch to zoom & pan view' : '张合缩放并平移画面',
              })
                .layoutWeight(1)
            }
            .width('100%')

            LiquidSheetButton({
              text: this.strings.isEn ? 'Start Controlling' : '开始操控',
              primary: true,
              darkOverlay: true,
              onAction: () => this.onDismiss(),
              onHaptic: () => this.onHaptic(),
            })
          }
          .width('100%')
          .padding(18)
        }
        .scrollable(ScrollDirection.Vertical)
        .width('92%')
        .constraintSize({ maxWidth: 400, maxHeight: '92%' })
        .borderRadius(24)
        .clip(true)
        .backdropBlur(28)
        .backgroundColor('#F01C1D24')
        .border({ width: 1, color: DarkRcPalette.rimHi, radius: 24 })
        .onClick(() => {
          // Absorb taps inside card.
        })
      }
      .width('100%')
      .height('100%')
    }
  }
}

@ComponentV2
export struct MorphKeyboardTutorialOverlay {
  @Param visible: boolean = false;
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  build() {
    if (this.visible) {
      Stack({ alignContent: Alignment.Center }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor('#B3000000')
          .onClick(() => this.onDismiss())

        Column({ space: 14 }) {
          LiquidIconTile({
            darkOverlay: true,
            symbol: RcSymbols.KEYBOARD,
            tint: DarkRcPalette.accent,
            tileSize: 48,
            cornerRadius: 14,
          })

          Text(this.strings.isEn ? 'Keyboard Bar Tips' : '键盘工具栏小贴士')
            .fontSize(18)
            .fontWeight(FontWeight.Bold)
            .fontColor(DarkRcPalette.label)
            .textAlign(TextAlign.Center)

          Text(
            this.strings.isEn
              ? 'Use Draft mode for multiline text, Aa for live keystrokes, and drag the 6-dot handle on the right to reposition the bar.'
              : '草稿模式适合多行编辑后统一发送；Aa 模式实时直输；拖动最右侧 6 点把手可自由移动工具栏位置。',
          )
            .fontSize(13.5)
            .fontColor(DarkRcPalette.label2)
            .lineHeight(20)
            .textAlign(TextAlign.Center)

          LiquidSheetButton({
            text: this.strings.isEn ? 'Got It' : '知道了',
            primary: true,
            darkOverlay: true,
            onAction: () => this.onDismiss(),
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('90%')
        .constraintSize({ maxWidth: 360 })
        .padding(20)
        .borderRadius(24)
        .backdropBlur(28)
        .backgroundColor('#F01C1D24')
        .border({ width: 1, color: DarkRcPalette.rimHi, radius: 24 })
        .alignItems(HorizontalAlign.Center)
        .onClick(() => {
          // Absorb taps inside card.
        })
      }
      .width('100%')
      .height('100%')
    }
  }
}

@ComponentV2
export struct VirtualGamepadTutorialOverlay {
  @Param visible: boolean = false;
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  build() {
    if (this.visible) {
      Stack({ alignContent: Alignment.Center }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor('#B3000000')
          .onClick(() => this.onDismiss())

        Column({ space: 14 }) {
          LiquidIconTile({
            darkOverlay: true,
            symbol: RcSymbols.GAMEPAD,
            tint: DarkRcPalette.accent,
            tileSize: 48,
            cornerRadius: 14,
          })

          Text(this.strings.isEn ? 'Virtual Xbox Gamepad' : '虚拟 Xbox 手柄')
            .fontSize(18)
            .fontWeight(FontWeight.Bold)
            .fontColor(DarkRcPalette.label)
            .textAlign(TextAlign.Center)

          Text(
            this.strings.isEn
              ? 'Open Control Center to customize button positions, sizes, opacity, and haptics independently for portrait and landscape.'
              : '可在控制中心分别自定义横竖屏的按键位置、大小、透明度和震动触感反馈。',
          )
            .fontSize(13.5)
            .fontColor(DarkRcPalette.label2)
            .lineHeight(20)
            .textAlign(TextAlign.Center)

          LiquidSheetButton({
            text: this.strings.isEn ? 'Got It' : '知道了',
            primary: true,
            darkOverlay: true,
            onAction: () => this.onDismiss(),
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('90%')
        .constraintSize({ maxWidth: 360 })
        .padding(20)
        .borderRadius(24)
        .backdropBlur(28)
        .backgroundColor('#F01C1D24')
        .border({ width: 1, color: DarkRcPalette.rimHi, radius: 24 })
        .alignItems(HorizontalAlign.Center)
        .onClick(() => {
          // Absorb taps inside card.
        })
      }
      .width('100%')
      .height('100%')
    }
  }
}

@ComponentV2
export struct ControlCenterGuidePage {
  @Param activeMode: TouchMode = TouchMode.Trackpad;
  @Param hostMac: boolean = false;
  @Param darkOverlay: boolean = true;
  @Event onReplayTutorials: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get sections(): GuideSection[] {
    return GuideCatalog.sections(this.activeMode, this.strings.isEn, this.hostMac);
  }

  build() {
    Column({ space: 12 }) {
      ForEach(this.sections, (section: GuideSection) => {
        LiquidGlassGroup({ cornerRadius: 18, darkOverlay: this.darkOverlay }) {
          Column() {
            Row({ space: 10 }) {
              SymbolGlyph(section.icon)
                .fontSize(18)
                .fontColor([this.palette.accent])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)

              Text(section.title)
                .fontSize(14.5)
                .fontWeight(600)
                .fontColor(this.palette.label)
                .layoutWeight(1)

              if (section.badge !== undefined && section.badge.length > 0) {
                StatusBadge({
                  text: section.badge,
                  tone: 'online',
                  compact: true,
                  showDot: false,
                  darkOverlay: this.darkOverlay,
                })
              }
            }
            .width('100%')
            .padding({ left: 14, right: 14, top: 12, bottom: 10 })
            .alignItems(VerticalAlign.Center)

            HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })

            ForEach(section.items, (row: GuideRowItem, idx: number) => {
              Column() {
                if (idx > 0) {
                  HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })
                }
                Column({ space: 2 }) {
                  Text(row.action)
                    .fontSize(13.5)
                    .fontWeight(FontWeight.Medium)
                    .fontColor(this.palette.label)
                  Text(row.detail)
                    .fontSize(12)
                    .fontColor(this.palette.label2)
                    .lineHeight(17)
                }
                .alignItems(HorizontalAlign.Start)
                .width('100%')
                .padding({ left: 14, right: 14, top: 9, bottom: 9 })
              }
              .width('100%')
            }, (row: GuideRowItem, idx: number) => `${idx}_${row.action}`)
          }
          .width('100%')
        }
      }, (section: GuideSection) => section.title)

      Row() {
        LiquidRowPillButton({
          text: this.strings.isEn ? 'Replay interactive tutorials' : '重看新手引导教程',
          primary: false,
          darkOverlay: this.darkOverlay,
          onAction: () => this.onReplayTutorials(),
          onHaptic: () => this.onHaptic(),
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.Center)
      .padding({ top: 4, bottom: 8 })
    }
    .width('100%')
  }
}
