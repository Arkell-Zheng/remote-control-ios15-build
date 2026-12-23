import { window } from '@kit.ArkUI';
import { KeyCode } from '@kit.InputKit';
import {
  charToScan,
  computeDraftDeleteRange,
  DirectImeConnections,
  KEYBOARD_TYPE_ALPHABETIC,
  MORPH_DRAFT_SENTINEL,
  Scan,
  shouldForwardHardwareKeyToRemote,
} from './RemoteKeyboardLogic';

const FOCUS_REASSERT_DELAY_MS: number = 80;
const ENTER_DEBOUNCE_MS: number = 70;
const DEFAULT_DIRECT_IME_INPUT_ID: string = 'rc_v2_direct_ime_input';

/**
 * Maps a HarmonyOS `@kit.InputKit` `KeyCode` to a Windows set-1 scan code used on the wire.
 * Returns `0` for keys that have no PC scan code mapping.
 */
export function harmonyKeyCodeToScan(keyCode: number): number {
  if (keyCode >= KeyCode.KEYCODE_A && keyCode <= KeyCode.KEYCODE_Z) {
    const ch: string = String.fromCharCode(0x61 + (keyCode - KeyCode.KEYCODE_A));
    return charToScan(ch);
  }
  if (keyCode >= KeyCode.KEYCODE_0 && keyCode <= KeyCode.KEYCODE_9) {
    const ch: string = String.fromCharCode(0x30 + (keyCode - KeyCode.KEYCODE_0));
    return charToScan(ch);
  }
  if (keyCode >= KeyCode.KEYCODE_F1 && keyCode <= KeyCode.KEYCODE_F12) {
    return Scan.f(1 + (keyCode - KeyCode.KEYCODE_F1));
  }
  switch (keyCode) {
    case KeyCode.KEYCODE_ESCAPE:
      return Scan.ESC;
    case KeyCode.KEYCODE_DEL:
      return Scan.BACKSPACE;
    case KeyCode.KEYCODE_TAB:
      return Scan.TAB;
    case KeyCode.KEYCODE_ENTER:
    case KeyCode.KEYCODE_NUMPAD_ENTER:
      return Scan.ENTER;
    case KeyCode.KEYCODE_CTRL_LEFT:
      return Scan.CTRL;
    case KeyCode.KEYCODE_CTRL_RIGHT:
      return 0xE01D;
    case KeyCode.KEYCODE_SHIFT_LEFT:
      return Scan.SHIFT;
    case KeyCode.KEYCODE_SHIFT_RIGHT:
      return 0x36;
    case KeyCode.KEYCODE_ALT_LEFT:
      return Scan.ALT;
    case KeyCode.KEYCODE_ALT_RIGHT:
      return 0xE038;
    case KeyCode.KEYCODE_SPACE:
      return Scan.SPACE;
    case KeyCode.KEYCODE_CAPS_LOCK:
      return Scan.CAPS;
    case KeyCode.KEYCODE_META_LEFT:
      return Scan.WIN;
    case KeyCode.KEYCODE_META_RIGHT:
      return 0xE05C;
    case KeyCode.KEYCODE_MOVE_HOME:
      return Scan.HOME;
    case KeyCode.KEYCODE_DPAD_UP:
      return Scan.UP;
    case KeyCode.KEYCODE_PAGE_UP:
      return Scan.PGUP;
    case KeyCode.KEYCODE_DPAD_LEFT:
      return Scan.LEFT;
    case KeyCode.KEYCODE_DPAD_RIGHT:
      return Scan.RIGHT;
    case KeyCode.KEYCODE_MOVE_END:
      return Scan.END;
    case KeyCode.KEYCODE_DPAD_DOWN:
      return Scan.DOWN;
    case KeyCode.KEYCODE_PAGE_DOWN:
      return Scan.PGDN;
    case KeyCode.KEYCODE_INSERT:
      return 0xE052;
    case KeyCode.KEYCODE_FORWARD_DEL:
      return Scan.DELETE;
    case KeyCode.KEYCODE_SYSRQ:
      return 0xE037;
    case KeyCode.KEYCODE_MINUS:
      return 0x0C;
    case KeyCode.KEYCODE_EQUALS:
      return 0x0D;
    case KeyCode.KEYCODE_LEFT_BRACKET:
      return 0x1A;
    case KeyCode.KEYCODE_RIGHT_BRACKET:
      return 0x1B;
    case KeyCode.KEYCODE_SEMICOLON:
      return 0x27;
    case KeyCode.KEYCODE_APOSTROPHE:
      return 0x28;
    case KeyCode.KEYCODE_GRAVE:
      return 0x29;
    case KeyCode.KEYCODE_BACKSLASH:
      return 0x2B;
    case KeyCode.KEYCODE_COMMA:
      return 0x33;
    case KeyCode.KEYCODE_PERIOD:
      return 0x34;
    case KeyCode.KEYCODE_SLASH:
      return 0x35;
    case KeyCode.KEYCODE_NUMPAD_0:
      return 0x52;
    case KeyCode.KEYCODE_NUMPAD_1:
      return 0x4F;
    case KeyCode.KEYCODE_NUMPAD_2:
      return 0x50;
    case KeyCode.KEYCODE_NUMPAD_3:
      return 0x51;
    case KeyCode.KEYCODE_NUMPAD_4:
      return 0x4B;
    case KeyCode.KEYCODE_NUMPAD_5:
      return 0x4C;
    case KeyCode.KEYCODE_NUMPAD_6:
      return 0x4D;
    case KeyCode.KEYCODE_NUMPAD_7:
      return 0x47;
    case KeyCode.KEYCODE_NUMPAD_8:
      return 0x48;
    case KeyCode.KEYCODE_NUMPAD_9:
      return 0x49;
    case KeyCode.KEYCODE_NUMPAD_ADD:
      return 0x4E;
    case KeyCode.KEYCODE_NUMPAD_SUBTRACT:
      return 0x4A;
    case KeyCode.KEYCODE_NUMPAD_MULTIPLY:
      return 0x37;
    case KeyCode.KEYCODE_NUMPAD_DIVIDE:
      return 0xE035;
    case KeyCode.KEYCODE_NUMPAD_DOT:
      return 0x53;
    default:
      return 0;
  }
}

