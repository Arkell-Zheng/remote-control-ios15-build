import { KeyboardAvoidMode, window } from '@kit.ArkUI';
import { KeyCode } from '@kit.InputKit';
import { remote } from '../core/Remote';
import { ImeTargetState } from '../core/Models';
import { getActiveWindow } from '../entryability/EntryAbility';
import { autoImeController } from '../input/TouchGestureEngine';

export const MORPH_DRAFT_SENTINEL: string = '\u200B';

const DIRECT_IME_INPUT_ID: string = 'rc_direct_ime_input';
const FOCUS_REASSERT_DELAY_MS: number = 80;
const SCAN_ESC: number = 0x01;
const SCAN_BACKSPACE: number = 0x0E;
const SCAN_TAB: number = 0x0F;
const SCAN_ENTER: number = 0x1C;
const SCAN_DELETE: number = 0xE053;

export interface AutoImeTapSignal {
  seq: number;
  anchorX: number;
  anchorY: number;
  sentMs: number;
}

export interface ImeFocusAnchor {
  x: number;
  y: number;
}

/**
 * Transparent zero-draft Chinese IME sink matching Android `DirectImeInput.kt` & `AutoIme.kt`.
 *
 * - Uses `MORPH_DRAFT_SENTINEL` (`\u200B`) at index 0 so Backspace works even when the remote buffer is empty.
 * - Syncs `this.buffer = value` before resetting to the sentinel so ArkUI `@State` diff always updates the native
 *   `TextInput` after Backspace (`value === ''`) or text commit (`value === '\u200Babc'`).
 * - Configures `KeyboardAvoidMode.NONE` so the video surface is never squashed vertically, publishing live
 *   `rcImeHeightVp` to `AppStorage` for `DesktopView` IME viewport lift.
 * - Integrates `AutoImeController` to validate host `rcImeTarget` replies against tap confirmation seqs (1000ms
 *   timeout + `dismissedField` guard) and supports `suspendDirectIme` when the inline Draft Box takes focus.
 */
@Component
export struct DirectIme {
  @Prop @Watch('onActiveChanged') active: boolean = false;
  @Prop @Watch('onActiveChanged') suspendDirectIme: boolean = false;

  @StorageProp('rcImeTarget') @Watch('onImeTargetChanged') imeTarget: ImeTargetState | undefined = undefined;
  @StorageProp('rcDirectImeSuspended') @Watch('onActiveChanged') storageSuspended: boolean = false;

  hasActiveModifier: () => boolean = () => false;
  onModifierChordText: (text: string) => void = () => {};
  onBackspaceKey: () => void = () => {
    remote.sendKey(SCAN_BACKSPACE, true);
    remote.sendKey(SCAN_BACKSPACE, false);
  };
  onEnterKey: () => void = () => {
    remote.sendKey(SCAN_ENTER, true);
    remote.sendKey(SCAN_ENTER, false);
  };
  onKey: (scan: number) => void = (scan: number) => {
    remote.sendKey(scan, true);
    remote.sendKey(scan, false);
  };
  onImeHeightChange: (heightVp: number) => void = () => {};
  onFocusChange: (focused: boolean) => void = () => {};
  onAutoOpenIme: (open: boolean, anchorX: number, anchorY: number) => void = () => {};

  @State private buffer: string = MORPH_DRAFT_SENTINEL;
  private readonly controller: TextInputController = new TextInputController();
  private suppressResetChange: boolean = false;
  private isFocused: boolean = false;
  private keyboardListenerAttached: boolean = false;
  private boundWindow: window.Window | undefined = undefined;
  private refocusTimer: number = -1;
  private lastKeyboardHeightVp: number = 0;

  private readonly keyboardHeightListener = (heightPx: number): void => {
    let heightVp = 0;
    if (heightPx > 0) {
      try {
        heightVp = Math.max(0, this.getUIContext().px2vp(heightPx));
      } catch {
        heightVp = Math.max(0, heightPx / 3);
      }
    }
    const prevHeight = this.lastKeyboardHeightVp;
    this.lastKeyboardHeightVp = heightVp;
    AppStorage.setOrCreate<number>('rcImeHeightVp', heightVp);
    this.onImeHeightChange(heightVp);

    if (prevHeight > 0 && heightVp <= 0 && !this.isSuspended()) {
      // User dismissed the system IME manually: record dismissedField so AutoIme does not re-open it.
      autoImeController.manual();
    }
  };

