/** Windows set-1 scan codes used by the key bar and the keyboard sink. */
export class Scan {
  static readonly ESC: number = 0x01;
  static readonly BACKSPACE: number = 0x0E;
  static readonly TAB: number = 0x0F;
  static readonly ENTER: number = 0x1C;
  static readonly CTRL: number = 0x1D;
  static readonly SHIFT: number = 0x2A;
  static readonly ALT: number = 0x38;
  static readonly SPACE: number = 0x39;
  static readonly CAPS: number = 0x3A;
  static readonly WIN: number = 0xE05B;
  static readonly HOME: number = 0xE047;
  static readonly UP: number = 0xE048;
  static readonly PGUP: number = 0xE049;
  static readonly LEFT: number = 0xE04B;
  static readonly RIGHT: number = 0xE04D;
  static readonly END: number = 0xE04F;
  static readonly DOWN: number = 0xE050;
  static readonly PGDN: number = 0xE051;
  static readonly DELETE: number = 0xE053;

  static f(n: number): number {
    if (n >= 1 && n <= 10) {
      return 0x3A + n;
    }
    if (n === 11) {
      return 0x57;
    }
    return 0x58;
  }
}

interface LetterRowSpec {
  readonly row: string;
  readonly base: number;
}

const LETTER_ROWS: ReadonlyArray<LetterRowSpec> = [
  { row: 'qwertyuiop', base: 0x10 },
  { row: 'asdfghjkl', base: 0x1E },
  { row: 'zxcvbnm', base: 0x2C },
];

/**
 * US-layout scan code for a character typed while a sticky modifier is active,
 * so Ctrl + "c" from the phone keyboard becomes the real Ctrl+C key, not the text "c".
 * Returns 0 for characters without a key.
 */
export function charToScan(ch: string): number {
  if (ch.length === 0) {
    return 0;
  }
  const c = ch[0].toLowerCase();
  for (let r = 0; r < LETTER_ROWS.length; r++) {
    const spec = LETTER_ROWS[r];
    const idx = spec.row.indexOf(c);
    if (idx >= 0) {
      return spec.base + idx;
    }
  }
  const code = c.charCodeAt(0);
  if (code >= 0x31 && code <= 0x39) {
    return 0x02 + (code - 0x31);
  }
  switch (c) {
    case '0':
      return 0x0B;
    case '-':
      return 0x0C;
    case '=':
      return 0x0D;
    case '[':
      return 0x1A;
    case ']':
      return 0x1B;
    case ';':
      return 0x27;
    case '\'':
      return 0x28;
    case '`':
      return 0x29;
    case '\\':
      return 0x2B;
    case ',':
      return 0x33;
    case '.':
      return 0x34;
    case '/':
      return 0x35;
    case ' ':
      return Scan.SPACE;
    case '\n':
      return Scan.ENTER;
    case '\t':
      return Scan.TAB;
    default:
      return 0;
  }
}

export const MODIFIER_LOCK_WINDOW_MS: number = 380;
export const KEY_REPEAT_INITIAL_DELAY_MS: number = 320;

export function keyRepeatIntervalMs(step: number): number {
  const interval = 110 - step * 11;
  return interval > 55 ? interval : 55;
}

export enum KeyBarModState {
  Off = 'Off',
  Armed = 'Armed',
  Locked = 'Locked',
}

export enum KbTab {
  Ime = 'Ime',
  Pc = 'Pc',
}

export enum MorphImeMode {
  None = 'None',
  Direct = 'Direct',
  Draft = 'Draft',
}

/** One key on the full PC keyboard. `mod` marks Ctrl/Alt/Shift/Win (sticky). */
export interface PcKeyDef {
  readonly label: string;
  readonly scan: number;
  readonly w: number;
  readonly repeat: boolean;
  readonly mod: boolean;
  readonly caps: boolean;
  readonly isLetter: boolean;
  readonly shiftLabel: string | null;
}

export interface PcKeyDefOptions {
  readonly w?: number;
  readonly repeat?: boolean;
  readonly mod?: boolean;
  readonly caps?: boolean;
  readonly isLetter?: boolean;
  readonly shiftLabel?: string | null;
}

export function makePcKey(label: string, scan: number, opts?: PcKeyDefOptions): PcKeyDef {
  return {
    label,
    scan,
    w: opts !== undefined && opts.w !== undefined ? opts.w : 1,
    repeat: opts !== undefined && opts.repeat !== undefined ? opts.repeat : false,
    mod: opts !== undefined && opts.mod !== undefined ? opts.mod : false,
    caps: opts !== undefined && opts.caps !== undefined ? opts.caps : false,
    isLetter: opts !== undefined && opts.isLetter !== undefined ? opts.isLetter : false,
    shiftLabel: opts !== undefined && opts.shiftLabel !== undefined ? opts.shiftLabel : null,
  };
}

function buildLetterKeys(row: string, base: number): PcKeyDef[] {
  const keys: PcKeyDef[] = [];
  for (let i = 0; i < row.length; i++) {
    const ch = row[i];
    keys.push(makePcKey(ch, base + i, { isLetter: true, shiftLabel: ch.toUpperCase() }));
  }
  return keys;
}

function buildDigitKeys(): PcKeyDef[] {
  const digits = '1234567890';
  const shiftChars = ')!@#$%^&*(';
  const keys: PcKeyDef[] = [];
  for (let i = 0; i < digits.length; i++) {
    keys.push(makePcKey(digits[i], 0x02 + i, { shiftLabel: shiftChars[(i + 1) % 10] }));
  }
  return keys;
}

