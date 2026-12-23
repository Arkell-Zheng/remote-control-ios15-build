import { KeyCode } from '@kit.InputKit';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { stringsFor } from './AppStrings';
import { RcSymbols } from './DesignSystem';
import {
  MAC_CUSTOM_KEY_CHOICES,
  MAC_CUSTOM_MODIFIERS,
  MAC_DELETE_ID,
  MAC_FWD_DELETE_ID,
  MAC_MORPH_KEYS,
  MAC_REPEAT_MORPH_KEY_IDS,
  MAC_RETURN_ID,
  MacModifierSymbol,
  macComboLabel,
  macMorphPoolLabel,
  MacScan,
} from './MacHostKeys';
import { MotionParams } from './Motion';
import {
  ALL_MORPH_KEYS,
  clampMorphWidthPct,
  CUSTOM_KEY_CHOICES,
  CustomKeyChoice,
  DEFAULT_MORPH_WIDTH_PCT,
  KEY_REPEAT_INITIAL_DELAY_MS,
  KeyBarModState,
  keyRepeatIntervalMs,
  makeMorphShortcut,
  MAX_MORPH_WIDTH_PCT,
  MIN_MORPH_WIDTH_PCT,
  MORPH_DRAFT_SENTINEL,
  MorphImeMode,
  MorphShortcutDef,
  REPEAT_MORPH_KEY_IDS,
  Scan,
} from './RemoteKeyboardLogic';
import { argbToCssRgba } from './Theme';

export interface MorphRect {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

interface WidthPresetItem {
  readonly pct: number;
  readonly labelZh: string;
  readonly labelEn: string;
}

const WIDTH_PRESETS: WidthPresetItem[] = [
  { pct: MIN_MORPH_WIDTH_PCT, labelZh: '紧凑', labelEn: 'Compact' },
  { pct: 65, labelZh: '适中', labelEn: 'Medium' },
  { pct: DEFAULT_MORPH_WIDTH_PCT, labelZh: '标准', labelEn: 'Standard' },
  { pct: MAX_MORPH_WIDTH_PCT, labelZh: '满宽', labelEn: 'Full' },
];

const WIN_CUSTOM_MODIFIERS: ReadonlyArray<MacModifierSymbol> = [
  { scan: Scan.CTRL, symbol: 'Ctrl' },
  { scan: Scan.SHIFT, symbol: 'Shift' },
  { scan: Scan.ALT, symbol: 'Alt' },
  { scan: Scan.WIN, symbol: 'Win' },
];

const REPEAT_CANCEL_VP: number = 8;
const REORDER_HOLD_MS: number = 140;

function areaToMorphRect(area: Area): MorphRect {
  const x: number = typeof area.globalPosition.x === 'number' ? area.globalPosition.x : 0;
  const y: number = typeof area.globalPosition.y === 'number' ? area.globalPosition.y : 0;
  const w: number = typeof area.width === 'number' ? area.width : 0;
  const h: number = typeof area.height === 'number' ? area.height : 0;
  return {
    left: x,
    top: y,
    right: x + w,
    bottom: y + h,
  };
}

function rectContains(rect: MorphRect, x: number, y: number): boolean {
  return x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
}

/**
 * WeChat / iOS SF Symbols style hollow outlined Backspace icon:
 * pointed left triangle + rounded right rectangle, with a small airy `×` centered inside.
 */
@ComponentV2
export struct MorphBackspaceIcon {
  @Param tint: string = '#FFFFFFFF';
  @Param iconWidth: number = 19;
  @Param iconHeight: number = 13.5;

  private settings: RenderingContextSettings = new RenderingContextSettings(true);
  private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.settings);
  private ready: boolean = false;

  @Monitor('tint', 'iconWidth', 'iconHeight')
  onVisualChange(): void {
    this.drawIcon();
  }

  private drawIcon(): void {
    if (!this.ready) {
      return;
    }
    const w: number = this.ctx.width;
    const h: number = this.ctx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const ctx = this.ctx;
    ctx.clearRect(0, 0, w, h);

    const strokeW: number = Math.max(1.2, Math.min(1.7, h * 0.115));
    const r: number = h * 0.16;
    const leftTipX: number = w * 0.08;
    const shoulderX: number = w * 0.34;
    const rightX: number = w * 0.92;
    const topY: number = h * 0.12;
    const botY: number = h * 0.88;
    const midY: number = h * 0.50;

    ctx.strokeStyle = argbToCssRgba(this.tint);
    ctx.lineWidth = strokeW;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';

    ctx.beginPath();
    ctx.moveTo(leftTipX, midY);
    ctx.lineTo(shoulderX, topY);
    ctx.lineTo(rightX - r, topY);
    ctx.quadraticCurveTo(rightX, topY, rightX, topY + r);
    ctx.lineTo(rightX, botY - r);
    ctx.quadraticCurveTo(rightX, botY, rightX - r, botY);
    ctx.lineTo(shoulderX, botY);
    ctx.closePath();
    ctx.stroke();

    const cx: number = (shoulderX + rightX) * 0.50;
    const arm: number = h * 0.17;
    ctx.beginPath();
    ctx.moveTo(cx - arm, midY - arm);
    ctx.lineTo(cx + arm, midY + arm);
    ctx.moveTo(cx + arm, midY - arm);
    ctx.lineTo(cx - arm, midY + arm);
    ctx.stroke();
  }

  build() {
    Canvas(this.ctx)
      .width(this.iconWidth)
      .height(this.iconHeight)
      .hitTestBehavior(HitTestMode.None)
      .onReady(() => {
        this.ready = true;
        this.drawIcon();
      })
      .onAreaChange(() => {
        this.drawIcon();
      })
  }
}

@ComponentV2
struct MorphShortcutChip {
  @Param def: MorphShortcutDef = ALL_MORPH_KEYS[0];
  @Param slim: boolean = false;
  @Param pillH: number = 32;
  @Param touchH: number = 32;
  @Param modState: KeyBarModState = KeyBarModState.Off;
  @Param isRepeatKey: boolean = false;
  @Param onModifierDown: ((scan: number) => number) | undefined = undefined;
  @Param onModifierUp: ((scan: number, canceled: boolean, gesture: number) => void) | undefined = undefined;
  @Param isLockedQuery: ((scan: number) => boolean) | undefined = undefined;
  @Event onHitShortcut: (def: MorphShortcutDef) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private holding: boolean = false;
  private downX: number = 0;
  private downY: number = 0;
  private pointerActive: boolean = false;
  private canceled: boolean = false;
  private repeated: boolean = false;
  private activeGesture: number = -1;
  private repeatTimer: number = -1;
  private repeatStep: number = 0;

  @Computed
  get chipMinW(): number {
    if (this.def.id === 'enter' || this.def.id === MAC_RETURN_ID) {
      return this.slim ? 44 : 54;
    }
    if (
      this.def.id === 'bksp' ||
      this.def.id === 'del' ||
      this.def.id === MAC_DELETE_ID ||
      this.def.id === MAC_FWD_DELETE_ID
    ) {
      return this.slim ? 36 : 44;
    }
    return this.slim ? 30 : 36;
  }

  @Computed
  get bgColor(): string {
    if (this.holding) {
      return '#52FFFFFF';
    }
    if (this.modState === KeyBarModState.Locked) {
      return '#FFF5F5F7';
    }
    if (this.modState === KeyBarModState.Armed) {
      return '#47FFFFFF';
    }
    if (this.def.danger) {
      return '#29FF453A';
    }
    return '#1AFFFFFF';
  }