/**
 * Intercepts a physical hardware keyboard `KeyEvent` in fullscreen and forwards it to the remote host.
 * Returns `true` if the event was consumed and sent as a remote key scan code.
 */
export function handleRemoteHardwareKeyEvent(
  event: KeyEvent,
  isFullscreen: boolean,
  editTextFocused: boolean,
  onSendKey: (scan: number, down: boolean) => void,
): boolean {
  const isHardwareSource: boolean = event.keySource === KeySource.Keyboard;
  const deviceId: number = event.deviceId;
  const isVolumeKey: boolean =
    event.keyCode === KeyCode.KEYCODE_VOLUME_UP || event.keyCode === KeyCode.KEYCODE_VOLUME_DOWN;
  if (isVolumeKey) {
    return false;
  }
  const shouldForward: boolean = shouldForwardHardwareKeyToRemote(
    isFullscreen,
    editTextFocused,
    deviceId,
    deviceId > 0,
    false,
    isHardwareSource,
    0,
    event.keyCode,
    KEYBOARD_TYPE_ALPHABETIC > 0,
  );
  if (!shouldForward) {
    return false;
  }
  const scan: number = harmonyKeyCodeToScan(event.keyCode);
  if (scan === 0) {
    return false;
  }
  if (event.type === KeyType.Down) {
    onSendKey(scan, true);
    return true;
  }
  if (event.type === KeyType.Up) {
    onSendKey(scan, false);
    return true;
  }
  return false;
}

/**
 * Zero-draft hidden TextInput IME sink (V2 1:1 port of Android `RemoteDirectImeView`).
 *
 * - Keeps `MORPH_DRAFT_SENTINEL` (`\u200B`) at index 0 so Backspace on an empty buffer is detected.
 * - Requests focus ONLY when `active && !suspendDirectIme`.
 * - Observes `keyboardHeightChange` on the window to report IME height to parent components.
 * - Does NOT set `KeyboardAvoidMode.NONE` — that policy is owned by the Fullscreen route.
 */
