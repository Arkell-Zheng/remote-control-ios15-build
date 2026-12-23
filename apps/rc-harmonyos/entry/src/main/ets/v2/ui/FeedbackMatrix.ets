import { FeedbackPrefs, HapticLevel, hapticLevelNext } from '../model/Models';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import {
  HairlineDivider,
  LiquidGlassGroup,
  LiquidRowPillButton,
  PillButtonStyle,
  RcSwitch,
} from './DesignSystem';
import { MotionParams, SCALE_PRESS_PILL } from './Motion';
import { DarkRcPalette, getRcPalette, RcPalette, RcRadii } from './Theme';

const COL_RIPPLE_W: number = 48;
const COL_HOLD_W: number = 58;
const COL_HAPTIC_W: number = 54;

function isDefaultFeedbackPrefs(p: FeedbackPrefs): boolean {
  return (
    p.trackpadRipple === true &&
    p.trackpadHoldRing === true &&
    p.trackpadHaptic === HapticLevel.MEDIUM &&
    p.directRipple === true &&
    p.directHoldRing === true &&
    p.directHaptic === HapticLevel.MEDIUM &&
    p.nativeTouchHaptic === HapticLevel.MEDIUM &&
    p.keyboardWheelHaptic === HapticLevel.MEDIUM &&
    p.uiHaptic === HapticLevel.MEDIUM &&
    p.showScrollWheel === true &&
    p.showPanWheel === true &&
    p.threeFingerAutoIme === true &&
    p.tapTextAutoIme === false
  );
}

function hapticLabel(s: RcStrings, level: HapticLevel): string {
  switch (level) {
    case HapticLevel.OFF:
      return s.fbHapticOff;
    case HapticLevel.LIGHT:
      return s.fbHapticLight;
    case HapticLevel.MEDIUM:
      return s.fbHapticMedium;
    case HapticLevel.STRONG:
      return s.fbHapticStrong;
  }
}

@ComponentV2
struct FeedbackTogglePill {
  @Param isEnabled: boolean = true;
  @Param darkOverlay: boolean = false;
  @Event onToggle: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private pressed: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Text(this.isEnabled ? this.strings.fbToggleOn : this.strings.fbToggleOff)
        .fontSize(12)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.isEnabled ? this.palette.onPrimary : this.palette.label2)
        .maxLines(1)
    }
    .width(40)
    .height(26)
    .borderRadius(RcRadii.pill)
    .backgroundColor(this.isEnabled ? this.palette.accent : this.palette.bgField)
    .scale({
      x: this.pressed ? SCALE_PRESS_PILL : 1.0,
      y: this.pressed ? SCALE_PRESS_PILL : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .onTouch((event: TouchEvent) => {
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      this.onHaptic();
      this.onToggle();
    })
  }
}

@ComponentV2
struct HapticLevelPill {
  @Param level: HapticLevel = HapticLevel.MEDIUM;
  @Param darkOverlay: boolean = false;
  @Event onCycle: (next: HapticLevel) => void = () => {};

  @Local private pressed: boolean = false;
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
  get isActive(): boolean {
    return this.level !== HapticLevel.OFF;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Text(hapticLabel(this.strings, this.level))
        .fontSize(12)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.isActive ? this.palette.onPrimary : this.palette.label2)
        .maxLines(1)
    }
    .width(48)
    .height(26)
    .borderRadius(RcRadii.pill)
    .backgroundColor(this.isActive ? this.palette.accent : this.palette.bgField)
    .scale({
      x: this.pressed ? SCALE_PRESS_PILL : 1.0,
      y: this.pressed ? SCALE_PRESS_PILL : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .onTouch((event: TouchEvent) => {
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      const next: HapticLevel = hapticLevelNext(this.level);
      this.onCycle(next);
    })
  }
}

@ComponentV2
export struct FeedbackMatrixTable {
  @Param prefs: FeedbackPrefs = new FeedbackPrefs();
  @Param darkOverlay: boolean = false;
  @Event onChange: (next: FeedbackPrefs) => void = () => {};
  @Event onPreviewHaptic: (level: HapticLevel) => void = () => {};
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