  @Computed
  get chipBorderColor(): string {
    if (this.modState === KeyBarModState.Locked) {
      return '#FFFFFFFF';
    }
    if (this.modState === KeyBarModState.Armed) {
      return '#8CFFFFFF';
    }
    if (this.def.danger) {
      return '#57FF453A';
    }
    return '#21FFFFFF';
  }

  @Computed
  get fgColor(): string {
    if (this.modState === KeyBarModState.Locked) {
      return '#FF141519';
    }
    if (this.def.danger) {
      return '#FFFF6961';
    }
    return '#FFFFFFFF';
  }

  private setHoldingAnimated(next: boolean): void {
    try {
      this.getUIContext().animateTo(MotionParams.liquidPress(next), () => {
        this.holding = next;
      });
    } catch {
      this.holding = next;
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
      if (this.canceled || !this.pointerActive) {
        return;
      }
      this.onHitShortcut(this.def);
      this.scheduleNextRepeat();
    }, interval);
  }

  aboutToDisappear(): void {
    this.stopRepeat();
    if (
      this.pointerActive &&
      this.def.modifierScan !== null &&
      this.onModifierUp !== undefined &&
      this.activeGesture >= 0
    ) {
      const scan: number = this.def.modifierScan;
      const gesture: number = this.activeGesture;
      this.pointerActive = false;
      this.activeGesture = -1;
      this.onModifierUp(scan, true, gesture);
    }
  }

  private handleTouch(event: TouchEvent): void {
    const touch = event.touches.length > 0 ? event.touches[0] : undefined;
    const isModHold: boolean =
      this.def.modifierScan !== null && this.onModifierDown !== undefined && this.onModifierUp !== undefined;

    if (event.type === TouchType.Down) {
      this.stopRepeat();
      this.pointerActive = true;
      this.canceled = false;
      this.repeated = false;
      this.downX = touch !== undefined ? touch.windowX : 0;
      this.downY = touch !== undefined ? touch.windowY : 0;

      if (isModHold && this.def.modifierScan !== null && this.onModifierDown !== undefined) {
        this.onHaptic();
        this.activeGesture = this.onModifierDown(this.def.modifierScan);
        this.setHoldingAnimated(true);
      } else if (this.isRepeatKey) {
        this.setHoldingAnimated(true);
        this.repeatStep = 0;
        this.repeatTimer = setTimeout(() => {
          this.repeatTimer = -1;
          if (this.canceled || !this.pointerActive) {
            return;
          }
          this.repeated = true;
          this.onHaptic();
          this.onHitShortcut(this.def);
          this.scheduleNextRepeat();
        }, KEY_REPEAT_INITIAL_DELAY_MS);
      } else {
        this.setHoldingAnimated(true);
      }
      return;
    }

    if (event.type === TouchType.Move && this.pointerActive && !this.canceled && touch !== undefined) {
      const dx: number = touch.windowX - this.downX;
      const dy: number = touch.windowY - this.downY;
      if (Math.hypot(dx, dy) > REPEAT_CANCEL_VP) {
        if (!this.repeated) {
          this.canceled = true;
          this.stopRepeat();
          this.setHoldingAnimated(false);
          if (isModHold && this.def.modifierScan !== null && this.onModifierUp !== undefined && this.activeGesture >= 0) {
            const gesture: number = this.activeGesture;
            this.activeGesture = -1;
            this.pointerActive = false;
            this.onModifierUp(this.def.modifierScan, true, gesture);
          }
        }
      }
      return;
    }

    if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      const isCancel: boolean = event.type === TouchType.Cancel || this.canceled;
      this.stopRepeat();
      this.setHoldingAnimated(false);
      if (!this.pointerActive) {
        return;
      }
      this.pointerActive = false;

      if (isModHold && this.def.modifierScan !== null && this.onModifierUp !== undefined) {
        const scan: number = this.def.modifierScan;
        const gesture: number = this.activeGesture;
        this.activeGesture = -1;
        const wasLocked: boolean =
          this.isLockedQuery !== undefined ? this.isLockedQuery(scan) : this.modState === KeyBarModState.Locked;
        this.onModifierUp(scan, isCancel, gesture);
        const nowLocked: boolean =
          this.isLockedQuery !== undefined ? this.isLockedQuery(scan) : this.modState === KeyBarModState.Locked;
        if (!wasLocked && nowLocked) {
          this.onHaptic();
        }
      } else if (this.isRepeatKey) {
        if (!isCancel && !this.repeated) {
          this.onHaptic();
          this.onHitShortcut(this.def);
        }
      } else if (!isCancel) {
        this.onHaptic();
        this.onHitShortcut(this.def);
      }
    }
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Stack({ alignContent: Alignment.Center }) {
        if (this.def.id === 'bksp' || this.def.id === MAC_DELETE_ID) {
          MorphBackspaceIcon({
            tint: this.fgColor,
            iconWidth: this.slim ? 17 : 19,
            iconHeight: this.slim ? 12 : 13.5,
          })
        } else {
          Text(this.def.labelEn)
            .fontColor(this.fgColor)
            .fontSize(this.slim ? 11 : 12)
            .fontWeight(FontWeight.Medium)
            .maxLines(1)
        }
      }
      .height(this.pillH)
      .constraintSize({ minWidth: this.chipMinW })
      .borderRadius(999)
      .clip(true)
      .backgroundColor(this.bgColor)
      .border({ width: 0.5, color: this.chipBorderColor, radius: 999 })
      .padding({ left: this.slim ? 7 : 9, right: this.slim ? 7 : 9 })
      .scale({ x: this.holding ? 0.93 : 1.0, y: this.holding ? 0.93 : 1.0 })
    }
    .height(this.touchH)
    .constraintSize({ minWidth: this.slim ? 36 : this.chipMinW })
    .onTouch((event: TouchEvent) => {
      this.handleTouch(event);
    })
  }
}

/**
 * P3 Morphing Capsule Keyboard Bar — 1:1 V2 port of Android `MorphKeyboardBar`.
 *
 * - Wide idle single row: `[‹] [Shortcuts scroll] | [Draft preview] [Aa 输入法] [⌨ 全键盘] [⋮⋮]`
 * - Wide focused takeover: `[⚡] [Full-width auto-growing Draft Box] [Aa 输入法] [⋮⋮]`
 * - Portrait compact 2 rows: Row 1 `[‹] [Shortcuts scroll] [Aa] [⌨] [⋮⋮]`, Row 2 `[Full-width Draft Box]`
 */
@ComponentV2
export struct MorphKeyboardBar {
  @Param isWide: boolean = false;
  @Param isPhoneLandscape: boolean = false;
  @Param draftText: string = MORPH_DRAFT_SENTINEL;
  @Param imeMode: MorphImeMode = MorphImeMode.None;
  @Param pcKeyboardOpen: boolean = false;
  @Param dragging: boolean = false;
  @Param shortcutOrder: ReadonlyArray<string> = [];
  @Param customKeys: ReadonlyArray<MorphShortcutDef> = [];
  @Param modStates: Map<number, KeyBarModState> = new Map<number, KeyBarModState>();
  @Param draftInputId: string = 'rc_v2_morph_draft_input';
  @Param maxWidthVp: number | undefined = undefined;
  @Param macHost: boolean = false;

  @Param onModifierDown: ((scan: number) => number) | undefined = undefined;
  @Param onModifierUp: ((scan: number, canceled: boolean, gesture: number) => void) | undefined = undefined;

