import { preferences } from '@kit.ArkData';
import { pasteboard } from '@kit.BasicServicesKit';
import { remote } from '../core/Remote';
import { haptics, clipboardService } from '../core/Services';
import { getActiveAbilityContext } from '../entryability/EntryAbility';
import { autoImeController, ViewportRect } from '../input/TouchGestureEngine';
import { RcSymbols } from '../theme/DesignSystem';
import { MotionParams, SCALE_PRESS_PILL } from '../theme/Motion';
import { isEnglish } from '../theme/Strings';
import { MORPH_DRAFT_SENTINEL } from './DirectIme';

/** PC Set-1 scan codes matching Android RemoteKeyboard.kt & MacHostKeys.kt. */
export class ScanCodes {
  static readonly ESC: number = 0x01;
  static readonly BACKSPACE: number = 0x0E;
  static readonly TAB: number = 0x0F;
  static readonly ENTER: number = 0x1C;
  static readonly CTRL: number = 0x1D;
  static readonly SHIFT: number = 0x2A;
  static readonly SHIFT_R: number = 0x36;
  static readonly ALT: number = 0x38;
  static readonly SPACE: number = 0x39;
  static readonly CAPS_LOCK: number = 0x3A;
  static readonly WIN: number = 0xE05B;
  static readonly PRTSC: number = 0xE037;
  static readonly HOME: number = 0xE047;
  static readonly UP: number = 0xE048;
  static readonly PGUP: number = 0xE049;
  static readonly LEFT: number = 0xE04B;
  static readonly RIGHT: number = 0xE04D;
  static readonly END: number = 0xE04F;
  static readonly DOWN: number = 0xE050;
  static readonly PGDN: number = 0xE051;
  static readonly INS: number = 0xE052;
  static readonly DELETE: number = 0xE053;

  static fnKey(n: number): number {
    if (n >= 1 && n <= 10) {
      return 0x3A + n;
    }
    if (n === 11) {
      return 0x57;
    }
    return 0x58;
  }
}

export function charToScanCode(ch: string): number {
  if (ch.length === 0) {
    return 0;
  }
  const c = ch.charAt(0).toLowerCase();
  const row1 = 'qwertyuiop';
  const idx1 = row1.indexOf(c);
  if (idx1 >= 0) {
    return 0x10 + idx1;
  }
  const row2 = 'asdfghjkl';
  const idx2 = row2.indexOf(c);
  if (idx2 >= 0) {
    return 0x1E + idx2;
  }
  const row3 = 'zxcvbnm';
  const idx3 = row3.indexOf(c);
  if (idx3 >= 0) {
    return 0x2C + idx3;
  }
  const code = c.charCodeAt(0);
  if (code >= 49 && code <= 57) {
    return 0x02 + (code - 49);
  }
  switch (c) {
    case '0': return 0x0B;
    case '-': return 0x0C;
    case '=': return 0x0D;
    case '[': return 0x1A;
    case ']': return 0x1B;
    case ';': return 0x27;
    case '\'': return 0x28;
    case '`': return 0x29;
    case '\\': return 0x2B;
    case ',': return 0x33;
    case '.': return 0x34;
    case '/': return 0x35;
    case ' ': return ScanCodes.SPACE;
    case '\n': return ScanCodes.ENTER;
    case '\t': return ScanCodes.TAB;
    default: return 0;
  }
}

export type ModifierState = 'off' | 'armed' | 'locked';

const MODIFIER_LOCK_WINDOW_MS: number = 380;
const KEY_REPEAT_INITIAL_MS: number = 320;
const CHIP_MOVE_SLOP_VP: number = 8;

function repeatIntervalMs(step: number): number {
  return Math.max(55, 110 - step * 11);
}

/**
 * Hold-chord + one-shot Armed + double-tap Locked modifier state machine (1:1 Android parity).
 */
export class KeyBarModifierController {
  private readonly states: Map<number, ModifierState> = new Map<number, ModifierState>();
  private readonly pressedSet: Set<number> = new Set<number>();
  private readonly chordActiveSet: Set<number> = new Set<number>();
  private readonly wireDownSet: Set<number> = new Set<number>();
  private readonly downAtMap: Map<number, number> = new Map<number, number>();
  private readonly armedAtMap: Map<number, number> = new Map<number, number>();
  private isMacHost: boolean = false;
  private readonly listeners: Array<() => void> = [];

  constructor(onStateChanged?: () => void) {
    if (onStateChanged !== undefined) {
      this.listeners.push(onStateChanged);
    }
    this.states.set(ScanCodes.CTRL, 'off');
    this.states.set(ScanCodes.ALT, 'off');
    this.states.set(ScanCodes.SHIFT, 'off');
    this.states.set(ScanCodes.WIN, 'off');
  }

  addListener(listener: () => void): void {
    if (this.listeners.indexOf(listener) < 0) {
      this.listeners.push(listener);
    }
  }

  removeListener(listener: () => void): void {
    const idx = this.listeners.indexOf(listener);
    if (idx >= 0) {
      this.listeners.splice(idx, 1);
    }
  }

  private notifyStateChanged(): void {
    for (let i = 0; i < this.listeners.length; i++) {
      this.listeners[i]();
    }
  }

  setMacHost(mac: boolean): void {
    this.isMacHost = mac;
  }

  getState(scan: number): ModifierState {
    return this.states.get(scan) ?? 'off';
  }

  isPressed(scan: number): boolean {
    return this.pressedSet.has(scan);
  }

  hasActiveModifier(): boolean {
    if (this.pressedSet.size > 0) {
      return true;
    }
    let active = false;
    this.states.forEach((st: ModifierState) => {
      if (st !== 'off') {
        active = true;
      }
    });
    return active;
  }

  private isStartKey(scan: number): boolean {
    return scan === ScanCodes.WIN && !this.isMacHost;
  }

  private ensureWireDown(scan: number): void {
    if (!this.wireDownSet.has(scan)) {
      this.wireDownSet.add(scan);
      remote.sendKey(scan, true);
    }
  }

  private ensureWireUp(scan: number): void {
    if (this.wireDownSet.has(scan)) {
      this.wireDownSet.delete(scan);
      remote.sendKey(scan, false);
    }
  }

  private tapScan(scan: number): void {
    remote.sendKey(scan, true);
    remote.sendKey(scan, false);
  }

  onModifierDown(scan: number): void {
    autoImeController.invalidate();
    this.pressedSet.add(scan);
    this.chordActiveSet.delete(scan);
    this.downAtMap.set(scan, Date.now());
    this.notifyStateChanged();
  }

  onModifierUp(scan: number, canceled: boolean = false): void {
    const wasPressed = this.pressedSet.has(scan);
    this.pressedSet.delete(scan);
    const downAt = this.downAtMap.get(scan);
    this.downAtMap.delete(scan);

    if (this.chordActiveSet.has(scan)) {
      this.chordActiveSet.delete(scan);
      this.ensureWireUp(scan);
      this.armedAtMap.delete(scan);
      this.states.set(scan, 'off');
      this.notifyStateChanged();
      return;
    }

    if (!wasPressed || canceled) {
      this.notifyStateChanged();
      return;
    }

    const now = Date.now();
    const heldMs = downAt !== undefined ? Math.max(0, now - downAt) : 0;
    const isLongHold = heldMs >= MODIFIER_LOCK_WINDOW_MS;
    const prev = this.getState(scan);

    if (this.isStartKey(scan)) {
      if (prev === 'off') {
        if (!isLongHold) {
          this.tapScan(ScanCodes.WIN);
        }
      } else {
        if (prev === 'locked') {
          this.ensureWireUp(scan);
        }
        this.armedAtMap.delete(scan);
        this.states.set(scan, 'off');
      }
    } else {
      if (prev === 'off') {
        if (!isLongHold) {
          this.states.set(scan, 'armed');
          this.armedAtMap.set(scan, now);
        }
      } else if (prev === 'armed') {
        const lastArmed = this.armedAtMap.get(scan);
        this.armedAtMap.delete(scan);
        const withinWindow = !isLongHold && lastArmed !== undefined && now - lastArmed <= MODIFIER_LOCK_WINDOW_MS;
        if (withinWindow) {
          this.states.set(scan, 'locked');
          this.ensureWireDown(scan);
        } else {
          this.states.set(scan, 'off');
        }
      } else {
        this.ensureWireUp(scan);
        this.armedAtMap.delete(scan);
        this.states.set(scan, 'off');
      }
    }
    this.notifyStateChanged();
  }

  promoteHeldForChord(): void {
    this.pressedSet.forEach((scan: number) => {
      this.chordActiveSet.add(scan);
      if (this.getState(scan) !== 'locked') {
        this.states.set(scan, 'armed');
      }
      this.ensureWireDown(scan);
    });
  }

  fireKey(scan: number): void {
    autoImeController.invalidate();
    this.promoteHeldForChord();
    const armedToWrap: number[] = [];
    this.states.forEach((st: ModifierState, key: number) => {
      if (st === 'armed' && !this.wireDownSet.has(key)) {
        armedToWrap.push(key);
      }
    });
    for (let i = 0; i < armedToWrap.length; i++) {
      remote.sendKey(armedToWrap[i], true);
    }
    this.tapScan(scan);
    for (let i = armedToWrap.length - 1; i >= 0; i--) {
      remote.sendKey(armedToWrap[i], false);
    }
    this.clearUnheldArmed();
  }

  /** Fires a multi-key shortcut chord (e.g. [CTRL, C] or [CTRL, SHIFT, ESC]). */
  fireCombo(scans: number[]): void {
    if (scans.length === 0) {
      return;
    }
    if (scans.length === 1) {
      this.fireKey(scans[0]);
      return;
    }
    autoImeController.invalidate();
    this.promoteHeldForChord();
    for (let i = 0; i < scans.length - 1; i++) {
      remote.sendKey(scans[i], true);
    }
    this.tapScan(scans[scans.length - 1]);
    for (let i = scans.length - 2; i >= 0; i--) {
      remote.sendKey(scans[i], false);
    }
    this.clearUnheldArmed();
  }

  fireChordText(text: string): void {
    autoImeController.invalidate();
    this.promoteHeldForChord();
    const armedToWrap: number[] = [];
    this.states.forEach((st: ModifierState, key: number) => {
      if (st === 'armed' && !this.wireDownSet.has(key)) {
        armedToWrap.push(key);
      }
    });
    for (let i = 0; i < armedToWrap.length; i++) {
      remote.sendKey(armedToWrap[i], true);
    }
    for (let i = 0; i < text.length; i++) {
      const ch = text.charAt(i);
      const scan = charToScanCode(ch);
      if (scan !== 0) {
        this.tapScan(scan);
      } else {
        remote.sendText(ch);
      }
    }
    for (let i = armedToWrap.length - 1; i >= 0; i--) {
      remote.sendKey(armedToWrap[i], false);
    }
    this.clearUnheldArmed();
  }

  releaseArmed(): void {
    this.clearUnheldArmed();
  }

  releaseAll(): void {
    this.wireDownSet.forEach((scan: number) => {
      remote.sendKey(scan, false);
    });
    this.wireDownSet.clear();
    this.pressedSet.clear();
    this.chordActiveSet.clear();
    this.downAtMap.clear();
    this.armedAtMap.clear();
    this.states.set(ScanCodes.CTRL, 'off');
    this.states.set(ScanCodes.ALT, 'off');
    this.states.set(ScanCodes.SHIFT, 'off');
    this.states.set(ScanCodes.WIN, 'off');
    this.notifyStateChanged();
  }

  private clearUnheldArmed(): void {
    let changed = false;
    this.states.forEach((st: ModifierState, key: number) => {
      if (st === 'armed' && !this.chordActiveSet.has(key) && !this.wireDownSet.has(key)) {
        this.armedAtMap.delete(key);
        this.states.set(key, 'off');
        changed = true;
      }
    });
    if (changed) {
      this.notifyStateChanged();
    }
  }
}

export type MorphShortcutKind = 'key' | 'combo' | 'modifier' | 'backspace' | 'enter';

export interface MorphShortcutDef {
  id: string;
  labelZh: string;
  labelEn: string;
  scans: number[];
  kind: MorphShortcutKind;
  repeatable: boolean;
  danger: boolean;
  custom?: boolean;
}

function mkKey(
  id: string,
  labelZh: string,
  labelEn: string,
  scans: number[],
  kind: MorphShortcutKind = 'combo',
  repeatable: boolean = false,
  danger: boolean = false
): MorphShortcutDef {
  return {
    id: id,
    labelZh: labelZh,
    labelEn: labelEn,
    scans: scans,
    kind: kind,
    repeatable: repeatable,
    danger: danger,
  };
}