  aboutToAppear(): void {
    AppStorage.setOrCreate<number>('rcImeHeightVp', 0);
    this.configureKeyboardAvoidMode();
    this.attachKeyboardListener();
    if (this.isEffectivelyActive()) {
      this.focusSink();
    }
  }

  aboutToDisappear(): void {
    this.clearRefocusTimer();
    this.detachKeyboardListener();
    this.blurSink();
    AppStorage.setOrCreate<number>('rcImeHeightVp', 0);
  }

  private isSuspended(): boolean {
    return this.suspendDirectIme || this.storageSuspended;
  }

  private isEffectivelyActive(): boolean {
    return this.active && !this.isSuspended();
  }

  private clearRefocusTimer(): void {
    if (this.refocusTimer !== -1) {
      clearTimeout(this.refocusTimer);
      this.refocusTimer = -1;
    }
  }

  private configureKeyboardAvoidMode(): void {
    try {
      this.getUIContext().setKeyboardAvoidMode(KeyboardAvoidMode.NONE);
    } catch {
      // Ignore if UIContext is not ready yet.
    }
  }

  private attachKeyboardListener(): void {
    if (this.keyboardListenerAttached) {
      return;
    }
    const win = getActiveWindow();
    if (!win) {
      return;
    }
    try {
      win.on('keyboardHeightChange', this.keyboardHeightListener);
      this.boundWindow = win;
      this.keyboardListenerAttached = true;
    } catch {
      // Ignore if window listener registration fails.
    }
  }

