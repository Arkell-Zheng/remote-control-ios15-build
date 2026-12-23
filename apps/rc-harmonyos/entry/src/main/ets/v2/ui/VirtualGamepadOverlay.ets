import {
  GDRIVER_FAILED,
  GDRIVER_INSTALLING,
  GDRIVER_NOT_INSTALLED,
  GDRIVER_UNKNOWN,
  GP_A,
  GP_B,
  GP_BACK,
  GP_DPAD_DOWN,
  GP_DPAD_LEFT,
  GP_DPAD_RIGHT,
  GP_DPAD_UP,
  GP_LB,
  GP_LTHUMB,
  GP_RB,
  GP_RTHUMB,
  GP_START,
  GP_X,
  GP_Y,
  HapticLevel,
  hapticLevelNext,
} from '../model/Models';
import { GamepadNormalizer } from '../input/GamepadMap';
import {
  ControlPlacement,
  GAMEPAD_CONTROL_IDS,
  GamepadControlId,
  gamepadControlLabel,
  VirtualGamepadLayoutConfig,
} from '../input/VirtualGamepadLayout';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import { FloatingGlass, LiquidRowPillButton, RcSymbols } from './DesignSystem';
import { GlassBackdrop } from './GlassBackdrop';
import { MotionParams } from './Motion';
import { DarkRcPalette, RcRadii } from './Theme';

function clampNum(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

function hapticShortLabel(strings: RcStrings, level: HapticLevel): string {
  switch (level) {
    case HapticLevel.OFF:
      return strings.fbHapticOff;
    case HapticLevel.LIGHT:
      return strings.fbHapticLight;
    case HapticLevel.MEDIUM:
      return strings.fbHapticMedium;
    case HapticLevel.STRONG:
      return strings.fbHapticStrong;
  }
}

function claimChangedTouches(
  event: TouchEvent,
  onClaimTouch: (id: number, claimed: boolean) => void,
): void {
  for (let i = 0; i < event.changedTouches.length; i++) {
    const ch = event.changedTouches[i];
    if (ch.type === TouchType.Down) {
      onClaimTouch(ch.id, true);
    } else if (ch.type === TouchType.Up || ch.type === TouchType.Cancel) {
      onClaimTouch(ch.id, false);
    }
  }
}

function updateButtonPressed(
  event: TouchEvent,
  activePointerIds: Set<number>,
): boolean {
  for (let i = 0; i < event.changedTouches.length; i++) {
    const ch = event.changedTouches[i];
    if (ch.type === TouchType.Down) {
      activePointerIds.add(ch.id);
    } else if (ch.type === TouchType.Up || ch.type === TouchType.Cancel) {
      activePointerIds.delete(ch.id);
    }
  }
  return activePointerIds.size > 0;
}

@ComponentV2
export struct GamepadDriverBanner {
  @Param status: number = GDRIVER_UNKNOWN;
  @Param errorMsg: string = '';
  @Param backdrop: GlassBackdrop | null = null;
  @Event onInstall: () => void = () => {};
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};
  @Event onClaimTouch: (id: number, claimed: boolean) => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get isZh(): boolean {
    return this.env.effectiveLang === 'zh';
  }

  private statusText(): string {
    if (this.status === GDRIVER_INSTALLING) {
      return this.isZh ? '正在安装虚拟手柄驱动…' : 'Installing virtual gamepad driver…';
    }
    if (this.status === GDRIVER_FAILED) {
      if (this.errorMsg.length > 0) {
        return this.isZh ? `手柄驱动安装失败：${this.errorMsg}` : `Gamepad driver failed: ${this.errorMsg}`;
      }
      return this.isZh ? '虚拟手柄驱动安装失败' : 'Virtual gamepad driver install failed';
    }
    return this.isZh ? '被控端尚未安装 ViGEm 手柄驱动' : 'Host needs ViGEm virtual gamepad driver';
  }

  build() {
    if (
      this.status === GDRIVER_NOT_INSTALLED ||
      this.status === GDRIVER_INSTALLING ||
      this.status === GDRIVER_FAILED
    ) {
      Column() {
        FloatingGlass({
          cornerRadius: RcRadii.pill,
          darkOverlay: true,
          backdrop: this.backdrop ?? undefined,
        }) {
          Row({ space: 10 }) {
            SymbolGlyph($r('sys.symbol.exclamationmark_triangle_fill'))
              .fontSize(15)
              .fontColor([this.status === GDRIVER_FAILED ? DarkRcPalette.red : DarkRcPalette.warn])
              .accessibilityLevel('no')

            Text(this.statusText())
              .fontSize(12)
              .fontWeight(FontWeight.Medium)
              .fontColor(DarkRcPalette.label)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)

            if (this.status !== GDRIVER_INSTALLING) {
              LiquidRowPillButton({
                text: this.isZh ? '一键安装' : 'Install',
                primary: true,
                darkOverlay: true,
                onAction: () => this.onInstall(),
                onHaptic: () => this.onHaptic(),
              })
            }

            Button('✕', { type: ButtonType.Circle })
              .width(30)
              .height(30)
              .padding(0)
              .fontSize(14)
              .fontColor(DarkRcPalette.label2)
              .backgroundColor(DarkRcPalette.bgField)
              .accessibilityText(this.strings.close)
              .onClick((): void => this.onDismiss())
          }
          .padding({ left: 14, right: 10, top: 8, bottom: 8 })
          .alignItems(VerticalAlign.Center)
        }
      }
      .width('86%')
      .constraintSize({ maxWidth: 460 })
      .hitTestBehavior(HitTestMode.Default)
      .onTouch((event: TouchEvent): void => {
        event.stopPropagation();
        claimChangedTouches(event, this.onClaimTouch);
      })
    }
  }
}