function buildFunctionKeys(): PcKeyDef[] {
  const keys: PcKeyDef[] = [];
  for (let n = 1; n <= 12; n++) {
    keys.push(makePcKey(`F${n}`, Scan.f(n)));
  }
  return keys;
}

export const PC_ROWS: ReadonlyArray<ReadonlyArray<PcKeyDef>> = [
  [makePcKey('Esc', Scan.ESC)].concat(buildFunctionKeys(), [makePcKey('Del', Scan.DELETE, { repeat: true })]),
  [makePcKey('`', 0x29, { shiftLabel: '~' })].concat(
    buildDigitKeys(),
    [
      makePcKey('-', 0x0C, { shiftLabel: '_' }),
      makePcKey('=', 0x0D, { shiftLabel: '+' }),
      makePcKey('Bksp', Scan.BACKSPACE, { w: 1.6, repeat: true }),
    ],
  ),
  [makePcKey('Tab', Scan.TAB, { w: 1.4 })].concat(
    buildLetterKeys('qwertyuiop', 0x10),
    [
      makePcKey('[', 0x1A, { shiftLabel: '{' }),
      makePcKey(']', 0x1B, { shiftLabel: '}' }),
      makePcKey('\\', 0x2B, { w: 1.2, shiftLabel: '|' }),
    ],
  ),
  [makePcKey('Caps', Scan.CAPS, { w: 1.7, caps: true })].concat(
    buildLetterKeys('asdfghjkl', 0x1E),
    [
      makePcKey(';', 0x27, { shiftLabel: ':' }),
      makePcKey('\'', 0x28, { shiftLabel: '"' }),
      makePcKey('Enter', Scan.ENTER, { w: 1.9 }),
    ],
  ),
  [makePcKey('Shift', Scan.SHIFT, { w: 2.4, mod: true })].concat(
    buildLetterKeys('zxcvbnm', 0x2C),
    [
      makePcKey(',', 0x33, { shiftLabel: '<' }),
      makePcKey('.', 0x34, { shiftLabel: '>' }),
      makePcKey('/', 0x35, { shiftLabel: '?' }),
      makePcKey('↑', Scan.UP, { w: 1.2, repeat: true }),
      makePcKey('Home', Scan.HOME),
    ],
  ),
  [
    makePcKey('Ctrl', Scan.CTRL, { w: 1.4, mod: true }),
    makePcKey('Win', Scan.WIN, { w: 1.2, mod: true }),
    makePcKey('Alt', Scan.ALT, { w: 1.2, mod: true }),
    makePcKey('Space', Scan.SPACE, { w: 6.2 }),
    makePcKey('←', Scan.LEFT, { w: 1.2, repeat: true }),
    makePcKey('↓', Scan.DOWN, { w: 1.2, repeat: true }),
    makePcKey('→', Scan.RIGHT, { w: 1.2, repeat: true }),
    makePcKey('End', Scan.END),
  ],
];

export interface MorphShortcutDef {
  readonly id: string;
  readonly labelZh: string;
  readonly labelEn: string;
  readonly modifierScan: number | null;
  readonly mods: ReadonlyArray<number>;
  readonly scan: number;
  readonly danger: boolean;
  readonly isCustom: boolean;
}

export interface MorphShortcutOptions {
  readonly modifierScan?: number | null;
  readonly mods?: ReadonlyArray<number>;
  readonly scan?: number;
  readonly danger?: boolean;
  readonly isCustom?: boolean;
}

export function makeMorphShortcut(
  id: string,
  labelZh: string,
  labelEn: string,
  opts?: MorphShortcutOptions,
): MorphShortcutDef {
  return {
    id,
    labelZh,
    labelEn,
    modifierScan: opts !== undefined && opts.modifierScan !== undefined ? opts.modifierScan : null,
    mods: opts !== undefined && opts.mods !== undefined ? opts.mods.slice() : [],
    scan: opts !== undefined && opts.scan !== undefined ? opts.scan : 0,
    danger: opts !== undefined && opts.danger !== undefined ? opts.danger : false,
    isCustom: opts !== undefined && opts.isCustom !== undefined ? opts.isCustom : false,
  };
}

