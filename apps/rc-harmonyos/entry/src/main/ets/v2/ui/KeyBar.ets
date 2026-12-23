import { window } from '@kit.ArkUI';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { stringsFor } from './AppStrings';
import { MacPcRows } from './MacHostKeys';
import { MotionParams } from './Motion';
import { RemoteDirectImeSink } from './RemoteKeyboard';
import {
  KbTab,
  KEY_REPEAT_INITIAL_DELAY_MS,
  KeyBarModState,
  keyRepeatIntervalMs,
  PC_ROWS,
  PcKeyDef,
  Scan,
} from './RemoteKeyboardLogic';

function resolveKeyFontSize(heightVp: number, label: string): number {
  if (heightVp < 30) {
    return label.length >= 3 ? 8.5 : 10;
  }
  if (label.length >= 3) {
    return 9.5;
  }
  if (label.length === 2) {
    return 10.5;
  }
  return 12;
}

/**
 * Modifier key cap (Shift / Ctrl / Alt / Win / ⌘ / ⌥ / ⌃) supporting:
 * - Short tap: one-shot Armed (or Win Start Menu tap on Windows)
 * - Double tap within 380ms: haptic buzz + sticky Locked until next tap
 * - Hold + companion key/click: live two-handed chord, released on lift
 */
@ComponentV2
struct PcModifierKeyCap {
  @Param label: string = '';
  @Param scan: number = 0;
  @Param keyHeight: number = 34;
  @Param highlight: KeyBarModState = KeyBarModState.Off;
  @Param onModifierDown: ((scan: number) => number) | undefined = undefined;
  @Param onModifierUp: ((scan: number, canceled: boolean, gesture: number) => void) | undefined = undefined;
  @Param isLockedQuery: ((scan: number) => boolean) | undefined = undefined;
  @Event onToggleModifier: (scan: number) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private pressed: boolean = false;
  private activeGesture: number = -1;
  private pointerDown: boolean = false;

  @Computed
  get bgColor(): string {
    if (this.highlight === KeyBarModState.Locked) {
      return '#FFFFFFFF';
    }
    if (this.highlight === KeyBarModState.Armed) {
      return '#47FFFFFF';
    }
    if (this.pressed) {
      return '#3DFFFFFF';
    }
    return '#1AFFFFFF';
  }

  @Computed
  get keyBorderColor(): string {
    if (this.highlight === KeyBarModState.Locked) {
      return '#FFFFFFFF';
    }
    if (this.highlight === KeyBarModState.Armed || this.pressed) {
      return '#66FFFFFF';
    }
    return '#1AFFFFFF';
  }

  @Computed
  get textColor(): string {
    return this.highlight === KeyBarModState.Locked ? '#FF111111' : '#FFFFFFFF';
  }

  private setPressedAnimated(next: boolean): void {
    try {
      this.getUIContext().animateTo(MotionParams.liquidPress(next), () => {
        this.pressed = next;
      });
    } catch {
      this.pressed = next;
    }
  }

  aboutToDisappear(): void {
    if (this.pointerDown && this.onModifierUp !== undefined && this.activeGesture >= 0) {
      const gesture = this.activeGesture;
      this.pointerDown = false;
      this.activeGesture = -1;
      this.onModifierUp(this.scan, true, gesture);
    }
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Text(this.label)
        .fontColor(this.textColor)
        .fontSize(resolveKeyFontSize(this.keyHeight, this.label))
        .fontWeight(this.highlight !== KeyBarModState.Off ? FontWeight.Medium : FontWeight.Normal)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Clip })
    }
    .width('100%')
    .height(this.keyHeight)
    .borderRadius(7)
    .clip(true)
    .backgroundColor(this.bgColor)
    .border({ width: 0.5, color: this.keyBorderColor, radius: 7 })
    .scale({ x: this.pressed ? 0.94 : 1.0, y: this.pressed ? 0.94 : 1.0 })
    .onTouch((event: TouchEvent) => {
      event.stopPropagation();
      if (event.type === TouchType.Down) {
        this.pointerDown = true;
        this.setPressedAnimated(true);
        this.onHaptic();
        if (this.onModifierDown !== undefined && this.onModifierUp !== undefined) {
          this.activeGesture = this.onModifierDown(this.scan);
        }
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        const canceled: boolean = event.type === TouchType.Cancel;
        this.setPressedAnimated(false);
        if (!this.pointerDown) {
          return;
        }
        this.pointerDown = false;
        if (this.onModifierDown !== undefined && this.onModifierUp !== undefined) {
          const gesture = this.activeGesture;
          this.activeGesture = -1;
          const wasLocked: boolean =
            this.isLockedQuery !== undefined ? this.isLockedQuery(this.scan) : this.highlight === KeyBarModState.Locked;
          this.onModifierUp(this.scan, canceled, gesture);
          const nowLocked: boolean =
            this.isLockedQuery !== undefined ? this.isLockedQuery(this.scan) : this.highlight === KeyBarModState.Locked;
          if (!wasLocked && nowLocked) {
            this.onHaptic();
          }
        } else if (!canceled) {
          this.onToggleModifier(this.scan);
        }
      }
    })
  }
}