@ComponentV2
struct VirtualShoulderButton {
  @Param label: string = '';
  @Param widthVp: number = 68;
  @Param heightVp: number = 36;
  @Param alphaVal: number = 0.7;
  @Param disabled: boolean = false;
  @Event onPressChange: (pressed: boolean) => void = () => {};
  @Event onClaimTouch: (id: number, claimed: boolean) => void = () => {};

  @Local private pressed: boolean = false;
  private readonly activePointerIds: Set<number> = new Set<number>();

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Text(this.label)
        .fontSize(12)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.pressed ? '#FF111318' : '#F2FFFFFF')
    }
    .width(this.widthVp)
    .height(this.heightVp)
    .borderRadius(12)
    .backgroundColor(this.pressed ? '#E6FFFFFF' : '#40141720')
    .border({
      width: 1,
      color: this.pressed ? '#FFFFFFFF' : '#55FFFFFF',
    })
    .opacity(this.alphaVal)
    .scale({ x: this.pressed ? 0.94 : 1, y: this.pressed ? 0.94 : 1 })
    .hitTestBehavior(this.disabled ? HitTestMode.None : HitTestMode.Block)
    .onTouch((event: TouchEvent): void => {
      if (this.disabled) {
        return;
      }
      event.stopPropagation();
      claimChangedTouches(event, this.onClaimTouch);
      const nextPressed = updateButtonPressed(event, this.activePointerIds);
      if (nextPressed !== this.pressed) {
        this.pressed = nextPressed;
        this.onPressChange(nextPressed);
      }
    })
  }
}

@ComponentV2
struct VirtualThumbButton {
  @Param label: string = '';
  @Param sizeVp: number = 42;
  @Param alphaVal: number = 0.7;
  @Param disabled: boolean = false;
  @Event onPressChange: (pressed: boolean) => void = () => {};
  @Event onClaimTouch: (id: number, claimed: boolean) => void = () => {};

  @Local private pressed: boolean = false;
  private readonly activePointerIds: Set<number> = new Set<number>();

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Text(this.label)
        .fontSize(11)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.pressed ? '#FF111318' : '#F0FFFFFF')
    }
    .width(this.sizeVp)
    .height(this.sizeVp)
    .borderRadius(this.sizeVp / 2)
    .backgroundColor(this.pressed ? '#E6FFFFFF' : '#3B141720')
    .border({
      width: 1,
      color: this.pressed ? '#FFFFFFFF' : '#4DFFFFFF',
    })
    .opacity(this.alphaVal)
    .scale({ x: this.pressed ? 0.92 : 1, y: this.pressed ? 0.92 : 1 })
    .hitTestBehavior(this.disabled ? HitTestMode.None : HitTestMode.Block)
    .onTouch((event: TouchEvent): void => {
      if (this.disabled) {
        return;
      }
      event.stopPropagation();
      claimChangedTouches(event, this.onClaimTouch);
      const nextPressed = updateButtonPressed(event, this.activePointerIds);
      if (nextPressed !== this.pressed) {
        this.pressed = nextPressed;
        this.onPressChange(nextPressed);
      }
    })
  }
}

@ComponentV2
struct VirtualPillButton {
  @Param label: string = '';
  @Param widthVp: number = 58;
  @Param heightVp: number = 28;
  @Param alphaVal: number = 0.7;
  @Param disabled: boolean = false;
  @Event onPressChange: (pressed: boolean) => void = () => {};
  @Event onClaimTouch: (id: number, claimed: boolean) => void = () => {};