  @Builder
  private buildDash(colWidth: number): void {
    Text('—')
      .fontSize(13)
      .fontColor(this.palette.label3)
      .textAlign(TextAlign.Center)
      .width(colWidth)
  }

  build() {
    Column() {
      // Header row
      Row() {
        Text(this.strings.fbColMode)
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label3)
          .layoutWeight(1)
        Text(this.strings.fbColRipple)
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label3)
          .textAlign(TextAlign.Center)
          .width(COL_RIPPLE_W)
        Text(this.strings.fbColHoldRing)
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label3)
          .textAlign(TextAlign.Center)
          .width(COL_HOLD_W)
        Text(this.strings.fbColHaptic)
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label3)
          .textAlign(TextAlign.Center)
          .width(COL_HAPTIC_W)
      }
      .width('100%')
      .padding({ left: 14, right: 14, top: 10, bottom: 8 })
      .alignItems(VerticalAlign.Center)

      HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })

      // Row 1: Trackpad
      Row() {
        Text(this.strings.fbRowTrackpad)
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        Stack({ alignContent: Alignment.Center }) {
          FeedbackTogglePill({
            isEnabled: this.prefs.trackpadRipple,
            darkOverlay: this.darkOverlay,
            onToggle: () => {
              this.onChange(this.prefs.copy({ trackpadRipple: !this.prefs.trackpadRipple }));
            },
            onHaptic: () => this.onHaptic(),
          })
        }
        .width(COL_RIPPLE_W)
        Stack({ alignContent: Alignment.Center }) {
          FeedbackTogglePill({
            isEnabled: this.prefs.trackpadHoldRing,
            darkOverlay: this.darkOverlay,
            onToggle: () => {
              this.onChange(this.prefs.copy({ trackpadHoldRing: !this.prefs.trackpadHoldRing }));
            },
            onHaptic: () => this.onHaptic(),
          })
        }
        .width(COL_HOLD_W)
        Stack({ alignContent: Alignment.Center }) {
          HapticLevelPill({
            level: this.prefs.trackpadHaptic,
            darkOverlay: this.darkOverlay,
            onCycle: (next: HapticLevel) => {
              this.onPreviewHaptic(next);
              this.onChange(this.prefs.copy({ trackpadHaptic: next }));
            },
          })
        }
        .width(COL_HAPTIC_W)
      }
      .width('100%')
      .padding({ left: 14, right: 14, top: 9, bottom: 9 })
      .alignItems(VerticalAlign.Center)

      HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })

      // Row 2: Direct Touch
      Row() {
        Text(this.strings.fbRowDirect)
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        Stack({ alignContent: Alignment.Center }) {
          FeedbackTogglePill({
            isEnabled: this.prefs.directRipple,
            darkOverlay: this.darkOverlay,
            onToggle: () => {
              this.onChange(this.prefs.copy({ directRipple: !this.prefs.directRipple }));
            },
            onHaptic: () => this.onHaptic(),
          })
        }
        .width(COL_RIPPLE_W)
        Stack({ alignContent: Alignment.Center }) {
          FeedbackTogglePill({
            isEnabled: this.prefs.directHoldRing,
            darkOverlay: this.darkOverlay,
            onToggle: () => {
              this.onChange(this.prefs.copy({ directHoldRing: !this.prefs.directHoldRing }));
            },
            onHaptic: () => this.onHaptic(),
          })
        }
        .width(COL_HOLD_W)
        Stack({ alignContent: Alignment.Center }) {
          HapticLevelPill({
            level: this.prefs.directHaptic,
            darkOverlay: this.darkOverlay,
            onCycle: (next: HapticLevel) => {
              this.onPreviewHaptic(next);
              this.onChange(this.prefs.copy({ directHaptic: next }));
            },
          })
        }
        .width(COL_HAPTIC_W)
      }
      .width('100%')
      .padding({ left: 14, right: 14, top: 9, bottom: 9 })
      .alignItems(VerticalAlign.Center)

      HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })

      // Row 3: Native Touch
      Row() {
        Text(this.strings.fbRowNative)
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        this.buildDash(COL_RIPPLE_W)
        this.buildDash(COL_HOLD_W)
        Stack({ alignContent: Alignment.Center }) {
          HapticLevelPill({
            level: this.prefs.nativeTouchHaptic,
            darkOverlay: this.darkOverlay,
            onCycle: (next: HapticLevel) => {
              this.onPreviewHaptic(next);
              this.onChange(this.prefs.copy({ nativeTouchHaptic: next }));
            },
          })
        }
        .width(COL_HAPTIC_W)
      }
      .width('100%')
      .padding({ left: 14, right: 14, top: 9, bottom: 9 })
      .alignItems(VerticalAlign.Center)

      HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })

      // Row 4: Keys & Wheel
      Row() {
        Text(this.strings.fbRowKeysWheel)
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        this.buildDash(COL_RIPPLE_W)
        this.buildDash(COL_HOLD_W)
        Stack({ alignContent: Alignment.Center }) {
          HapticLevelPill({
            level: this.prefs.keyboardWheelHaptic,
            darkOverlay: this.darkOverlay,
            onCycle: (next: HapticLevel) => {
              this.onPreviewHaptic(next);
              this.onChange(this.prefs.copy({ keyboardWheelHaptic: next }));
            },
          })
        }
        .width(COL_HAPTIC_W)
      }
      .width('100%')
      .padding({ left: 14, right: 14, top: 9, bottom: 9 })
      .alignItems(VerticalAlign.Center)

      HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })

      // Row 5: UI Controls
      Row() {
        Text(this.strings.fbRowUi)
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        this.buildDash(COL_RIPPLE_W)
        this.buildDash(COL_HOLD_W)
        Stack({ alignContent: Alignment.Center }) {
          HapticLevelPill({
            level: this.prefs.uiHaptic,
            darkOverlay: this.darkOverlay,
            onCycle: (next: HapticLevel) => {
              this.onPreviewHaptic(next);
              this.onChange(this.prefs.copy({ uiHaptic: next }));
            },
          })
        }
        .width(COL_HAPTIC_W)
      }
      .width('100%')
      .padding({ left: 14, right: 14, top: 9, bottom: 10 })
      .alignItems(VerticalAlign.Center)
    }
    .width('100%')
  }
}