/**
 * Standard / repeat / caps key cap that fires on press like a real keyboard and repeats while held
 * when `repeat` is true. Never takes input focus so it does not disturb the soft keyboard.
 */
@ComponentV2
struct PcKeyCap {
  @Param label: string = '';
  @Param keyHeight: number = 34;
  @Param highlight: KeyBarModState = KeyBarModState.Off;
  @Param repeat: boolean = false;
  @Event onPress: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private pressed: boolean = false;
  private repeatTimer: number = -1;
  private repeatStep: number = 0;

  @Computed
  get bgColor(): string {
    if (this.highlight === KeyBarModState.Locked) {
      return '#FFFFFFFF';
    }
    if (this.highlight === KeyBarModState.Armed) {
      return '#47FFFFFF';
    }
    if (this.pressed) {
      return '#3DFFFFFF';
    }
    return '#1AFFFFFF';
  }

  @Computed
  get keyBorderColor(): string {
    if (this.highlight === KeyBarModState.Locked) {
      return '#FFFFFFFF';
    }
    if (this.highlight === KeyBarModState.Armed) {
      return '#66FFFFFF';
    }
    return '#1AFFFFFF';
  }

  @Computed
  get textColor(): string {
    return this.highlight === KeyBarModState.Locked ? '#FF111111' : '#FFFFFFFF';
  }

  private setPressedAnimated(next: boolean): void {
    try {
      this.getUIContext().animateTo(MotionParams.liquidPress(next), () => {
        this.pressed = next;
      });
    } catch {
      this.pressed = next;
    }
  }

  private stopRepeat(): void {
    if (this.repeatTimer !== -1) {
      clearTimeout(this.repeatTimer);
      this.repeatTimer = -1;
    }
    this.repeatStep = 0;
  }

  private scheduleNextRepeat(): void {
    const interval: number = keyRepeatIntervalMs(this.repeatStep);
    this.repeatStep++;
    this.repeatTimer = setTimeout(() => {
      this.repeatTimer = -1;
      if (!this.pressed) {
        return;
      }
      this.onPress();
      this.scheduleNextRepeat();
    }, interval);
  }

  aboutToDisappear(): void {
    this.stopRepeat();
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Text(this.label)
        .fontColor(this.textColor)
        .fontSize(resolveKeyFontSize(this.keyHeight, this.label))
        .fontWeight(this.highlight !== KeyBarModState.Off ? FontWeight.Medium : FontWeight.Normal)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Clip })
    }
    .width('100%')
    .height(this.keyHeight)
    .borderRadius(7)
    .clip(true)
    .backgroundColor(this.bgColor)
    .border({ width: 0.5, color: this.keyBorderColor, radius: 7 })
    .scale({ x: this.pressed ? 0.94 : 1.0, y: this.pressed ? 0.94 : 1.0 })
    .onTouch((event: TouchEvent) => {
      event.stopPropagation();
      if (event.type === TouchType.Down) {
        this.stopRepeat();
        this.setPressedAnimated(true);
        this.onHaptic();
        this.onPress();
        if (this.repeat) {
          this.repeatStep = 0;
          this.repeatTimer = setTimeout(() => {
            this.repeatTimer = -1;
            if (!this.pressed) {
              return;
            }
            this.onPress();
            this.scheduleNextRepeat();
          }, KEY_REPEAT_INITIAL_DELAY_MS);
        }
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.stopRepeat();
        this.setPressedAnimated(false);
      }
    })
  }
}