  @Local private pressed: boolean = false;
  private readonly activePointerIds: Set<number> = new Set<number>();

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Text(this.label)
        .fontSize(10)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.pressed ? '#FF111318' : '#E6FFFFFF')
    }
    .width(this.widthVp)
    .height(this.heightVp)
    .borderRadius(this.heightVp / 2)
    .backgroundColor(this.pressed ? '#E6FFFFFF' : '#3B141720')
    .border({
      width: 1,
      color: this.pressed ? '#FFFFFFFF' : '#4DFFFFFF',
    })
    .opacity(this.alphaVal)
    .scale({ x: this.pressed ? 0.94 : 1, y: this.pressed ? 0.94 : 1 })
    .hitTestBehavior(this.disabled ? HitTestMode.None : HitTestMode.Block)
    .onTouch((event: TouchEvent): void => {
      if (this.disabled) {
        return;
      }
      event.stopPropagation();
      claimChangedTouches(event, this.onClaimTouch);
      const nextPressed = updateButtonPressed(event, this.activePointerIds);
      if (nextPressed !== this.pressed) {
        this.pressed = nextPressed;
        this.onPressChange(nextPressed);
      }
    })
  }
}

@ComponentV2
struct VirtualAnalogStick {
  @Param label: string = 'L';
  @Param sizeVp: number = 128;
  @Param alphaVal: number = 0.7;
  @Param disabled: boolean = false;
  @Event onAxisChange: (x: number, y: number) => void = () => {};
  @Event onEngageHaptic: () => void = () => {};
  @Event onClaimTouch: (id: number, claimed: boolean) => void = () => {};

  @Local private active: boolean = false;
  @Local private knobX: number = 0;
  @Local private knobY: number = 0;
  private activePointerId: number = -1;

  private updateFromLocal(localX: number, localY: number): void {
    const center = this.sizeVp / 2;
    const maxTravel = this.sizeVp * 0.34;
    let dx = localX - center;
    let dy = localY - center;
    const dist = Math.hypot(dx, dy);
    if (dist > maxTravel && dist > 0) {
      const ratio = maxTravel / dist;
      dx *= ratio;
      dy *= ratio;
    }
    this.knobX = dx;
    this.knobY = dy;
    const normX = maxTravel > 0 ? clampNum(dx / maxTravel, -1, 1) : 0;
    const normY = maxTravel > 0 ? clampNum(dy / maxTravel, -1, 1) : 0;
    this.onAxisChange(
      GamepadNormalizer.normalizeStickAxis(normX, false),
      GamepadNormalizer.normalizeStickAxis(normY, true),
    );
  }

  private resetStick(): void {
    this.active = false;
    this.activePointerId = -1;
    this.getUIContext().animateTo(
      MotionParams.capsuleSnap(),
      (): void => {
        this.knobX = 0;
        this.knobY = 0;
      },
    );
    this.onAxisChange(0, 0);
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Circle({ width: this.sizeVp, height: this.sizeVp })
        .fill(this.active ? '#33242A38' : '#26141720')
        .stroke(this.active ? '#80FFFFFF' : '#40FFFFFF')
        .strokeWidth(1.5)

      Circle({ width: this.sizeVp * 0.42, height: this.sizeVp * 0.42 })
        .fill(this.active ? '#CCFFFFFF' : '#80E5E8F0')
        .stroke('#99FFFFFF')
        .strokeWidth(1)
        .translate({ x: this.knobX, y: this.knobY })

      Text(this.label)
        .fontSize(11)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.active ? '#FF141519' : '#CCFFFFFF')
        .translate({ x: this.knobX, y: this.knobY })
        .hitTestBehavior(HitTestMode.None)
    }
    .width(this.sizeVp)
    .height(this.sizeVp)
    .opacity(this.alphaVal)
    .hitTestBehavior(this.disabled ? HitTestMode.None : HitTestMode.Block)
    .onTouch((event: TouchEvent): void => {
      if (this.disabled) {
        return;
      }
      event.stopPropagation();
      claimChangedTouches(event, this.onClaimTouch);
      for (let i = 0; i < event.changedTouches.length; i++) {
        const touch = event.changedTouches[i];
        if (touch.type === TouchType.Down && this.activePointerId < 0) {
          this.activePointerId = touch.id;
          this.active = true;
          this.onEngageHaptic();
          this.updateFromLocal(touch.x, touch.y);
        } else if (touch.id === this.activePointerId) {
          if (touch.type === TouchType.Move) {
            this.updateFromLocal(touch.x, touch.y);
          } else if (touch.type === TouchType.Up || touch.type === TouchType.Cancel) {
            this.resetStick();
          }
        }
      }
    })
  }
}