  @Event onDraftTextChange: (nextText: string) => void = () => {};
  @Event onBackToCapsule: () => void = () => {};
  @Event onBackToShortcuts: () => void = () => {};
  @Event onFocusDraftInput: () => void = () => {};
  @Event onDraftFocusChanged: (focused: boolean) => void = () => {};
  @Event onToggleDirectIme: () => void = () => {};
  @Event onSendDraft: (text: string, withEnter: boolean) => void = () => {};
  @Event onClearDraft: () => void = () => {};
  @Event onEmptyBackspace: () => void = () => {};
  @Event onHitShortcut: (def: MorphShortcutDef) => void = () => {};
  @Event onTogglePcKeyboard: () => void = () => {};
  @Event onGrabBoundsChanged: (rect: MorphRect) => void = () => {};
  @Event onDraftBoxBoundsChanged: (rect: MorphRect) => void = () => {};
  @Event onKeysStripBoundsChanged: (rect: MorphRect) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private leftBtnPressed: boolean = false;
  @Local private directBtnPressed: boolean = false;
  @Local private pcBtnPressed: boolean = false;
  @Local private draftLineCount: number = 1;
  @Local private animWideTakeover: boolean = false;

  private env: WindowEnvStore = windowEnv;
  private readonly draftController: TextAreaController = new TextAreaController();
  private mounted: boolean = true;
  private morphAnimTimer: number = -1;

  aboutToAppear(): void {
    this.mounted = true;
    this.animWideTakeover = this.isWide && this.imeMode === MorphImeMode.Draft;
  }

  aboutToDisappear(): void {
    this.mounted = false;
    if (this.morphAnimTimer !== -1) {
      clearTimeout(this.morphAnimTimer);
      this.morphAnimTimer = -1;
    }
  }

  @Monitor('isWide', 'imeMode')
  onMorphModeChanged(): void {
    const nextTakeover: boolean = this.isWide && this.imeMode === MorphImeMode.Draft;
    if (this.morphAnimTimer !== -1) {
      clearTimeout(this.morphAnimTimer);
      this.morphAnimTimer = -1;
    }
    if (this.animWideTakeover !== nextTakeover) {
      this.morphAnimTimer = setTimeout((): void => {
        this.morphAnimTimer = -1;
        if (!this.mounted) {
          return;
        }
        try {
          this.getUIContext().animateTo(MotionParams.capsuleSnap(), () => {
            this.animWideTakeover = nextTakeover;
          });
        } catch {
          this.animWideTakeover = nextTakeover;
        }
      }, 16);
    }
    if (this.imeMode === MorphImeMode.Draft) {
      this.requestDraftFocus();
    } else {
      try {
        this.draftController.stopEditing();
      } catch {
        // Ignore if not editing.
      }
    }
  }

  private requestDraftFocus(): void {
    try {
      this.getUIContext().getFocusController().requestFocus(this.draftInputId);
    } catch {
      // Ignore focus failure during route transitions.
    }
  }

  @Computed
  get isEn(): boolean {
    return stringsFor(this.env.effectiveLang).isEn;
  }

  @Computed
  get cleanDraft(): string {
    return this.draftText.startsWith(MORPH_DRAFT_SENTINEL)
      ? this.draftText.substring(MORPH_DRAFT_SENTINEL.length)
      : this.draftText;
  }

  @Computed
  get hasDraft(): boolean {
    return this.cleanDraft.length > 0;
  }

  @Computed
  get wideTakeover(): boolean {
    return this.animWideTakeover;
  }

  @Computed
  get wideIdle(): boolean {
    return this.isWide && !this.wideTakeover;
  }

  @Computed
  get slim(): boolean {
    return this.isPhoneLandscape;
  }

  @Computed
  get pillH(): number {
    return this.slim ? 26 : 32;
  }

  @Computed
  get touchH(): number {
    return this.slim ? 36 : this.pillH;
  }

  @Computed
  get barRadius(): number {
    if (this.wideIdle) {
      return 999;
    }
    if (this.wideTakeover) {
      return this.slim ? 18 : 22;
    }
    return 20;
  }

  @Computed
  get resolvedMaxWidth(): number | undefined {
    if (this.maxWidthVp !== undefined) {
      return this.maxWidthVp;
    }
    if (this.slim) {
      return 560;
    }
    if (this.isWide) {
      return 700;
    }
    return undefined;
  }

  @Computed
  get resolvedShortcuts(): MorphShortcutDef[] {
    const base: ReadonlyArray<MorphShortcutDef> = this.macHost ? MAC_MORPH_KEYS : ALL_MORPH_KEYS;
    const map: Map<string, MorphShortcutDef> = new Map<string, MorphShortcutDef>();
    for (let i = 0; i < base.length; i++) {
      map.set(base[i].id, base[i]);
    }
    for (let i = 0; i < this.customKeys.length; i++) {
      map.set(this.customKeys[i].id, this.customKeys[i]);
    }
    const list: MorphShortcutDef[] = [];
    for (let i = 0; i < this.shortcutOrder.length; i++) {
      const def = map.get(this.shortcutOrder[i]);
      if (def !== undefined) {
        list.push(def);
      }
    }
    return list;
  }

  private modStateFor(scan: number | null): KeyBarModState {
    if (scan === null) {
      return KeyBarModState.Off;
    }
    const st = this.modStates.get(scan);
    return st !== undefined ? st : KeyBarModState.Off;
  }

  private animatePress(setter: (v: boolean) => void, pressed: boolean): void {
    try {
      this.getUIContext().animateTo(MotionParams.liquidPress(pressed), () => {
        setter(pressed);
      });
    } catch {
      setter(pressed);
    }
  }

  private handleDraftChange(incoming: string): void {
    if (!incoming.startsWith(MORPH_DRAFT_SENTINEL)) {
      if (this.cleanDraft.length === 0) {
        this.onEmptyBackspace();
      }
      const restored: string = MORPH_DRAFT_SENTINEL + incoming;
      this.onDraftTextChange(restored);
      return;
    }
    this.onDraftTextChange(incoming);
    const lines: number = incoming.split('\n').length;
    this.draftLineCount = Math.max(1, lines);
  }

  @Builder
  private buildLeftBtn(): void {
    Stack({ alignContent: Alignment.Center }) {
      if (this.wideTakeover) {
        SymbolGlyph($r('sys.symbol.bolt_fill'))
          .fontSize(this.slim ? 14 : 16.5)
          .fontColor(['#FFFFFFFF'])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      } else {
        SymbolGlyph(RcSymbols.BACK)
          .fontSize(this.slim ? 16 : 18)
          .fontColor(['#FFFFFFFF'])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      }
    }
    .width(this.pillH)
    .height(this.pillH)
    .borderRadius(999)
    .clip(true)
    .backgroundColor('#1FFFFFFF')
    .scale({ x: this.leftBtnPressed ? 0.90 : 1.0, y: this.leftBtnPressed ? 0.90 : 1.0 })
    .accessibilityText(
      this.wideTakeover
        ? (this.isEn ? 'Back to shortcuts' : '切回快捷键栏')
        : (this.isEn ? 'Back to capsule' : '变回主胶囊'),
    )
    .onTouch((event: TouchEvent) => {
      if (event.type === TouchType.Down) {
        this.animatePress((v: boolean) => { this.leftBtnPressed = v; }, true);
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.animatePress((v: boolean) => { this.leftBtnPressed = v; }, false);
      }
    })
    .onClick(() => {
      this.onHaptic();
      if (this.wideTakeover) {
        this.onBackToShortcuts();
      } else {
        this.onBackToCapsule();
      }
    })
  }