@ComponentV2
struct FeedbackSwitchRow {
  @Param title: string = '';
  @Param subtitle: string = '';
  @Param checked: boolean = false;
  @Param darkOverlay: boolean = false;
  @Event onToggle: (next: boolean) => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  build() {
    Row({ space: 12 }) {
      Column({ space: 2 }) {
        Text(this.title)
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label)
          .maxLines(2)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
        Text(this.subtitle)
          .fontSize(12)
          .fontColor(this.palette.label2)
          .lineHeight(16.5)
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)

      RcSwitch({
        checked: this.checked,
        darkOverlay: this.darkOverlay,
        onCheckedChange: (next: boolean) => {
          this.onToggle(next);
        },
        onHaptic: () => this.onHaptic(),
      })
    }
    .width('100%')
    .padding({ left: 14, right: 14, top: 11, bottom: 11 })
    .alignItems(VerticalAlign.Center)
  }
}

@ComponentV2
export struct FeedbackWheelToggles {
  @Param prefs: FeedbackPrefs = new FeedbackPrefs();
  @Param darkOverlay: boolean = false;
  @Event onChange: (next: FeedbackPrefs) => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  build() {
    Column() {
      FeedbackSwitchRow({
        title: this.strings.fbScrollWheelTitle,
        subtitle: this.strings.fbScrollWheelSubtitle,
        checked: this.prefs.showScrollWheel,
        darkOverlay: this.darkOverlay,
        onToggle: (next: boolean) => {
          this.onChange(this.prefs.copy({ showScrollWheel: next }));
        },
        onHaptic: () => this.onHaptic(),
      })
      HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })
      FeedbackSwitchRow({
        title: this.strings.fbPanWheelTitle,
        subtitle: this.strings.fbPanWheelSubtitle,
        checked: this.prefs.showPanWheel,
        darkOverlay: this.darkOverlay,
        onToggle: (next: boolean) => {
          this.onChange(this.prefs.copy({ showPanWheel: next }));
        },
        onHaptic: () => this.onHaptic(),
      })
      HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })
      FeedbackSwitchRow({
        title: this.strings.fbThreeFingerAutoImeTitle,
        subtitle: this.strings.fbThreeFingerAutoImeSubtitle,
        checked: this.prefs.threeFingerAutoIme,
        darkOverlay: this.darkOverlay,
        onToggle: (next: boolean) => {
          this.onChange(this.prefs.copy({ threeFingerAutoIme: next }));
        },
        onHaptic: () => this.onHaptic(),
      })
      HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })
      FeedbackSwitchRow({
        title: this.strings.fbTapTextAutoImeTitle,
        subtitle: this.strings.fbTapTextAutoImeSubtitle,
        checked: this.prefs.tapTextAutoIme,
        darkOverlay: this.darkOverlay,
        onToggle: (next: boolean) => {
          this.onChange(this.prefs.copy({ tapTextAutoIme: next }));
        },
        onHaptic: () => this.onHaptic(),
      })
    }
    .width('100%')
  }
}