export const DEFAULT_PC_ORDER: string[] = [
  'copy',
  'paste',
  'enter',
  'bksp',
  'all',
  'del',
  'undo',
];

export const DEFAULT_MAC_ORDER: string[] = [
  'mac_copy',
  'mac_paste',
  'mac_return',
  'mac_delete',
  'mac_all',
  'mac_fwd_delete',
  'mac_undo',
];

/** Complete 57 built-in Windows/Linux shortcut catalog matching Android `ALL_MORPH_KEYS`. */
export const ALL_MORPH_KEYS: MorphShortcutDef[] = [
  mkKey('copy', '复制', 'Copy', [ScanCodes.CTRL, charToScanCode('c')]),
  mkKey('paste', '粘贴', 'Paste', [ScanCodes.CTRL, charToScanCode('v')]),
  mkKey('enter', '回车', 'Enter', [ScanCodes.ENTER], 'enter', false, false),
  mkKey('bksp', '退格', 'Bksp', [ScanCodes.BACKSPACE], 'backspace', true, false),
  mkKey('all', '全选', 'All', [ScanCodes.CTRL, charToScanCode('a')]),
  mkKey('del', 'Del', 'Del', [ScanCodes.DELETE], 'key', true, false),
  mkKey('undo', '撤销', 'Undo', [ScanCodes.CTRL, charToScanCode('z')]),
  mkKey('redo', '重做', 'Redo', [ScanCodes.CTRL, charToScanCode('y')]),
  mkKey('cut', '剪切', 'Cut', [ScanCodes.CTRL, charToScanCode('x')]),
  mkKey('save', '保存', 'Save', [ScanCodes.CTRL, charToScanCode('s')]),
  mkKey('find', '查找', 'Find', [ScanCodes.CTRL, charToScanCode('f')]),
  mkKey('new_tab', '新标签', 'New Tab', [ScanCodes.CTRL, charToScanCode('t')]),
  mkKey('close_tab', '关标签', 'Close Tab', [ScanCodes.CTRL, charToScanCode('w')]),
  mkKey('reopen_tab', '恢复页', 'Reopen', [ScanCodes.CTRL, ScanCodes.SHIFT, charToScanCode('t')]),
  mkKey('refresh', '刷新', 'Refresh', [ScanCodes.fnKey(5)], 'key', false, false),
  mkKey('esc', 'Esc', 'Esc', [ScanCodes.ESC], 'key', false, false),
  mkKey('tab', 'Tab', 'Tab', [ScanCodes.TAB], 'key', false, false),
  mkKey('shift_tab', '⇧Tab', '⇧Tab', [ScanCodes.SHIFT, ScanCodes.TAB]),
  mkKey('space', '空格', 'Space', [ScanCodes.SPACE], 'key', true, false),
  mkKey('ctrl', 'Ctrl', 'Ctrl', [ScanCodes.CTRL], 'modifier', false, false),
  mkKey('alt', 'Alt', 'Alt', [ScanCodes.ALT], 'modifier', false, false),
  mkKey('shift', 'Shift', 'Shift', [ScanCodes.SHIFT], 'modifier', false, false),
  mkKey('win', 'Win', 'Win', [ScanCodes.WIN], 'modifier', false, false),
  mkKey('alt_tab', '切窗口', 'Alt+Tab', [ScanCodes.ALT, ScanCodes.TAB]),
  mkKey('alt_f4', '关窗口', 'Alt+F4', [ScanCodes.ALT, ScanCodes.fnKey(4)], 'combo', false, true),
  mkKey('win_d', '桌面', 'Desktop', [ScanCodes.WIN, charToScanCode('d')]),
  mkKey('win_e', '文件', 'Explorer', [ScanCodes.WIN, charToScanCode('e')]),
  mkKey('win_r', '运行', 'Run', [ScanCodes.WIN, charToScanCode('r')]),
  mkKey('win_l', '锁屏', 'Lock', [ScanCodes.WIN, charToScanCode('l')], 'combo', false, true),
  mkKey('win_tab', '任务视图', 'Task View', [ScanCodes.WIN, ScanCodes.TAB]),
  mkKey('win_v', '剪贴板', 'Clip Hist', [ScanCodes.WIN, charToScanCode('v')]),
  mkKey('win_s', '搜索', 'Search', [ScanCodes.WIN, charToScanCode('s')]),
  mkKey('win_shift_s', '截图', 'Snip', [ScanCodes.WIN, ScanCodes.SHIFT, charToScanCode('s')]),
  mkKey('task_mgr', '任务管理', 'Task Mgr', [ScanCodes.CTRL, ScanCodes.SHIFT, ScanCodes.ESC]),
  mkKey('cad', 'Ctrl+Alt+Del', 'Ctrl+Alt+Del', [ScanCodes.CTRL, ScanCodes.ALT, ScanCodes.DELETE], 'combo', false, true),
  mkKey('ctrl_c_int', '中断 ^C', 'Break ^C', [ScanCodes.CTRL, charToScanCode('c')], 'combo', false, true),
  mkKey('ctrl_d', 'EOF ^D', 'EOF ^D', [ScanCodes.CTRL, charToScanCode('d')]),
  mkKey('left', '←', '←', [ScanCodes.LEFT], 'key', true, false),
  mkKey('up', '↑', '↑', [ScanCodes.UP], 'key', true, false),
  mkKey('down', '↓', '↓', [ScanCodes.DOWN], 'key', true, false),
  mkKey('right', '→', '→', [ScanCodes.RIGHT], 'key', true, false),
  mkKey('home', 'Home', 'Home', [ScanCodes.HOME], 'key', false, false),
  mkKey('end', 'End', 'End', [ScanCodes.END], 'key', false, false),
  mkKey('pgup', 'PgUp', 'PgUp', [ScanCodes.PGUP], 'key', true, false),
  mkKey('pgdn', 'PgDn', 'PgDn', [ScanCodes.PGDN], 'key', true, false),
  mkKey('ins', 'Ins', 'Ins', [ScanCodes.INS], 'key', false, false),
  mkKey('prtsc', 'PrtSc', 'PrtSc', [ScanCodes.PRTSC], 'key', false, false),
  mkKey('f1', 'F1', 'F1', [ScanCodes.fnKey(1)], 'key', false, false),
  mkKey('f2', 'F2', 'F2', [ScanCodes.fnKey(2)], 'key', false, false),
  mkKey('f3', 'F3', 'F3', [ScanCodes.fnKey(3)], 'key', false, false),
  mkKey('f4', 'F4', 'F4', [ScanCodes.fnKey(4)], 'key', false, false),
  mkKey('f6', 'F6', 'F6', [ScanCodes.fnKey(6)], 'key', false, false),
  mkKey('f7', 'F7', 'F7', [ScanCodes.fnKey(7)], 'key', false, false),
  mkKey('f8', 'F8', 'F8', [ScanCodes.fnKey(8)], 'key', false, false),
  mkKey('f9', 'F9', 'F9', [ScanCodes.fnKey(9)], 'key', false, false),
  mkKey('f10', 'F10', 'F10', [ScanCodes.fnKey(10)], 'key', false, false),
  mkKey('f11', 'F11', 'F11', [ScanCodes.fnKey(11)], 'key', false, false),
  mkKey('f12', 'F12', 'F12', [ScanCodes.fnKey(12)], 'key', false, false),
];

/** Complete 56 built-in macOS host shortcut catalog matching Android `MAC_MORPH_KEYS`. */
export const MAC_MORPH_KEYS: MorphShortcutDef[] = [
  mkKey('mac_copy', '复制', 'Copy', [ScanCodes.CTRL, charToScanCode('c')]),
  mkKey('mac_paste', '粘贴', 'Paste', [ScanCodes.CTRL, charToScanCode('v')]),
  mkKey('mac_return', '回车', 'Return', [ScanCodes.ENTER], 'enter', false, false),
  mkKey('mac_delete', '退格', 'Delete', [ScanCodes.BACKSPACE], 'backspace', true, false),
  mkKey('mac_all', '全选', 'All', [ScanCodes.CTRL, charToScanCode('a')]),
  mkKey('mac_fwd_delete', 'Del', 'Fwd Del', [ScanCodes.DELETE], 'key', true, false),
  mkKey('mac_undo', '撤销', 'Undo', [ScanCodes.CTRL, charToScanCode('z')]),
  mkKey('mac_redo', '重做', 'Redo', [ScanCodes.CTRL, ScanCodes.SHIFT, charToScanCode('z')]),
  mkKey('mac_cut', '剪切', 'Cut', [ScanCodes.CTRL, charToScanCode('x')]),
  mkKey('mac_save', '保存', 'Save', [ScanCodes.CTRL, charToScanCode('s')]),
  mkKey('mac_find', '查找', 'Find', [ScanCodes.CTRL, charToScanCode('f')]),
  mkKey('mac_new_tab', '新标签', 'New Tab', [ScanCodes.CTRL, charToScanCode('t')]),
  mkKey('mac_close_tab', '关标签', 'Close Tab', [ScanCodes.CTRL, charToScanCode('w')]),
  mkKey('mac_quit', '退出 ⌘Q', 'Quit ⌘Q', [ScanCodes.CTRL, charToScanCode('q')], 'combo', false, true),
  mkKey('mac_hide', '隐藏 ⌘H', 'Hide ⌘H', [ScanCodes.CTRL, charToScanCode('h')]),
  mkKey('mac_min', '最小化', 'Minimize', [ScanCodes.CTRL, charToScanCode('m')]),
  mkKey('mac_spotlight', '聚焦 ⌘␣', 'Spotlight', [ScanCodes.CTRL, ScanCodes.SPACE]),
  mkKey('mac_app_switch', '切应用', '⌘Tab', [ScanCodes.CTRL, ScanCodes.TAB]),
  mkKey('mac_win_switch', '切窗口', '⌘`', [ScanCodes.CTRL, charToScanCode('`')]),
  mkKey('mac_refresh', '刷新 ⌘R', 'Reload', [ScanCodes.CTRL, charToScanCode('r')]),
  mkKey('mac_screenshot', '截图', 'Screen', [ScanCodes.CTRL, ScanCodes.SHIFT, charToScanCode('4')]),
  mkKey('mac_force_quit', '强制退出', 'Force Quit', [ScanCodes.CTRL, ScanCodes.ALT, ScanCodes.ESC], 'combo', false, true),
  mkKey('mac_lock', '锁屏', 'Lock', [ScanCodes.WIN, ScanCodes.CTRL, charToScanCode('q')], 'combo', false, true),
  mkKey('mac_esc', 'Esc', 'Esc', [ScanCodes.ESC], 'key', false, false),
  mkKey('mac_tab', 'Tab', 'Tab', [ScanCodes.TAB], 'key', false, false),
  mkKey('mac_shift_tab', '⇧Tab', '⇧Tab', [ScanCodes.SHIFT, ScanCodes.TAB]),
  mkKey('mac_space', '空格', 'Space', [ScanCodes.SPACE], 'key', true, false),
  mkKey('mac_cmd', '⌘', '⌘', [ScanCodes.CTRL], 'modifier', false, false),
  mkKey('mac_opt', '⌥', '⌥', [ScanCodes.ALT], 'modifier', false, false),
  mkKey('mac_ctrl', '⌃', '⌃', [ScanCodes.WIN], 'modifier', false, false),
  mkKey('mac_shift', '⇧', '⇧', [ScanCodes.SHIFT], 'modifier', false, false),
  mkKey('mac_line_start', '行首 ⌘←', '⌘←', [ScanCodes.CTRL, ScanCodes.LEFT]),
  mkKey('mac_line_end', '行尾 ⌘→', '⌘→', [ScanCodes.CTRL, ScanCodes.RIGHT]),
  mkKey('mac_doc_top', '顶部 ⌘↑', '⌘↑', [ScanCodes.CTRL, ScanCodes.UP]),
  mkKey('mac_doc_bottom', '底部 ⌘↓', '⌘↓', [ScanCodes.CTRL, ScanCodes.DOWN]),
  mkKey('mac_left', '←', '←', [ScanCodes.LEFT], 'key', true, false),
  mkKey('mac_up', '↑', '↑', [ScanCodes.UP], 'key', true, false),
  mkKey('mac_down', '↓', '↓', [ScanCodes.DOWN], 'key', true, false),
  mkKey('mac_right', '→', '→', [ScanCodes.RIGHT], 'key', true, false),
  mkKey('mac_home', 'Home', 'Home', [ScanCodes.HOME], 'key', false, false),
  mkKey('mac_end', 'End', 'End', [ScanCodes.END], 'key', false, false),
  mkKey('mac_pgup', 'PgUp', 'PgUp', [ScanCodes.PGUP], 'key', true, false),
  mkKey('mac_pgdn', 'PgDn', 'PgDn', [ScanCodes.PGDN], 'key', true, false),
  mkKey('mac_ctrl_c', '中断 ^C', 'Break ^C', [ScanCodes.WIN, charToScanCode('c')], 'combo', false, true),
  mkKey('mac_f1', 'F1', 'F1', [ScanCodes.fnKey(1)], 'key', false, false),
  mkKey('mac_f2', 'F2', 'F2', [ScanCodes.fnKey(2)], 'key', false, false),
  mkKey('mac_f3', 'F3', 'F3', [ScanCodes.fnKey(3)], 'key', false, false),
  mkKey('mac_f4', 'F4', 'F4', [ScanCodes.fnKey(4)], 'key', false, false),
  mkKey('mac_f5', 'F5', 'F5', [ScanCodes.fnKey(5)], 'key', false, false),
  mkKey('mac_f6', 'F6', 'F6', [ScanCodes.fnKey(6)], 'key', false, false),
  mkKey('mac_f7', 'F7', 'F7', [ScanCodes.fnKey(7)], 'key', false, false),
  mkKey('mac_f8', 'F8', 'F8', [ScanCodes.fnKey(8)], 'key', false, false),
  mkKey('mac_f9', 'F9', 'F9', [ScanCodes.fnKey(9)], 'key', false, false),
  mkKey('mac_f10', 'F10', 'F10', [ScanCodes.fnKey(10)], 'key', false, false),
  mkKey('mac_f11', 'F11', 'F11', [ScanCodes.fnKey(11)], 'key', false, false),
  mkKey('mac_f12', 'F12', 'F12', [ScanCodes.fnKey(12)], 'key', false, false),
];

