import {
  ALL_MORPH_KEYS,
  DEFAULT_MORPH_KEY_IDS,
  Scan,
  WINDOWS_MORPH_KEY_CUSTOM,
  WINDOWS_MORPH_KEY_ORDER,
  charToScan,
  makeMorphShortcut,
  makePcKey,
  parseMorphCustomKeys,
  parseMorphOrder,
  parseWindowsMorphOrder,
  serializeMorphCustomKeys,
} from './RemoteKeyboardLogic';
import type { CustomKeyChoice, MorphShortcutDef, PcKeyDef } from './RemoteKeyboardLogic';

/*
 * Keys for a Mac host (`RcUiState.hostMac`). The wire still carries PC set-1 scans; the Mac host maps
 * them by function: Ctrl -> ⌘ Command, Win -> ⌃ Control, Alt -> ⌥ Option, Backspace -> delete ⌫,
 * Delete -> forward delete ⌦. So ⌘C is sent as Ctrl+C and ⌃↑ as Win+Up.
 * Everything for a Windows host stays in RemoteKeyboardLogic.ts.
 */

/** PC scans as the Mac host reads them. */
export class MacScan {
  static readonly COMMAND: number = Scan.CTRL;
  static readonly CONTROL: number = Scan.WIN;
  static readonly OPTION: number = Scan.ALT;
  static readonly SHIFT: number = Scan.SHIFT;

  /** PC right Ctrl: the right ⌘ Command. */
  static readonly RIGHT_COMMAND: number = 0xE01D;

  /** PC right Alt: the right ⌥ Option. */
  static readonly RIGHT_OPTION: number = 0xE038;
}

export interface MacModifierSymbol {
  readonly scan: number;
  readonly symbol: string;
}

/** Apple's modifier order (⌃ ⌥ ⇧ ⌘) and the PC scan each one is sent as. */
export const MAC_MODIFIER_SYMBOLS: ReadonlyArray<MacModifierSymbol> = [
  { scan: MacScan.CONTROL, symbol: '⌃' },
  { scan: MacScan.OPTION, symbol: '⌥' },
  { scan: MacScan.SHIFT, symbol: '⇧' },
  { scan: MacScan.COMMAND, symbol: '⌘' },
];

/** Mac menu notation for a shortcut, e.g. `[SHIFT, CTRL] + "Z"` -> `⇧⌘Z`. */
export function macComboLabel(mods: ReadonlyArray<number>, key: string): string {
  const modSet: Set<number> = new Set<number>(mods);
  let prefix = '';
  for (let i = 0; i < MAC_MODIFIER_SYMBOLS.length; i++) {
    const entry = MAC_MODIFIER_SYMBOLS[i];
    if (modSet.has(entry.scan)) {
      prefix += entry.symbol;
    }
  }
  return `${prefix}${key}`;
}

// ---- Full keyboard (the PC tab of RemoteKeyBar) ----

function macLetters(row: string, base: number): PcKeyDef[] {
  const keys: PcKeyDef[] = [];
  for (let i = 0; i < row.length; i++) {
    const ch = row[i];
    keys.push(makePcKey(ch, base + i, { isLetter: true, shiftLabel: ch.toUpperCase() }));
  }
  return keys;
}

function macFunctionKeys(): PcKeyDef[] {
  const keys: PcKeyDef[] = [];
  for (let n = 1; n <= 12; n++) {
    keys.push(makePcKey(`F${n}`, Scan.f(n)));
  }
  return keys;
}

function macDigitKeys(): PcKeyDef[] {
  const digits = '1234567890';
  const shiftChars = ')!@#$%^&*(';
  const keys: PcKeyDef[] = [];
  for (let i = 0; i < digits.length; i++) {
    keys.push(makePcKey(digits[i], 0x02 + i, { shiftLabel: shiftChars[(i + 1) % 10] }));
  }
  return keys;
}