@ComponentV2
struct VirtualDpadCluster {
  @Param sizeVp: number = 116;
  @Param alphaVal: number = 0.7;
  @Param disabled: boolean = false;
  @Event onDirectionChange: (mask: number, prevMask: number) => void = () => {};
  @Event onClaimTouch: (id: number, claimed: boolean) => void = () => {};

  @Local private activeMask: number = 0;
  private activePointerId: number = -1;

  private maskForPoint(localX: number, localY: number): number {
    const center = this.sizeVp / 2;
    const dx = localX - center;
    const dy = localY - center;
    const deadZone = this.sizeVp * 0.14;
    if (Math.hypot(dx, dy) < deadZone) {
      return 0;
    }
    const angle = (Math.atan2(dy, dx) * 180) / Math.PI;
    let mask = 0;
    if (angle >= -157.5 && angle <= -22.5) {
      mask |= GP_DPAD_UP;
    }
    if (angle >= 22.5 && angle <= 157.5) {
      mask |= GP_DPAD_DOWN;
    }
    if (angle >= -67.5 && angle <= 67.5) {
      mask |= GP_DPAD_RIGHT;
    }
    if (angle >= 112.5 || angle <= -112.5) {
      mask |= GP_DPAD_LEFT;
    }
    return mask;
  }

  private setMask(next: number): void {
    if (next === this.activeMask) {
      return;
    }
    const prev = this.activeMask;
    this.activeMask = next;
    this.onDirectionChange(next, prev);
  }

  @Builder
  private dpadArm(symbol: string, bit: number, align: Alignment) {
    Stack({ alignContent: Alignment.Center }) {
      Text(symbol)
        .fontSize(12)
        .fontWeight(FontWeight.Bold)
        .fontColor((this.activeMask & bit) !== 0 ? '#FF111318' : '#E6FFFFFF')
    }
    .width(this.sizeVp * 0.34)
    .height(this.sizeVp * 0.34)
    .borderRadius(8)
    .backgroundColor((this.activeMask & bit) !== 0 ? '#E6FFFFFF' : '#40141720')
    .border({
      width: 1,
      color: (this.activeMask & bit) !== 0 ? '#FFFFFFFF' : '#4DFFFFFF',
    })
    .align(align)
    .hitTestBehavior(HitTestMode.None)
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Column() {
        this.dpadArm('▲', GP_DPAD_UP, Alignment.Center)
        Row() {
          this.dpadArm('◀', GP_DPAD_LEFT, Alignment.Center)
          Blank().width(this.sizeVp * 0.32)
          this.dpadArm('▶', GP_DPAD_RIGHT, Alignment.Center)
        }
        .width(this.sizeVp)
        .justifyContent(FlexAlign.SpaceBetween)
        this.dpadArm('▼', GP_DPAD_DOWN, Alignment.Center)
      }
      .width(this.sizeVp)
      .height(this.sizeVp)
      .justifyContent(FlexAlign.SpaceBetween)
      .alignItems(HorizontalAlign.Center)
    }
    .width(this.sizeVp)
    .height(this.sizeVp)
    .opacity(this.alphaVal)
    .hitTestBehavior(this.disabled ? HitTestMode.None : HitTestMode.Block)
    .onTouch((event: TouchEvent): void => {
      if (this.disabled) {
        return;
      }
      event.stopPropagation();
      claimChangedTouches(event, this.onClaimTouch);
      for (let i = 0; i < event.changedTouches.length; i++) {
        const touch = event.changedTouches[i];
        if (touch.type === TouchType.Down && this.activePointerId < 0) {
          this.activePointerId = touch.id;
          this.setMask(this.maskForPoint(touch.x, touch.y));
        } else if (touch.id === this.activePointerId) {
          if (touch.type === TouchType.Move) {
            this.setMask(this.maskForPoint(touch.x, touch.y));
          } else if (touch.type === TouchType.Up || touch.type === TouchType.Cancel) {
            this.activePointerId = -1;
            this.setMask(0);
          }
        }
      }
    })
  }
}

@ComponentV2
struct VirtualFaceButton {
  @Param label: string = 'A';
  @Param accentColor: string = '#FF34C759';
  @Param sizeVp: number = 44;
  @Param alphaVal: number = 0.7;
  @Param disabled: boolean = false;
  @Event onPressChange: (pressed: boolean) => void = () => {};
  @Event onClaimTouch: (id: number, claimed: boolean) => void = () => {};