export const ALL_MORPH_KEYS: ReadonlyArray<MorphShortcutDef> = [
  // 常用编辑 & 切换
  makeMorphShortcut('copy', '复制', 'Copy', { mods: [Scan.CTRL], scan: 0x2E }),
  makeMorphShortcut('paste', '粘贴', 'Paste', { mods: [Scan.CTRL], scan: 0x2F }),
  makeMorphShortcut('undo', '撤销', 'Undo', { mods: [Scan.CTRL], scan: 0x2C }),
  makeMorphShortcut('all', '全选', 'All', { mods: [Scan.CTRL], scan: 0x1E }),
  makeMorphShortcut('esc', 'Esc', 'Esc', { scan: Scan.ESC }),
  makeMorphShortcut('wintab', 'Alt+Tab', 'Alt+Tab', { mods: [Scan.ALT], scan: Scan.TAB }),
  makeMorphShortcut('tab', 'Tab', 'Tab', { scan: Scan.TAB }),
  makeMorphShortcut('ctrl', 'Ctrl', 'Ctrl', { modifierScan: Scan.CTRL }),
  // 编辑 & 删除
  makeMorphShortcut('bksp', '退格', 'Bksp', { scan: Scan.BACKSPACE }),
  makeMorphShortcut('del', 'DEL', 'DEL', { scan: Scan.DELETE }),
  makeMorphShortcut('enter', '回车', 'Enter', { scan: Scan.ENTER }),
  makeMorphShortcut('space', '空格', 'Space', { scan: Scan.SPACE }),
  makeMorphShortcut('cut', '剪切', 'Cut', { mods: [Scan.CTRL], scan: 0x2D }),
  makeMorphShortcut('redo', '重做', 'Redo', { mods: [Scan.CTRL], scan: 0x15 }),
  makeMorphShortcut('redo_shift', '重做', 'Ctrl+⇧+Z', { mods: [Scan.CTRL, Scan.SHIFT], scan: 0x2C }),
  makeMorphShortcut('save', '保存', 'Save', { mods: [Scan.CTRL], scan: 0x1F }),
  makeMorphShortcut('find', '查找', 'Find', { mods: [Scan.CTRL], scan: 0x21 }),
  makeMorphShortcut('replace', '替换', 'Replace', { mods: [Scan.CTRL], scan: 0x23 }),
  // 方向 & 翻页导航
  makeMorphShortcut('left', '←', '←', { scan: Scan.LEFT }),
  makeMorphShortcut('up', '↑', '↑', { scan: Scan.UP }),
  makeMorphShortcut('down', '↓', '↓', { scan: Scan.DOWN }),
  makeMorphShortcut('right', '→', '→', { scan: Scan.RIGHT }),
  makeMorphShortcut('home', 'Home', 'Home', { scan: Scan.HOME }),
  makeMorphShortcut('end', 'End', 'End', { scan: Scan.END }),
  makeMorphShortcut('pgup', 'PgUp', 'PgUp', { scan: 0xE049 }),
  makeMorphShortcut('pgdn', 'PgDn', 'PgDn', { scan: 0xE051 }),
  // 粘滞修饰键
  makeMorphShortcut('shift', 'Shift', 'Shift', { modifierScan: Scan.SHIFT }),
  makeMorphShortcut('alt', 'Alt', 'Alt', { modifierScan: Scan.ALT }),
  makeMorphShortcut('win', 'Win', 'Win', { modifierScan: Scan.WIN }),
  // Windows & 系统快捷键
  makeMorphShortcut('desk', 'Win+D', 'Win+D', { mods: [Scan.WIN], scan: 0x20 }),
  makeMorphShortcut('win_m', 'Win+M', 'Win+M', { mods: [Scan.WIN], scan: 0x32 }),
  makeMorphShortcut('explorer', 'Win+E', 'Win+E', { mods: [Scan.WIN], scan: 0x12 }),
  makeMorphShortcut('win_v', 'Win+V', 'Win+V', { mods: [Scan.WIN], scan: 0x2F }),
  makeMorphShortcut('win_r', 'Win+R', 'Win+R', { mods: [Scan.WIN], scan: 0x13 }),
  makeMorphShortcut('win_i', 'Win+I', 'Win+I', { mods: [Scan.WIN], scan: 0x17 }),
  makeMorphShortcut('win_x', 'Win+X', 'Win+X', { mods: [Scan.WIN], scan: 0x2D }),
  makeMorphShortcut('win_space', '切换输入法', 'Win+Space', { mods: [Scan.WIN], scan: Scan.SPACE }),
  makeMorphShortcut('taskview', 'Win+Tab', 'Win+Tab', { mods: [Scan.WIN], scan: Scan.TAB }),
  makeMorphShortcut('win_left', 'Win+←', 'Win+←', { mods: [Scan.WIN], scan: Scan.LEFT }),
  makeMorphShortcut('win_right', 'Win+→', 'Win+→', { mods: [Scan.WIN], scan: Scan.RIGHT }),
  makeMorphShortcut('win_up', 'Win+↑', 'Win+↑', { mods: [Scan.WIN], scan: Scan.UP }),
  makeMorphShortcut('minwin', 'Win+↓', 'Win+↓', { mods: [Scan.WIN], scan: Scan.DOWN }),
  makeMorphShortcut('shot', 'Win+Shift+S', 'Win+Shift+S', { mods: [Scan.WIN, Scan.SHIFT], scan: 0x1F }),
  makeMorphShortcut('lock', 'Win+L', 'Win+L', { mods: [Scan.WIN], scan: 0x26 }),
  makeMorphShortcut('prtsc', 'PrtSc', 'PrtSc', { scan: 0xE037 }),
  // 浏览器 / 功能键 / 系统
  makeMorphShortcut('ctrl_tab', 'Ctrl+Tab', 'Ctrl+Tab', { mods: [Scan.CTRL], scan: Scan.TAB }),
  makeMorphShortcut('newtab', 'Ctrl+T', 'Ctrl+T', { mods: [Scan.CTRL], scan: 0x14 }),
  makeMorphShortcut('clstab', 'Ctrl+W', 'Ctrl+W', { mods: [Scan.CTRL], scan: 0x11 }),
  makeMorphShortcut('reopen_tab', 'Ctrl+Shift+T', 'Ctrl+Shift+T', { mods: [Scan.CTRL, Scan.SHIFT], scan: 0x14 }),
  makeMorphShortcut('refresh', 'F5', 'F5', { scan: Scan.f(5) }),
  makeMorphShortcut('rename', 'F2', 'F2', { scan: Scan.f(2) }),
  makeMorphShortcut('f11', 'F11', 'F11', { scan: Scan.f(11) }),
  makeMorphShortcut('f12', 'F12', 'F12', { scan: Scan.f(12) }),
  makeMorphShortcut('task', 'Ctrl+Shift+Esc', 'Ctrl+Shift+Esc', { mods: [Scan.CTRL, Scan.SHIFT], scan: Scan.ESC }),
  makeMorphShortcut('close', 'Alt+F4', 'Alt+F4', { mods: [Scan.ALT], scan: Scan.f(4), danger: true }),
  makeMorphShortcut('cad', 'Ctrl+Alt+Del', 'Ctrl+Alt+Del', { mods: [Scan.CTRL, Scan.ALT], scan: Scan.DELETE, danger: true }),
];