@ComponentV2
export struct FeedbackMatrixFooter {
  @Param prefs: FeedbackPrefs = new FeedbackPrefs();
  @Param darkOverlay: boolean = false;
  @Event onReset: () => void = () => {};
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
  get isModified(): boolean {
    return !isDefaultFeedbackPrefs(this.prefs);
  }

  build() {
    Column({ space: 8 }) {
      if (this.prefs.hasHoldCueWarning()) {
        Row() {
          Text(this.strings.fbHoldCueWarning)
            .fontSize(12)
            .fontColor(this.palette.warnText)
            .lineHeight(17)
            .layoutWeight(1)
        }
        .width('100%')
        .padding({ left: 12, right: 12, top: 8, bottom: 8 })
        .borderRadius(12)
        .backgroundColor(this.palette.warnTint)
      }

      Row({ space: 10 }) {
        Text(this.strings.fbNativeNote)
          .fontSize(12)
          .fontColor(this.palette.label3)
          .lineHeight(17)
          .layoutWeight(1)

        if (this.isModified) {
          LiquidRowPillButton({
            text: this.strings.fbResetDefault,
            pillStyle: PillButtonStyle.Secondary,
            darkOverlay: this.darkOverlay,
            onAction: () => {
              this.onReset();
            },
            onHaptic: () => this.onHaptic(),
          })
        }
      }
      .width('100%')
      .padding({ left: 4, right: 4 })
      .alignItems(VerticalAlign.Center)
    }
    .width('100%')
  }
}

@ComponentV2
export struct FeedbackMatrix {
  @Param prefs: FeedbackPrefs = new FeedbackPrefs();
  @Param darkOverlay: boolean = false;
  @Event onChange: (next: FeedbackPrefs) => void = () => {};
  @Event onPreviewHaptic: (level: HapticLevel) => void = () => {};
  @Event onHaptic: () => void = () => {};

  build() {
    Column({ space: 10 }) {
      LiquidGlassGroup({ cornerRadius: RcRadii.card, darkOverlay: this.darkOverlay }) {
        FeedbackMatrixTable({
          prefs: this.prefs,
          darkOverlay: this.darkOverlay,
          onChange: (next: FeedbackPrefs) => this.onChange(next),
          onPreviewHaptic: (level: HapticLevel) => this.onPreviewHaptic(level),
          onHaptic: () => this.onHaptic(),
        })
        HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })
        FeedbackWheelToggles({
          prefs: this.prefs,
          darkOverlay: this.darkOverlay,
          onChange: (next: FeedbackPrefs) => this.onChange(next),
          onHaptic: () => this.onHaptic(),
        })
      }

      FeedbackMatrixFooter({
        prefs: this.prefs,
        darkOverlay: this.darkOverlay,
        onReset: () => {
          this.onChange(new FeedbackPrefs());
        },
        onHaptic: () => this.onHaptic(),
      })
    }
    .width('100%')
  }
}