/**
 * Remote PC / Mac full keyboard and direct IME sink (V2 1:1 port of Android `RemoteKeyBar`).
 */
@ComponentV2
export struct RemoteKeyBar {
  @Param compact: boolean = false;
  @Param phoneKeyboardOn: boolean = false;
  @Param pcKeyboardOpen: boolean = false;
  @Param hasHardwareKeyboard: boolean = false;
  @Param modStates: Map<number, KeyBarModState> = new Map<number, KeyBarModState>();
  @Param activeTab: KbTab | undefined = undefined;
  @Param suspendDirectIme: boolean = false;
  @Param macHost: boolean = false;
  @Param hostWindow: window.Window | undefined = undefined;

  @Param onModifierDown: ((scan: number) => number) | undefined = undefined;
  @Param onModifierUp: ((scan: number, canceled: boolean, gesture: number) => void) | undefined = undefined;
  @Param onCollapse: (() => void) | undefined = undefined;

  @Event onToggleModifier: (scan: number) => void = () => {};
  @Event onKey: (scan: number) => void = () => {};
  @Event onSendDraft: (text: string, withEnter: boolean) => void = () => {};
  @Event onModifierChordText: (text: string) => void = () => {};
  @Event onDraftFocused: () => void = () => {};
  @Event onDraftBlurred: () => void = () => {};
  @Event onTogglePhoneKeyboard: () => void = () => {};
  @Event onTogglePcKeyboard: () => void = () => {};
  @Event onImeHeightChange: (heightVp: number) => void = () => {};
  @Event onImeHiddenByUser: () => void = () => {};
  @Event onBackPressedPreIme: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private capsOn: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Computed
  get resolvedTab(): KbTab {
    if (this.activeTab !== undefined) {
      return this.activeTab;
    }
    return this.pcKeyboardOpen ? KbTab.Pc : KbTab.Ime;
  }

  @Computed
  get pcH(): number {
    return this.compact ? 25 : 34;
  }

  @Computed
  get rowGap(): number {
    return this.compact ? 4 : 5;
  }

  @Computed
  get shiftActive(): boolean {
    const st = this.modStates.get(Scan.SHIFT);
    return st !== undefined && st !== KeyBarModState.Off;
  }

  @Computed
  get anyModifierActive(): boolean {
    let active: boolean = false;
    this.modStates.forEach((st: KeyBarModState): void => {
      if (st !== KeyBarModState.Off) {
        active = true;
      }
    });
    return active;
  }

  @Computed
  get keyboardRows(): PcKeyDef[][] {
    const src: ReadonlyArray<ReadonlyArray<PcKeyDef>> = this.macHost ? MacPcRows : PC_ROWS;
    return src.map((r: ReadonlyArray<PcKeyDef>): PcKeyDef[] => r.slice());
  }

  private modStateFor(scan: number): KeyBarModState {
    const st = this.modStates.get(scan);
    return st !== undefined ? st : KeyBarModState.Off;
  }

  private keyHighlight(k: PcKeyDef): KeyBarModState {
    if (k.mod) {
      return this.modStateFor(k.scan);
    }
    if (k.caps && this.capsOn) {
      return KeyBarModState.Armed;
    }
    return KeyBarModState.Off;
  }

  private keyLabel(k: PcKeyDef): string {
    const useShift: boolean = k.isLetter ? (this.shiftActive !== this.capsOn) : this.shiftActive;
    return useShift && k.shiftLabel !== null ? k.shiftLabel : k.label;
  }

  private collapseKeyboard(): void {
    if (this.onCollapse !== undefined) {
      this.onCollapse();
      return;
    }
    if (this.pcKeyboardOpen) {
      this.onTogglePcKeyboard();
    }
    if (this.phoneKeyboardOn) {
      this.onTogglePhoneKeyboard();
    }
  }