export const DEFAULT_MORPH_KEY_IDS: ReadonlyArray<string> = [
  'copy',
  'paste',
  'enter',
  'bksp',
  'all',
  'del',
  'undo',
];

export const REPEAT_MORPH_KEY_IDS: ReadonlySet<string> = new Set<string>([
  'bksp',
  'del',
  'left',
  'up',
  'down',
  'right',
  'space',
]);

export const MIN_MORPH_WIDTH_PCT: number = 50;
export const MAX_MORPH_WIDTH_PCT: number = 100;
export const DEFAULT_MORPH_WIDTH_PCT: number = 80;
export const MORPH_DRAFT_SENTINEL: string = '\u200B';

export const MORPH_PREFS_NAME: string = 'rc_fullscreen_capsule';
export const WINDOWS_MORPH_KEY_ORDER: string = 'p3m_sc_order_v4';
export const WINDOWS_MORPH_KEY_WIDTH_PCT: string = 'p3m_wide_width_pct_v2';
export const WINDOWS_MORPH_KEY_CUSTOM: string = 'p3m_custom_keys_v1';

export interface CustomKeyChoice {
  readonly label: string;
  readonly scan: number;
}

function buildCustomKeyChoices(): CustomKeyChoice[] {
  const list: CustomKeyChoice[] = [];
  for (let code = 0x41; code <= 0x5A; code++) {
    const ch = String.fromCharCode(code);
    list.push({ label: ch, scan: charToScan(ch) });
  }
  for (let code = 0x30; code <= 0x39; code++) {
    const ch = String.fromCharCode(code);
    list.push({ label: ch, scan: charToScan(ch) });
  }
  for (let n = 1; n <= 12; n++) {
    list.push({ label: `F${n}`, scan: Scan.f(n) });
  }
  list.push({ label: 'Tab', scan: Scan.TAB });
  list.push({ label: 'Enter', scan: Scan.ENTER });
  list.push({ label: 'Space', scan: Scan.SPACE });
  list.push({ label: 'Esc', scan: Scan.ESC });
  list.push({ label: 'Bksp', scan: Scan.BACKSPACE });
  list.push({ label: 'DEL', scan: Scan.DELETE });
  list.push({ label: '←', scan: Scan.LEFT });
  list.push({ label: '↑', scan: Scan.UP });
  list.push({ label: '↓', scan: Scan.DOWN });
  list.push({ label: '→', scan: Scan.RIGHT });
  list.push({ label: 'Home', scan: Scan.HOME });
  list.push({ label: 'End', scan: Scan.END });
  list.push({ label: 'PgUp', scan: Scan.PGUP });
  list.push({ label: 'PgDn', scan: Scan.PGDN });
  list.push({ label: 'PrtSc', scan: 0xE037 });
  list.push({ label: 'Ins', scan: 0xE052 });
  const punct = ',./;\'[]\\`-=';
  for (let i = 0; i < punct.length; i++) {
    const ch = punct[i];
    list.push({ label: ch, scan: charToScan(ch) });
  }
  return list;
}

export const CUSTOM_KEY_CHOICES: ReadonlyArray<CustomKeyChoice> = buildCustomKeyChoices();

interface RawCustomKeyJson {
  id?: string | number | boolean | null;
  label?: string | number | boolean | null;
  scan?: number | string | boolean | null;
  mods?: ReadonlyArray<number | string | boolean | null> | null;
}

export function parseMorphCustomKeys(raw: string | null | undefined): MorphShortcutDef[] {
  if (raw === null || raw === undefined || raw.length === 0) {
    return [];
  }
  try {
    const parsed: RawCustomKeyJson[] = JSON.parse(raw) as RawCustomKeyJson[];
    if (!Array.isArray(parsed)) {
      return [];
    }
    const result: MorphShortcutDef[] = [];
    for (let i = 0; i < parsed.length; i++) {
      const item = parsed[i];
      if (item === null || typeof item !== 'object') {
        continue;
      }
      const id = typeof item.id === 'string' ? item.id : '';
      if (!id.startsWith('custom_')) {
        continue;
      }
      const label = typeof item.label === 'string' ? item.label.trim() : '';
      if (label.length === 0) {
        continue;
      }
      const scan = typeof item.scan === 'number' && Number.isFinite(item.scan) ? Math.trunc(item.scan) : 0;
      if (scan === 0) {
        continue;
      }
      const mods: number[] = [];
      if (Array.isArray(item.mods)) {
        for (let j = 0; j < item.mods.length; j++) {
          const m = item.mods[j];
          if (typeof m === 'number' && Number.isFinite(m)) {
            const mi = Math.trunc(m);
            if (mi !== 0) {
              mods.push(mi);
            }
          }
        }
      }
      result.push(
        makeMorphShortcut(id, label, label, {
          mods,
          scan,
          isCustom: true,
        }),
      );
    }
    return result;
  } catch {
    return [];
  }
}