/** Mac layout of the full keyboard. Each row adds up to the same 14.6 key widths as the PC layout. */
export const MacPcRows: ReadonlyArray<ReadonlyArray<PcKeyDef>> = [
  [makePcKey('esc', Scan.ESC)].concat(macFunctionKeys(), [makePcKey('⌦', Scan.DELETE, { repeat: true })]),
  [makePcKey('`', 0x29, { shiftLabel: '~' })].concat(
    macDigitKeys(),
    [
      makePcKey('-', 0x0C, { shiftLabel: '_' }),
      makePcKey('=', 0x0D, { shiftLabel: '+' }),
      makePcKey('⌫', Scan.BACKSPACE, { w: 1.6, repeat: true }),
    ],
  ),
  [makePcKey('tab', Scan.TAB, { w: 1.4 })].concat(
    macLetters('qwertyuiop', 0x10),
    [
      makePcKey('[', 0x1A, { shiftLabel: '{' }),
      makePcKey(']', 0x1B, { shiftLabel: '}' }),
      makePcKey('\\', 0x2B, { w: 1.2, shiftLabel: '|' }),
    ],
  ),
  [makePcKey('⇪', Scan.CAPS, { w: 1.7, caps: true })].concat(
    macLetters('asdfghjkl', 0x1E),
    [
      makePcKey(';', 0x27, { shiftLabel: ':' }),
      makePcKey('\'', 0x28, { shiftLabel: '"' }),
      makePcKey('return', Scan.ENTER, { w: 1.9 }),
    ],
  ),
  [makePcKey('⇧ shift', MacScan.SHIFT, { w: 2.4, mod: true })].concat(
    macLetters('zxcvbnm', 0x2C),
    [
      makePcKey(',', 0x33, { shiftLabel: '<' }),
      makePcKey('.', 0x34, { shiftLabel: '>' }),
      makePcKey('/', 0x35, { shiftLabel: '?' }),
      makePcKey('⇧ shift', MacScan.SHIFT, { w: 2.2, mod: true }),
    ],
  ),
  [
    makePcKey('⌃', MacScan.CONTROL, { w: 1.1, mod: true }),
    makePcKey('⌥', MacScan.OPTION, { w: 1.1, mod: true }),
    makePcKey('⌘', MacScan.COMMAND, { w: 1.4, mod: true }),
    makePcKey('space', Scan.SPACE, { w: 4.6 }),
    makePcKey('⌘', MacScan.RIGHT_COMMAND, { w: 1.4, mod: true }),
    makePcKey('⌥', MacScan.RIGHT_OPTION, { w: 1.0, mod: true }),
    makePcKey('←', Scan.LEFT, { repeat: true }),
    makePcKey('↑', Scan.UP, { repeat: true }),
    makePcKey('↓', Scan.DOWN, { repeat: true }),
    makePcKey('→', Scan.RIGHT, { repeat: true }),
  ],
];

// ---- Shortcut bar (MorphKeyboardBar) catalogue ----

interface MacKeyDefOptions {
  readonly mods?: ReadonlyArray<number>;
  readonly scan?: number;
  readonly key?: string;
  readonly modifierScan?: number | null;
  readonly danger?: boolean;
  readonly chip?: string | null;
}

class MacKeyDef {
  readonly id: string;
  readonly zh: string;
  readonly en: string;
  readonly mods: ReadonlyArray<number>;
  readonly scan: number;
  readonly modifierScan: number | null;
  readonly danger: boolean;
  readonly combo: string;
  readonly chip: string;

  constructor(id: string, zh: string, en: string, opts?: MacKeyDefOptions) {
    this.id = id;
    this.zh = zh;
    this.en = en;
    this.mods = opts !== undefined && opts.mods !== undefined ? opts.mods.slice() : [];
    this.scan = opts !== undefined && opts.scan !== undefined ? opts.scan : 0;
    const key = opts !== undefined && opts.key !== undefined ? opts.key : '';
    this.modifierScan = opts !== undefined && opts.modifierScan !== undefined ? opts.modifierScan : null;
    this.danger = opts !== undefined && opts.danger !== undefined ? opts.danger : false;
    this.combo = this.modifierScan !== null ? key : macComboLabel(this.mods, key);
    const chip = opts !== undefined && opts.chip !== undefined ? opts.chip : null;
    this.chip = chip !== null ? chip : this.combo;
  }