@ComponentV2
export struct RemoteDirectImeSink {
  @Param active: boolean = false;
  @Param suspendDirectIme: boolean = false;
  @Param hasHardwareKeyboard: boolean = false;
  @Param modifierActive: boolean = false;
  @Param showToken: number = 0;
  @Param inputId: string = DEFAULT_DIRECT_IME_INPUT_ID;
  @Param hostWindow: window.Window | undefined = undefined;

  @Event onCommitText: (text: string, withEnter: boolean) => void = () => {};
  @Event onHardwareKeyEvent: (event: KeyEvent) => boolean = (_event: KeyEvent): boolean => false;
  @Event onKey: (scan: number) => void = () => {};
  @Event onModifierChordText: (text: string) => void = () => {};
  @Event onFocused: () => void = () => {};
  @Event onBlurred: () => void = () => {};
  @Event onImeHeightChange: (heightVp: number) => void = () => {};
  @Event onImeHiddenByUser: () => void = () => {};
  @Event onBackPressedPreIme: () => void = () => {};

  @Local private buffer: string = MORPH_DRAFT_SENTINEL;
  private readonly controller: TextInputController = new TextInputController();
  private readonly connections: DirectImeConnections = new DirectImeConnections();
  private suppressResetChange: boolean = false;
  private isFocused: boolean = false;
  private keyboardListenerAttached: boolean = false;
  private boundWindow: window.Window | undefined = undefined;
  private nextFrameFocusTimer: number = -1;
  private refocusTimer: number = -1;
  private lastKeyboardHeightVp: number = 0;
  private lastImeEnterMs: number = 0;
  private isDisposed: boolean = false;

  private readonly keyboardHeightListener = (heightPx: number): void => {
    let heightVp: number = 0;
    if (heightPx > 0) {
      try {
        heightVp = Math.max(0, this.getUIContext().px2vp(heightPx));
      } catch {
        heightVp = Math.max(0, heightPx / 3);
      }
    }
    const prevHeight: number = this.lastKeyboardHeightVp;
    this.lastKeyboardHeightVp = heightVp;
    this.onImeHeightChange(heightVp);

    if (prevHeight > 0 && heightVp <= 0 && this.effectivelyActive) {
      this.onImeHiddenByUser();
    }
  };

  @Computed
  get effectivelyActive(): boolean {
    return this.active && !this.suspendDirectIme;
  }

  @Monitor('active', 'suspendDirectIme', 'hasHardwareKeyboard', 'showToken')
  onActivationChanged(): void {
    if (this.effectivelyActive) {
      this.resetToSentinel(true);
      this.focusSink();
    } else {
      this.blurSink();
    }
  }

  @Monitor('hostWindow')
  onHostWindowChanged(): void {
    this.detachKeyboardListener();
    this.attachKeyboardListener();
  }

  aboutToAppear(): void {
    this.isDisposed = false;
    this.attachKeyboardListener();
    if (this.effectivelyActive) {
      this.resetToSentinel(true);
      this.focusSink();
    }
  }

  aboutToDisappear(): void {
    this.isDisposed = true;
    this.connections.discard();
    this.clearRefocusTimer();
    this.detachKeyboardListener();
    if (!this.suspendDirectIme) {
      this.blurSink();
    } else {
      this.resetToSentinel(false);
    }
  }

  private clearRefocusTimer(): void {
    if (this.nextFrameFocusTimer !== -1) {
      clearTimeout(this.nextFrameFocusTimer);
      this.nextFrameFocusTimer = -1;
    }
    if (this.refocusTimer !== -1) {
      clearTimeout(this.refocusTimer);
      this.refocusTimer = -1;
    }
  }

  private attachKeyboardListener(): void {
    if (this.keyboardListenerAttached || this.isDisposed) {
      return;
    }
    if (this.hostWindow !== undefined) {
      this.bindWindowListener(this.hostWindow);
      return;
    }
    try {
      const ctx = this.getUIContext().getHostContext();
      if (ctx !== undefined) {
        window.getLastWindow(ctx).then((win: window.Window) => {
          if (!this.isDisposed && !this.keyboardListenerAttached) {
            this.bindWindowListener(win);
          }
        }).catch(() => {
          // Ignore when host window is unavailable.
        });
      }
    } catch {
      // Ignore if UIContext is not ready yet.
    }
  }