  @Builder
  private buildShortcutStrip(): void {
    Scroll() {
      Row({ space: this.slim ? 4 : 5 }) {
        ForEach(this.resolvedShortcuts, (def: MorphShortcutDef) => {
          MorphShortcutChip({
            def: def,
            slim: this.slim,
            pillH: this.pillH,
            touchH: this.touchH,
            modState: this.modStateFor(def.modifierScan),
            isRepeatKey: REPEAT_MORPH_KEY_IDS.has(def.id) || MAC_REPEAT_MORPH_KEY_IDS.has(def.id),
            onModifierDown: this.onModifierDown,
            onModifierUp: this.onModifierUp,
            isLockedQuery: (scan: number): boolean => this.modStateFor(scan) === KeyBarModState.Locked,
            onHitShortcut: (hit: MorphShortcutDef) => {
              this.onHitShortcut(hit);
            },
            onHaptic: () => {
              this.onHaptic();
            },
          })
        }, (def: MorphShortcutDef) => def.id)
      }
      .padding({ right: this.slim ? 8 : 10 })
      .alignItems(VerticalAlign.Center)
    }
    .scrollable(ScrollDirection.Horizontal)
    .scrollBar(BarState.Off)
    .edgeEffect(EdgeEffect.Spring)
    .height(this.touchH)
    .layoutWeight(1)
    .opacity(this.hasDraft ? 0.62 : 1.0)
    .onAreaChange((_oldVal: Area, newVal: Area) => {
      this.onKeysStripBoundsChanged(areaToMorphRect(newVal));
    })
  }

  @Builder
  private buildDraftBox(): void {
    Row({ space: this.wideIdle ? 5 : 8 }) {
      Stack({ alignContent: Alignment.Start }) {
        if (!this.hasDraft) {
          Text(
            this.wideTakeover
              ? (this.isEn ? 'Draft text, wraps & scrolls…' : '草稿箱，超长自动换行可上下滑改…')
              : (this.wideIdle
                ? (this.isEn ? 'Draft' : '草稿箱')
                : (this.isEn ? 'Draft box (multi-line)…' : '草稿箱（支持多行编辑）…')),
          )
            .fontColor('#70EBEBF5')
            .fontSize(this.slim ? 11 : 12.5)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .hitTestBehavior(HitTestMode.None)
        }

        TextArea({ text: this.draftText, controller: this.draftController })
          .id(this.draftInputId)
          .width('100%')
          .constraintSize({
            minHeight: this.slim ? 22 : 26,
            maxHeight: this.wideIdle ? (this.slim ? 24 : 26) : (this.slim ? 54 : 92),
          })
          .padding({ left: 0, right: 0, top: 2, bottom: 2 })
          .backgroundColor('#00000000')
          .fontColor('#FFFFFFFF')
          .fontSize(this.slim ? 11.5 : 13)
          .lineHeight(this.slim ? 16 : 19)
          .caretColor('#FFF5F5F7')
          .maxLines(this.wideIdle ? 1 : (this.slim ? 3 : 4))
          .onChange((val: string) => {
            this.handleDraftChange(val);
          })
          .onFocus(() => {
            this.onDraftFocusChanged(true);
          })
          .onBlur(() => {
            this.onDraftFocusChanged(false);
          })
          .onClick(() => {
            this.onFocusDraftInput();
          })
          .onKeyPreIme((event: KeyEvent): boolean => {
            if (event.keyCode === KeyCode.KEYCODE_BACK) {
              if (event.type === KeyType.Down) {
                return true;
              }
              if (event.type === KeyType.Up) {
                this.onBackToCapsule();
                return true;
              }
            }
            return false;
          })
      }
      .layoutWeight(1)

      if (this.hasDraft) {
        Stack({ alignContent: Alignment.Center }) {
          Stack({ alignContent: Alignment.Center }) {
            Text('×')
              .fontColor('#C7FFFFFF')
              .fontSize(this.slim ? 11 : 12.5)
              .fontWeight(FontWeight.Medium)
          }
          .width(this.slim ? 18 : 20)
          .height(this.slim ? 18 : 20)
          .borderRadius(999)
          .backgroundColor('#24FFFFFF')
        }
        .width(this.slim ? 32 : 28)
        .height(this.slim ? 32 : 28)
        .accessibilityText(this.isEn ? 'Clear draft' : '清空草稿')
        .onClick(() => {
          this.onHaptic();
          this.onClearDraft();
        })
      }

      Stack({ alignContent: Alignment.Center }) {
        Stack({ alignContent: Alignment.Center }) {
          Text(this.isEn ? 'Send' : '发送')
            .fontColor(this.hasDraft ? '#FF141519' : '#73FFFFFF')
            .fontSize(this.slim ? 10.5 : 11.5)
            .fontWeight(FontWeight.Bold)
            .maxLines(1)
        }
        .height(this.slim ? 22 : 24)
        .borderRadius(999)
        .backgroundColor(this.hasDraft ? '#FFF5F5F7' : '#1FFFFFFF')
        .padding({ left: this.slim ? 7 : 9, right: this.slim ? 7 : 9 })
      }
      .height(this.slim ? 32 : 28)
      .constraintSize({ minWidth: this.slim ? 42 : 44 })
      .accessibilityText(this.isEn ? 'Send text' : '发送')
      .onClick(() => {
        if (this.hasDraft) {
          this.onHaptic();
          const txt: string = this.cleanDraft;
          this.onSendDraft(txt, false);
          this.onDraftTextChange(MORPH_DRAFT_SENTINEL);
        }
      })
    }
    .constraintSize({ minHeight: 32 })
    .borderRadius(this.wideIdle ? 999 : (this.wideTakeover ? 18 : 16))
    .clip(true)
    .backgroundColor(
      this.wideIdle && this.hasDraft
        ? '#26FFFFFF'
        : (this.imeMode === MorphImeMode.Draft ? '#21FFFFFF' : '#17FFFFFF'),
    )
    .border({
      width: 0.5,
      color: this.wideIdle && this.hasDraft
        ? '#52FFFFFF'
        : (this.imeMode === MorphImeMode.Draft ? '#5CFFFFFF' : '#24FFFFFF'),
      radius: this.wideIdle ? 999 : (this.wideTakeover ? 18 : 16),
    })
    .padding({
      left: this.slim ? 9 : 11,
      right: this.slim ? 3 : 4,
      top: !this.wideIdle && this.hasDraft && this.draftLineCount > 1 ? (this.slim ? 2 : 3) : 0,
      bottom: !this.wideIdle && this.hasDraft && this.draftLineCount > 1 ? (this.slim ? 2 : 3) : 0,
    })
    .alignItems(!this.wideIdle && this.hasDraft && this.draftLineCount > 1 ? VerticalAlign.Bottom : VerticalAlign.Center)
    .onClick(() => {
      this.onFocusDraftInput();
    })
    .onAreaChange((_oldVal: Area, newVal: Area) => {
      this.onDraftBoxBoundsChanged(areaToMorphRect(newVal));
    })
  }