  toDef(): MorphShortcutDef {
    return makeMorphShortcut(this.id, this.zh, this.chip, {
      modifierScan: this.modifierScan,
      mods: this.mods,
      scan: this.scan,
      danger: this.danger,
    });
  }
}

const CMD: ReadonlyArray<number> = [MacScan.COMMAND];
const CTL: ReadonlyArray<number> = [MacScan.CONTROL];
const OPT: ReadonlyArray<number> = [MacScan.OPTION];
const SHIFT_CMD: ReadonlyArray<number> = [MacScan.SHIFT, MacScan.COMMAND];
const CTL_CMD: ReadonlyArray<number> = [MacScan.CONTROL, MacScan.COMMAND];

function chr(
  id: string,
  zh: string,
  en: string,
  mods: ReadonlyArray<number>,
  ch: string,
  chip: string | null = null,
  danger: boolean = false,
): MacKeyDef {
  return new MacKeyDef(id, zh, en, {
    mods,
    scan: charToScan(ch),
    key: ch.toUpperCase(),
    chip,
    danger,
  });
}

const MAC_KEY_DEFS: ReadonlyArray<MacKeyDef> = [
  // 常用
  chr('mac_copy', '复制', 'Copy', CMD, 'c', 'Copy'),
  chr('mac_paste', '粘贴', 'Paste', CMD, 'v', 'Paste'),
  chr('mac_undo', '撤销', 'Undo', CMD, 'z', 'Undo'),
  chr('mac_all', '全选', 'Select All', CMD, 'a', 'All'),
  new MacKeyDef('mac_esc', 'esc', 'esc', { scan: Scan.ESC, key: 'esc' }),
  new MacKeyDef('mac_app_switch', '切换应用', 'App Switcher', { mods: CMD, scan: Scan.TAB, key: 'Tab' }),
  new MacKeyDef('mac_tab', 'tab', 'tab', { scan: Scan.TAB, key: 'tab' }),
  new MacKeyDef('mac_cmd', 'Command', 'Command', { key: '⌘', modifierScan: MacScan.COMMAND }),
  // 编辑与删除
  new MacKeyDef('mac_delete', '删除', 'Delete', { scan: Scan.BACKSPACE, key: '⌫' }),
  new MacKeyDef('mac_fwd_delete', '向前删除', 'Fwd Delete', { scan: Scan.DELETE, key: '⌦' }),
  new MacKeyDef('mac_return', '换行', 'Return', { scan: Scan.ENTER, key: '↩', chip: 'return' }),
  new MacKeyDef('mac_space', '空格', 'Space', { scan: Scan.SPACE, key: 'Space', chip: 'space' }),
  chr('mac_cut', '剪切', 'Cut', CMD, 'x', 'Cut'),
  chr('mac_redo', '重做', 'Redo', SHIFT_CMD, 'z', 'Redo'),
  chr('mac_save', '保存', 'Save', CMD, 's', 'Save'),
  chr('mac_find', '查找', 'Find', CMD, 'f', 'Find'),
  new MacKeyDef('mac_del_line', '删除整行前', 'Delete to Line Start', { mods: CMD, scan: Scan.BACKSPACE, key: '⌫' }),
  new MacKeyDef('mac_del_word', '删除单词', 'Delete Word', { mods: OPT, scan: Scan.BACKSPACE, key: '⌫' }),
  // 方向与导航
  new MacKeyDef('mac_left', '←', '←', { scan: Scan.LEFT, key: '←' }),
  new MacKeyDef('mac_up', '↑', '↑', { scan: Scan.UP, key: '↑' }),
  new MacKeyDef('mac_down', '↓', '↓', { scan: Scan.DOWN, key: '↓' }),
  new MacKeyDef('mac_right', '→', '→', { scan: Scan.RIGHT, key: '→' }),
  new MacKeyDef('mac_line_start', '行首', 'Line Start', { mods: CMD, scan: Scan.LEFT, key: '←' }),
  new MacKeyDef('mac_line_end', '行尾', 'Line End', { mods: CMD, scan: Scan.RIGHT, key: '→' }),
  new MacKeyDef('mac_doc_top', '文首', 'Top', { mods: CMD, scan: Scan.UP, key: '↑' }),
  new MacKeyDef('mac_doc_end', '文尾', 'Bottom', { mods: CMD, scan: Scan.DOWN, key: '↓' }),
  new MacKeyDef('mac_word_left', '上一词', 'Word Left', { mods: OPT, scan: Scan.LEFT, key: '←' }),
  new MacKeyDef('mac_word_right', '下一词', 'Word Right', { mods: OPT, scan: Scan.RIGHT, key: '→' }),
  new MacKeyDef('mac_pgup', '上翻页', 'Page Up', { scan: Scan.PGUP, key: 'PgUp' }),
  new MacKeyDef('mac_pgdn', '下翻页', 'Page Down', { scan: Scan.PGDN, key: 'PgDn' }),
  // 粘滞修饰键
  new MacKeyDef('mac_shift', 'Shift', 'Shift', { key: '⇧', modifierScan: MacScan.SHIFT }),
  new MacKeyDef('mac_opt', 'Option', 'Option', { key: '⌥', modifierScan: MacScan.OPTION }),
  new MacKeyDef('mac_ctrl', 'Control', 'Control', { key: '⌃', modifierScan: MacScan.CONTROL }),
  // macOS
  new MacKeyDef('mac_spotlight', '聚焦搜索', 'Spotlight', { mods: CMD, scan: Scan.SPACE, key: 'Space' }),
  new MacKeyDef('mac_input_src', '切换输入法', 'Input Source', { mods: CTL, scan: Scan.SPACE, key: 'Space' }),
  new MacKeyDef('mac_mission', '调度中心', 'Mission Control', { mods: CTL, scan: Scan.UP, key: '↑' }),
  new MacKeyDef('mac_app_windows', '应用窗口', 'App Windows', { mods: CTL, scan: Scan.DOWN, key: '↓' }),
  new MacKeyDef('mac_space_left', '左边的桌面', 'Space Left', { mods: CTL, scan: Scan.LEFT, key: '←' }),
  new MacKeyDef('mac_space_right', '右边的桌面', 'Space Right', { mods: CTL, scan: Scan.RIGHT, key: '→' }),
  new MacKeyDef('mac_show_desktop', '显示桌面', 'Show Desktop', { scan: Scan.f(11), key: 'F11' }),
  chr('mac_window_cycle', '同应用切窗', 'Cycle Windows', CMD, '`'),
  chr('mac_hide', '隐藏', 'Hide', CMD, 'h'),
  chr('mac_minimize', '最小化', 'Minimize', CMD, 'm'),
  chr('mac_fullscreen', '全屏', 'Full Screen', CTL_CMD, 'f'),
  chr('mac_close_win', '关闭窗口', 'Close Window', CMD, 'w'),
  chr('mac_quit', '退出应用', 'Quit App', CMD, 'q', null, true),
  new MacKeyDef('mac_force_quit', '强制退出', 'Force Quit', {
    mods: [MacScan.OPTION, MacScan.COMMAND],
    scan: Scan.ESC,
    key: 'Esc',
    danger: true,
  }),
  chr('mac_lock', '锁定屏幕', 'Lock Screen', CTL_CMD, 'q'),
  chr('mac_shot_full', '截屏', 'Screenshot', SHIFT_CMD, '3'),
  chr('mac_shot_area', '截取区域', 'Capture Area', SHIFT_CMD, '4'),
  chr('mac_shot_tool', '截屏与录屏', 'Screenshot Tool', SHIFT_CMD, '5'),
  new MacKeyDef('mac_emoji', '表情与符号', 'Emoji', { mods: CTL_CMD, scan: Scan.SPACE, key: 'Space' }),
  chr('mac_settings', '设置', 'Settings', CMD, ','),
  // 浏览器
  chr('mac_new_tab', '新标签', 'New Tab', CMD, 't'),
  chr('mac_reopen_tab', '重开标签', 'Reopen Tab', SHIFT_CMD, 't'),
  chr('mac_reload', '刷新', 'Reload', CMD, 'r'),
  chr('mac_new', '新建', 'New', CMD, 'n'),
];