interface PcKeyDef {
  id: string;
  label: string;
  scan: number;
  weight: number;
  isModifier: boolean;
  repeatable: boolean;
}

function pcK(
  id: string,
  label: string,
  scan: number,
  weight: number = 1.0,
  isModifier: boolean = false,
  repeatable: boolean = false
): PcKeyDef {
  return {
    id: id,
    label: label,
    scan: scan,
    weight: weight,
    isModifier: isModifier,
    repeatable: repeatable,
  };
}

const PC_ROW_0: PcKeyDef[] = [
  pcK('r0_esc', 'Esc', ScanCodes.ESC, 1.15),
  pcK('r0_f1', 'F1', ScanCodes.fnKey(1)),
  pcK('r0_f2', 'F2', ScanCodes.fnKey(2)),
  pcK('r0_f3', 'F3', ScanCodes.fnKey(3)),
  pcK('r0_f4', 'F4', ScanCodes.fnKey(4)),
  pcK('r0_f5', 'F5', ScanCodes.fnKey(5)),
  pcK('r0_f6', 'F6', ScanCodes.fnKey(6)),
  pcK('r0_f7', 'F7', ScanCodes.fnKey(7)),
  pcK('r0_f8', 'F8', ScanCodes.fnKey(8)),
  pcK('r0_f9', 'F9', ScanCodes.fnKey(9)),
  pcK('r0_f10', 'F10', ScanCodes.fnKey(10)),
  pcK('r0_f11', 'F11', ScanCodes.fnKey(11)),
  pcK('r0_f12', 'F12', ScanCodes.fnKey(12)),
  pcK('r0_del', 'Del', ScanCodes.DELETE, 1.2, false, true),
];

const PC_ROW_1: PcKeyDef[] = [
  pcK('r1_grv', '`', charToScanCode('`')),
  pcK('r1_1', '1', charToScanCode('1')),
  pcK('r1_2', '2', charToScanCode('2')),
  pcK('r1_3', '3', charToScanCode('3')),
  pcK('r1_4', '4', charToScanCode('4')),
  pcK('r1_5', '5', charToScanCode('5')),
  pcK('r1_6', '6', charToScanCode('6')),
  pcK('r1_7', '7', charToScanCode('7')),
  pcK('r1_8', '8', charToScanCode('8')),
  pcK('r1_9', '9', charToScanCode('9')),
  pcK('r1_0', '0', charToScanCode('0')),
  pcK('r1_min', '-', charToScanCode('-')),
  pcK('r1_eq', '=', charToScanCode('=')),
  pcK('r1_bksp', '⌫', ScanCodes.BACKSPACE, 1.6, false, true),
];

const PC_ROW_2: PcKeyDef[] = [
  pcK('r2_tab', 'Tab', ScanCodes.TAB, 1.4),
  pcK('r2_q', 'Q', charToScanCode('q')),
  pcK('r2_w', 'W', charToScanCode('w')),
  pcK('r2_e', 'E', charToScanCode('e')),
  pcK('r2_r', 'R', charToScanCode('r')),
  pcK('r2_t', 'T', charToScanCode('t')),
  pcK('r2_y', 'Y', charToScanCode('y')),
  pcK('r2_u', 'U', charToScanCode('u')),
  pcK('r2_i', 'I', charToScanCode('i')),
  pcK('r2_o', 'O', charToScanCode('o')),
  pcK('r2_p', 'P', charToScanCode('p')),
  pcK('r2_lb', '[', charToScanCode('[')),
  pcK('r2_rb', ']', charToScanCode(']')),
  pcK('r2_bs', '\\', charToScanCode('\\')),
];

const PC_ROW_3_WIN: PcKeyDef[] = [
  pcK('r3_caps', 'Caps', ScanCodes.CAPS_LOCK, 1.6),
  pcK('r3_a', 'A', charToScanCode('a')),
  pcK('r3_s', 'S', charToScanCode('s')),
  pcK('r3_d', 'D', charToScanCode('d')),
  pcK('r3_f', 'F', charToScanCode('f')),
  pcK('r3_g', 'G', charToScanCode('g')),
  pcK('r3_h', 'H', charToScanCode('h')),
  pcK('r3_j', 'J', charToScanCode('j')),
  pcK('r3_k', 'K', charToScanCode('k')),
  pcK('r3_l', 'L', charToScanCode('l')),
  pcK('r3_semi', ';', charToScanCode(';')),
  pcK('r3_apos', '\'', charToScanCode('\'')),
  pcK('r3_ent', 'Enter', ScanCodes.ENTER, 1.8),
];

const PC_ROW_3_MAC: PcKeyDef[] = [
  pcK('r3_caps', 'Caps', ScanCodes.CAPS_LOCK, 1.6),
  pcK('r3_a', 'A', charToScanCode('a')),
  pcK('r3_s', 'S', charToScanCode('s')),
  pcK('r3_d', 'D', charToScanCode('d')),
  pcK('r3_f', 'F', charToScanCode('f')),
  pcK('r3_g', 'G', charToScanCode('g')),
  pcK('r3_h', 'H', charToScanCode('h')),
  pcK('r3_j', 'J', charToScanCode('j')),
  pcK('r3_k', 'K', charToScanCode('k')),
  pcK('r3_l', 'L', charToScanCode('l')),
  pcK('r3_semi', ';', charToScanCode(';')),
  pcK('r3_apos', '\'', charToScanCode('\'')),
  pcK('r3_ent', 'Return', ScanCodes.ENTER, 1.8),
];

const PC_ROW_4: PcKeyDef[] = [
  pcK('r4_shl', 'Shift', ScanCodes.SHIFT, 2.1, true, false),
  pcK('r4_z', 'Z', charToScanCode('z')),
  pcK('r4_x', 'X', charToScanCode('x')),
  pcK('r4_c', 'C', charToScanCode('c')),
  pcK('r4_v', 'V', charToScanCode('v')),
  pcK('r4_b', 'B', charToScanCode('b')),
  pcK('r4_n', 'N', charToScanCode('n')),
  pcK('r4_m', 'M', charToScanCode('m')),
  pcK('r4_com', ',', charToScanCode(',')),
  pcK('r4_dot', '.', charToScanCode('.')),
  pcK('r4_sl', '/', charToScanCode('/')),
  pcK('r4_up', '↑', ScanCodes.UP, 1.0, false, true),
  pcK('r4_shr', '⇧', ScanCodes.SHIFT, 1.2, true, false),
];

const PC_ROW_5_WIN: PcKeyDef[] = [
  pcK('r5_ctrl', 'Ctrl', ScanCodes.CTRL, 1.3, true, false),
  pcK('r5_win', 'Win', ScanCodes.WIN, 1.2, true, false),
  pcK('r5_alt', 'Alt', ScanCodes.ALT, 1.2, true, false),
  pcK('r5_spc', 'Space', ScanCodes.SPACE, 4.5, false, true),
  pcK('r5_altr', 'Alt', ScanCodes.ALT, 1.1, true, false),
  pcK('r5_left', '←', ScanCodes.LEFT, 1.0, false, true),
  pcK('r5_down', '↓', ScanCodes.DOWN, 1.0, false, true),
  pcK('r5_right', '→', ScanCodes.RIGHT, 1.0, false, true),
];

const PC_ROW_5_MAC: PcKeyDef[] = [
  pcK('r5_ctrl', '⌃', ScanCodes.WIN, 1.2, true, false),
  pcK('r5_opt', '⌥', ScanCodes.ALT, 1.2, true, false),
  pcK('r5_cmd', '⌘', ScanCodes.CTRL, 1.3, true, false),
  pcK('r5_spc', 'Space', ScanCodes.SPACE, 4.5, false, true),
  pcK('r5_cmdr', '⌘', ScanCodes.CTRL, 1.1, true, false),
  pcK('r5_left', '←', ScanCodes.LEFT, 1.0, false, true),
  pcK('r5_down', '↓', ScanCodes.DOWN, 1.0, false, true),
  pcK('r5_right', '→', ScanCodes.RIGHT, 1.0, false, true),
];

interface CustomKeyChoice {
  label: string;
  scan: number;
}

interface CustomModifierChoice {
  scan: number;
  label: string;
}

const PC_CUSTOM_MODIFIERS: CustomModifierChoice[] = [
  { scan: ScanCodes.CTRL, label: 'Ctrl' },
  { scan: ScanCodes.SHIFT, label: 'Shift' },
  { scan: ScanCodes.ALT, label: 'Alt' },
  { scan: ScanCodes.WIN, label: 'Win' },
];

const MAC_CUSTOM_MODIFIERS: CustomModifierChoice[] = [
  { scan: ScanCodes.CTRL, label: '⌘' },
  { scan: ScanCodes.SHIFT, label: '⇧' },
  { scan: ScanCodes.ALT, label: '⌥' },
  { scan: ScanCodes.WIN, label: '⌃' },
];

function buildCustomKeyChoices(): CustomKeyChoice[] {
  const list: CustomKeyChoice[] = [];
  const letters = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ';
  for (let i = 0; i < letters.length; i++) {
    const ch = letters.charAt(i);
    list.push({ label: ch, scan: charToScanCode(ch) });
  }
  const digits = '0123456789';
  for (let i = 0; i < digits.length; i++) {
    const ch = digits.charAt(i);
    list.push({ label: ch, scan: charToScanCode(ch) });
  }
  for (let n = 1; n <= 12; n++) {
    list.push({ label: `F${n}`, scan: ScanCodes.fnKey(n) });
  }
  list.push({ label: 'Tab', scan: ScanCodes.TAB });
  list.push({ label: 'Enter', scan: ScanCodes.ENTER });
  list.push({ label: 'Space', scan: ScanCodes.SPACE });
  list.push({ label: 'Esc', scan: ScanCodes.ESC });
  list.push({ label: 'Bksp', scan: ScanCodes.BACKSPACE });
  list.push({ label: 'DEL', scan: ScanCodes.DELETE });
  list.push({ label: '←', scan: ScanCodes.LEFT });
  list.push({ label: '↑', scan: ScanCodes.UP });
  list.push({ label: '↓', scan: ScanCodes.DOWN });
  list.push({ label: '→', scan: ScanCodes.RIGHT });
  list.push({ label: 'Home', scan: ScanCodes.HOME });
  list.push({ label: 'End', scan: ScanCodes.END });
  list.push({ label: 'PgUp', scan: ScanCodes.PGUP });
  list.push({ label: 'PgDn', scan: ScanCodes.PGDN });
  list.push({ label: 'PrtSc', scan: ScanCodes.PRTSC });
  list.push({ label: 'Ins', scan: ScanCodes.INS });
  const punct = '-=[]\\;\',./`';
  for (let i = 0; i < punct.length; i++) {
    const ch = punct.charAt(i);
    list.push({ label: ch, scan: charToScanCode(ch) });
  }
  return list;
}