  @Builder
  private buildDirectImeBtn(): void {
    Row({ space: this.slim ? 3 : 3.5 }) {
      Text('Aa')
        .fontColor(this.imeMode === MorphImeMode.Direct ? '#FF141519' : '#E6FFFFFF')
        .fontSize(this.slim ? 11 : 12)
        .fontWeight(FontWeight.Bold)
        .maxLines(1)

      if (this.isWide) {
        Text(this.isEn ? 'IME' : '输入法')
          .fontColor(this.imeMode === MorphImeMode.Direct ? '#FF141519' : '#E6FFFFFF')
          .fontSize(this.slim ? 10.5 : 11.5)
          .fontWeight(FontWeight.Medium)
          .maxLines(1)
      }
    }
    .height(this.pillH)
    .constraintSize({ minWidth: this.slim ? 28 : 34 })
    .borderRadius(999)
    .clip(true)
    .backgroundColor(this.imeMode === MorphImeMode.Direct ? '#FFF5F5F7' : '#1CFFFFFF')
    .padding({ left: this.slim ? 7.5 : 9, right: this.slim ? 7.5 : 9 })
    .alignItems(VerticalAlign.Center)
    .justifyContent(FlexAlign.Center)
    .scale({ x: this.directBtnPressed ? 0.92 : 1.0, y: this.directBtnPressed ? 0.92 : 1.0 })
    .accessibilityText(
      this.imeMode === MorphImeMode.Direct
        ? (this.isEn ? 'Hide system IME' : '关闭系统输入法')
        : (this.isEn ? 'Direct system IME' : '直输模式'),
    )
    .onTouch((event: TouchEvent) => {
      if (event.type === TouchType.Down) {
        this.animatePress((v: boolean) => { this.directBtnPressed = v; }, true);
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.animatePress((v: boolean) => { this.directBtnPressed = v; }, false);
      }
    })
    .onClick(() => {
      this.onHaptic();
      this.onToggleDirectIme();
    })
  }

  @Builder
  private buildPcBtn(): void {
    Row({ space: this.slim ? 3 : 3.5 }) {
      SymbolGlyph(RcSymbols.KEYBOARD)
        .fontSize(this.slim ? 13 : 15)
        .fontColor([this.pcKeyboardOpen ? '#FF141519' : '#E6FFFFFF'])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)

      if (this.isWide) {
        Text(this.isEn ? 'PC' : '全键盘')
          .fontColor(this.pcKeyboardOpen ? '#FF141519' : '#E6FFFFFF')
          .fontSize(this.slim ? 10.5 : 11.5)
          .fontWeight(FontWeight.Medium)
          .maxLines(1)
      }
    }
    .height(this.pillH)
    .constraintSize({ minWidth: this.pillH })
    .borderRadius(999)
    .clip(true)
    .backgroundColor(this.pcKeyboardOpen ? '#FFF5F5F7' : '#1CFFFFFF')
    .padding({
      left: this.isWide ? (this.slim ? 7.5 : 9.5) : 7,
      right: this.isWide ? (this.slim ? 7.5 : 9.5) : 7,
    })
    .alignItems(VerticalAlign.Center)
    .justifyContent(FlexAlign.Center)
    .scale({ x: this.pcBtnPressed ? 0.92 : 1.0, y: this.pcBtnPressed ? 0.92 : 1.0 })
    .accessibilityText(this.isEn ? 'Full PC keyboard' : '电脑全键盘')
    .onTouch((event: TouchEvent) => {
      if (event.type === TouchType.Down) {
        this.animatePress((v: boolean) => { this.pcBtnPressed = v; }, true);
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.animatePress((v: boolean) => { this.pcBtnPressed = v; }, false);
      }
    })
    .onClick(() => {
      this.onHaptic();
      this.onTogglePcKeyboard();
    })
  }

  @Builder
  private buildRightGrabHandle(): void {
    Stack({ alignContent: Alignment.Center }) {
      Column({ space: this.slim ? 3 : 3.5 }) {
        ForEach([0, 1, 2], (_r: number) => {
          Row({ space: this.slim ? 3 : 3.5 }) {
            Circle({ width: this.slim ? 2.5 : 3, height: this.slim ? 2.5 : 3 })
              .fill(this.dragging ? '#E8F5F5F7' : '#78FFFFFF')
            Circle({ width: this.slim ? 2.5 : 3, height: this.slim ? 2.5 : 3 })
              .fill(this.dragging ? '#E8F5F5F7' : '#78FFFFFF')
          }
        }, (r: number) => `dot_row_${r}`)
      }
      .alignItems(HorizontalAlign.Center)
    }
    .width(this.slim ? 32 : 26)
    .height(this.slim ? 36 : 32)
    .borderRadius(999)
    .backgroundColor(this.dragging ? '#28FFFFFF' : '#00000000')
    .accessibilityText(this.isEn ? 'Drag keyboard bar' : '拖动键盘栏')
  }

  build() {
    Column() {
      if (this.isWide) {
        // Single Row keeps TextArea mounted in the exact same tree slot across wideIdle <-> wideTakeover.
        Row({ space: this.slim ? 4 : (this.wideTakeover ? 6 : 5) }) {
          this.buildLeftBtn()

          if (!this.wideTakeover) {
            this.buildShortcutStrip()

            Column()
              .width(0.5)
              .height(this.slim ? 16 : 20)
              .backgroundColor('#29FFFFFF')
          }

          Column() {
            this.buildDraftBox()
          }
          .layoutWeight(this.wideTakeover ? 1 : 0)
          .constraintSize(
            this.wideTakeover
              ? {}
              : { minWidth: this.slim ? 92 : 110, maxWidth: this.slim ? 172 : 230 },
          )

          this.buildDirectImeBtn()

          if (!this.wideTakeover) {
            this.buildPcBtn()
          }

          this.buildRightGrabHandle()
        }
        .width('100%')
        .alignItems(VerticalAlign.Center)
        .padding({
          left: this.slim ? 5 : 6,
          right: this.slim ? 5 : 6,
          top: this.slim ? 2 : 4,
          bottom: this.slim ? 2 : 4,
        })
      } else {
        // Portrait (narrow): compact 2 rows with [⋮⋮] on Row 1 far-right and full-width Draft Box on Row 2
        Column({ space: 5 }) {
          Row({ space: 5 }) {
            this.buildLeftBtn()
            this.buildShortcutStrip()
            this.buildDirectImeBtn()
            this.buildPcBtn()
            this.buildRightGrabHandle()
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)

          Column() {
            this.buildDraftBox()
          }
          .width('100%')
        }
        .width('100%')
        .padding({ left: 6, right: 6, top: 6, bottom: 6 })
      }
    }
    .width('100%')
    .constraintSize(this.resolvedMaxWidth !== undefined ? { maxWidth: this.resolvedMaxWidth } : {})
    .borderRadius(this.barRadius)
    .clip(true)
    .backgroundColor('#EB14151A')
    .border({
      width: this.dragging ? 1.25 : 0.75,
      color: this.dragging ? '#75FFFFFF' : '#38FFFFFF',
      radius: this.barRadius,
    })
    .shadow({
      radius: this.dragging ? 16 : 10,
      color: '#66000000',
      offsetX: 0,
      offsetY: 4,
    })
    .onAreaChange((_oldVal: Area, newVal: Area) => {
      this.onGrabBoundsChanged(areaToMorphRect(newVal));
    })
  }
}

/**
 * Embedded inside the `…` Control Center (`ControlCenterPage.KeyboardShortcuts`),
 * 1:1 V2 port of Android `MorphShortcutCustomizerContent`.
 */
@ComponentV2
export struct MorphShortcutCustomizerContent {
  @Param order: ReadonlyArray<string> = [];
  @Param customKeys: ReadonlyArray<MorphShortcutDef> = [];
  @Param widthPct: number = DEFAULT_MORPH_WIDTH_PCT;
  @Param macHost: boolean = false;

  @Event onAddCustomKey: (def: MorphShortcutDef) => void = () => {};
  @Event onDeleteCustomKey: (id: string) => void = () => {};
  @Event onWidthPctChange: (pct: number) => void = () => {};
  @Event onBack: () => void = () => {};
  @Event onOrderChange: (nextOrder: string[]) => void = () => {};
  @Event onResetDefault: () => void = () => {};
  @Event onShowToast: (message: string) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private draggingId: string | null = null;
  @Local private overId: string | null = null;
  @Local private customBuilderOpen: boolean = false;
  @Local private customMods: number[] = [Scan.WIN];
  @Local private customKeyIndex: number = 12; // 'M'
  @Local private customNameDraft: string = '';