export function serializeMorphCustomKeys(keys: ReadonlyArray<MorphShortcutDef>): string {
  const payload: Array<{ id: string; label: string; scan: number; mods: number[] }> = [];
  for (let i = 0; i < keys.length; i++) {
    const k = keys[i];
    payload.push({
      id: k.id,
      label: k.labelEn,
      scan: k.scan,
      mods: k.mods.slice(),
    });
  }
  return JSON.stringify(payload);
}

export function parseMorphOrder(
  raw: string | null | undefined,
  catalogue: ReadonlyArray<MorphShortcutDef>,
  defaultIds: ReadonlyArray<string>,
  customKeys: ReadonlyArray<MorphShortcutDef> = [],
): string[] {
  if (raw === null || raw === undefined) {
    return defaultIds.slice();
  }
  const valid: Set<string> = new Set<string>();
  for (let i = 0; i < catalogue.length; i++) {
    valid.add(catalogue[i].id);
  }
  for (let i = 0; i < customKeys.length; i++) {
    valid.add(customKeys[i].id);
  }
  const seen: Set<string> = new Set<string>();
  const parsed: string[] = [];
  const parts = raw.split(',');
  for (let i = 0; i < parts.length; i++) {
    const id = parts[i].trim();
    if (valid.has(id) && !seen.has(id)) {
      seen.add(id);
      parsed.push(id);
    }
  }
  return parsed.length > 0 ? parsed : defaultIds.slice();
}

export function parseWindowsMorphOrder(
  raw: string | null | undefined,
  customKeys: ReadonlyArray<MorphShortcutDef> = [],
): string[] {
  return parseMorphOrder(raw, ALL_MORPH_KEYS, DEFAULT_MORPH_KEY_IDS, customKeys);
}

export function clampMorphWidthPct(pct: number): number {
  const intPct = Number.isFinite(pct) ? Math.trunc(pct) : DEFAULT_MORPH_WIDTH_PCT;
  if (intPct < MIN_MORPH_WIDTH_PCT) {
    return MIN_MORPH_WIDTH_PCT;
  }
  if (intPct > MAX_MORPH_WIDTH_PCT) {
    return MAX_MORPH_WIDTH_PCT;
  }
  return intPct;
}

export interface ModifierStateMachineOptions {
  readonly states: Map<number, KeyBarModState>;
  readonly onSendKey: (scan: number, down: boolean) => void;
  readonly onTapKey: (scan: number) => void;
  readonly onSendText?: (text: string) => void;
  readonly macHost?: () => boolean;
  readonly clockMs?: () => number;
}

/**
 * Unified modifier state machine for Ctrl / Alt / Shift / Win:
 * - Short tap (< 380ms, no companion input):
 *     - Ctrl / Alt / Shift (and Mac ⌃):
 *         - Off -> Armed (zero wire packets; one-shot wraps next key or click).
 *         - Armed -> Locked when tapped again within MODIFIER_LOCK_WINDOW_MS (sends KeyDown;
 *           stays held until next tap or releaseAll).
 *         - Armed -> Off when tapped again after MODIFIER_LOCK_WINDOW_MS (zero wire packets).
 *         - Locked -> Off (sends KeyUp).
 *     - Win on Windows: Off -> atomic Win tap (opens Start Menu); Armed/Locked -> Off cleanly.
 * - Holding a modifier finger down never auto-locks:
 *     - With a companion key or pointer action: promoteHeldModifiersForChord sends KeyDown
 *       right before the companion input, stays held for repeated chords (e.g. Alt+Tabx3 or
 *       Ctrl+multi-click), and sends KeyUp + returns to Off on finger lift.
 *     - Held >= MODIFIER_LOCK_WINDOW_MS and lifted alone without companion input: cancels cleanly
 *       without locking (or opening Start Menu on Win).
 * - Mac host (macHost): Win is ⌃ Control there, so it behaves like Ctrl / Alt / Shift.
 */
export class ModifierStateMachine {
  private readonly states: Map<number, KeyBarModState>;
  private readonly onSendKey: (scan: number, down: boolean) => void;
  private readonly onTapKey: (scan: number) => void;
  private readonly onSendText: (text: string) => void;
  private readonly macHost: () => boolean;
  private readonly clockMs: () => number;

  private readonly pressedModifiers: Set<number> = new Set<number>();
  private readonly chordActiveModifiers: Set<number> = new Set<number>();
  private readonly wireDownModifiers: Set<number> = new Set<number>();
  private readonly downAtMs: Map<number, number> = new Map<number, number>();
  private readonly armedAtMs: Map<number, number> = new Map<number, number>();
  private gestureGeneration: number = 0;

  constructor(options: ModifierStateMachineOptions) {
    this.states = options.states;
    this.onSendKey = options.onSendKey;
    this.onTapKey = options.onTapKey;
    this.onSendText = options.onSendText !== undefined ? options.onSendText : (_text: string): void => {};
    this.macHost = options.macHost !== undefined ? options.macHost : (): boolean => false;
    this.clockMs = options.clockMs !== undefined ? options.clockMs : (): number => Date.now();
  }