  @Local private pressed: boolean = false;
  private readonly activePointerIds: Set<number> = new Set<number>();

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Text(this.label)
        .fontSize(15)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.pressed ? '#FF111318' : this.accentColor)
    }
    .width(this.sizeVp)
    .height(this.sizeVp)
    .borderRadius(this.sizeVp / 2)
    .backgroundColor(this.pressed ? this.accentColor : '#40141720')
    .border({
      width: 1.5,
      color: this.pressed ? '#FFFFFFFF' : this.accentColor,
    })
    .opacity(this.alphaVal)
    .scale({ x: this.pressed ? 0.91 : 1, y: this.pressed ? 0.91 : 1 })
    .hitTestBehavior(this.disabled ? HitTestMode.None : HitTestMode.Block)
    .onTouch((event: TouchEvent): void => {
      if (this.disabled) {
        return;
      }
      event.stopPropagation();
      claimChangedTouches(event, this.onClaimTouch);
      const nextPressed = updateButtonPressed(event, this.activePointerIds);
      if (nextPressed !== this.pressed) {
        this.pressed = nextPressed;
        this.onPressChange(nextPressed);
      }
    })
  }
}

@ComponentV2
struct VirtualAbxyCluster {
  @Param sizeVp: number = 128;
  @Param alphaVal: number = 0.7;
  @Param disabled: boolean = false;
  @Event onFaceButton: (mask: number, pressed: boolean) => void = () => {};
  @Event onClaimTouch: (id: number, claimed: boolean) => void = () => {};

  build() {
    Column() {
      VirtualFaceButton({
        label: 'Y',
        accentColor: '#FFFFD60A',
        sizeVp: this.sizeVp * 0.34,
        alphaVal: this.alphaVal,
        disabled: this.disabled,
        onPressChange: (pressed: boolean): void => this.onFaceButton(GP_Y, pressed),
        onClaimTouch: (id: number, claimed: boolean): void => this.onClaimTouch(id, claimed),
      })

      Row() {
        VirtualFaceButton({
          label: 'X',
          accentColor: '#FF4CA6FF',
          sizeVp: this.sizeVp * 0.34,
          alphaVal: this.alphaVal,
          disabled: this.disabled,
          onPressChange: (pressed: boolean): void => this.onFaceButton(GP_X, pressed),
          onClaimTouch: (id: number, claimed: boolean): void => this.onClaimTouch(id, claimed),
        })
        Blank().width(this.sizeVp * 0.32)
        VirtualFaceButton({
          label: 'B',
          accentColor: '#FFFF453A',
          sizeVp: this.sizeVp * 0.34,
          alphaVal: this.alphaVal,
          disabled: this.disabled,
          onPressChange: (pressed: boolean): void => this.onFaceButton(GP_B, pressed),
          onClaimTouch: (id: number, claimed: boolean): void => this.onClaimTouch(id, claimed),
        })
      }
      .width(this.sizeVp)
      .justifyContent(FlexAlign.SpaceBetween)

      VirtualFaceButton({
        label: 'A',
        accentColor: '#FF34C759',
        sizeVp: this.sizeVp * 0.34,
        alphaVal: this.alphaVal,
        disabled: this.disabled,
        onPressChange: (pressed: boolean): void => this.onFaceButton(GP_A, pressed),
        onClaimTouch: (id: number, claimed: boolean): void => this.onClaimTouch(id, claimed),
      })
    }
    .width(this.sizeVp)
    .height(this.sizeVp)
    .justifyContent(FlexAlign.SpaceBetween)
    .alignItems(HorizontalAlign.Center)
  }
}

/**
 * Full-screen virtual Xbox gamepad overlay with live multi-touch input and drag/scale/haptic layout editor.
 * Takes explicit @Param data and @Event callbacks (zero direct RcAppStore dependency).
 */
@ComponentV2
export struct VirtualGamepadOverlay {
  @Param layout: VirtualGamepadLayoutConfig = VirtualGamepadLayoutConfig.defaultFor(false);
  @Param editing: boolean = false;
  @Param backdrop: GlassBackdrop | null = null;
  @Event onButton: (mask: number, pressed: boolean) => void = () => {};
  @Event onLeftTrigger: (value: number) => void = () => {};
  @Event onRightTrigger: (value: number) => void = () => {};
  @Event onLeftStick: (x: number, y: number) => void = () => {};
  @Event onRightStick: (x: number, y: number) => void = () => {};
  @Event onLayoutChange: (next: VirtualGamepadLayoutConfig) => void = () => {};
  @Event onExitEdit: () => void = () => {};
  @Event onHaptic: (level: HapticLevel) => void = () => {};
  @Event onClaimTouch: (id: number, claimed: boolean) => void = () => {};