const CUSTOM_KEY_CHOICES: CustomKeyChoice[] = buildCustomKeyChoices();

const KEYBAR_PREFS_STORE: string = 'rc_keybar_prefs';
const KEYBAR_PREFS_JSON_KEY: string = 'keybar_custom_v1';
const STORAGE_PC_ORDER: string = 'rcKeyBarPcOrder';
const STORAGE_MAC_ORDER: string = 'rcKeyBarMacOrder';
const STORAGE_WIDTH_PCT: string = 'rcKeyBarWidthPct';
const STORAGE_CUSTOM_KEYS: string = 'rcKeyBarCustomKeys';

interface KeyBarPersistedState {
  pcOrder: string[];
  macOrder: string[];
  widthPct: number;
  customKeys: MorphShortcutDef[];
}

function copyStringArray(src: string[]): string[] {
  const out: string[] = [];
  for (let i = 0; i < src.length; i++) {
    out.push(src[i]);
  }
  return out;
}

function copyShortcutArray(src: MorphShortcutDef[]): MorphShortcutDef[] {
  const out: MorphShortcutDef[] = [];
  for (let i = 0; i < src.length; i++) {
    out.push(src[i]);
  }
  return out;
}

function parsePersistedCustomKeys(raw: Object | undefined): MorphShortcutDef[] {
  if (!Array.isArray(raw)) {
    return [];
  }
  const arr = raw as Array<Object>;
  const out: MorphShortcutDef[] = [];
  for (let i = 0; i < arr.length; i++) {
    const item = arr[i];
    if (item === null || typeof item !== 'object' || Array.isArray(item)) {
      continue;
    }
    const rec = item as Record<string, Object>;
    const id = typeof rec['id'] === 'string' ? rec['id'] as string : '';
    const labelZh = typeof rec['labelZh'] === 'string' ? rec['labelZh'] as string : '';
    const labelEn = typeof rec['labelEn'] === 'string' ? rec['labelEn'] as string : labelZh;
    const rawScans = rec['scans'];
    if (!id.startsWith('custom_') || labelZh.length === 0 || !Array.isArray(rawScans)) {
      continue;
    }
    const scans: number[] = [];
    const scanArr = rawScans as Array<Object>;
    for (let j = 0; j < scanArr.length; j++) {
      if (typeof scanArr[j] === 'number' && Number.isFinite(scanArr[j] as number)) {
        scans.push(Math.round(scanArr[j] as number));
      }
    }
    if (scans.length === 0) {
      continue;
    }
    out.push({
      id: id,
      labelZh: labelZh,
      labelEn: labelEn,
      scans: scans,
      kind: scans.length > 1 ? 'combo' : 'key',
      repeatable: false,
      danger: false,
      custom: true,
    });
  }
  return out;
}

function parsePersistedOrder(
  raw: Object | undefined,
  builtIn: MorphShortcutDef[],
  customKeys: MorphShortcutDef[],
  fallback: string[]
): string[] {
  if (!Array.isArray(raw)) {
    return copyStringArray(fallback);
  }
  const validIds: Set<string> = new Set<string>();
  for (let i = 0; i < builtIn.length; i++) {
    validIds.add(builtIn[i].id);
  }
  for (let i = 0; i < customKeys.length; i++) {
    validIds.add(customKeys[i].id);
  }
  const arr = raw as Array<Object>;
  const out: string[] = [];
  for (let i = 0; i < arr.length; i++) {
    if (typeof arr[i] === 'string') {
      const id = arr[i] as string;
      if (validIds.has(id) && out.indexOf(id) < 0) {
        out.push(id);
      }
    }
  }
  return out.length > 0 ? out : copyStringArray(fallback);
}

class KeyBarCustomizationStore {
  private prefsHandle: preferences.Preferences | undefined = undefined;
  private diskHydrated: boolean = false;

  readCached(): KeyBarPersistedState {
    const storedPc = AppStorage.get<string[]>(STORAGE_PC_ORDER);
    const storedMac = AppStorage.get<string[]>(STORAGE_MAC_ORDER);
    const storedWidth = AppStorage.get<number>(STORAGE_WIDTH_PCT);
    const storedCustom = AppStorage.get<MorphShortcutDef[]>(STORAGE_CUSTOM_KEYS);
    return {
      pcOrder: storedPc !== undefined && storedPc.length > 0 ? copyStringArray(storedPc) : copyStringArray(DEFAULT_PC_ORDER),
      macOrder: storedMac !== undefined && storedMac.length > 0 ? copyStringArray(storedMac) : copyStringArray(DEFAULT_MAC_ORDER),
      widthPct: storedWidth !== undefined ? Math.max(50, Math.min(100, Math.round(storedWidth))) : 100,
      customKeys: storedCustom !== undefined ? copyShortcutArray(storedCustom) : [],
    };
  }

  writeCache(state: KeyBarPersistedState): void {
    AppStorage.setOrCreate<string[]>(STORAGE_PC_ORDER, copyStringArray(state.pcOrder));
    AppStorage.setOrCreate<string[]>(STORAGE_MAC_ORDER, copyStringArray(state.macOrder));
    AppStorage.setOrCreate<number>(STORAGE_WIDTH_PCT, Math.max(50, Math.min(100, Math.round(state.widthPct))));
    AppStorage.setOrCreate<MorphShortcutDef[]>(STORAGE_CUSTOM_KEYS, copyShortcutArray(state.customKeys));
  }

  async hydrateFromDisk(): Promise<KeyBarPersistedState | null> {
    if (this.diskHydrated) {
      return null;
    }
    const ctx = getActiveAbilityContext();
    if (!ctx) {
      return null;
    }
    try {
      const store = await preferences.getPreferences(ctx, KEYBAR_PREFS_STORE);
      this.prefsHandle = store;
      this.diskHydrated = true;
      const raw = await store.get(KEYBAR_PREFS_JSON_KEY, '');
      if (typeof raw !== 'string' || raw.length === 0) {
        return null;
      }
      const parsed = JSON.parse(raw) as Object;
      if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
        return null;
      }
      const rec = parsed as Record<string, Object>;
      const customKeys = parsePersistedCustomKeys(rec['customKeys']);
      const pcOrder = parsePersistedOrder(rec['pcOrder'], ALL_MORPH_KEYS, customKeys, DEFAULT_PC_ORDER);
      const macOrder = parsePersistedOrder(rec['macOrder'], MAC_MORPH_KEYS, customKeys, DEFAULT_MAC_ORDER);
      const widthRaw = typeof rec['widthPct'] === 'number' && Number.isFinite(rec['widthPct'] as number)
        ? Math.round(rec['widthPct'] as number)
        : 100;
      const state: KeyBarPersistedState = {
        pcOrder: pcOrder,
        macOrder: macOrder,
        widthPct: Math.max(50, Math.min(100, widthRaw)),
        customKeys: customKeys,
      };
      this.writeCache(state);
      return state;
    } catch {
      return null;
    }
  }

  save(state: KeyBarPersistedState): void {
    this.writeCache(state);
    const jsonText = JSON.stringify({
      pcOrder: state.pcOrder,
      macOrder: state.macOrder,
      widthPct: state.widthPct,
      customKeys: state.customKeys,
    });
    const persist = (store: preferences.Preferences): void => {
      store.put(KEYBAR_PREFS_JSON_KEY, jsonText).then((): void => {
        store.flush().catch(() => {
          // Ignore flush error.
        });
      }).catch(() => {
        // Ignore put error.
      });
    };
    if (this.prefsHandle !== undefined) {
      persist(this.prefsHandle);
      return;
    }
    const ctx = getActiveAbilityContext();
    if (!ctx) {
      return;
    }
    preferences.getPreferences(ctx, KEYBAR_PREFS_STORE).then((store: preferences.Preferences): void => {
      this.prefsHandle = store;
      this.diskHydrated = true;
      persist(store);
    }).catch(() => {
      // Ignore preferences open error.
    });
  }
}

const keyBarStore: KeyBarCustomizationStore = new KeyBarCustomizationStore();

/**
 * Shortcut customizer matching Android `MorphShortcutCustomizerContent`:
 * width slider (50%..100%), reorder/remove active chips, custom combo builder (modifiers + key + rename),
 * toggle built-in & custom catalog with delete, and reset default.
 */
@Component
export struct MorphShortcutCustomizer {
  @Prop isHostMac: boolean = false;
  @Prop order: string[] = DEFAULT_PC_ORDER;
  @Prop widthPct: number = 100;
  @Prop customKeys: MorphShortcutDef[] = [];

  onOrderChange: (nextOrder: string[]) => void = () => {};
  onWidthPctChange: (nextPct: number) => void = () => {};
  onAddCustomKey: (def: MorphShortcutDef) => void = () => {};
  onDeleteCustomKey: (id: string) => void = () => {};
  onResetDefault: () => void = () => {};
  onClose: () => void = () => {};

  @State private customBuilderOpen: boolean = false;
  @State private customMods: number[] = [];
  @State private customKeyIndex: number = 12; // 'M'
  @State private customNameDraft: string = '';

  aboutToAppear(): void {
    this.customMods = [this.isHostMac ? ScanCodes.CTRL : ScanCodes.WIN];
  }

  aboutToDisappear(): void {
    AppStorage.setOrCreate<boolean>('rcDirectImeSuspended', false);
  }

  private catalog(): MorphShortcutDef[] {
    const base = this.isHostMac ? MAC_MORPH_KEYS : ALL_MORPH_KEYS;
    const all: MorphShortcutDef[] = [];
    for (let i = 0; i < base.length; i++) {
      all.push(base[i]);
    }
    for (let i = 0; i < this.customKeys.length; i++) {
      all.push(this.customKeys[i]);
    }
    return all;
  }

  private modifierChoices(): CustomModifierChoice[] {
    return this.isHostMac ? MAC_CUSTOM_MODIFIERS : PC_CUSTOM_MODIFIERS;
  }

  private selectedKeyChoice(): CustomKeyChoice {
    if (this.customKeyIndex >= 0 && this.customKeyIndex < CUSTOM_KEY_CHOICES.length) {
      return CUSTOM_KEY_CHOICES[this.customKeyIndex];
    }
    return CUSTOM_KEY_CHOICES[0];
  }

  private autoComboLabel(): string {
    const mods = this.modifierChoices();
    const parts: string[] = [];
    for (let i = 0; i < mods.length; i++) {
      if (this.customMods.indexOf(mods[i].scan) >= 0) {
        parts.push(mods[i].label);
      }
    }
    const keyLabel = this.selectedKeyChoice().label;
    if (this.isHostMac) {
      return `${parts.join('')}${keyLabel}`;
    }
    parts.push(keyLabel);
    return parts.join('+');
  }

  private toggleBuilderMod(scan: number): void {
    const next: number[] = [];
    const idx = this.customMods.indexOf(scan);
    if (idx >= 0) {
      for (let i = 0; i < this.customMods.length; i++) {
        if (i !== idx) {
          next.push(this.customMods[i]);
        }
      }
    } else {
      for (let i = 0; i < this.customMods.length; i++) {
        next.push(this.customMods[i]);
      }
      next.push(scan);
    }
    haptics.light();
    this.customMods = next;
  }

  private commitCustomCombo(): void {
    const choice = this.selectedKeyChoice();
    const mods = this.modifierChoices();
    const scans: number[] = [];
    for (let i = 0; i < mods.length; i++) {
      if (this.customMods.indexOf(mods[i].scan) >= 0) {
        scans.push(mods[i].scan);
      }
    }
    scans.push(choice.scan);
    const trimmed = this.customNameDraft.trim();
    const finalLabel = trimmed.length > 0 ? trimmed : this.autoComboLabel();
    const created: MorphShortcutDef = {
      id: `custom_${Date.now()}`,
      labelZh: finalLabel,
      labelEn: finalLabel,
      scans: scans,
      kind: scans.length > 1 ? 'combo' : 'key',
      repeatable: false,
      danger: false,
      custom: true,
    };
    haptics.light();
    this.onAddCustomKey(created);
    this.customNameDraft = '';
    this.customBuilderOpen = false;
    AppStorage.setOrCreate<boolean>('rcDirectImeSuspended', false);
  }

  private findById(id: string): MorphShortcutDef | undefined {
    const list = this.catalog();
    for (let i = 0; i < list.length; i++) {
      if (list[i].id === id) {
        return list[i];
      }
    }
    return undefined;
  }

  private labelFor(def: MorphShortcutDef): string {
    return isEnglish() ? def.labelEn : def.labelZh;
  }

  private isInOrder(id: string): boolean {
    return this.order.indexOf(id) >= 0;
  }