  /** The Windows-only Win rules: a lone short tap opens Start; holding with a key fires a chord. */
  private isStartKey(scan: number): boolean {
    return scan === Scan.WIN && !this.macHost();
  }

  private ensureWireDown(scan: number): void {
    if (!this.wireDownModifiers.has(scan)) {
      this.wireDownModifiers.add(scan);
      this.onSendKey(scan, true);
    }
  }

  private ensureWireUp(scan: number): void {
    if (this.wireDownModifiers.delete(scan)) {
      this.onSendKey(scan, false);
    }
  }

  hasActiveModifier(): boolean {
    if (this.pressedModifiers.size > 0) {
      return true;
    }
    let active = false;
    this.states.forEach((st: KeyBarModState): void => {
      if (st !== KeyBarModState.Off) {
        active = true;
      }
    });
    return active;
  }

  onModifierDown(scan: number): number {
    this.pressedModifiers.add(scan);
    this.chordActiveModifiers.delete(scan);
    this.downAtMs.set(scan, this.clockMs());
    return this.gestureGeneration;
  }

  /** Retained for call-site compatibility; holding a modifier no longer auto-locks. */
  onModifierLongPress(_scan: number, _gesture: number = this.gestureGeneration): boolean {
    return false;
  }

  onModifierUp(
    scan: number,
    canceled: boolean = false,
    gesture: number = this.gestureGeneration,
  ): void {
    if (gesture !== this.gestureGeneration) {
      return;
    }
    const wasPressed = this.pressedModifiers.delete(scan);
    const downAt = this.downAtMs.get(scan);
    this.downAtMs.delete(scan);
    if (this.chordActiveModifiers.delete(scan)) {
      this.ensureWireUp(scan);
      this.armedAtMs.delete(scan);
      this.states.set(scan, KeyBarModState.Off);
      return;
    }
    if (!wasPressed || canceled) {
      return;
    }

    const now = this.clockMs();
    const heldMs = downAt !== undefined ? Math.max(now - downAt, 0) : 0;
    const isLongHold = heldMs >= MODIFIER_LOCK_WINDOW_MS;

    const prevRaw = this.states.get(scan);
    const prev = prevRaw !== undefined ? prevRaw : KeyBarModState.Off;
    if (this.isStartKey(scan)) {
      switch (prev) {
        case KeyBarModState.Off:
          if (!isLongHold) {
            this.onTapKey(Scan.WIN);
          }
          break;
        case KeyBarModState.Armed:
          this.armedAtMs.delete(scan);
          this.states.set(scan, KeyBarModState.Off);
          break;
        case KeyBarModState.Locked:
          this.ensureWireUp(scan);
          this.armedAtMs.delete(scan);
          this.states.set(scan, KeyBarModState.Off);
          break;
      }
    } else {
      switch (prev) {
        case KeyBarModState.Off:
          if (!isLongHold) {
            this.states.set(scan, KeyBarModState.Armed);
            this.armedAtMs.set(scan, now);
          }
          break;
        case KeyBarModState.Armed: {
          const lastArmed = this.armedAtMs.get(scan);
          this.armedAtMs.delete(scan);
          const withinWindow =
            !isLongHold && lastArmed !== undefined && now - lastArmed <= MODIFIER_LOCK_WINDOW_MS;
          if (withinWindow) {
            this.states.set(scan, KeyBarModState.Locked);
            this.ensureWireDown(scan);
          } else {
            this.states.set(scan, KeyBarModState.Off);
          }
          break;
        }
        case KeyBarModState.Locked:
          this.ensureWireUp(scan);
          this.armedAtMs.delete(scan);
          this.states.set(scan, KeyBarModState.Off);
          break;
      }
    }
  }

  /**
   * Promotes any currently held modifier fingers into active Hold-Chord state and sends their
   * KeyDown immediately before a companion key or mouse event.
   */
  promoteHeldModifiersForChord(): void {
    const pressed: number[] = Array.from(this.pressedModifiers);
    for (let i = 0; i < pressed.length; i++) {
      const scan = pressed[i];
      this.chordActiveModifiers.add(scan);
      if (this.states.get(scan) !== KeyBarModState.Locked) {
        this.states.set(scan, KeyBarModState.Armed);
      }
      this.ensureWireDown(scan);
    }
  }

  /** Atomically fires a single key wrapped in any Armed modifiers, preserving Locked/HoldChord mods. */
  fireKey(scan: number): void {
    this.promoteHeldModifiersForChord();
    const armedToWrap: number[] = [];
    this.states.forEach((st: KeyBarModState, key: number): void => {
      if (st === KeyBarModState.Armed && !this.wireDownModifiers.has(key)) {
        armedToWrap.push(key);
      }
    });
    for (let i = 0; i < armedToWrap.length; i++) {
      this.onSendKey(armedToWrap[i], true);
    }
    this.onTapKey(scan);
    for (let i = armedToWrap.length - 1; i >= 0; i--) {
      this.onSendKey(armedToWrap[i], false);
    }
    this.clearUnheldArmed();
  }

