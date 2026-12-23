import { DeviceInfo, LockState } from '../core/Models';
import { remote } from '../core/Remote';
import { haptics } from '../core/Services';
import { RcSwitch, RcSymbols, SheetActionButton } from '../theme/DesignSystem';
import { MotionParams, MotionTransitions, SCALE_PRESS_BUTTON } from '../theme/Motion';
import { isEnglish, t } from '../theme/Strings';
import { getPalette, RC_RADII, RcPalette } from '../theme/Theme';

/**
 * Bottom-anchored Windows Auto-Unlock / Credential sheet matching Android
 * `AutoUnlockCredentialSheet` (AutoUnlockSettingsCard.kt:213-450).
 * - Top corners 28vp, 36x4.5vp drag handle, 20vp horizontal padding, 14vp vertical spacing.
 * - Device name header (17fp 600, -0.2 letterSpacing) + 30vp circular close button.
 * - PIN / Password monochrome segmented toggle.
 * - Focus-bordered 46vp credential field with trailing 32vp Visibility/VisibilityOff toggle.
 * - Monochrome `RcSwitch` for "Auto-unlock on connect" + local-keystore encryption footnote.
 */
@Component
export struct UnlockSheet {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @StorageProp('rcDevices') devices: DeviceInfo[] = [];
  @StorageProp('rcActivePeerId') activePeerId: string = '';
  @StorageProp('rcLockState') @Watch('onLockStateChanged') lockState: LockState | undefined = undefined;
  @StorageProp('rcSafeBottom') safeBottom: number = 0;
  @StorageProp('rcWindowWidthVp') windowWidthVp: number = 390;

  onDismiss: () => void = () => {};

  @State private isPin: boolean = true;
  @State private secret: string = '';
  @State private showSecret: boolean = false;
  @State private inputFocused: boolean = false;
  @State private rememberAuto: boolean = true;
  @State private submitting: boolean = false;
  @State private closePressed: boolean = false;
  @State private eyePressed: boolean = false;

  aboutToDisappear(): void {
    this.secret = '';
  }

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private onLockStateChanged(): void {
    if (!this.submitting) {
      return;
    }
    if (!this.lockState?.locked) {
      this.submitting = false;
      this.secret = '';
      this.onDismiss();
    } else if (this.lockState.error.length > 0) {
      this.submitting = false;
    }
  }

  private deviceName(): string {
    for (let i = 0; i < this.devices.length; i++) {
      if (this.devices[i].id === this.activePeerId && this.devices[i].name.length > 0) {
        return this.devices[i].name;
      }
    }
    return t('unlock.title');
  }

  private inputPlaceholder(): string {
    const en = isEnglish();
    if (this.isPin) {
      return en ? 'Enter Windows Hello PIN' : '输入 Windows Hello PIN';
    }
    return en ? 'Enter Windows password' : '输入 Windows 登录密码';
  }

  private focusBorderColor(): string {
    return this.isDark ? '#8CF5F5F7' : '#8C1D1D1F';
  }

  private submitUnlock(): void {
    if (this.secret.length === 0 || this.submitting) {
      return;
    }
    haptics.tap();
    this.submitting = true;
    remote.sendUnlock(this.secret, this.isPin, this.rememberAuto);
  }