const MAC_KEY_BY_ID: Map<string, MacKeyDef> = new Map<string, MacKeyDef>(
  MAC_KEY_DEFS.map((k: MacKeyDef): [string, MacKeyDef] => [k.id, k]),
);

/** The Mac shortcut bar catalogue (ids all start with `mac_`, so they never meet the PC ones). */
export const MAC_MORPH_KEYS: ReadonlyArray<MorphShortcutDef> = MAC_KEY_DEFS.map(
  (k: MacKeyDef): MorphShortcutDef => k.toDef(),
);

/** Mirrors the PC default 7: copy, paste, enter, backspace, select all, delete, undo. */
export const DEFAULT_MAC_MORPH_KEY_IDS: ReadonlyArray<string> = [
  'mac_copy',
  'mac_paste',
  'mac_return',
  'mac_delete',
  'mac_all',
  'mac_fwd_delete',
  'mac_undo',
];

export const MAC_DELETE_ID: string = 'mac_delete';
export const MAC_FWD_DELETE_ID: string = 'mac_fwd_delete';
export const MAC_RETURN_ID: string = 'mac_return';

/** Mac bar keys that repeat while held (like the PC bar's backspace, delete, arrows and space). */
export const MAC_REPEAT_MORPH_KEY_IDS: ReadonlySet<string> = new Set<string>([
  MAC_DELETE_ID,
  MAC_FWD_DELETE_ID,
  'mac_left',
  'mac_up',
  'mac_down',
  'mac_right',
  'mac_space',
]);