  @Local private innerW: number = 0;
  @Local private innerH: number = 0;
  @Local private selectedId: GamepadControlId = GamepadControlId.LEFT_STICK;
  private dragStartX: number = 0;
  private dragStartY: number = 0;
  private env: WindowEnvStore = windowEnv;
  private readonly controlIds: GamepadControlId[] = Array.from(GAMEPAD_CONTROL_IDS);

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get isZh(): boolean {
    return this.env.effectiveLang === 'zh';
  }

  @Computed
  get selectedPlacement(): ControlPlacement {
    return this.layout.placement(this.selectedId);
  }

  private fireControlHaptic(id: GamepadControlId): void {
    const level: HapticLevel = this.layout.placement(id).hapticLevel;
    if (level !== HapticLevel.OFF) {
      this.onHaptic(level);
    }
  }

  private emitButtonWithHaptic(id: GamepadControlId, mask: number, pressed: boolean): void {
    if (pressed) {
      this.fireControlHaptic(id);
    }
    this.onButton(mask, pressed);
  }

  private handleDpadMaskChange(nextMask: number, prevMask: number): void {
    const dirs: number[] = [GP_DPAD_UP, GP_DPAD_DOWN, GP_DPAD_LEFT, GP_DPAD_RIGHT];
    let anyPressed = false;
    for (let i = 0; i < dirs.length; i++) {
      const bit = dirs[i];
      const wasOn = (prevMask & bit) !== 0;
      const isOn = (nextMask & bit) !== 0;
      if (!wasOn && isOn) {
        anyPressed = true;
        this.onButton(bit, true);
      } else if (wasOn && !isOn) {
        this.onButton(bit, false);
      }
    }
    if (anyPressed) {
      this.fireControlHaptic(GamepadControlId.DPAD);
    }
  }

  private updateSelectedPlacement(patch: ControlPlacement): void {
    this.onLayoutChange(this.layout.withControl(this.selectedId, patch));
  }