  private bindWindowListener(win: window.Window): void {
    if (this.keyboardListenerAttached) {
      return;
    }
    try {
      win.on('keyboardHeightChange', this.keyboardHeightListener);
      this.boundWindow = win;
      this.keyboardListenerAttached = true;
    } catch {
      // Ignore listener registration failure.
    }
  }

  private detachKeyboardListener(): void {
    if (!this.keyboardListenerAttached || this.boundWindow === undefined) {
      return;
    }
    try {
      this.boundWindow.off('keyboardHeightChange', this.keyboardHeightListener);
    } catch {
      // Ignore cleanup errors.
    }
    this.boundWindow = undefined;
    this.keyboardListenerAttached = false;
  }

  private requestFocusImmediate(): void {
    if (!this.effectivelyActive || this.isDisposed) {
      return;
    }
    try {
      this.getUIContext().getFocusController().requestFocus(this.inputId);
    } catch {
      // Ignore focus failure during route transitions.
    }
    this.placeCaretAtEnd();
  }

  private focusSink(): void {
    this.clearRefocusTimer();
    this.connections.replace(() => {
      this.clearRefocusTimer();
    });
    const capturedGen: number = this.connections.generation;
    this.requestFocusImmediate();
    // ArkUI commits .focusable(true)/.enabled(true) on the next frame after @Monitor fires.
    this.nextFrameFocusTimer = setTimeout(() => {
      this.nextFrameFocusTimer = -1;
      this.connections.runIfCurrent(capturedGen, () => {
        if (this.effectivelyActive && !this.isDisposed && (!this.isFocused || this.lastKeyboardHeightVp <= 0)) {
          this.requestFocusImmediate();
        }
      });
    }, 16);
    if (!this.hasHardwareKeyboard) {
      this.refocusTimer = setTimeout(() => {
        this.refocusTimer = -1;
        this.connections.runIfCurrent(capturedGen, () => {
          if (this.effectivelyActive && !this.isDisposed && (!this.isFocused || this.lastKeyboardHeightVp <= 0)) {
            this.requestFocusImmediate();
          }
        });
      }, FOCUS_REASSERT_DELAY_MS);
    }
  }

  private blurSink(): void {
    this.connections.discard();
    this.clearRefocusTimer();
    try {
      this.controller.stopEditing();
    } catch {
      // Ignore if already unfocused.
    }
    this.resetToSentinel(false);
  }

  private placeCaretAtEnd(): void {
    try {
      this.controller.caretPosition(this.buffer.length);
    } catch {
      // Ignore caret positioning errors before layout.
    }
  }

  private resetToSentinel(force: boolean): void {
    if (force || this.buffer !== MORPH_DRAFT_SENTINEL) {
      this.suppressResetChange = true;
      this.buffer = MORPH_DRAFT_SENTINEL;
    }
    this.placeCaretAtEnd();
  }

  private stripSentinel(raw: string): string {
    if (raw.startsWith(MORPH_DRAFT_SENTINEL)) {
      return raw.substring(MORPH_DRAFT_SENTINEL.length);
    }
    if (raw.endsWith(MORPH_DRAFT_SENTINEL)) {
      return raw.substring(0, raw.length - MORPH_DRAFT_SENTINEL.length);
    }
    return raw.split(MORPH_DRAFT_SENTINEL).join('');
  }

  private commitDelta(delta: string): void {
    if (delta.length === 0) {
      return;
    }
    if (this.modifierActive) {
      this.onModifierChordText(delta);
    } else {
      this.onCommitText(delta, false);
    }
  }

  private flushPendingAndEnter(): void {
    if (!this.effectivelyActive) {
      return;
    }
    const now: number = Date.now();
    if (now - this.lastImeEnterMs < ENTER_DEBOUNCE_MS) {
      return;
    }
    this.lastImeEnterMs = now;
    const pending: string = this.stripSentinel(this.buffer);
    if (pending.length > 0) {
      this.resetToSentinel(true);
      this.onCommitText(pending, true);
    } else {
      this.onKey(Scan.ENTER);
      this.resetToSentinel(true);
    }
  }