/** Name plus Mac notation for the customizer's "add" list, e.g. `调度中心 ⌃↑`; custom keys keep their label. */
export function macMorphPoolLabel(def: MorphShortcutDef, isEn: boolean): string {
  const mac = MAC_KEY_BY_ID.get(def.id);
  if (mac === undefined) {
    return def.labelEn;
  }
  const name = isEn ? mac.en : mac.zh;
  return name === mac.combo ? name : `${name} ${mac.combo}`;
}

/** Modifier chips of the custom-shortcut builder, in the order shown: ⌘ ⇧ ⌥ ⌃. */
export const MAC_CUSTOM_MODIFIERS: ReadonlyArray<MacModifierSymbol> = [
  { scan: MacScan.COMMAND, symbol: '⌘' },
  { scan: MacScan.SHIFT, symbol: '⇧' },
  { scan: MacScan.OPTION, symbol: '⌥' },
  { scan: MacScan.CONTROL, symbol: '⌃' },
];

function buildMacCustomKeyChoices(): CustomKeyChoice[] {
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
  list.push({ label: 'Space', scan: Scan.SPACE });
  list.push({ label: 'Tab', scan: Scan.TAB });
  list.push({ label: '↩', scan: Scan.ENTER });
  list.push({ label: 'Esc', scan: Scan.ESC });
  list.push({ label: '⌫', scan: Scan.BACKSPACE });
  list.push({ label: '⌦', scan: Scan.DELETE });
  list.push({ label: '←', scan: Scan.LEFT });
  list.push({ label: '↑', scan: Scan.UP });
  list.push({ label: '↓', scan: Scan.DOWN });
  list.push({ label: '→', scan: Scan.RIGHT });
  list.push({ label: 'PgUp', scan: Scan.PGUP });
  list.push({ label: 'PgDn', scan: Scan.PGDN });
  list.push({ label: 'Home', scan: Scan.HOME });
  list.push({ label: 'End', scan: Scan.END });
  const punct = ',./;\'[]\\`-=';
  for (let i = 0; i < punct.length; i++) {
    const ch = punct[i];
    list.push({ label: ch, scan: charToScan(ch) });
  }
  return list;
}

/** Keys the custom-shortcut builder offers for a Mac, with Mac key names. */
export const MAC_CUSTOM_KEY_CHOICES: ReadonlyArray<CustomKeyChoice> = buildMacCustomKeyChoices();