  private env: WindowEnvStore = windowEnv;
  private readonly chipBounds: Map<string, MorphRect> = new Map<string, MorphRect>();
  private holdTimer: number = -1;

  aboutToAppear(): void {
    this.resetBuilderDefaults();
  }

  aboutToDisappear(): void {
    this.clearHoldTimer();
  }

  @Monitor('macHost')
  onHostTypeChanged(): void {
    this.resetBuilderDefaults();
  }

  @Monitor('order')
  onOrderPruned(): void {
    const valid: Set<string> = new Set<string>(this.order);
    const stale: string[] = [];
    this.chipBounds.forEach((_rect: MorphRect, id: string) => {
      if (!valid.has(id)) {
        stale.push(id);
      }
    });
    for (let i = 0; i < stale.length; i++) {
      this.chipBounds.delete(stale[i]);
    }
  }

  private resetBuilderDefaults(): void {
    this.customMods = [this.macHost ? MacScan.COMMAND : Scan.WIN];
    const choices: ReadonlyArray<CustomKeyChoice> = this.keyChoices;
    let idx: number = 0;
    for (let i = 0; i < choices.length; i++) {
      if (choices[i].label === 'M') {
        idx = i;
        break;
      }
    }
    this.customKeyIndex = idx;
  }

  private clearHoldTimer(): void {
    if (this.holdTimer !== -1) {
      clearTimeout(this.holdTimer);
      this.holdTimer = -1;
    }
  }

  @Computed
  get isEn(): boolean {
    return stringsFor(this.env.effectiveLang).isEn;
  }

  @Computed
  get clampedWidthPct(): number {
    return clampMorphWidthPct(this.widthPct);
  }

  @Computed
  get allKeys(): MorphShortcutDef[] {
    const base: ReadonlyArray<MorphShortcutDef> = this.macHost ? MAC_MORPH_KEYS : ALL_MORPH_KEYS;
    return base.slice().concat(this.customKeys);
  }

  @Computed
  get keyMap(): Map<string, MorphShortcutDef> {
    const map: Map<string, MorphShortcutDef> = new Map<string, MorphShortcutDef>();
    const all: MorphShortcutDef[] = this.allKeys;
    for (let i = 0; i < all.length; i++) {
      map.set(all[i].id, all[i]);
    }
    return map;
  }

  @Computed
  get enabledDefs(): MorphShortcutDef[] {
    const map = this.keyMap;
    const list: MorphShortcutDef[] = [];
    for (let i = 0; i < this.order.length; i++) {
      const def = map.get(this.order[i]);
      if (def !== undefined) {
        list.push(def);
      }
    }
    return list;
  }

  @Computed
  get poolKeys(): MorphShortcutDef[] {
    const enabledSet: Set<string> = new Set<string>(this.order);
    const list: MorphShortcutDef[] = [];
    const all: MorphShortcutDef[] = this.allKeys;
    for (let i = 0; i < all.length; i++) {
      if (!enabledSet.has(all[i].id)) {
        list.push(all[i]);
      }
    }
    return list;
  }

  @Computed
  get keyChoices(): CustomKeyChoice[] {
    return (this.macHost ? MAC_CUSTOM_KEY_CHOICES : CUSTOM_KEY_CHOICES).slice();
  }

  @Computed
  get modDefs(): MacModifierSymbol[] {
    return (this.macHost ? MAC_CUSTOM_MODIFIERS : WIN_CUSTOM_MODIFIERS).slice();
  }

  @Computed
  get selectedKeyChoice(): CustomKeyChoice {
    const choices = this.keyChoices;
    if (this.customKeyIndex >= 0 && this.customKeyIndex < choices.length) {
      return choices[this.customKeyIndex];
    }
    return choices[0];
  }

  @Computed
  get autoLabel(): string {
    const keyLabel: string = this.selectedKeyChoice.label;
    if (this.macHost) {
      return macComboLabel(this.customMods, keyLabel);
    }
    const labels: string[] = [];
    const defs = this.modDefs;
    for (let i = 0; i < defs.length; i++) {
      if (this.customMods.includes(defs[i].scan)) {
        labels.push(defs[i].symbol);
      }
    }
    labels.push(keyLabel);
    return labels.join('+');
  }

  private toggleCustomBuilder(): void {
    try {
      this.getUIContext().animateTo(MotionParams.popover(), () => {
        this.customBuilderOpen = !this.customBuilderOpen;
      });
    } catch {
      this.customBuilderOpen = !this.customBuilderOpen;
    }
  }

  private toggleCustomMod(scan: number): void {
    if (this.customMods.includes(scan)) {
      this.customMods = this.customMods.filter((m: number) => m !== scan);
    } else {
      this.customMods = this.customMods.concat([scan]);
    }
  }