  /** Atomically fires a shortcut chord (e.g. Ctrl+C, Ctrl+Shift+Esc) while respecting active mods. */
  fireChord(mods: ReadonlyArray<number>, scan: number): void {
    this.promoteHeldModifiersForChord();
    const modSet: Set<number> = new Set<number>(mods);
    const armedToWrap: number[] = [];
    this.states.forEach((st: KeyBarModState, key: number): void => {
      if (st === KeyBarModState.Armed && !this.wireDownModifiers.has(key) && !modSet.has(key)) {
        armedToWrap.push(key);
      }
    });
    const chordModsToWrap: number[] = [];
    for (let i = 0; i < mods.length; i++) {
      const m = mods[i];
      if (!this.wireDownModifiers.has(m)) {
        chordModsToWrap.push(m);
      }
    }
    const allToWrap = armedToWrap.concat(chordModsToWrap);
    for (let i = 0; i < allToWrap.length; i++) {
      this.onSendKey(allToWrap[i], true);
    }
    this.onTapKey(scan);
    for (let i = allToWrap.length - 1; i >= 0; i--) {
      this.onSendKey(allToWrap[i], false);
    }
    this.clearUnheldArmed();
  }

  /** Fires ASCII text as chord keys while modifiers are active, then clears Armed modifiers. */
  fireModifierChordText(text: string): void {
    this.promoteHeldModifiersForChord();
    const armedToWrap: number[] = [];
    this.states.forEach((st: KeyBarModState, key: number): void => {
      if (st === KeyBarModState.Armed && !this.wireDownModifiers.has(key)) {
        armedToWrap.push(key);
      }
    });
    for (let i = 0; i < armedToWrap.length; i++) {
      this.onSendKey(armedToWrap[i], true);
    }
    for (let i = 0; i < text.length; i++) {
      const ch = text[i];
      const scan = charToScan(ch);
      if (scan !== 0) {
        this.onTapKey(scan);
      } else {
        this.onSendText(ch);
      }
    }
    for (let i = armedToWrap.length - 1; i >= 0; i--) {
      this.onSendKey(armedToWrap[i], false);
    }
    this.clearUnheldArmed();
  }

  /** Clears one-shot Armed modifiers (zero wire packets since Armed never sent KeyDown). */
  releaseArmed(): void {
    this.clearUnheldArmed();
  }

  private clearUnheldArmed(): void {
    const toClear: number[] = [];
    this.states.forEach((st: KeyBarModState, key: number): void => {
      if (
        st === KeyBarModState.Armed &&
        !this.chordActiveModifiers.has(key) &&
        !this.wireDownModifiers.has(key)
      ) {
        toClear.push(key);
      }
    });
    for (let i = 0; i < toClear.length; i++) {
      const m = toClear[i];
      this.armedAtMs.delete(m);
      this.states.set(m, KeyBarModState.Off);
    }
  }

  /** Releases every modifier currently held on the wire and resets all UI states to Off. */
  releaseAll(): void {
    const downList: number[] = Array.from(this.wireDownModifiers);
    for (let i = 0; i < downList.length; i++) {
      this.onSendKey(downList[i], false);
    }
    this.resetAfterGlobalRelease();
  }

  /** The global ReleaseAll handles the wire state. Forget old fingers and locks without sending KeyUp. */
  resetAfterGlobalRelease(): void {
    // A delayed callback from either keyboard bar must not act on a new press of the same key.
    this.gestureGeneration++;
    this.wireDownModifiers.clear();
    this.pressedModifiers.clear();
    this.chordActiveModifiers.clear();
    this.downAtMs.clear();
    this.armedAtMs.clear();
    const keys: number[] = Array.from(this.states.keys());
    for (let i = 0; i < keys.length; i++) {
      this.states.set(keys[i], KeyBarModState.Off);
    }
  }
}

/** Half-open UTF-16 deletion span `[start, end)` inside the local composing buffer. */
export interface DraftDeleteSpan {
  readonly start: number;
  readonly end: number;
}

// Values from HarmonyOS inputDevice.KeyboardType (available since API 9).
export enum OhosKeyboardType {
  Unknown = 1,
  Alphabetic = 2,
  Digital = 3,
}

export interface InputDeviceCaps {
  readonly keyboardType: number;
  readonly hasKeyboardSource: boolean;
  readonly hasJoystickSource: boolean;
  readonly isVirtual: boolean;
}

export type InputDevices = Map<number, InputDeviceCaps>;

export function hasTypingKeyboard(devices: InputDevices): boolean {
  for (const device of devices.values()) {
    if (!device.isVirtual && (device.keyboardType === OhosKeyboardType.Alphabetic ||
      (device.keyboardType === OhosKeyboardType.Unknown && device.hasKeyboardSource && !device.hasJoystickSource))) {
      return true;
    }
  }
  return false;
}

/** Only the newest enumeration can replace the complete snapshot. */
export class InputDeviceScan {
  private generation: number = 0;

  invalidate(): void {
    this.generation++;
  }

  async refresh(list: () => Promise<number[]>, read: (id: number) => InputDeviceCaps,
    publish: (devices: InputDevices) => void): Promise<void> {
    const generation = ++this.generation;
    let ids: number[];
    try {
      ids = await list();
    } catch {
      ids = [];
    }
    if (generation !== this.generation) {
      return;
    }
    const devices: InputDevices = new Map<number, InputDeviceCaps>();
    for (const id of ids) {
      try {
        devices.set(id, read(id));
      } catch {
        // The device can disappear between the list and detail queries.
      }
    }
    publish(devices);
  }
}