// ---- Which bar the session uses, and where it is saved ----

export interface MorphKeyValueStore {
  getString(key: string): string | null;
  putString(key: string, value: string): void;
}

/** One shortcut-bar keyset: its catalogue, defaults and saved order / custom keys. */
export interface MorphKeySet {
  readonly catalogue: ReadonlyArray<MorphShortcutDef>;
  readonly defaultIds: ReadonlyArray<string>;
  readonly KEY_ORDER: string;
  readonly KEY_CUSTOM: string;
  loadCustomKeys(store: MorphKeyValueStore): MorphShortcutDef[];
  saveCustomKeys(store: MorphKeyValueStore, keys: ReadonlyArray<MorphShortcutDef>): void;
  loadOrder(store: MorphKeyValueStore, customKeys?: ReadonlyArray<MorphShortcutDef>): string[];
  saveOrder(store: MorphKeyValueStore, order: ReadonlyArray<string>): void;
}

/** Saved Mac bar order: known ids only, no duplicates, defaults when nothing is left. */
export function parseMacMorphOrder(
  raw: string | null | undefined,
  customKeys: ReadonlyArray<MorphShortcutDef> = [],
): string[] {
  return parseMorphOrder(raw, MAC_MORPH_KEYS, DEFAULT_MAC_MORPH_KEY_IDS, customKeys);
}

/** A Windows host: exactly the existing MorphKeyStore keys and defaults. */
export const WindowsMorphKeySet: MorphKeySet = {
  catalogue: ALL_MORPH_KEYS,
  defaultIds: DEFAULT_MORPH_KEY_IDS,
  KEY_ORDER: WINDOWS_MORPH_KEY_ORDER,
  KEY_CUSTOM: WINDOWS_MORPH_KEY_CUSTOM,
  loadCustomKeys(store: MorphKeyValueStore): MorphShortcutDef[] {
    return parseMorphCustomKeys(store.getString(WINDOWS_MORPH_KEY_CUSTOM));
  },
  saveCustomKeys(store: MorphKeyValueStore, keys: ReadonlyArray<MorphShortcutDef>): void {
    store.putString(WINDOWS_MORPH_KEY_CUSTOM, serializeMorphCustomKeys(keys));
  },
  loadOrder(store: MorphKeyValueStore, customKeys: ReadonlyArray<MorphShortcutDef> = []): string[] {
    return parseWindowsMorphOrder(store.getString(WINDOWS_MORPH_KEY_ORDER), customKeys);
  },
  saveOrder(store: MorphKeyValueStore, order: ReadonlyArray<string>): void {
    store.putString(WINDOWS_MORPH_KEY_ORDER, order.join(','));
  },
};

/** A Mac host: its own catalogue and its own saved order and custom keys (the PC ones are left alone). */
export const MacMorphKeySet: MorphKeySet = {
  catalogue: MAC_MORPH_KEYS,
  defaultIds: DEFAULT_MAC_MORPH_KEY_IDS,
  KEY_ORDER: 'p3m_sc_order_mac_v1',
  KEY_CUSTOM: 'p3m_custom_keys_mac_v1',
  loadCustomKeys(store: MorphKeyValueStore): MorphShortcutDef[] {
    return parseMorphCustomKeys(store.getString('p3m_custom_keys_mac_v1'));
  },
  saveCustomKeys(store: MorphKeyValueStore, keys: ReadonlyArray<MorphShortcutDef>): void {
    store.putString('p3m_custom_keys_mac_v1', serializeMorphCustomKeys(keys));
  },
  loadOrder(store: MorphKeyValueStore, customKeys: ReadonlyArray<MorphShortcutDef> = []): string[] {
    return parseMacMorphOrder(store.getString('p3m_sc_order_mac_v1'), customKeys);
  },
  saveOrder(store: MorphKeyValueStore, order: ReadonlyArray<string>): void {
    store.putString('p3m_sc_order_mac_v1', order.join(','));
  },
};

export function morphKeySet(hostMac: boolean): MorphKeySet {
  return hostMac ? MacMorphKeySet : WindowsMorphKeySet;
}