  build() {
    Stack({ alignContent: Alignment.Bottom }) {
      // Scrim backdrop
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor(this.palette().sheetBackdrop)
        .onClick(() => {
          this.onDismiss();
        })

      // Bottom-anchored sheet surface (28vp top corners)
      Column({ space: 0 }) {
        // Drag handle (36vp x 4.5vp)
        Row() {
          Column()
            .width(36)
            .height(4.5)
            .borderRadius(RC_RADII.pill)
            .backgroundColor(this.palette().label3)
            .opacity(0.55)
        }
        .width('100%')
        .justifyContent(FlexAlign.Center)
        .padding({ top: 10, bottom: 10 })

        Column({ space: 14 }) {
          // Header: Device name (17fp 600, -0.2 letterSpacing) + 30vp circular close button
          Row({ space: 12 }) {
            Text(this.deviceName())
              .fontSize(17)
              .fontWeight(600)
              .letterSpacing(-0.2)
              .fontColor(this.palette().label)
              .maxLines(1)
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

          // PIN / Password segmented toggle
          Row({ space: 4 }) {
            this.modeSegment(t('unlock.pinTab'), true)
            this.modeSegment(t('unlock.passwordTab'), false)
          }
          .width('100%')
          .height(36)
          .padding(3)
          .borderRadius(RC_RADII.pill)
          .backgroundColor(this.palette().segTrack)

          // Credential input field (minHeight 46vp, 12vp radius, focus border, trailing visibility toggle)
          Row({ space: 4 }) {
            TextInput({
              text: this.secret,
              placeholder: this.inputPlaceholder(),
            })
              .type(
                this.showSecret
                  ? (this.isPin ? InputType.Number : InputType.Normal)
                  : (this.isPin ? InputType.NUMBER_PASSWORD : InputType.Password)
              )
              .showPasswordIcon(false)
              .enterKeyType(EnterKeyType.Done)
              .fontSize(14.5)
              .fontColor(this.palette().label)
              .placeholderColor(this.palette().label3)
              .caretColor(this.palette().accent)
              .backgroundColor('#00000000')
              .padding({ left: 0, right: 0, top: 0, bottom: 0 })
              .layoutWeight(1)
              .onFocus(() => {
                this.inputFocused = true;
              })
              .onBlur(() => {
                this.inputFocused = false;
              })
              .onChange((val: string) => {
                this.secret = val.replace(/\n/g, '');
              })
              .onSubmit(() => {
                this.submitUnlock();
              })

            // Trailing 32vp Visibility / VisibilityOff button (18vp icon)
            Stack({ alignContent: Alignment.Center }) {
              SymbolGlyph(this.showSecret ? RcSymbols.EYE_SLASH : $r('sys.symbol.eye'))
                .fontSize(18)
                .fontColor([this.palette().label2])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)
            }
            .width(32)
            .height(32)
            .borderRadius(16)
            .scale({
              x: this.eyePressed ? SCALE_PRESS_BUTTON : 1.0,
              y: this.eyePressed ? SCALE_PRESS_BUTTON : 1.0,
            })
            .animation(MotionParams.liquidPress(this.eyePressed))
            .accessibilityText(
              this.showSecret
                ? (isEnglish() ? 'Hide' : '隐藏')
                : (isEnglish() ? 'Show' : '显示')
            )
            .onTouch((event: TouchEvent) => {
              if (event.type === TouchType.Down) {
                this.eyePressed = true;
              } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
                this.eyePressed = false;
              }
            })
            .onClick(() => {
              haptics.tap();
              this.showSecret = !this.showSecret;
            })
          }
          .width('100%')
          .constraintSize({ minHeight: 46 })
          .padding({ left: 14, right: 8, top: 4, bottom: 4 })
          .borderRadius(12)
          .backgroundColor(this.palette().bgField)
          .border({
            width: this.inputFocused ? 1.0 : 0.75,
            color: this.inputFocused ? this.focusBorderColor() : this.palette().chipBorder,
            radius: 12,
          })
          .alignItems(VerticalAlign.Center)

          // Auto-unlock on connect toggle row with monochrome RcSwitch
          Row({ space: 10 }) {
            Text(isEnglish() ? 'Auto-unlock on connect' : '连入时自动解锁')
              .fontSize(14.5)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.palette().label)
              .layoutWeight(1)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })

            RcSwitch({
              checked: this.rememberAuto,
              darkOverlay: this.isDark,
              onCheckedChange: (checked: boolean) => {
                this.rememberAuto = checked;
              },
            })
          }
          .width('100%')
          .constraintSize({ minHeight: 40 })
          .alignItems(VerticalAlign.Center)

          // Host-reported unlock error banner (driven by lockState.error, no blind timeout)
          if (this.lockState !== undefined && this.lockState.error.length > 0) {
            Row() {
              Text(this.lockState.error)
                .fontSize(12)
                .lineHeight(17)
                .fontColor(this.palette().redText)
                .width('100%')
            }
            .width('100%')
            .padding({ left: 12, right: 12, top: 8, bottom: 8 })
            .borderRadius(12)
            .backgroundColor(this.palette().redTint)
            .border({ width: 0.75, color: '#40FF453A', radius: 12 })
          }

          // Primary unlock button
          SheetActionButton({
            text: this.submitting ? t('unlock.unlocking') : t('unlock.submit'),
            primary: true,
            darkOverlay: this.isDark,
            busy: this.submitting,
            enabledState: this.secret.length > 0 && !this.submitting,
            onTap: () => {
              this.submitUnlock();
            },
          })

          // Local-keystore encryption footnote (11.5fp label3)
          Text(
            isEnglish()
              ? 'Credentials are encrypted locally using the device keystore and never uploaded.'
              : '凭据仅使用本机安全密钥加密保存在设备本地，不会上传到任何服务器'
          )
            .fontSize(11.5)
            .lineHeight(16)
            .fontColor(this.palette().label3)
            .width('100%')
        }
        .width('100%')
        .padding({ left: 20, right: 20, top: 4, bottom: Math.max(20, this.safeBottom + 16) })
      }
      .width('100%')
      .constraintSize({ maxWidth: Math.min(500, this.windowWidthVp) })
      .borderRadius({ topLeft: 28, topRight: 28, bottomLeft: 0, bottomRight: 0 })
      .backgroundColor(this.palette().sheetBg)
      .border({
        width: { top: 0.75, left: 0.75, right: 0.75, bottom: 0 },
        color: this.palette().sheetBorder,
        radius: { topLeft: 28, topRight: 28, bottomLeft: 0, bottomRight: 0 },
      })
      .clip(true)
      .onClick(() => {
        // Absorb taps inside sheet
      })
      .transition(MotionTransitions.sheet())
    }
    .width('100%')
    .height('100%')
    .transition(MotionTransitions.fade(160))
  }

  @Builder
  private modeSegment(label: string, targetPin: boolean): void {
    Row() {
      Text(label)
        .fontSize(12.5)
        .fontWeight(this.isPin === targetPin ? 600 : FontWeight.Medium)
        .fontColor(this.isPin === targetPin ? this.palette().label : this.palette().label2)
        .maxLines(1)
    }
    .layoutWeight(1)
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .borderRadius(RC_RADII.pill)
    .backgroundColor(this.isPin === targetPin ? this.palette().segThumb : '#00000000')
    .border({
      width: this.isPin === targetPin ? 0.75 : 0,
      color: this.palette().segThumbBorder,
      radius: RC_RADII.pill,
    })
    .animation(MotionParams.fade(140))
    .onClick(() => {
      if (this.isPin !== targetPin) {
        haptics.tap();
        this.isPin = targetPin;
        this.secret = '';
      }
    })
  }
}