  private detachKeyboardListener(): void {
    if (!this.keyboardListenerAttached || !this.boundWindow) {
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

  private onActiveChanged(): void {
    if (this.isEffectivelyActive()) {
      this.resetToSentinel(true);
      this.focusSink();
    } else {
      if (!this.active && !this.isSuspended()) {
        autoImeController.manual();
      }
      this.blurSink();
    }
  }

  private onImeTargetChanged(): void {
    const target = this.imeTarget;
    if (target === undefined) {
      return;
    }
    const prevOwner = autoImeController.owner;
    const barOpen = (AppStorage.get<boolean>('rcKeyBarActive') ?? false) || this.active;
    const accepted = autoImeController.receive(target.seq, target.field, Date.now(), barOpen);
    const owner = autoImeController.owner;
    if (accepted && owner !== null) {
      const anchor: ImeFocusAnchor = { x: owner.anchorX, y: owner.anchorY };
      AppStorage.setOrCreate<ImeFocusAnchor>('rcImeFocusAnchor', anchor);
      this.onAutoOpenIme(true, owner.anchorX, owner.anchorY);
      if (this.isEffectivelyActive() && !this.isFocused) {
        this.focusSink();
      }
    } else if (prevOwner !== null && owner === null) {
      this.onAutoOpenIme(false, 0, 0);
    } else if (this.isEffectivelyActive() && !this.isFocused && target.field.length > 0 && target.field !== '0') {
      this.focusSink();
    }
  }

  private requestFocusImmediate(): void {
    try {
      this.getUIContext().getFocusController().requestFocus(DIRECT_IME_INPUT_ID);
    } catch {
      try {
        focusControl.requestFocus(DIRECT_IME_INPUT_ID);
      } catch {
        // Ignore focus failure when page is transitioning.
      }
    }
    this.placeCaretAtEnd();
  }

  private focusSink(): void {
    this.clearRefocusTimer();
    this.requestFocusImmediate();
    // 80ms post-transition focus re-assertion (matches Android IME focus reliability).
    this.refocusTimer = setTimeout(() => {
      this.refocusTimer = -1;
      if (this.isEffectivelyActive() && !this.isFocused) {
        this.requestFocusImmediate();
      }
    }, FOCUS_REASSERT_DELAY_MS);
  }

  private blurSink(): void {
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
      // Ignore caret errors before layout.
    }
  }

  private resetToSentinel(force: boolean = false): void {
    if (force || this.buffer !== MORPH_DRAFT_SENTINEL) {
      this.suppressResetChange = true;
      this.buffer = MORPH_DRAFT_SENTINEL;
    }
    this.placeCaretAtEnd();
  }

  private commitDelta(delta: string): void {
    if (delta.length === 0) {
      return;
    }
    if (this.hasActiveModifier()) {
      this.onModifierChordText(delta);
    } else {
      remote.sendText(delta);
    }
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

    // While Chinese IME composition (Pinyin / Wubi / Cangjie) is active, hold off committing.
    if (previewText !== undefined && previewText.value.length > 0) {
      this.buffer = value;
      return;
    }

    if (!this.isEffectivelyActive()) {
      this.buffer = value;
      this.resetToSentinel(true);
      return;
    }

    // Sync state to incoming value first so resetting to MORPH_DRAFT_SENTINEL always triggers an ArkUI diff.
    this.buffer = value;

    // Sentinel deleted => Backspace pressed on empty buffer.
    if (value.length === 0) {
      this.onBackspaceKey();
      this.resetToSentinel(true);
      return;
    }

    if (value === MORPH_DRAFT_SENTINEL) {
      this.placeCaretAtEnd();
      return;
    }

    let delta: string;
    if (value.startsWith(MORPH_DRAFT_SENTINEL)) {
      delta = value.substring(MORPH_DRAFT_SENTINEL.length);
    } else if (value.endsWith(MORPH_DRAFT_SENTINEL)) {
      delta = value.substring(0, value.length - MORPH_DRAFT_SENTINEL.length);
    } else {
      delta = value.split(MORPH_DRAFT_SENTINEL).join('');
    }

    if (delta.length > 0) {
      this.commitDelta(delta);
    }
    this.resetToSentinel(true);
  }

  private handleSpecialKey(event: KeyEvent): boolean {
    if (!this.isEffectivelyActive()) {
      return false;
    }
    if (event.type !== KeyType.Down) {
      return false;
    }
    switch (event.keyCode) {
      case KeyCode.KEYCODE_DEL:
        this.onBackspaceKey();
        this.resetToSentinel(true);
        return true;
      case KeyCode.KEYCODE_FORWARD_DEL:
        this.onKey(SCAN_DELETE);
        return true;
      case KeyCode.KEYCODE_ENTER:
      case KeyCode.KEYCODE_NUMPAD_ENTER:
        this.onEnterKey();
        this.resetToSentinel(true);
        return true;
      case KeyCode.KEYCODE_ESCAPE:
        this.onKey(SCAN_ESC);
        return true;
      case KeyCode.KEYCODE_TAB:
        this.onKey(SCAN_TAB);
        return true;
      default:
        return false;
    }
  }

  build() {
    TextInput({ text: this.buffer, controller: this.controller })
      .id(DIRECT_IME_INPUT_ID)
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
      .focusable(this.isEffectivelyActive())
      .enabled(this.isEffectivelyActive())
      .onFocus(() => {
        this.isFocused = true;
        this.resetToSentinel(true);
        this.onFocusChange(true);
      })
      .onBlur(() => {
        this.isFocused = false;
        // Do not signal focus loss when temporarily suspended for the inline Draft Box.
        if (!this.isSuspended()) {
          this.onFocusChange(false);
        }
      })
      .onChange((value: string, previewText?: PreviewText) => {
        this.handleTextChange(value, previewText);
      })
      .onKeyPreIme((event: KeyEvent): boolean => {
        return this.handleSpecialKey(event);
      })
      .onKeyEvent((event: KeyEvent) => {
        this.handleSpecialKey(event);
      })
      .onSubmit((_enterKey: EnterKeyType, event: SubmitEvent) => {
        event.keepEditableState();
        if (this.isEffectivelyActive()) {
          this.onEnterKey();
          this.resetToSentinel(true);
        }
      })
  }
}