  private toggleShortcut(id: string): void {
    const next: string[] = [];
    const idx = this.order.indexOf(id);
    if (idx >= 0) {
      if (this.order.length <= 1) {
        return;
      }
      for (let i = 0; i < this.order.length; i++) {
        if (i !== idx) {
          next.push(this.order[i]);
        }
      }
    } else {
      for (let i = 0; i < this.order.length; i++) {
        next.push(this.order[i]);
      }
      next.push(id);
    }
    haptics.light();
    this.onOrderChange(next);
  }

  private moveItem(index: number, delta: number): void {
    const target = index + delta;
    if (target < 0 || target >= this.order.length) {
      return;
    }
    const next: string[] = [];
    for (let i = 0; i < this.order.length; i++) {
      next.push(this.order[i]);
    }
    const tmp = next[index];
    next[index] = next[target];
    next[target] = tmp;
    haptics.light();
    this.onOrderChange(next);
  }

  build() {
    Column({ space: 10 }) {
      // Header
      Row({ space: 8 }) {
        Text(isEnglish() ? 'Customize Shortcuts' : '自定义快捷键')
          .fontSize(14)
          .fontWeight(600)
          .fontColor('#FFFFFFFF')
          .layoutWeight(1)

        Text(isEnglish() ? 'Reset' : '恢复默认')
          .fontSize(12)
          .fontWeight(600)
          .fontColor('#B8FFFFFF')
          .padding({ left: 10, right: 10, top: 4, bottom: 4 })
          .borderRadius(999)
          .backgroundColor('#1AFFFFFF')
          .onClick(() => {
            haptics.light();
            this.onResetDefault();
          })

        Stack({ alignContent: Alignment.Center }) {
          SymbolGlyph(RcSymbols.CLOSE)
            .fontSize(13)
            .fontColor(['#FFFFFFFF'])
            .renderingStrategy(SymbolRenderingStrategy.SINGLE)
        }
        .width(26)
        .height(26)
        .borderRadius(999)
        .backgroundColor('#1FFFFFFF')
        .onClick(() => {
          haptics.light();
          this.onClose();
        })
      }
      .width('100%')
      .alignItems(VerticalAlign.Center)

      // Width slider (50% .. 100%)
      Row({ space: 8 }) {
        Text(isEnglish() ? `Bar Width ${this.widthPct}%` : `工具栏宽度 ${this.widthPct}%`)
          .fontSize(12)
          .fontWeight(600)
          .fontColor('#CCFFFFFF')
        Slider({
          value: this.widthPct,
          min: 50,
          max: 100,
          step: 5,
        })
          .layoutWeight(1)
          .selectedColor('#FFF5F5F7')
          .trackColor('#29FFFFFF')
          .onChange((val: number) => {
            this.onWidthPctChange(Math.round(val));
          })
      }
      .width('100%')
      .alignItems(VerticalAlign.Center)

      // Active order strip (reorder left/right or tap to remove)
      Scroll() {
        Row({ space: 6 }) {
          ForEach(this.order, (id: string, index: number) => {
            Row({ space: 4 }) {
              if (index > 0) {
                Text('‹')
                  .fontSize(13)
                  .fontWeight(600)
                  .fontColor('#B8FFFFFF')
                  .padding({ left: 2, right: 2 })
                  .onClick(() => this.moveItem(index, -1))
              }
              Text(this.findById(id) !== undefined ? this.labelFor(this.findById(id) as MorphShortcutDef) : id)
                .fontSize(12)
                .fontWeight(600)
                .fontColor('#FF141519')
              if (index < this.order.length - 1) {
                Text('›')
                  .fontSize(13)
                  .fontWeight(600)
                  .fontColor('#B8FFFFFF')
                  .padding({ left: 2, right: 2 })
                  .onClick(() => this.moveItem(index, 1))
              }
              Text('×')
                .fontSize(12)
                .fontWeight(600)
                .fontColor('#99141519')
                .padding({ left: 2 })
                .onClick(() => this.toggleShortcut(id))
            }
            .height(28)
            .padding({ left: 8, right: 8 })
            .borderRadius(999)
            .backgroundColor('#FFF5F5F7')
            .alignItems(VerticalAlign.Center)
          }, (id: string, index: number) => `ord_${index}_${id}`)
        }
        .alignItems(VerticalAlign.Center)
      }
      .scrollable(ScrollDirection.Horizontal)
      .scrollBar(BarState.Off)
      .width('100%')

      // Catalog header + Custom combo builder toggle
      Row({ space: 8 }) {
        Text(
          isEnglish()
            ? `Available keys (${this.catalog().length})`
            : `可选按键（共 ${this.catalog().length} 个）`
        )
          .fontSize(11)
          .fontWeight(600)
          .fontColor('#8FEBEBF5')
          .layoutWeight(1)

        Text(
          this.customBuilderOpen
            ? (isEnglish() ? 'Close' : '收起')
            : (isEnglish() ? '＋ Custom' : '＋ 自定义')
        )
          .fontSize(11)
          .fontWeight(600)
          .fontColor(this.customBuilderOpen ? '#FF141519' : '#FFFFFFFF')
          .padding({ left: 10, right: 10, top: 4, bottom: 4 })
          .borderRadius(999)
          .backgroundColor(this.customBuilderOpen ? '#FFF5F5F7' : '#21FFFFFF')
          .border({
            width: 0.5,
            color: this.customBuilderOpen ? '#FFFFFFFF' : '#36FFFFFF',
            radius: 999,
          })
          .onClick(() => {
            haptics.light();
            this.customBuilderOpen = !this.customBuilderOpen;
            if (!this.customBuilderOpen) {
              AppStorage.setOrCreate<boolean>('rcDirectImeSuspended', false);
            }
          })
      }
      .width('100%')
      .alignItems(VerticalAlign.Center)

      // Inline custom combo builder (modifiers + key picker + optional rename + add)
      if (this.customBuilderOpen) {
        Column({ space: 8 }) {
          // Step 1: Multi-select modifiers
          Row({ space: 6 }) {
            ForEach(this.modifierChoices(), (mod: CustomModifierChoice) => {
              Row() {
                Text(mod.label)
                  .fontSize(11)
                  .fontWeight(600)
                  .fontColor(this.customMods.indexOf(mod.scan) >= 0 ? '#FF141519' : '#D9FFFFFF')
              }
              .layoutWeight(1)
              .height(28)
              .justifyContent(FlexAlign.Center)
              .alignItems(VerticalAlign.Center)
              .borderRadius(999)
              .backgroundColor(this.customMods.indexOf(mod.scan) >= 0 ? '#FFF5F5F7' : '#1AFFFFFF')
              .border({
                width: 0.5,
                color: this.customMods.indexOf(mod.scan) >= 0 ? '#FFFFFFFF' : '#2BFFFFFF',
                radius: 999,
              })
              .onClick(() => this.toggleBuilderMod(mod.scan))
            }, (mod: CustomModifierChoice) => `mod_${mod.scan}_${this.isHostMac ? 'm' : 'w'}`)
          }
          .width('100%')

          // Step 2: Key selector horizontal strip
          Scroll() {
            Row({ space: 5 }) {
              ForEach(CUSTOM_KEY_CHOICES, (choice: CustomKeyChoice, idx: number) => {
                Row() {
                  Text(choice.label)
                    .fontSize(11)
                    .fontWeight(this.customKeyIndex === idx ? 600 : 500)
                    .fontColor(this.customKeyIndex === idx ? '#FF141519' : '#D9FFFFFF')
                }
                .height(26)
                .padding({ left: 9, right: 9 })
                .justifyContent(FlexAlign.Center)
                .alignItems(VerticalAlign.Center)
                .borderRadius(999)
                .backgroundColor(this.customKeyIndex === idx ? '#FFF5F5F7' : '#14FFFFFF')
                .border({
                  width: 0.5,
                  color: this.customKeyIndex === idx ? '#FFFFFFFF' : '#26FFFFFF',
                  radius: 999,
                })
                .onClick(() => {
                  haptics.light();
                  this.customKeyIndex = idx;
                })
              }, (choice: CustomKeyChoice, idx: number) => `ck_${idx}_${choice.label}`)
            }
            .alignItems(VerticalAlign.Center)
          }
          .scrollable(ScrollDirection.Horizontal)
          .scrollBar(BarState.Off)
          .width('100%')

          // Step 3: Optional custom label + Add button
          Row({ space: 6 }) {
            TextInput({
              text: this.customNameDraft,
              placeholder: isEnglish()
                ? `${this.autoComboLabel()} (optional name)`
                : `${this.autoComboLabel()}（可留空直接用）`,
            })
              .layoutWeight(1)
              .height(30)
              .fontSize(12)
              .fontColor('#FFFFFFFF')
              .placeholderColor('#80EBEBF5')
              .placeholderFont({ size: 11 })
              .caretColor('#FFF5F5F7')
              .backgroundColor('#24000000')
              .border({ width: 0.5, color: '#33FFFFFF', radius: 10 })
              .borderRadius(10)
              .padding({ left: 9, right: 9, top: 0, bottom: 0 })
              .maxLength(16)
              .onFocus(() => {
                AppStorage.setOrCreate<boolean>('rcDirectImeSuspended', true);
              })
              .onBlur(() => {
                AppStorage.setOrCreate<boolean>('rcDirectImeSuspended', false);
              })
              .onChange((val: string) => {
                this.customNameDraft = val.length <= 16 ? val : val.substring(0, 16);
              })

            Row() {
              Text(isEnglish() ? 'Add' : '添加')
                .fontSize(11.5)
                .fontWeight(600)
                .fontColor('#FF141519')
            }
            .height(30)
            .padding({ left: 13, right: 13 })
            .borderRadius(999)
            .backgroundColor('#FFF5F5F7')
            .justifyContent(FlexAlign.Center)
            .alignItems(VerticalAlign.Center)
            .onClick(() => this.commitCustomCombo())
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)
        }
        .width('100%')
        .padding(10)
        .borderRadius(14)
        .backgroundColor('#14FFFFFF')
        .border({ width: 0.6, color: '#33FFFFFF', radius: 14 })
      }

      // Catalog picker (built-in + custom shortcuts)
      Scroll() {
        Column({ space: 6 }) {
          Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Start, alignItems: ItemAlign.Center }) {
            ForEach(this.catalog(), (def: MorphShortcutDef) => {
              Row({ space: 4 }) {
                Text(this.labelFor(def))
                  .fontSize(11)
                  .fontWeight(600)
                  .fontColor(
                    this.isInOrder(def.id)
                      ? '#FF141519'
                      : (def.danger ? '#FFFF6961' : '#FFFFFFFF')
                  )
                if (def.custom === true) {
                  Stack({ alignContent: Alignment.Center }) {
                    Text('×')
                      .fontSize(10)
                      .fontWeight(600)
                      .fontColor(this.isInOrder(def.id) ? '#FF141519' : '#E6FFFFFF')
                  }
                  .width(16)
                  .height(16)
                  .borderRadius(999)
                  .backgroundColor(this.isInOrder(def.id) ? '#1F000000' : '#24FFFFFF')
                  .onClick(() => {
                    haptics.light();
                    this.onDeleteCustomKey(def.id);
                  })
                }
              }
              .height(28)
              .padding({ left: 10, right: def.custom === true ? 6 : 10 })
              .margin({ right: 6, bottom: 6 })
              .borderRadius(999)
              .backgroundColor(
                this.isInOrder(def.id)
                  ? '#FFF5F5F7'
                  : (def.danger ? '#29FF453A' : '#1AFFFFFF')
              )
              .border({
                width: 0.5,
                color: this.isInOrder(def.id)
                  ? '#FFFFFFFF'
                  : (def.danger ? '#57FF453A' : '#21FFFFFF'),
                radius: 999,
              })
              .alignItems(VerticalAlign.Center)
              .onClick(() => this.toggleShortcut(def.id))
            }, (def: MorphShortcutDef) => def.id)
          }
          .width('100%')
        }
        .width('100%')
        .justifyContent(FlexAlign.Start)
      }
      .align(Alignment.Top)
      .constraintSize({ maxHeight: 168 })
      .scrollBar(BarState.Auto)
      .width('100%')
    }
    .width('100%')
    .constraintSize({ maxWidth: 680 })
    .padding({ left: 12, right: 12, top: 10, bottom: 10 })
    .borderRadius(20)
    .backgroundColor('#EB16171C')
    .border({ width: 0.75, color: '#38FFFFFF', radius: 20 })
    .shadow({ radius: 14, color: '#66000000', offsetX: 0, offsetY: 4 })
  }
}