  private deleteComposingLocally(forward: boolean): boolean {
    const clean: string = this.stripSentinel(this.buffer);
    if (clean.length === 0) {
      return false;
    }
    const span = computeDraftDeleteRange(clean, clean.length, clean.length, forward);
    if (span === null) {
      return false;
    }
    const next: string = clean.substring(0, span.start) + clean.substring(span.end);
    this.buffer = MORPH_DRAFT_SENTINEL + next;
    this.placeCaretAtEnd();
    return true;
  }

  private handleTextChange(value: string, previewText?: PreviewText): void {
    if (this.suppressResetChange) {
      this.suppressResetChange = false;
      if (value === MORPH_DRAFT_SENTINEL) {
        this.buffer = MORPH_DRAFT_SENTINEL;
        this.placeCaretAtEnd();
        return;
      }
    }

    // Hold off committing while Chinese IME composition (Pinyin / Wubi / Cangjie) is active.
    if (previewText !== undefined && previewText.value.length > 0) {
      this.buffer = value;
      return;
    }

    if (!this.effectivelyActive) {
      this.buffer = value;
      this.resetToSentinel(true);
      return;
    }

    // Sync state to incoming value first so resetting to MORPH_DRAFT_SENTINEL triggers an ArkUI diff.
    this.buffer = value;

    // Sentinel deleted => Backspace pressed on empty remote buffer.
    if (value.length === 0) {
      this.onKey(Scan.BACKSPACE);
      this.resetToSentinel(true);
      return;
    }

    if (value === MORPH_DRAFT_SENTINEL) {
      this.placeCaretAtEnd();
      return;
    }

    const delta: string = this.stripSentinel(value);
    if (delta.length > 0) {
      this.commitDelta(delta);
    }
    this.resetToSentinel(true);
  }

  private handleSpecialKey(event: KeyEvent): boolean {
    if (!this.effectivelyActive) {
      return false;
    }
    if (event.keyCode === KeyCode.KEYCODE_BACK) {
      if (event.type === KeyType.Down) {
        return true;
      }
      if (event.type === KeyType.Up) {
        this.onBackPressedPreIme();
        return true;
      }
      return false;
    }
    if (event.type !== KeyType.Down) {
      return false;
    }
    switch (event.keyCode) {
      case KeyCode.KEYCODE_DEL:
        if (!this.deleteComposingLocally(false)) {
          this.onKey(Scan.BACKSPACE);
          this.resetToSentinel(true);
        }
        return true;
      case KeyCode.KEYCODE_FORWARD_DEL:
        if (!this.deleteComposingLocally(true)) {
          this.onKey(Scan.DELETE);
        }
        return true;
      case KeyCode.KEYCODE_ENTER:
      case KeyCode.KEYCODE_NUMPAD_ENTER:
        this.flushPendingAndEnter();
        return true;
      case KeyCode.KEYCODE_ESCAPE:
        this.onKey(Scan.ESC);
        return true;
      case KeyCode.KEYCODE_TAB:
        this.onKey(Scan.TAB);
        return true;
      default:
        return false;
    }
  }

  build() {
    TextInput({ text: this.buffer, controller: this.controller })
      .id(this.inputId)
      .width(1)
      .height(1)
      .opacity(0.01)
      .backgroundColor('#00000000')
      .fontColor('#00000000')
      .caretColor('#00000000')
      .padding(0)
      .margin(0)
      .type(InputType.Normal)
      .enterKeyType(EnterKeyType.Send)
      .enablePreviewText(true)
      .focusable(this.effectivelyActive)
      .enabled(this.effectivelyActive)
      .onFocus(() => {
        this.isFocused = true;
        this.resetToSentinel(true);
        this.onFocused();
      })
      .onBlur(() => {
        this.isFocused = false;
        this.resetToSentinel(false);
        if (!this.suspendDirectIme) {
          this.onBlurred();
        }
      })
      .onChange((value: string, previewText?: PreviewText) => {
        this.handleTextChange(value, previewText);
      })
      .onKeyPreIme((event: KeyEvent): boolean => {
        return (this.effectivelyActive && this.onHardwareKeyEvent(event)) || this.handleSpecialKey(event);
      })
      .onKeyEvent((event: KeyEvent) => {
        this.handleSpecialKey(event);
      })
      .onSubmit((_enterKey: EnterKeyType, event: SubmitEvent) => {
        event.keepEditableState();
        this.flushPendingAndEnter();
      })
  }
}