  @Builder
  private renderControlBody(id: GamepadControlId) {
    if (id === GamepadControlId.LEFT_SHOULDERS) {
      Column({ space: 6 * this.layout.placement(id).scale }) {
        VirtualShoulderButton({
          label: 'LT',
          widthVp: 68 * this.layout.placement(id).scale,
          heightVp: 36 * this.layout.placement(id).scale,
          alphaVal: this.layout.alpha,
          disabled: this.editing,
          onPressChange: (pressed: boolean): void => {
            if (pressed) {
              this.fireControlHaptic(GamepadControlId.LEFT_SHOULDERS);
            }
            this.onLeftTrigger(pressed ? 255 : 0);
          },
          onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
        })
        VirtualShoulderButton({
          label: 'LB',
          widthVp: 64 * this.layout.placement(id).scale,
          heightVp: 34 * this.layout.placement(id).scale,
          alphaVal: this.layout.alpha,
          disabled: this.editing,
          onPressChange: (pressed: boolean): void =>
            this.emitButtonWithHaptic(GamepadControlId.LEFT_SHOULDERS, GP_LB, pressed),
          onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
        })
      }
      .alignItems(HorizontalAlign.Center)
    } else if (id === GamepadControlId.RIGHT_SHOULDERS) {
      Column({ space: 6 * this.layout.placement(id).scale }) {
        VirtualShoulderButton({
          label: 'RT',
          widthVp: 68 * this.layout.placement(id).scale,
          heightVp: 36 * this.layout.placement(id).scale,
          alphaVal: this.layout.alpha,
          disabled: this.editing,
          onPressChange: (pressed: boolean): void => {
            if (pressed) {
              this.fireControlHaptic(GamepadControlId.RIGHT_SHOULDERS);
            }
            this.onRightTrigger(pressed ? 255 : 0);
          },
          onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
        })
        VirtualShoulderButton({
          label: 'RB',
          widthVp: 64 * this.layout.placement(id).scale,
          heightVp: 34 * this.layout.placement(id).scale,
          alphaVal: this.layout.alpha,
          disabled: this.editing,
          onPressChange: (pressed: boolean): void =>
            this.emitButtonWithHaptic(GamepadControlId.RIGHT_SHOULDERS, GP_RB, pressed),
          onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
        })
      }
      .alignItems(HorizontalAlign.Center)
    } else if (id === GamepadControlId.L3) {
      VirtualThumbButton({
        label: 'L3',
        sizeVp: 42 * this.layout.placement(id).scale,
        alphaVal: this.layout.alpha,
        disabled: this.editing,
        onPressChange: (pressed: boolean): void => this.emitButtonWithHaptic(GamepadControlId.L3, GP_LTHUMB, pressed),
        onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
      })
    } else if (id === GamepadControlId.R3) {
      VirtualThumbButton({
        label: 'R3',
        sizeVp: 42 * this.layout.placement(id).scale,
        alphaVal: this.layout.alpha,
        disabled: this.editing,
        onPressChange: (pressed: boolean): void => this.emitButtonWithHaptic(GamepadControlId.R3, GP_RTHUMB, pressed),
        onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
      })
    } else if (id === GamepadControlId.MENU_KEYS) {
      Row({ space: 8 * this.layout.placement(id).scale }) {
        VirtualPillButton({
          label: 'BACK',
          widthVp: 58 * this.layout.placement(id).scale,
          heightVp: 28 * this.layout.placement(id).scale,
          alphaVal: this.layout.alpha,
          disabled: this.editing,
          onPressChange: (pressed: boolean): void =>
            this.emitButtonWithHaptic(GamepadControlId.MENU_KEYS, GP_BACK, pressed),
          onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
        })
        VirtualPillButton({
          label: 'START',
          widthVp: 58 * this.layout.placement(id).scale,
          heightVp: 28 * this.layout.placement(id).scale,
          alphaVal: this.layout.alpha,
          disabled: this.editing,
          onPressChange: (pressed: boolean): void =>
            this.emitButtonWithHaptic(GamepadControlId.MENU_KEYS, GP_START, pressed),
          onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
        })
      }
      .alignItems(VerticalAlign.Center)
    } else if (id === GamepadControlId.LEFT_STICK) {
      VirtualAnalogStick({
        label: 'L',
        sizeVp: 128 * this.layout.placement(id).scale,
        alphaVal: this.layout.alpha,
        disabled: this.editing,
        onAxisChange: (x: number, y: number): void => this.onLeftStick(x, y),
        onEngageHaptic: (): void => this.fireControlHaptic(GamepadControlId.LEFT_STICK),
        onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
      })
    } else if (id === GamepadControlId.RIGHT_STICK) {
      VirtualAnalogStick({
        label: 'R',
        sizeVp: 128 * this.layout.placement(id).scale,
        alphaVal: this.layout.alpha,
        disabled: this.editing,
        onAxisChange: (x: number, y: number): void => this.onRightStick(x, y),
        onEngageHaptic: (): void => this.fireControlHaptic(GamepadControlId.RIGHT_STICK),
        onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
      })
    } else if (id === GamepadControlId.DPAD) {
      VirtualDpadCluster({
        sizeVp: 116 * this.layout.placement(id).scale,
        alphaVal: this.layout.alpha,
        disabled: this.editing,
        onDirectionChange: (nextMask: number, prevMask: number): void => this.handleDpadMaskChange(nextMask, prevMask),
        onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
      })
    } else if (id === GamepadControlId.ABXY) {
      VirtualAbxyCluster({
        sizeVp: 128 * this.layout.placement(id).scale,
        alphaVal: this.layout.alpha,
        disabled: this.editing,
        onFaceButton: (mask: number, pressed: boolean): void => this.emitButtonWithHaptic(GamepadControlId.ABXY, mask, pressed),
        onClaimTouch: (touchId: number, claimed: boolean): void => this.onClaimTouch(touchId, claimed),
      })
    }
  }

  @Builder
  private renderEditableAnchor(id: GamepadControlId) {
    if (this.editing) {
      Stack({ alignContent: Alignment.Center }) {
        this.renderControlBody(id)
      }
      .padding(4)
      .borderRadius(14)
      .border({
        width: this.selectedId === id ? 2 : 1,
        color: this.selectedId === id ? '#FF5AC8FA' : '#55FFFFFF',
      })
      .position({
        x: this.layout.placement(id).x * this.innerW,
        y: this.layout.placement(id).y * this.innerH,
      })
      .markAnchor({ x: '50%', y: '50%' })
      .onClick((): void => {
        this.selectedId = id;
        this.onHaptic(HapticLevel.LIGHT);
      })
      .gesture(
        PanGesture({ fingers: 1, distance: 1 })
          .onActionStart((): void => {
            this.selectedId = id;
            const p = this.layout.placement(id);
            this.dragStartX = p.x;
            this.dragStartY = p.y;
          })
          .onActionUpdate((event: GestureEvent): void => {
            if (this.innerW <= 0 || this.innerH <= 0) {
              return;
            }
            const p = this.layout.placement(id);
            const halfW = Math.min(0.5, Number(event.target.area.width) / (2 * this.innerW));
            const halfH = Math.min(0.5, Number(event.target.area.height) / (2 * this.innerH));
            const nx = clampNum(this.dragStartX + event.offsetX / this.innerW, halfW, 1 - halfW);
            const ny = clampNum(this.dragStartY + event.offsetY / this.innerH, halfH, 1 - halfH);
            this.onLayoutChange(this.layout.withControl(id, p.copy({ x: nx, y: ny })));
          }),
      )
    } else if (this.layout.placement(id).visible) {
      Stack({ alignContent: Alignment.Center }) {
        this.renderControlBody(id)
      }
      .position({
        x: this.layout.placement(id).x * this.innerW,
        y: this.layout.placement(id).y * this.innerH,
      })
      .markAnchor({ x: '50%', y: '50%' })
      .hitTestBehavior(HitTestMode.None)
    }
  }