/**
 * Floating Morphing Keyboard Bar matching Android `MorphKeyBar.kt` & `KeyBar.kt` 1:1.
 *
 * - 3-mode responsive layout (`wideIdle`, `wideTakeover`, `portrait` 2-row).
 * - Inline multiline Draft Box (`TextArea`) with `\u200B` sentinel, Clear `×`, and Send/`发送` pill.
 * - Direct IME toggle (`Aa` + `输入法`/`IME`) and full 6-row PC/Mac keyboard panel (`PcRows`/`MacPcRows`).
 * - 8vp movement slop cancellation for modifiers and repeatable chips (320ms initial delay).
 * - Custom hollow outlined `MorphBackspaceIcon`, right-edge gradient fade mask, 6-dot drag grip,
 *   and inline `MorphShortcutCustomizer`.
 */
@Component
export struct KeyBar {
  @StorageProp('rcHostMac') @Watch('onHostMacChanged') isHostMac: boolean = false;
  @StorageProp('rcWindowWidthVp') windowWidthVp: number = 390;
  @StorageProp('rcWindowHeightVp') windowHeightVp: number = 844;

  @Prop directImeActive: boolean = false;
  @Prop compact: boolean = false;
  modifierController: KeyBarModifierController | undefined = undefined;
  onToggleDirectIme: () => void = () => {};
  onBackToCapsule: () => void = () => {};
  onPasteResult: (success: boolean) => void = () => {};
  onDraftFocusChange: (focused: boolean) => void = () => {};

  @State private showPcKeyboard: boolean = false;
  @State private showCustomizer: boolean = false;
  @State private modRevision: number = 0;
  @State private pressedKeyId: string = '';

  // Shortcut order, width %, and user-created custom combos (persisted in AppStorage + Preferences)
  @State private pcOrder: string[] = copyStringArray(DEFAULT_PC_ORDER);
  @State private macOrder: string[] = copyStringArray(DEFAULT_MAC_ORDER);
  @State private barWidthPct: number = 100;
  @State private customKeys: MorphShortcutDef[] = [];

  // Inline multiline Draft Box state
  @State private draftRaw: string = '';
  @State private draftFocused: boolean = false;
  private readonly draftController: TextAreaController = new TextAreaController();
  private suppressDraftReset: boolean = false;

  // 6-dot drag grip offset state
  @State private isDraggingBar: boolean = false;
  @State private dragOffsetX: number = 0;
  @State private dragOffsetY: number = 0;
  private dragStartX: number = 0;
  private dragStartY: number = 0;

  // Chip pointer slop & repeat tracking
  private internalModCtrl: KeyBarModifierController | undefined = undefined;
  private readonly modListener: () => void = (): void => {
    this.modRevision++;
  };
  private alive: boolean = false;
  private repeatDelayTimer: number = -1;
  private repeatTickTimer: number = -1;
  private chipDownX: number = 0;
  private chipDownY: number = 0;
  private chipSlopCanceled: boolean = false;
  private chipRepeated: boolean = false;

  aboutToAppear(): void {
    this.alive = true;
    AppStorage.setOrCreate<boolean>('rcKeyBarActive', true);
    const cached = keyBarStore.readCached();
    this.pcOrder = cached.pcOrder;
    this.macOrder = cached.macOrder;
    this.barWidthPct = cached.widthPct;
    this.customKeys = cached.customKeys;
    keyBarStore.hydrateFromDisk().then((persisted: KeyBarPersistedState | null): void => {
      if (persisted !== null && this.alive) {
        this.pcOrder = persisted.pcOrder;
        this.macOrder = persisted.macOrder;
        this.barWidthPct = persisted.widthPct;
        this.customKeys = persisted.customKeys;
      }
    }).catch(() => {
      // Ignore disk hydration errors; cached/default state remains active.
    });
    if (this.modifierController === undefined) {
      this.internalModCtrl = new KeyBarModifierController();
    }
    const ctrl = this.activeModCtrl();
    ctrl.addListener(this.modListener);
    ctrl.setMacHost(this.isHostMac);
  }

  aboutToDisappear(): void {
    this.alive = false;
    this.activeModCtrl().removeListener(this.modListener);
    this.stopKeyRepeat();
    AppStorage.setOrCreate<boolean>('rcDirectImeSuspended', false);
    AppStorage.setOrCreate<boolean>('rcKeyBarActive', false);
  }

  private onHostMacChanged(): void {
    this.activeModCtrl().setMacHost(this.isHostMac);
    this.modRevision++;
  }

  private activeModCtrl(): KeyBarModifierController {
    if (this.modifierController !== undefined) {
      return this.modifierController;
    }
    if (this.internalModCtrl === undefined) {
      this.internalModCtrl = new KeyBarModifierController();
    }
    return this.internalModCtrl;
  }

  private isWide(): boolean {
    return this.windowWidthVp >= 520;
  }

  private isSlim(): boolean {
    return this.compact || (this.windowHeightVp > 0 && this.windowHeightVp < 420);
  }

  private cleanDraftText(): string {
    return this.draftRaw.split(MORPH_DRAFT_SENTINEL).join('');
  }

  private hasDraft(): boolean {
    return this.cleanDraftText().length > 0;
  }

  private isWideTakeover(): boolean {
    return this.isWide() && (this.draftFocused || this.hasDraft());
  }

  private isWideIdle(): boolean {
    return this.isWide() && !this.isWideTakeover();
  }

  private barMaxWidth(): number {
    const baseMax = this.windowHeightVp < 480 && this.isWide() ? 560 : 700;
    const pct = Math.max(50, Math.min(100, this.barWidthPct)) / 100;
    return Math.round(baseMax * pct);
  }

  private barRadius(): number {
    if (this.isWideIdle()) {
      return 999;
    }
    if (this.isWideTakeover()) {
      return this.isSlim() ? 18 : 22;
    }
    return 20;
  }

  private activeOrder(): string[] {
    return this.isHostMac ? this.macOrder : this.pcOrder;
  }

  private activeCatalog(): MorphShortcutDef[] {
    return this.isHostMac ? MAC_MORPH_KEYS : ALL_MORPH_KEYS;
  }

  private resolvedShortcuts(): MorphShortcutDef[] {
    const order = this.activeOrder();
    const cat = this.activeCatalog();
    const result: MorphShortcutDef[] = [];
    for (let i = 0; i < order.length; i++) {
      const id = order[i];
      let matched: MorphShortcutDef | undefined = undefined;
      for (let j = 0; j < cat.length; j++) {
        if (cat[j].id === id) {
          matched = cat[j];
          break;
        }
      }
      if (matched === undefined) {
        for (let k = 0; k < this.customKeys.length; k++) {
          if (this.customKeys[k].id === id) {
            matched = this.customKeys[k];
            break;
          }
        }
      }
      if (matched !== undefined) {
        result.push(matched);
      }
    }
    return result;
  }

  private persistCustomizations(): void {
    keyBarStore.save({
      pcOrder: this.pcOrder,
      macOrder: this.macOrder,
      widthPct: this.barWidthPct,
      customKeys: this.customKeys,
    });
  }

  private addCustomShortcut(def: MorphShortcutDef): void {
    const nextCustom = copyShortcutArray(this.customKeys);
    nextCustom.push(def);
    this.customKeys = nextCustom;
    if (this.isHostMac) {
      const nextMac = copyStringArray(this.macOrder);
      nextMac.push(def.id);
      this.macOrder = nextMac;
    } else {
      const nextPc = copyStringArray(this.pcOrder);
      nextPc.push(def.id);
      this.pcOrder = nextPc;
    }
    this.persistCustomizations();
  }

  private deleteCustomShortcut(id: string): void {
    const nextCustom: MorphShortcutDef[] = [];
    for (let i = 0; i < this.customKeys.length; i++) {
      if (this.customKeys[i].id !== id) {
        nextCustom.push(this.customKeys[i]);
      }
    }
    this.customKeys = nextCustom;

    const filterOrder = (src: string[], fallback: string[]): string[] => {
      const out: string[] = [];
      for (let i = 0; i < src.length; i++) {
        if (src[i] !== id) {
          out.push(src[i]);
        }
      }
      return out.length > 0 ? out : copyStringArray(fallback);
    };
    this.pcOrder = filterOrder(this.pcOrder, DEFAULT_PC_ORDER);
    this.macOrder = filterOrder(this.macOrder, DEFAULT_MAC_ORDER);
    this.persistCustomizations();
  }

  private stopKeyRepeat(): void {
    if (this.repeatDelayTimer !== -1) {
      clearTimeout(this.repeatDelayTimer);
      this.repeatDelayTimer = -1;
    }
    if (this.repeatTickTimer !== -1) {
      clearTimeout(this.repeatTickTimer);
      this.repeatTickTimer = -1;
    }
  }

  private startScanRepeat(scan: number): void {
    this.stopKeyRepeat();
    let step = 0;
    const scheduleTick = (): void => {
      this.chipRepeated = true;
      this.activeModCtrl().fireKey(scan);
      this.repeatTickTimer = setTimeout(() => {
        step++;
        scheduleTick();
      }, repeatIntervalMs(step));
    };
    this.repeatDelayTimer = setTimeout(() => {
      this.repeatDelayTimer = -1;
      if (this.chipSlopCanceled) {
        return;
      }
      haptics.light();
      scheduleTick();
    }, KEY_REPEAT_INITIAL_MS);
  }

  private handleNativePaste(result: PasteButtonOnClickResult): void {
    if (result !== PasteButtonOnClickResult.SUCCESS) {
      this.onPasteResult(false);
      return;
    }
    haptics.light();
    try {
      const sysBoard = pasteboard.getSystemPasteboard();
      sysBoard.getData().then((data: pasteboard.PasteData) => {
        const text = data.getPrimaryText();
        if (text && text.length > 0) {
          remote.sendClipboardText(text);
          this.onPasteResult(true);
        } else {
          this.onPasteResult(false);
        }
      }).catch(() => {
        clipboardService.pushToHost();
        this.onPasteResult(false);
      });
    } catch {
      clipboardService.pushToHost();
      this.onPasteResult(false);
    }
  }

  private handleDraftChange(value: string): void {
    if (this.suppressDraftReset) {
      this.suppressDraftReset = false;
      this.draftRaw = value;
      return;
    }
    if (this.draftFocused && value.length === 0) {
      // Sentinel deleted on empty draft box => forward remote Backspace.
      this.activeModCtrl().fireKey(ScanCodes.BACKSPACE);
      this.suppressDraftReset = true;
      this.draftRaw = MORPH_DRAFT_SENTINEL;
      return;
    }
    this.draftRaw = value;
  }

  private sendDraft(): void {
    const clean = this.cleanDraftText();
    if (clean.length === 0) {
      return;
    }
    haptics.light();
    if (this.activeModCtrl().hasActiveModifier()) {
      this.activeModCtrl().fireChordText(clean);
    } else {
      remote.sendText(clean);
    }
    this.suppressDraftReset = true;
    this.draftRaw = this.draftFocused ? MORPH_DRAFT_SENTINEL : '';
  }

  private clearDraft(): void {
    haptics.light();
    this.suppressDraftReset = true;
    this.draftRaw = this.draftFocused ? MORPH_DRAFT_SENTINEL : '';
  }

  private blurDraft(): void {
    try {
      this.draftController.stopEditing();
    } catch {
      // Ignore if already blurred.
    }
    this.draftFocused = false;
    AppStorage.setOrCreate<boolean>('rcDirectImeSuspended', false);
    if (this.cleanDraftText().length === 0) {
      this.suppressDraftReset = true;
      this.draftRaw = '';
    }
    this.onDraftFocusChange(false);
  }

  private chipMinWidth(def: MorphShortcutDef): number {
    const slim = this.isSlim();
    if (def.kind === 'enter') {
      return slim ? 44 : 54;
    }
    if (def.kind === 'backspace' || def.id === 'del' || def.id === 'mac_fwd_delete') {
      return slim ? 36 : 44;
    }
    return slim ? 30 : 36;
  }

  private chipBg(id: string, isModifier: boolean, scan: number, danger: boolean): string {
    const rev = this.modRevision;
    if (rev < 0) {
      return '#1AFFFFFF';
    }
    if (this.pressedKeyId === id) {
      return '#52FFFFFF';
    }
    if (isModifier) {
      const st = this.activeModCtrl().getState(scan);
      if (st === 'locked') {
        return '#FFF5F5F7';
      }
      if (st === 'armed' || this.activeModCtrl().isPressed(scan)) {
        return '#47FFFFFF';
      }
    }
    if (danger) {
      return '#29FF453A';
    }
    return '#1AFFFFFF';
  }