export enum DesktopKeyRoute { Local, Keyboard, Gamepad }

export function desktopKeyRoute(device: InputDeviceCaps | undefined, keyboardSource: boolean,
  unknownSource: boolean, scan: number, gamepadKey: number | null): DesktopKeyRoute {
  if (device === undefined || device.isVirtual) {
    return DesktopKeyRoute.Local;
  }
  const keyboard = scan !== 0 && (device.keyboardType === OhosKeyboardType.Alphabetic ||
    device.keyboardType === OhosKeyboardType.Digital ||
    (device.keyboardType === OhosKeyboardType.Unknown && device.hasKeyboardSource));
  const gamepad = gamepadKey !== null && device.hasJoystickSource;
  if (keyboard && (keyboardSource || (unknownSource && !gamepad))) {
    return DesktopKeyRoute.Keyboard;
  }
  if (gamepad && (!keyboard || (!keyboardSource && !unknownSource))) {
    return DesktopKeyRoute.Gamepad;
  }
  return DesktopKeyRoute.Local;
}

export function shouldHandleMouseBackKey(scanCode: number, keyboardType: number): boolean {
  return scanCode !== 1 && keyboardType !== OhosKeyboardType.Alphabetic;
}

function isHighSurrogate(code: number): boolean {
  return code >= 0xD800 && code <= 0xDBFF;
}

function isLowSurrogate(code: number): boolean {
  return code >= 0xDC00 && code <= 0xDFFF;
}

function nextCodePointIndex(text: string, index: number): number {
  if (index >= text.length) {
    return text.length;
  }
  const first = text.charCodeAt(index);
  if (isHighSurrogate(first) && index + 1 < text.length && isLowSurrogate(text.charCodeAt(index + 1))) {
    return index + 2;
  }
  return index + 1;
}

function prevCodePointIndex(text: string, index: number): number {
  if (index <= 0) {
    return 0;
  }
  const prev = text.charCodeAt(index - 1);
  if (isLowSurrogate(prev) && index - 2 >= 0 && isHighSurrogate(text.charCodeAt(index - 2))) {
    return index - 2;
  }
  return index - 1;
}

/**
 * Computes the UTF-16 `[start, end)` range to remove inside a non-empty composing buffer on
 * Backspace (`forward = false`) or Forward-Delete (`forward = true`), or `null` if nothing
 * can be deleted.
 *
 * - Deletes the active selection if `rawSelStart != rawSelEnd`.
 * - Falls back to deleting from the end/start if selection indices are invalid (`< 0`).
 * - Steps by full Unicode code points so surrogate pairs (emoji) are deleted cleanly.
 */
export function computeDraftDeleteRange(
  text: string,
  rawSelStart: number,
  rawSelEnd: number,
  forward: boolean,
): DraftDeleteSpan | null {
  const len = text.length;
  if (len === 0) {
    return null;
  }
  const hasValidSel =
    rawSelStart >= 0 && rawSelStart <= len && rawSelEnd >= 0 && rawSelEnd <= len;
  if (hasValidSel) {
    const start = Math.min(rawSelStart, rawSelEnd);
    const end = Math.max(rawSelStart, rawSelEnd);
    if (end > start) {
      return { start, end };
    }
    if (forward) {
      return start >= len ? null : { start, end: nextCodePointIndex(text, start) };
    }
    return start <= 0 ? null : { start: prevCodePointIndex(text, start), end: start };
  }
  if (forward) {
    return { start: 0, end: nextCodePointIndex(text, 0) };
  }
  return { start: prevCodePointIndex(text, len), end: len };
}

/**
 * If an IME calls `deleteSurroundingText(before, after)` while text is selected (e.g. OEM IMEs
 * pressing Backspace with `"12#"` highlighted), standard input connections only delete
 * characters outside the selection (doing nothing when `selectionStart == 0`). Returns the
 * selected `[start, end)` span to delete instead, or `null` to let the standard implementation run.
 */
export function selectedRangeForDeleteSurrounding(
  textLength: number,
  rawSelStart: number,
  rawSelEnd: number,
  beforeLength: number,
  afterLength: number,
): DraftDeleteSpan | null {
  if (textLength <= 0 || (beforeLength <= 0 && afterLength <= 0)) {
    return null;
  }
  if (rawSelStart < 0 || rawSelStart > textLength || rawSelEnd < 0 || rawSelEnd > textLength) {
    return null;
  }
  const start = Math.min(rawSelStart, rawSelEnd);
  const end = Math.max(rawSelStart, rawSelEnd);
  return end > start ? { start, end } : null;
}

/** Only the latest InputConnection may reach the editor. Posted work also belongs to a route. */
export class DirectImeConnections {
  private _generation: number = 0;
  private retire: (() => void) | null = null;

  get generation(): number {
    return this._generation;
  }

  get connected(): boolean {
    return this.retire !== null;
  }

  replace(next: (() => void) | null): void {
    const old = this.retire;
    this.retire = next;
    if (old !== null) {
      old();
    }
  }

  discard(): void {
    this._generation++;
    this.replace(null);
  }

  runIfCurrent(captured: number, action: () => void): void {
    if (captured === this._generation) {
      action();
    }
  }
}

export function shouldSkipRedundantDirectImeShow(
  imeVisible: boolean,
  hasLiveConnection: boolean,
): boolean {
  return imeVisible && hasLiveConnection;
}