  @Builder
  private renderEditToolbar() {
    Column() {
      FloatingGlass({
        cornerRadius: RcRadii.card,
        darkOverlay: true,
        backdrop: this.backdrop ?? undefined,
      }) {
        Column({ space: 8 }) {
          Row({ space: 8 }) {
            Text(gamepadControlLabel(this.selectedId, this.isZh))
              .fontSize(13)
              .fontWeight(FontWeight.Bold)
              .fontColor(DarkRcPalette.label)
              .layoutWeight(1)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })

            Text(`${Math.round(this.selectedPlacement.scale * 100)}%`)
              .fontSize(11)
              .fontColor(DarkRcPalette.label2)

            LiquidRowPillButton({
              text: `${this.isZh ? '震动' : 'Haptic'}: ${hapticShortLabel(this.strings, this.selectedPlacement.hapticLevel)}`,
              darkOverlay: true,
              onAction: (): void => {
                const nextLevel = hapticLevelNext(this.selectedPlacement.hapticLevel);
                this.updateSelectedPlacement(this.selectedPlacement.copy({ hapticLevel: nextLevel }));
                if (nextLevel !== HapticLevel.OFF) {
                  this.onHaptic(nextLevel);
                }
              },
            })

            LiquidRowPillButton({
              text: this.isZh ? '重置' : 'Reset',
              darkOverlay: true,
              onAction: (): void => {
                this.onLayoutChange(VirtualGamepadLayoutConfig.defaultFor(this.innerW < this.innerH));
                this.onHaptic(HapticLevel.MEDIUM);
              },
            })

            LiquidRowPillButton({
              text: this.isZh ? '完成' : 'Done',
              primary: true,
              darkOverlay: true,
              onAction: (): void => {
                this.onHaptic(HapticLevel.LIGHT);
                this.onExitEdit();
              },
            })
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)

          Row({ space: 10 }) {
            Text(this.isZh ? '缩放' : 'Scale')
              .fontSize(11)
              .fontColor(DarkRcPalette.label2)

            Slider({
              value: this.selectedPlacement.scale,
              min: ControlPlacement.MIN_SCALE,
              max: ControlPlacement.MAX_SCALE,
              step: 0.05,
              style: SliderStyle.OutSet,
            })
              .layoutWeight(1)
              .trackColor('#33FFFFFF')
              .selectedColor('#FFFFFFFF')
              .onChange((val: number): void => {
                this.updateSelectedPlacement(this.selectedPlacement.copy({ scale: val }));
              })
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)
        }
        .padding({ left: 14, right: 14, top: 10, bottom: 10 })
      }
    }
    .width('92%')
    .constraintSize({ maxWidth: 520 })
    .margin({ bottom: 8 })
  }

  build() {
    Column() {
      Stack({ alignContent: Alignment.Top }) {
        if (this.innerW > 0 && this.innerH > 0) {
          ForEach(
            this.controlIds,
            (id: GamepadControlId): void => {
              this.renderEditableAnchor(id)
            },
            (id: GamepadControlId): string => id,
          )
        }

        if (this.editing) {
          Stack({ alignContent: Alignment.Bottom }) {
            this.renderEditToolbar()
          }
          .width('100%')
          .height('100%')
          .hitTestBehavior(HitTestMode.None)
        }
      }
      .width('100%')
      .height('100%')
      .backgroundColor(this.editing ? '#5505060A' : Color.Transparent)
      .hitTestBehavior(
        this.editing || this.layout.effectiveLockTouch ? HitTestMode.Default : HitTestMode.None,
      )
      .onTouch((event: TouchEvent): void => {
        if (this.editing || this.layout.effectiveLockTouch) {
          event.stopPropagation();
        }
      })
      .onAreaChange((_oldArea: Area, newArea: Area): void => {
        const w = Number(newArea.width);
        const h = Number(newArea.height);
        if (Number.isFinite(w) && Number.isFinite(h) && (w !== this.innerW || h !== this.innerH)) {
          this.innerW = w;
          this.innerH = h;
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
    .hitTestBehavior(
      this.editing || this.layout.effectiveLockTouch ? HitTestMode.Default : HitTestMode.None,
    )
  }
}