  build() {
    Stack({ alignContent: Alignment.Bottom }) {
      // Hidden 1vp native IME sink: ONLY mounted in System IME mode when not suspended for Draft Box.
      if (this.resolvedTab === KbTab.Ime && !this.suspendDirectIme) {
        RemoteDirectImeSink({
          active: this.phoneKeyboardOn && !this.pcKeyboardOpen,
          suspendDirectIme: this.suspendDirectIme,
          hasHardwareKeyboard: this.hasHardwareKeyboard,
          modifierActive: this.anyModifierActive,
          hostWindow: this.hostWindow,
          onCommitText: (text: string, withEnter: boolean) => {
            this.onSendDraft(text, withEnter);
          },
          onKey: (scan: number) => {
            this.onKey(scan);
          },
          onModifierChordText: (text: string) => {
            this.onModifierChordText(text);
          },
          onFocused: () => {
            this.onDraftFocused();
          },
          onBlurred: () => {
            this.onDraftBlurred();
          },
          onImeHeightChange: (heightVp: number) => {
            this.onImeHeightChange(heightVp);
          },
          onImeHiddenByUser: () => {
            this.onImeHiddenByUser();
          },
          onBackPressedPreIme: () => {
            this.onBackPressedPreIme();
          },
        })
      }

      // Full PC / Mac Keyboard (bottom-docked, red-tinted × close separated from Del at end of Row 0)
      if (this.resolvedTab === KbTab.Pc) {
        Column({ space: this.rowGap }) {
          ForEach(this.keyboardRows, (row: PcKeyDef[], ri: number) => {
            Row({ space: ri === 0 ? 2.5 : 3.5 }) {
              ForEach(row, (k: PcKeyDef, ki: number) => {
                Column() {
                  if (k.mod) {
                    PcModifierKeyCap({
                      label: this.keyLabel(k),
                      scan: k.scan,
                      keyHeight: this.pcH,
                      highlight: this.keyHighlight(k),
                      onModifierDown: this.onModifierDown,
                      onModifierUp: this.onModifierUp,
                      isLockedQuery: (scan: number): boolean => this.modStateFor(scan) === KeyBarModState.Locked,
                      onToggleModifier: (scan: number) => {
                        this.onToggleModifier(scan);
                      },
                      onHaptic: () => {
                        this.onHaptic();
                      },
                    })
                  } else {
                    PcKeyCap({
                      label: this.keyLabel(k),
                      keyHeight: this.pcH,
                      highlight: this.keyHighlight(k),
                      repeat: k.repeat,
                      onPress: () => {
                        if (k.caps) {
                          this.capsOn = !this.capsOn;
                          this.onKey(Scan.CAPS);
                        } else {
                          this.onKey(k.scan);
                        }
                      },
                      onHaptic: () => {
                        this.onHaptic();
                      },
                    })
                  }
                }
                .layoutWeight(Math.max(1, Math.round(k.w * 10)))
              }, (k: PcKeyDef, ki: number) => `${this.macHost ? 'm' : 'p'}_${ri}_${ki}_${k.scan}`)

              if (ri === 0) {
                Column()
                  .width(1)
                  .height(this.pcH * 0.62)
                  .margin({ left: 4, right: 2 })
                  .backgroundColor('#33FFFFFF')

                Stack({ alignContent: Alignment.Center }) {
                  Text('×')
                    .fontColor('#FFFF857D')
                    .fontSize(13)
                    .fontWeight(FontWeight.Bold)
                }
                .width(24)
                .height(this.pcH)
                .borderRadius(7)
                .clip(true)
                .backgroundColor('#2EFF453A')
                .border({ width: 0.5, color: '#4DFF453A', radius: 7 })
                .accessibilityText(stringsFor(this.env.effectiveLang).close)
                .onClick(() => {
                  this.onHaptic();
                  this.collapseKeyboard();
                })
              }
            }
            .width('100%')
            .alignItems(VerticalAlign.Center)
          }, (_row: PcKeyDef[], ri: number) => `${this.macHost ? 'mr' : 'pr'}_${ri}`)
        }
        .width('100%')
        .constraintSize({ maxWidth: 740 })
        .borderRadius(20)
        .clip(true)
        .backgroundColor('#EB16171C')
        .border({ width: 0.75, color: '#29FFFFFF', radius: 20 })
        .padding({
          left: this.env.safeLeft + (this.compact ? 8 : 6),
          right: this.env.safeRight + (this.compact ? 8 : 6),
          top: this.compact ? 5 : 7,
          bottom: this.env.safeBottom + (this.compact ? 5 : 7),
        })
        .onTouch((event: TouchEvent) => {
          event.stopPropagation();
        })
      }
    }
    .width('100%')
  }
}