  private chipFg(isModifier: boolean, scan: number, danger: boolean): string {
    if (isModifier && this.activeModCtrl().getState(scan) === 'locked') {
      return '#FF141519';
    }
    if (danger) {
      return '#FFFF6961';
    }
    return '#FFFFFFFF';
  }

  private chipBorder(isModifier: boolean, scan: number, danger: boolean): string {
    if (isModifier) {
      const st = this.activeModCtrl().getState(scan);
      if (st === 'locked') {
        return '#FFFFFFFF';
      }
      if (st === 'armed' || this.activeModCtrl().isPressed(scan)) {
        return '#8CFFFFFF';
      }
    }
    if (danger) {
      return '#57FF453A';
    }
    return '#21FFFFFF';
  }

  private handleChipTouch(
    event: TouchEvent,
    id: string,
    isModifier: boolean,
    repeatable: boolean,
    scans: number[]
  ): void {
    const primaryScan = scans.length > 0 ? scans[0] : 0;
    if (event.type === TouchType.Down) {
      this.pressedKeyId = id;
      this.chipSlopCanceled = false;
      this.chipRepeated = false;
      if (event.touches.length > 0) {
        this.chipDownX = event.touches[0].x;
        this.chipDownY = event.touches[0].y;
      }
      haptics.light();
      if (isModifier && primaryScan !== 0) {
        this.activeModCtrl().onModifierDown(primaryScan);
        this.modRevision++;
      } else if (repeatable && primaryScan !== 0) {
        // Repeatable chips wait 320ms before repeating; single tap fires on Up if not repeated/canceled.
        this.startScanRepeat(primaryScan);
      }
    } else if (event.type === TouchType.Move) {
      if (!this.chipSlopCanceled && event.touches.length > 0) {
        const dx = event.touches[0].x - this.chipDownX;
        const dy = event.touches[0].y - this.chipDownY;
        if (Math.sqrt(dx * dx + dy * dy) > CHIP_MOVE_SLOP_VP) {
          this.chipSlopCanceled = true;
          if (this.pressedKeyId === id) {
            this.pressedKeyId = '';
          }
          if (repeatable) {
            this.stopKeyRepeat();
          }
          if (isModifier && primaryScan !== 0) {
            this.activeModCtrl().onModifierUp(primaryScan, true);
            this.modRevision++;
          }
        }
      }
    } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      const canceled = event.type === TouchType.Cancel || this.chipSlopCanceled;
      if (this.pressedKeyId === id) {
        this.pressedKeyId = '';
      }
      if (repeatable) {
        this.stopKeyRepeat();
        if (!canceled && !this.chipRepeated && scans.length > 0) {
          this.activeModCtrl().fireCombo(scans);
          this.modRevision++;
        }
      } else if (isModifier && primaryScan !== 0) {
        if (!this.chipSlopCanceled) {
          this.activeModCtrl().onModifierUp(primaryScan, canceled);
          this.modRevision++;
        }
      } else if (!canceled && scans.length > 0) {
        this.activeModCtrl().fireCombo(scans);
        this.modRevision++;
      }
      this.chipSlopCanceled = false;
      this.chipRepeated = false;
    }
  }

  /** Custom hollow outlined backspace icon matching Android `MorphBackspaceIcon` (19x13.5 / 17x12 slim). */
  @Builder
  private MorphBackspaceIcon(slim: boolean, color: string) {
    Shape() {
      // Pentagon outline
      Path()
        .commands('M6.2 1.2 L17.4 1.2 L17.4 12.3 L6.2 12.3 L1.5 6.75 Z')
        .fill('#00000000')
        .stroke(color)
        .strokeWidth(1.4)
        .strokeLineJoin(LineJoinStyle.Round)
      // Inner X
      Path()
        .commands('M9.3 4.3 L14.1 9.1 M14.1 4.3 L9.3 9.1')
        .fill('#00000000')
        .stroke(color)
        .strokeWidth(1.4)
        .strokeLineCap(LineCapStyle.Round)
    }
    .width(slim ? 17 : 19)
    .height(slim ? 12 : 13.5)
    .viewPort({ x: 0, y: 0, width: 19, height: 13.5 })
  }

  @Builder
  private MorphChip(def: MorphShortcutDef) {
    Row() {
      if (def.kind === 'backspace') {
        this.MorphBackspaceIcon(this.isSlim(), this.chipFg(false, ScanCodes.BACKSPACE, def.danger))
      } else {
        Text(isEnglish() ? def.labelEn : def.labelZh)
          .fontSize(this.isSlim() ? 11 : 12)
          .fontWeight(600)
          .fontColor(this.chipFg(def.kind === 'modifier', def.scans.length > 0 ? def.scans[0] : 0, def.danger))
          .maxLines(1)
      }
    }
    .height(this.isSlim() ? 26 : 32)
    .constraintSize({ minWidth: this.chipMinWidth(def) })
    .padding({ left: this.isSlim() ? 8 : 10, right: this.isSlim() ? 8 : 10 })
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .borderRadius(999)
    .backgroundColor(this.chipBg(def.id, def.kind === 'modifier', def.scans.length > 0 ? def.scans[0] : 0, def.danger))
    .border({
      width: 0.5,
      color: this.chipBorder(def.kind === 'modifier', def.scans.length > 0 ? def.scans[0] : 0, def.danger),
      radius: 999,
    })
    .scale({
      x: this.pressedKeyId === def.id ? SCALE_PRESS_PILL : 1.0,
      y: this.pressedKeyId === def.id ? SCALE_PRESS_PILL : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressedKeyId === def.id))
    .onTouch((event: TouchEvent) => {
      this.handleChipTouch(event, def.id, def.kind === 'modifier', def.repeatable, def.scans);
    })
  }

  @Builder
  private LeftActionButton() {
    Stack({ alignContent: Alignment.Center }) {
      Text(this.isWideTakeover() ? '⚡' : '‹')
        .fontSize(this.isWideTakeover() ? (this.isSlim() ? 14 : 16.5) : (this.isSlim() ? 17 : 20))
        .fontWeight(600)
        .fontColor('#FFFFFFFF')
    }
    .width(this.isSlim() ? 26 : 32)
    .height(this.isSlim() ? 26 : 32)
    .borderRadius(999)
    .backgroundColor('#1FFFFFFF')
    .onClick(() => {
      haptics.light();
      if (this.isWideTakeover()) {
        this.blurDraft();
      } else {
        this.onBackToCapsule();
      }
    })
  }

  @Builder
  private ShortcutStrip() {
    Stack({ alignContent: Alignment.End }) {
      Scroll() {
        Row({ space: 5 }) {
          ForEach(this.resolvedShortcuts(), (def: MorphShortcutDef) => {
            this.MorphChip(def)
          }, (def: MorphShortcutDef) => `${def.id}_${this.isHostMac ? 'm' : 'w'}`)

          // Native HarmonyOS PasteButton for zero-prompt system clipboard push
          PasteButton({
            icon: PasteIconStyle.LINES,
            buttonType: ButtonType.Capsule,
          })
            .height(this.isSlim() ? 26 : 32)
            .backgroundColor('#1AFFFFFF')
            .iconColor('#FFFFFFFF')
            .iconSize(this.isSlim() ? 13 : 15)
            .padding({ left: 8, right: 8 })
            .onClick((_event: ClickEvent, result: PasteButtonOnClickResult) => {
              this.handleNativePaste(result);
            })

          // Customize shortcuts trigger chip
          Stack({ alignContent: Alignment.Center }) {
            SymbolGlyph(RcSymbols.SETTINGS)
              .fontSize(this.isSlim() ? 12 : 14)
              .fontColor(['#CCFFFFFF'])
              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
          }
          .width(this.isSlim() ? 26 : 30)
          .height(this.isSlim() ? 26 : 32)
          .borderRadius(999)
          .backgroundColor(this.showCustomizer ? '#47FFFFFF' : '#1AFFFFFF')
          .border({ width: 0.5, color: '#21FFFFFF', radius: 999 })
          .onClick(() => {
            haptics.light();
            this.showCustomizer = !this.showCustomizer;
          })

          // Right breathing room under fade mask
          Row().width(14)
        }
        .alignItems(VerticalAlign.Center)
      }
      .scrollable(ScrollDirection.Horizontal)
      .scrollBar(BarState.Off)
      .width('100%')

      // Right-edge gradient fade mask matching Android (0.88..1.0)
      Row()
        .width(22)
        .height(this.isSlim() ? 26 : 32)
        .linearGradient({
          direction: GradientDirection.Right,
          colors: [['#0014151A', 0.0], ['#EB14151A', 1.0]],
        })
        .hitTestBehavior(HitTestMode.None)
    }
    .opacity(this.hasDraft() ? 0.62 : 1.0)
    .layoutWeight(1)
  }

  @Builder
  private DraftBox(mode: 'wideIdle' | 'wideTakeover' | 'portrait') {
    Row({ space: 6 }) {
      TextArea({
        text: this.draftRaw,
        placeholder: isEnglish() ? 'Type to send...' : '输入文字发送...',
        controller: this.draftController,
      })
        .layoutWeight(1)
        .constraintSize({
          minHeight: mode === 'wideIdle' ? 24 : 30,
          maxHeight: mode === 'wideIdle' ? 24 : (mode === 'wideTakeover' ? 54 : 92),
        })
        .fontSize(this.isSlim() ? 12 : 13)
        .fontColor('#FFFFFFFF')
        .placeholderColor('#7AFFFFFF')
        .placeholderFont({ size: this.isSlim() ? 12 : 13 })
        .caretColor('#FFF5F5F7')
        .backgroundColor('#00000000')
        .padding({ left: 6, right: 4, top: 4, bottom: 4 })
        .maxLines(mode === 'wideIdle' ? 1 : (mode === 'wideTakeover' ? 3 : 4))
        .onFocus(() => {
          this.draftFocused = true;
          AppStorage.setOrCreate<boolean>('rcDirectImeSuspended', true);
          if (this.draftRaw.length === 0) {
            this.suppressDraftReset = true;
            this.draftRaw = MORPH_DRAFT_SENTINEL;
          }
          this.onDraftFocusChange(true);
        })
        .onBlur(() => {
          this.draftFocused = false;
          AppStorage.setOrCreate<boolean>('rcDirectImeSuspended', false);
          if (this.cleanDraftText().length === 0) {
            this.suppressDraftReset = true;
            this.draftRaw = '';
          }
          this.onDraftFocusChange(false);
        })
        .onChange((val: string) => {
          this.handleDraftChange(val);
        })

      // Clear (×) circle button when draft is non-empty
      if (this.hasDraft()) {
        Stack({ alignContent: Alignment.Center }) {
          Text('×')
            .fontSize(this.isSlim() ? 12 : 13)
            .fontWeight(600)
            .fontColor('#E6FFFFFF')
        }
        .width(this.isSlim() ? 18 : 20)
        .height(this.isSlim() ? 18 : 20)
        .borderRadius(999)
        .backgroundColor('#24FFFFFF')
        .onClick(() => {
          this.clearDraft();
        })
      }

      // Send / 发送 pill button
      Row() {
        Text(isEnglish() ? 'Send' : '发送')
          .fontSize(this.isSlim() ? 11 : 12)
          .fontWeight(600)
          .fontColor(this.hasDraft() ? '#FF141519' : '#73FFFFFF')
      }
      .height(this.isSlim() ? 22 : 24)
      .padding({ left: 10, right: 10 })
      .borderRadius(999)
      .backgroundColor(this.hasDraft() ? '#FFF5F5F7' : '#1FFFFFFF')
      .justifyContent(FlexAlign.Center)
      .alignItems(VerticalAlign.Center)
      .onClick(() => {
        this.sendDraft();
      })
    }
    .width(mode === 'wideIdle' ? 168 : '100%')
    .layoutWeight(mode === 'wideTakeover' ? 1 : 0)
    .constraintSize({ minHeight: this.isSlim() ? 28 : 32 })
    .padding({ left: 6, right: 4, top: 2, bottom: 2 })
    .borderRadius(mode === 'wideIdle' ? 999 : 14)
    .backgroundColor(
      mode === 'wideIdle' ? '#17FFFFFF' : (mode === 'wideTakeover' ? '#21FFFFFF' : '#26FFFFFF')
    )
    .border({
      width: 0.5,
      color: mode === 'wideIdle' ? '#24FFFFFF' : (mode === 'wideTakeover' ? '#5CFFFFFF' : '#52FFFFFF'),
      radius: mode === 'wideIdle' ? 999 : 14,
    })
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  private DirectImeButton() {
    Row({ space: 4 }) {
      Text('Aa')
        .fontSize(this.isSlim() ? 11 : 12)
        .fontWeight(600)
        .fontColor(this.directImeActive ? '#FF141519' : '#E6FFFFFF')
      if (this.isWide()) {
        Text(isEnglish() ? 'IME' : '输入法')
          .fontSize(this.isSlim() ? 11 : 12)
          .fontWeight(600)
          .fontColor(this.directImeActive ? '#FF141519' : '#E6FFFFFF')
      }
    }
    .height(this.isSlim() ? 26 : 32)
    .padding({ left: this.isWide() ? 10 : 9, right: this.isWide() ? 10 : 9 })
    .borderRadius(999)
    .backgroundColor(this.directImeActive ? '#FFF5F5F7' : '#1CFFFFFF')
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .onClick(() => {
      haptics.light();
      if (this.draftFocused) {
        this.blurDraft();
      }
      this.onToggleDirectIme();
    })
  }

  @Builder
  private PcKeyboardToggleButton() {
    Row({ space: 4 }) {
      SymbolGlyph(RcSymbols.KEYBOARD)
        .fontSize(this.isSlim() ? 13 : 15)
        .fontColor([this.showPcKeyboard ? '#FF141519' : '#E6FFFFFF'])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      if (this.isWide()) {
        Text(isEnglish() ? 'PC' : '全键盘')
          .fontSize(this.isSlim() ? 11 : 12)
          .fontWeight(600)
          .fontColor(this.showPcKeyboard ? '#FF141519' : '#E6FFFFFF')
      }
    }
    .height(this.isSlim() ? 26 : 32)
    .padding({ left: this.isWide() ? 10 : 8, right: this.isWide() ? 10 : 8 })
    .borderRadius(999)
    .backgroundColor(this.showPcKeyboard ? '#FFF5F5F7' : '#1CFFFFFF')
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .onClick(() => {
      haptics.light();
      this.showPcKeyboard = !this.showPcKeyboard;
    })
  }

  /** 6-dot (2x3) drag handle matching Android `MorphDragHandle` (26x32 / 32x36 slim). */
  @Builder
  private DragGripHandle() {
    Column({ space: this.isSlim() ? 3 : 3.5 }) {
      Row({ space: this.isSlim() ? 3 : 3.5 }) {
        Circle({ width: this.isSlim() ? 2.5 : 3, height: this.isSlim() ? 2.5 : 3 })
          .fill(this.isDraggingBar ? '#E8F5F5F7' : '#78FFFFFF')
        Circle({ width: this.isSlim() ? 2.5 : 3, height: this.isSlim() ? 2.5 : 3 })
          .fill(this.isDraggingBar ? '#E8F5F5F7' : '#78FFFFFF')
      }
      Row({ space: this.isSlim() ? 3 : 3.5 }) {
        Circle({ width: this.isSlim() ? 2.5 : 3, height: this.isSlim() ? 2.5 : 3 })
          .fill(this.isDraggingBar ? '#E8F5F5F7' : '#78FFFFFF')
        Circle({ width: this.isSlim() ? 2.5 : 3, height: this.isSlim() ? 2.5 : 3 })
          .fill(this.isDraggingBar ? '#E8F5F5F7' : '#78FFFFFF')
      }
      Row({ space: this.isSlim() ? 3 : 3.5 }) {
        Circle({ width: this.isSlim() ? 2.5 : 3, height: this.isSlim() ? 2.5 : 3 })
          .fill(this.isDraggingBar ? '#E8F5F5F7' : '#78FFFFFF')
        Circle({ width: this.isSlim() ? 2.5 : 3, height: this.isSlim() ? 2.5 : 3 })
          .fill(this.isDraggingBar ? '#E8F5F5F7' : '#78FFFFFF')
      }
    }
    .width(this.isSlim() ? 26 : 26)
    .height(this.isSlim() ? 28 : 32)
    .justifyContent(FlexAlign.Center)
    .alignItems(HorizontalAlign.Center)
    .gesture(
      PanGesture({ fingers: 1, direction: PanDirection.All, distance: 2 })
        .onActionStart(() => {
          this.isDraggingBar = true;
          this.dragStartX = this.dragOffsetX;
          this.dragStartY = this.dragOffsetY;
          haptics.light();
        })
        .onActionUpdate((event: GestureEvent) => {
          this.dragOffsetX = this.dragStartX + event.offsetX;
          this.dragOffsetY = this.dragStartY + event.offsetY;
        })
        .onActionEnd(() => {
          this.isDraggingBar = false;
        })
        .onActionCancel(() => {
          this.isDraggingBar = false;
        })
    )
  }

  @Builder
  private PcKeyCell(k: PcKeyDef) {
    Row() {
      Text(k.label)
        .fontSize(this.isSlim() ? 10 : 11.5)
        .fontWeight(600)
        .fontColor(this.chipFg(k.isModifier, k.scan, false))
        .maxLines(1)
    }
    .height(this.isSlim() ? 25 : 34)
    .layoutWeight(k.weight)
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .borderRadius(7)
    .backgroundColor(this.chipBg(k.id, k.isModifier, k.scan, false))
    .border({
      width: 0.5,
      color: this.chipBorder(k.isModifier, k.scan, false),
      radius: 7,
    })
    .onTouch((event: TouchEvent) => {
      this.handleChipTouch(event, k.id, k.isModifier, k.repeatable, [k.scan]);
    })
  }

  @Builder
  private PcKeyboardPanel() {
    Column({ space: this.isSlim() ? 4 : 5 }) {
      // Row 0: Esc, F1..F12, Del, vertical divider, red-tinted Close (×)
      Row({ space: 3 }) {
        ForEach(PC_ROW_0, (k: PcKeyDef) => {
          this.PcKeyCell(k)
        }, (k: PcKeyDef) => k.id)

        Row()
          .width(0.5)
          .height(this.isSlim() ? 16 : 20)
          .backgroundColor('#29FFFFFF')
          .margin({ left: 2, right: 2 })

        Stack({ alignContent: Alignment.Center }) {
          Text('×')
            .fontSize(this.isSlim() ? 13 : 15)
            .fontWeight(600)
            .fontColor('#FFFF857D')
        }
        .width(24)
        .height(this.isSlim() ? 25 : 34)
        .borderRadius(7)
        .backgroundColor('#2EFF453A')
        .border({ width: 0.5, color: '#4DFF453A', radius: 7 })
        .onClick(() => {
          haptics.light();
          this.showPcKeyboard = false;
        })
      }
      .width('100%')
      .alignItems(VerticalAlign.Center)

      // Row 1: ` 1..0 - = Backspace
      Row({ space: 3 }) {
        ForEach(PC_ROW_1, (k: PcKeyDef) => {
          this.PcKeyCell(k)
        }, (k: PcKeyDef) => k.id)
      }
      .width('100%')

      // Row 2: Tab Q..P [ ] \
      Row({ space: 3 }) {
        ForEach(PC_ROW_2, (k: PcKeyDef) => {
          this.PcKeyCell(k)
        }, (k: PcKeyDef) => k.id)
      }
      .width('100%')

      // Row 3: Caps A..L ; ' Enter/Return
      Row({ space: 3 }) {
        ForEach(this.isHostMac ? PC_ROW_3_MAC : PC_ROW_3_WIN, (k: PcKeyDef) => {
          this.PcKeyCell(k)
        }, (k: PcKeyDef) => `${k.id}_${this.isHostMac ? 'm' : 'w'}`)
      }
      .width('100%')

      // Row 4: Shift Z..M , . / ↑ Shift
      Row({ space: 3 }) {
        ForEach(PC_ROW_4, (k: PcKeyDef) => {
          this.PcKeyCell(k)
        }, (k: PcKeyDef) => k.id)
      }
      .width('100%')

      // Row 5: Bottom modifier + Space + arrows
      Row({ space: 3 }) {
        ForEach(this.isHostMac ? PC_ROW_5_MAC : PC_ROW_5_WIN, (k: PcKeyDef) => {
          this.PcKeyCell(k)
        }, (k: PcKeyDef) => `${k.id}_${this.isHostMac ? 'm' : 'w'}`)
      }
      .width('100%')
    }
    .width('100%')
    .constraintSize({ maxWidth: 740 })
    .padding({ left: 6, right: 6, top: 6, bottom: 6 })
    .borderRadius(20)
    .backgroundColor('#EB16171C')
    .border({ width: 0.75, color: '#29FFFFFF', radius: 20 })
    .shadow({ radius: 14, color: '#66000000', offsetX: 0, offsetY: 4 })
  }

  build() {
    Column({ space: 6 }) {
      // Optional inline Shortcut Customizer popover
      if (this.showCustomizer) {
        MorphShortcutCustomizer({
          isHostMac: this.isHostMac,
          order: this.activeOrder(),
          widthPct: this.barWidthPct,
          customKeys: this.customKeys,
          onOrderChange: (nextOrder: string[]) => {
            if (this.isHostMac) {
              this.macOrder = nextOrder;
            } else {
              this.pcOrder = nextOrder;
            }
            this.persistCustomizations();
          },
          onWidthPctChange: (nextPct: number) => {
            this.barWidthPct = nextPct;
            this.persistCustomizations();
          },
          onAddCustomKey: (def: MorphShortcutDef) => {
            this.addCustomShortcut(def);
          },
          onDeleteCustomKey: (id: string) => {
            this.deleteCustomShortcut(id);
          },
          onResetDefault: () => {
            if (this.isHostMac) {
              this.macOrder = copyStringArray(DEFAULT_MAC_ORDER);
            } else {
              this.pcOrder = copyStringArray(DEFAULT_PC_ORDER);
            }
            this.barWidthPct = 100;
            this.persistCustomizations();
          },
          onClose: () => {
            this.showCustomizer = false;
          },
        })
      }

      // Optional 6-row full PC / Mac keyboard panel
      if (this.showPcKeyboard) {
        this.PcKeyboardPanel()
      }

      // Primary Morphing Keyboard Bar (3-mode responsive container)
      Column({ space: this.isWide() ? 0 : 6 }) {
        if (this.isWideIdle()) {
          // Mode 1: Wide Idle — single pill row
          Row({ space: 5 }) {
            this.LeftActionButton()
            this.ShortcutStrip()
            Row()
              .width(0.5)
              .height(this.isSlim() ? 16 : 20)
              .backgroundColor('#29FFFFFF')
            this.DraftBox('wideIdle')
            this.DirectImeButton()
            this.PcKeyboardToggleButton()
            this.DragGripHandle()
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)
        } else if (this.isWideTakeover()) {
          // Mode 2: Wide Takeover — Draft Box expands, left button becomes ⚡
          Row({ space: 5 }) {
            this.LeftActionButton()
            this.DraftBox('wideTakeover')
            this.DirectImeButton()
            this.PcKeyboardToggleButton()
            this.DragGripHandle()
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)
        } else {
          // Mode 3: Portrait — 2-row rounded-20 card
          Row({ space: 5 }) {
            this.LeftActionButton()
            this.ShortcutStrip()
            this.DirectImeButton()
            this.PcKeyboardToggleButton()
            this.DragGripHandle()
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)

          this.DraftBox('portrait')
        }
      }
      .width('100%')
      .constraintSize({ maxWidth: this.barMaxWidth() })
      .padding({
        left: this.isSlim() ? 5 : 6,
        right: this.isSlim() ? 5 : 6,
        top: this.isSlim() ? 2 : (this.isWide() ? 4 : 6),
        bottom: this.isSlim() ? 2 : (this.isWide() ? 4 : 6),
      })
      .borderRadius(this.barRadius())
      .backgroundColor('#EB14151A')
      .border({
        width: this.isDraggingBar ? 1.25 : 0.75,
        color: this.isDraggingBar ? '#75FFFFFF' : '#38FFFFFF',
        radius: this.barRadius(),
      })
      .shadow({
        radius: this.isDraggingBar ? 16 : 10,
        color: this.isDraggingBar ? '#80000000' : '#55000000',
        offsetX: 0,
        offsetY: 3,
      })
      .onAreaChange((_oldArea: Area, newArea: Area) => {
        const w = Number(newArea.width);
        const h = Number(newArea.height);
        const x = Number(newArea.globalPosition.x ?? 0);
        const y = Number(newArea.globalPosition.y ?? 0);
        if (w > 0 && h > 0) {
          const rect: ViewportRect = {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
          };
          AppStorage.setOrCreate<ViewportRect>('rcKeyBarRect', rect);
        }
      })
    }
    .width('100%')
    .alignItems(HorizontalAlign.Center)
    .translate({ x: this.dragOffsetX, y: this.dragOffsetY })
  }
}