  private handleEnabledChipTouch(id: string, event: TouchEvent): void {
    const touch = event.touches.length > 0 ? event.touches[0] : undefined;
    if (event.type === TouchType.Down) {
      this.clearHoldTimer();
      this.holdTimer = setTimeout(() => {
        this.holdTimer = -1;
        this.onHaptic();
        try {
          this.getUIContext().animateTo(MotionParams.liquidPress(true), () => {
            this.draggingId = id;
          });
        } catch {
          this.draggingId = id;
        }
      }, REORDER_HOLD_MS);
      return;
    }

    if (event.type === TouchType.Move) {
      if (this.draggingId !== id || touch === undefined) {
        return;
      }
      event.stopPropagation();
      const px: number = touch.windowX;
      const py: number = touch.windowY;
      let target: string | null = null;
      this.chipBounds.forEach((rect: MorphRect, key: string) => {
        if (key !== id && rectContains(rect, px, py)) {
          target = key;
        }
      });
      this.overId = target;
      if (target !== null) {
        const cur: string[] = this.order.slice();
        const from: number = cur.indexOf(id);
        const to: number = cur.indexOf(target);
        if (from >= 0 && to >= 0 && from !== to) {
          cur.splice(from, 1);
          cur.splice(to, 0, id);
          this.onOrderChange(cur);
        }
      }
      return;
    }

    if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      this.clearHoldTimer();
      if (this.draggingId === id) {
        try {
          this.getUIContext().animateTo(MotionParams.liquidPress(false), () => {
            this.draggingId = null;
            this.overId = null;
          });
        } catch {
          this.draggingId = null;
          this.overId = null;
        }
      }
    }
  }

  build() {
    Column({ space: 8 }) {
      // Header: ‹ 返回 | 自定义键盘快捷键 | [重置默认]
      Row({ space: 8 }) {
        Row({ space: 7 }) {
          Stack({ alignContent: Alignment.Center }) {
            Text(this.isEn ? '‹ Back' : '‹ 返回')
              .fontColor('#FFFFFFFF')
              .fontSize(11.5)
              .fontWeight(FontWeight.Medium)
          }
          .height(26)
          .borderRadius(999)
          .backgroundColor('#1AFFFFFF')
          .border({ width: 0.5, color: '#1AFFFFFF', radius: 999 })
          .padding({ left: 7, right: 10 })
          .onClick(() => {
            this.onHaptic();
            this.onBack();
          })

          Text(this.isEn ? 'Keyboard Shortcuts' : '自定义键盘快捷键')
            .fontColor('#FFFFFFFF')
            .fontSize(13.5)
            .fontWeight(FontWeight.Medium)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)
        }
        .layoutWeight(1)
        .alignItems(VerticalAlign.Center)

        Stack({ alignContent: Alignment.Center }) {
          Text(this.isEn ? 'Reset' : '重置默认')
            .fontColor('#FFFFFFFF')
            .fontSize(11)
            .fontWeight(FontWeight.Medium)
        }
        .height(26)
        .borderRadius(999)
        .backgroundColor('#1FFFFFFF')
        .border({ width: 0.5, color: '#24FFFFFF', radius: 999 })
        .padding({ left: 10, right: 10 })
        .onClick(() => {
          this.onHaptic();
          this.onResetDefault();
        })
      }
      .width('100%')
      .padding({ bottom: 4 })
      .alignItems(VerticalAlign.Center)

      Column()
        .width('100%')
        .height(0.5)
        .backgroundColor('#17FFFFFF')

      Text(
        this.isEn
          ? 'Live 1:1 preview above · drag slider to resize'
          : '上方半透明键盘条 1:1 实时预览 · 拖动滑条调横屏宽度',
      )
        .fontColor('#8FEBEBF5')
        .fontSize(10.5)
        .width('100%')

      // Landscape keyboard bar width slider (50%..100%) + presets
      Column({ space: 6 }) {
        Row() {
          Text(this.isEn ? 'Landscape Bar Width' : '横屏键盘条宽度')
            .fontColor('#E6FFFFFF')
            .fontSize(11.5)
            .fontWeight(FontWeight.Medium)
            .layoutWeight(1)

          Text(
            this.clampedWidthPct >= MAX_MORPH_WIDTH_PCT
              ? (this.isEn ? 'Full · 100%' : '满宽 · 100%')
              : `${this.clampedWidthPct}%`,
          )
            .fontColor('#FFF5F5F7')
            .fontSize(11)
            .fontWeight(FontWeight.Medium)
            .fontFamily('monospace')
        }
        .width('100%')
        .alignItems(VerticalAlign.Center)

        Slider({
          value: this.clampedWidthPct,
          min: MIN_MORPH_WIDTH_PCT,
          max: MAX_MORPH_WIDTH_PCT,
          step: 1,
          style: SliderStyle.OutSet,
        })
          .width('100%')
          .trackColor('#26FFFFFF')
          .selectedColor('#FFF5F5F7')
          .blockColor('#FFFFFFFF')
          .onChange((val: number) => {
            const nextPct: number = clampMorphWidthPct(Math.round(val));
            if (nextPct !== this.clampedWidthPct) {
              this.onWidthPctChange(nextPct);
            }
          })

        Row() {
          ForEach(WIDTH_PRESETS, (preset: WidthPresetItem) => {
            Stack({ alignContent: Alignment.Center }) {
              Text(this.isEn ? preset.labelEn : preset.labelZh)
                .fontColor(Math.abs(this.clampedWidthPct - preset.pct) <= 2 ? '#FF141519' : '#B8EBEBF5')
                .fontSize(10)
                .fontWeight(Math.abs(this.clampedWidthPct - preset.pct) <= 2 ? FontWeight.Medium : FontWeight.Normal)
            }
            .borderRadius(999)
            .backgroundColor(Math.abs(this.clampedWidthPct - preset.pct) <= 2 ? '#FFF5F5F7' : '#14FFFFFF')
            .border({
              width: 0.5,
              color: Math.abs(this.clampedWidthPct - preset.pct) <= 2 ? '#FFFFFFFF' : '#24FFFFFF',
              radius: 999,
            })
            .padding({ left: 9, right: 9, top: 3.5, bottom: 3.5 })
            .onClick(() => {
              this.onHaptic();
              this.onWidthPctChange(preset.pct);
            })
          }, (preset: WidthPresetItem) => `preset_${preset.pct}`)
        }
        .width('100%')
        .justifyContent(FlexAlign.SpaceBetween)
        .alignItems(VerticalAlign.Center)
      }
      .width('100%')
      .borderRadius(14)
      .backgroundColor('#0DFFFFFF')
      .border({ width: 0.5, color: '#29FFFFFF', radius: 14 })
      .padding({ left: 10, right: 10, top: 8, bottom: 8 })

      Text(
        this.isEn
          ? 'Enabled (hold & drag to reorder; saved automatically)'
          : '已启用（按住左右/上下拖动排顺序，松手即记住）',
      )
        .fontColor('#8FEBEBF5')
        .fontSize(11)
        .fontWeight(FontWeight.Medium)
        .width('100%')

      // Enabled shortcuts flow container
      Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) {
        ForEach(this.enabledDefs, (def: MorphShortcutDef, idx: number) => {
          Row({ space: 4 }) {
            Text(`${idx + 1}`)
              .fontColor(this.draggingId === def.id ? '#99141519' : '#8CFFFFFF')
              .fontSize(9.5)
              .fontFamily('monospace')

            if (def.id === 'bksp' || def.id === MAC_DELETE_ID) {
              MorphBackspaceIcon({
                tint: this.draggingId === def.id ? '#FF141519' : '#FFFFFFFF',
                iconWidth: 17,
                iconHeight: 12,
              })
            } else {
              Text(def.labelEn)
                .fontColor(this.draggingId === def.id ? '#FF141519' : '#FFFFFFFF')
                .fontSize(11.5)
                .fontWeight(FontWeight.Medium)
                .maxLines(1)
            }

            Stack({ alignContent: Alignment.Center }) {
              Text('×')
                .fontColor('#D9FFFFFF')
                .fontSize(11)
            }
            .width(18)
            .height(18)
            .borderRadius(999)
            .backgroundColor('#24FFFFFF')
            .onClick(() => {
              this.onHaptic();
              if (this.order.length <= 1) {
                this.onShowToast(this.isEn ? 'Keep at least 1 shortcut' : '至少保留 1 个快捷键');
              } else {
                this.onOrderChange(this.order.filter((item: string) => item !== def.id));
              }
            })
          }
          .height(30)
          .borderRadius(999)
          .backgroundColor(this.draggingId === def.id ? '#FFF5F5F7' : '#21FFFFFF')
          .border({
            width: this.overId === def.id ? 1.5 : 0.5,
            color: this.overId === def.id
              ? '#B3FFFFFF'
              : (this.draggingId === def.id ? '#FFFFFFFF' : '#33FFFFFF'),
            radius: 999,
          })
          .padding({ left: 8, right: 5 })
          .margin({ right: 6, bottom: 6 })
          .scale({
            x: this.draggingId === def.id ? 1.08 : 1.0,
            y: this.draggingId === def.id ? 1.08 : 1.0,
          })
          .alignItems(VerticalAlign.Center)
          .onAreaChange((_oldVal: Area, newVal: Area) => {
            this.chipBounds.set(def.id, areaToMorphRect(newVal));
          })
          .onTouch((event: TouchEvent) => {
            this.handleEnabledChipTouch(def.id, event);
          })
        }, (def: MorphShortcutDef) => def.id)
      }
      .width('100%')
      .borderRadius(14)
      .backgroundColor('#0DFFFFFF')
      .border({ width: 0.5, color: '#29FFFFFF', radius: 14 })
      .padding({ left: 8, right: 2, top: 8, bottom: 2 })

      // Available keys header + Custom builder toggle
      Row() {
        Text(
          this.isEn
            ? `Available keys (tap to add · ${this.poolKeys.length})`
            : `可添加按键（点按加入 · 共 ${this.poolKeys.length} 个）`,
        )
          .fontColor('#8FEBEBF5')
          .fontSize(11)
          .fontWeight(FontWeight.Medium)
          .layoutWeight(1)

        Stack({ alignContent: Alignment.Center }) {
          Text(
            this.customBuilderOpen
              ? (this.isEn ? 'Close' : '收起')
              : (this.isEn ? '＋ Custom' : '＋ 自定义'),
          )
            .fontColor(this.customBuilderOpen ? '#FF141519' : '#FFFFFFFF')
            .fontSize(10.5)
            .fontWeight(FontWeight.Medium)
        }
        .height(24)
        .borderRadius(999)
        .backgroundColor(this.customBuilderOpen ? '#FFF5F5F7' : '#21FFFFFF')
        .border({
          width: 0.5,
          color: this.customBuilderOpen ? '#FFFFFFFF' : '#36FFFFFF',
          radius: 999,
        })
        .padding({ left: 9, right: 9 })
        .onClick(() => {
          this.onHaptic();
          this.toggleCustomBuilder();
        })
      }
      .width('100%')
      .alignItems(VerticalAlign.Center)

      // Custom Shortcut Builder
      if (this.customBuilderOpen) {
        Column({ space: 8 }) {
          // Step 1: Modifiers
          Row({ space: 6 }) {
            ForEach(this.modDefs, (mod: MacModifierSymbol) => {
              Stack({ alignContent: Alignment.Center }) {
                Text(mod.symbol)
                  .fontColor(this.customMods.includes(mod.scan) ? '#FF141519' : '#D9FFFFFF')
                  .fontSize(11)
                  .fontWeight(FontWeight.Medium)
              }
              .layoutWeight(1)
              .height(28)
              .borderRadius(999)
              .backgroundColor(this.customMods.includes(mod.scan) ? '#FFF5F5F7' : '#1AFFFFFF')
              .border({
                width: 0.5,
                color: this.customMods.includes(mod.scan) ? '#FFFFFFFF' : '#2BFFFFFF',
                radius: 999,
              })
              .onClick(() => {
                this.onHaptic();
                this.toggleCustomMod(mod.scan);
              })
            }, (mod: MacModifierSymbol) => `mod_${mod.scan}`)
          }
          .width('100%')

          // Step 2: Key picker strip
          Scroll() {
            Row({ space: 5 }) {
              ForEach(this.keyChoices, (choice: CustomKeyChoice, idx: number) => {
                Stack({ alignContent: Alignment.Center }) {
                  Text(choice.label)
                    .fontColor(this.customKeyIndex === idx ? '#FF141519' : '#D9FFFFFF')
                    .fontSize(11)
                    .fontWeight(this.customKeyIndex === idx ? FontWeight.Medium : FontWeight.Normal)
                }
                .height(27)
                .borderRadius(999)
                .backgroundColor(this.customKeyIndex === idx ? '#FFF5F5F7' : '#14FFFFFF')
                .border({
                  width: 0.5,
                  color: this.customKeyIndex === idx ? '#FFFFFFFF' : '#26FFFFFF',
                  radius: 999,
                })
                .padding({ left: 9, right: 9 })
                .onClick(() => {
                  this.onHaptic();
                  this.customKeyIndex = idx;
                })
              }, (choice: CustomKeyChoice, idx: number) => `kc_${idx}_${choice.scan}`)
            }
          }
          .scrollable(ScrollDirection.Horizontal)
          .scrollBar(BarState.Off)
          .width('100%')

          // Step 3: Optional rename + Add button
          Row({ space: 6 }) {
            TextInput({
              text: this.customNameDraft,
              placeholder: this.isEn ? `${this.autoLabel} (optional rename)` : `${this.autoLabel}（可留空直接用）`,
            })
              .layoutWeight(1)
              .height(30)
              .borderRadius(10)
              .backgroundColor('#24000000')
              .border({ width: 0.5, color: '#33FFFFFF', radius: 10 })
              .padding({ left: 9, right: 9, top: 0, bottom: 0 })
              .fontColor('#FFFFFFFF')
              .placeholderColor('#80EBEBF5')
              .fontSize(11.5)
              .placeholderFont({ size: 11 })
              .caretColor('#FFFFFFFF')
              .maxLength(16)
              .onChange((val: string) => {
                this.customNameDraft = val;
              })

            Stack({ alignContent: Alignment.Center }) {
              Text(this.isEn ? 'Add' : '添加')
                .fontColor('#FF141519')
                .fontSize(11.5)
                .fontWeight(FontWeight.Medium)
            }
            .height(30)
            .borderRadius(999)
            .backgroundColor('#FFF5F5F7')
            .padding({ left: 13, right: 13 })
            .onClick(() => {
              this.onHaptic();
              const trimmed: string = this.customNameDraft.trim();
              const finalLabel: string = trimmed.length > 0 ? trimmed : this.autoLabel;
              const orderedMods: number[] = [];
              const defs = this.modDefs;
              for (let i = 0; i < defs.length; i++) {
                if (this.customMods.includes(defs[i].scan)) {
                  orderedMods.push(defs[i].scan);
                }
              }
              const created: MorphShortcutDef = makeMorphShortcut(
                `custom_${Date.now()}`,
                finalLabel,
                finalLabel,
                {
                  mods: orderedMods,
                  scan: this.selectedKeyChoice.scan,
                  isCustom: true,
                },
              );
              this.onAddCustomKey(created);
              this.customNameDraft = '';
              this.toggleCustomBuilder();
            })
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)
        }
        .width('100%')
        .borderRadius(14)
        .backgroundColor('#14FFFFFF')
        .border({ width: 0.6, color: '#33FFFFFF', radius: 14 })
        .padding(10)
      }

      // Pool of available keys (scrollable)
      Scroll() {
        Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) {
          ForEach(this.poolKeys, (def: MorphShortcutDef) => {
            Row({ space: 4 }) {
              if (def.id === 'bksp') {
                Text('＋')
                  .fontColor('#D6FFFFFF')
                  .fontSize(11.5)
                  .fontWeight(FontWeight.Medium)

                MorphBackspaceIcon({
                  tint: '#D6FFFFFF',
                  iconWidth: 16,
                  iconHeight: 11.5,
                })
              } else {
                Text(this.macHost ? `＋ ${macMorphPoolLabel(def, this.isEn)}` : `＋ ${def.labelEn}`)
                  .fontColor('#D6FFFFFF')
                  .fontSize(11.5)
                  .fontWeight(FontWeight.Medium)
                  .maxLines(1)
              }

              if (def.isCustom) {
                Stack({ alignContent: Alignment.Center }) {
                  Text('×')
                    .fontColor('#CCFFFFFF')
                    .fontSize(10)
                }
                .width(17)
                .height(17)
                .borderRadius(999)
                .backgroundColor('#24FFFFFF')
                .onClick(() => {
                  this.onHaptic();
                  this.onDeleteCustomKey(def.id);
                })
              }
            }
            .height(29)
            .borderRadius(999)
            .backgroundColor('#12FFFFFF')
            .border({ width: 0.5, color: '#29FFFFFF', radius: 999 })
            .padding({ left: 9, right: def.isCustom ? 5 : 9 })
            .margin({ right: 6, bottom: 6 })
            .alignItems(VerticalAlign.Center)
            .onClick(() => {
              this.onHaptic();
              if (!this.order.includes(def.id)) {
                this.onOrderChange(this.order.concat([def.id]));
              }
            })
          }, (def: MorphShortcutDef) => def.id)
        }
        .width('100%')
        .padding({ bottom: 4 })
      }
      .scrollable(ScrollDirection.Vertical)
      .scrollBar(BarState.Auto)
      .constraintSize({ maxHeight: 210 })
      .width('100%')
    }
    .width('100%')
  }
}
