import test from 'node:test';
import assert from 'node:assert/strict';
import {
  DEFAULT_MAC_MORPH_KEY_IDS,
  MAC_CUSTOM_KEY_CHOICES,
  MAC_CUSTOM_MODIFIERS,
  MAC_MORPH_KEYS,
  MAC_REPEAT_MORPH_KEY_IDS,
  MacMorphKeySet,
  MacPcRows,
  MacScan,
  WindowsMorphKeySet,
  macComboLabel,
  macMorphPoolLabel,
  morphKeySet,
  parseMacMorphOrder,
} from '../../entry/src/main/ets/v2/ui/MacHostKeys';
import {
  ALL_MORPH_KEYS,
  DEFAULT_MORPH_KEY_IDS,
  KeyBarModState,
  MODIFIER_LOCK_WINDOW_MS,
  ModifierStateMachine,
  Scan,
  makeMorphShortcut,
} from '../../entry/src/main/ets/v2/ui/RemoteKeyboardLogic';
import type { MorphShortcutDef, PcKeyDef } from '../../entry/src/main/ets/v2/ui/RemoteKeyboardLogic';
import type { MacModifierSymbol } from '../../entry/src/main/ets/v2/ui/MacHostKeys';

function mac(id: string): MorphShortcutDef {
  const matches = MAC_MORPH_KEYS.filter((k: MorphShortcutDef): boolean => k.id === id);
  assert.equal(matches.length, 1, `Expected single Mac key for id=${id}`);
  return matches[0];
}

function near(actual: number, expected: number, tolerance: number): void {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected} ± ${tolerance}`);
}

test('ui/MacHostKeysTest.macShortcutsSendTheMappedPcKeys', () => {
  // ⌘C is Ctrl+C on the wire.
  assert.deepEqual(mac('mac_copy').mods, [Scan.CTRL]);
  assert.equal(mac('mac_copy').scan, 0x2E);
  // ⌃↑ (Mission Control) is Win+Up.
  assert.deepEqual(mac('mac_mission').mods, [Scan.WIN]);
  assert.equal(mac('mac_mission').scan, Scan.UP);
  // ⌥⌘Esc (Force Quit) is Alt+Ctrl+Esc.
  assert.deepEqual(mac('mac_force_quit').mods, [Scan.ALT, Scan.CTRL]);
  assert.equal(mac('mac_force_quit').scan, Scan.ESC);
  assert.equal(mac('mac_force_quit').danger, true);
  assert.equal(mac('mac_quit').danger, true);
  // ⇧⌘Z, ⌃⌘Q, ⌘⌫, ⌥←, ⌘`, ⌘, and ⇧⌘4.
  assert.deepEqual(mac('mac_redo').mods, [Scan.SHIFT, Scan.CTRL]);
  assert.equal(mac('mac_redo').scan, 0x2C);
  assert.deepEqual(mac('mac_lock').mods, [Scan.WIN, Scan.CTRL]);
  assert.equal(mac('mac_lock').scan, 0x10);
  assert.deepEqual(mac('mac_del_line').mods, [Scan.CTRL]);
  assert.equal(mac('mac_del_line').scan, Scan.BACKSPACE);
  assert.deepEqual(mac('mac_word_left').mods, [Scan.ALT]);
  assert.equal(mac('mac_word_left').scan, Scan.LEFT);
  assert.equal(mac('mac_window_cycle').scan, 0x29);
  assert.equal(mac('mac_settings').scan, 0x33);
  assert.equal(mac('mac_shot_area').scan, 0x05);
  // Plain keys: delete is Backspace, forward delete is Delete, F11 shows the desktop.
  assert.equal(mac('mac_delete').scan, Scan.BACKSPACE);
  assert.equal(mac('mac_fwd_delete').scan, Scan.DELETE);
  assert.equal(mac('mac_show_desktop').scan, Scan.f(11));
  assert.equal(mac('mac_show_desktop').mods.length, 0);
});

test('ui/MacHostKeysTest.macStickyModifiersUseTheMappedScans', () => {
  assert.equal(mac('mac_cmd').modifierScan, Scan.CTRL);
  assert.equal(mac('mac_ctrl').modifierScan, Scan.WIN);
  assert.equal(mac('mac_opt').modifierScan, Scan.ALT);
  assert.equal(mac('mac_shift').modifierScan, Scan.SHIFT);
  for (let i = 0; i < MAC_MORPH_KEYS.length; i++) {
    const def = MAC_MORPH_KEYS[i];
    if (def.modifierScan === null) {
      assert.notEqual(def.scan, 0, def.id);
    }
  }
});

test('ui/MacHostKeysTest.macCatalogueIsSeparateFromThePcOne', () => {
  const ids: string[] = MAC_MORPH_KEYS.map((k: MorphShortcutDef): string => k.id);
  const idSet: Set<string> = new Set<string>(ids);
  assert.equal(ids.length, idSet.size);
  assert.ok(ids.every((id: string): boolean => id.startsWith('mac_')));
  const pcIds: Set<string> = new Set<string>(ALL_MORPH_KEYS.map((k: MorphShortcutDef): string => k.id));
  assert.ok(ids.every((id: string): boolean => !pcIds.has(id)));
  assert.deepEqual(
    DEFAULT_MAC_MORPH_KEY_IDS,
    ['mac_copy', 'mac_paste', 'mac_return', 'mac_delete', 'mac_all', 'mac_fwd_delete', 'mac_undo'],
  );
  assert.ok(DEFAULT_MAC_MORPH_KEY_IDS.every((id: string): boolean => idSet.has(id)));
  // The PC defaults are untouched.
  assert.deepEqual(DEFAULT_MORPH_KEY_IDS, ['copy', 'paste', 'enter', 'bksp', 'all', 'del', 'undo']);
});

test('ui/MacHostKeysTest.macLabelsUseMacSymbols', () => {
  assert.equal(macComboLabel([Scan.CTRL], 'C'), '⌘C');
  // Apple order (⌃ ⌥ ⇧ ⌘) whatever order the scans come in.
  assert.equal(macComboLabel([Scan.CTRL, Scan.SHIFT], 'Z'), '⇧⌘Z');
  assert.equal(macComboLabel([Scan.CTRL, Scan.SHIFT, Scan.ALT, Scan.WIN], 'K'), '⌃⌥⇧⌘K');
  assert.equal(mac('mac_mission').labelEn, '⌃↑');
  assert.equal(mac('mac_force_quit').labelEn, '⌥⌘Esc');
  assert.equal(mac('mac_app_switch').labelEn, '⌘Tab');
  assert.equal(mac('mac_copy').labelEn, 'Copy');
  assert.equal(mac('mac_cmd').labelEn, '⌘');
  assert.equal(macMorphPoolLabel(mac('mac_mission'), false), '调度中心 ⌃↑');
  assert.equal(macMorphPoolLabel(mac('mac_redo'), true), 'Redo ⇧⌘Z');
  assert.equal(macMorphPoolLabel(mac('mac_left'), true), '←');
  const custom = makeMorphShortcut('custom_1', '⌘K', '⌘K', { mods: [Scan.CTRL], scan: 0x25, isCustom: true });
  assert.equal(macMorphPoolLabel(custom, false), '⌘K');
  assert.deepEqual(
    MAC_CUSTOM_MODIFIERS.map((m: MacModifierSymbol): string => m.symbol),
    ['⌘', '⇧', '⌥', '⌃'],
  );
  assert.deepEqual(
    MAC_CUSTOM_MODIFIERS.map((m: MacModifierSymbol): number => m.scan),
    [Scan.CTRL, Scan.SHIFT, Scan.ALT, Scan.WIN],
  );
  assert.ok(MAC_CUSTOM_KEY_CHOICES.some((c): boolean => c.label === 'M'));
  assert.ok(MAC_CUSTOM_KEY_CHOICES.every((c): boolean => c.scan !== 0));
});

test('ui/MacHostKeysTest.macRepeatKeysAreTheDeleteArrowAndSpaceKeys', () => {
  assert.deepEqual(
    MAC_REPEAT_MORPH_KEY_IDS,
    new Set<string>(['mac_delete', 'mac_fwd_delete', 'mac_left', 'mac_up', 'mac_down', 'mac_right', 'mac_space']),
  );
  const macIds: Set<string> = new Set<string>(MAC_MORPH_KEYS.map((k: MorphShortcutDef): string => k.id));
  MAC_REPEAT_MORPH_KEY_IDS.forEach((id: string): void => {
    assert.ok(macIds.has(id), `Missing repeat key ${id}`);
  });
});

test('ui/MacHostKeysTest.macKeyboardRowsMatchTheMacLayout', () => {
  assert.equal(MacPcRows.length, 6);
  // Same widths as the PC layout: the top row leaves room for the close key.
  const sumW = (row: ReadonlyArray<PcKeyDef>): number =>
    row.reduce((acc: number, k: PcKeyDef): number => acc + k.w, 0);
  near(sumW(MacPcRows[0]), 14, 0.001);
  for (let i = 1; i < MacPcRows.length; i++) {
    near(sumW(MacPcRows[i]), 14.6, 0.001);
  }
  assert.equal(MacPcRows[0][0].scan, Scan.ESC);
  assert.equal(MacPcRows[0][MacPcRows[0].length - 1].scan, Scan.DELETE);
  assert.equal(MacPcRows[1][MacPcRows[1].length - 1].scan, Scan.BACKSPACE);
  assert.equal(MacPcRows[2][0].scan, Scan.TAB);
  assert.equal(MacPcRows[3][0].scan, Scan.CAPS);
  assert.equal(MacPcRows[3][MacPcRows[3].length - 1].scan, Scan.ENTER);
  assert.deepEqual(
    MacPcRows[4].filter((k: PcKeyDef): boolean => k.mod).map((k: PcKeyDef): number => k.scan),
    [Scan.SHIFT, Scan.SHIFT],
  );
  // control ⌃, option ⌥, command ⌘, space, command ⌘, option ⌥, ← ↑ ↓ →
  assert.deepEqual(
    MacPcRows[5].map((k: PcKeyDef): number => k.scan),
    [Scan.WIN, Scan.ALT, Scan.CTRL, Scan.SPACE, 0xE01D, 0xE038, Scan.LEFT, Scan.UP, Scan.DOWN, Scan.RIGHT],
  );
  assert.deepEqual(
    MacPcRows[5].map((k: PcKeyDef): string => k.label),
    ['⌃', '⌥', '⌘', 'space', '⌘', '⌥', '←', '↑', '↓', '→'],
  );
  assert.deepEqual(
    MacPcRows[5].map((k: PcKeyDef): boolean => k.mod),
    [true, true, true, false, true, true, false, false, false, false],
  );
});

test('ui/MacHostKeysTest.macBarIsSavedUnderItsOwnKeys', () => {
  assert.equal(MacMorphKeySet.KEY_ORDER, 'p3m_sc_order_mac_v1');
  assert.equal(MacMorphKeySet.KEY_CUSTOM, 'p3m_custom_keys_mac_v1');
  assert.notEqual(MacMorphKeySet.KEY_ORDER, 'p3m_sc_order_v4');
  assert.notEqual(MacMorphKeySet.KEY_CUSTOM, 'p3m_custom_keys_v1');
  assert.equal(morphKeySet(true), MacMorphKeySet);
  assert.equal(morphKeySet(false), WindowsMorphKeySet);
  assert.equal(WindowsMorphKeySet.catalogue, ALL_MORPH_KEYS);
  assert.equal(WindowsMorphKeySet.defaultIds, DEFAULT_MORPH_KEY_IDS);
  assert.equal(MacMorphKeySet.catalogue, MAC_MORPH_KEYS);
  assert.equal(MacMorphKeySet.defaultIds, DEFAULT_MAC_MORPH_KEY_IDS);
});

test('ui/MacHostKeysTest.macOrderKeepsOnlyMacIds', () => {
  assert.deepEqual(parseMacMorphOrder(null), DEFAULT_MAC_MORPH_KEY_IDS);
  assert.deepEqual(parseMacMorphOrder('copy,paste,win'), DEFAULT_MAC_MORPH_KEY_IDS);
  assert.deepEqual(parseMacMorphOrder('copy, mac_paste,mac_mission,mac_paste'), ['mac_paste', 'mac_mission']);
  const custom = makeMorphShortcut('custom_7', '⌘K', '⌘K', { mods: [Scan.CTRL], scan: 0x25, isCustom: true });
  assert.deepEqual(parseMacMorphOrder('custom_7,mac_copy', [custom]), ['custom_7', 'mac_copy']);
});

test('ui/MacHostKeysTest.macControlIsAPlainStickyModifier', () => {
  let nowMs = 1_000;
  const states: Map<number, KeyBarModState> = new Map<number, KeyBarModState>();
  const events: string[] = [];
  const sm = new ModifierStateMachine({
    states,
    onSendKey: (scan: number, down: boolean): void => {
      events.push(`key(${scan},${down ? 'D' : 'U'})`);
    },
    onTapKey: (scan: number): void => {
      events.push(`tap(${scan})`);
    },
    macHost: (): boolean => true,
    clockMs: (): number => nowMs,
  });

  // Tap ⌃ (Win scan): armed, no Start-menu tap, then ⌃↑ goes out as one chord.
  sm.onModifierDown(Scan.WIN);
  nowMs += 40;
  sm.onModifierUp(Scan.WIN);
  assert.equal(states.get(Scan.WIN), KeyBarModState.Armed);
  assert.equal(events.length, 0);
  sm.fireKey(Scan.UP);
  assert.deepEqual(events, [`key(${Scan.WIN},D)`, `tap(${Scan.UP})`, `key(${Scan.WIN},U)`]);
  assert.equal(states.get(Scan.WIN), KeyBarModState.Off);

  // Tap twice after > 380ms: cancels with zero packets.
  events.length = 0;
  sm.onModifierDown(Scan.WIN);
  nowMs += 40;
  sm.onModifierUp(Scan.WIN);
  nowMs += MODIFIER_LOCK_WINDOW_MS + 50;
  sm.onModifierDown(Scan.WIN);
  nowMs += 40;
  sm.onModifierUp(Scan.WIN);
  assert.equal(states.get(Scan.WIN), KeyBarModState.Off);
  assert.equal(events.length, 0);

  // Double-tap within 380ms locks and holds it down until the next tap.
  sm.onModifierDown(Scan.WIN);
  nowMs += 40;
  sm.onModifierUp(Scan.WIN);
  nowMs += 120;
  sm.onModifierDown(Scan.WIN);
  nowMs += 40;
  sm.onModifierUp(Scan.WIN);
  assert.equal(states.get(Scan.WIN), KeyBarModState.Locked);
  assert.deepEqual(events, [`key(${Scan.WIN},D)`]);
  nowMs += 100;
  sm.onModifierDown(Scan.WIN);
  nowMs += 40;
  sm.onModifierUp(Scan.WIN);
  assert.equal(states.get(Scan.WIN), KeyBarModState.Off);
  assert.deepEqual(events, [`key(${Scan.WIN},D)`, `key(${Scan.WIN},U)`]);

  // Right ⌘ (0xE01D) is its own sticky modifier.
  events.length = 0;
  sm.onModifierDown(MacScan.RIGHT_COMMAND);
  nowMs += 40;
  sm.onModifierUp(MacScan.RIGHT_COMMAND);
  sm.fireKey(0x2E);
  assert.deepEqual(events, [`key(${0xE01D},D)`, `tap(${0x2E})`, `key(${0xE01D},U)`]);
});

test('ui/MacHostKeysTest.pcHostKeepsTheWindowsStartKeyRules', () => {
  let macHost = false;
  const states: Map<number, KeyBarModState> = new Map<number, KeyBarModState>();
  const events: string[] = [];
  const sm = new ModifierStateMachine({
    states,
    onSendKey: (scan: number, down: boolean): void => {
      events.push(`key(${scan},${down ? 'D' : 'U'})`);
    },
    onTapKey: (scan: number): void => {
      events.push(`tap(${scan})`);
    },
    macHost: (): boolean => macHost,
  });
  sm.onModifierDown(Scan.WIN);
  sm.onModifierUp(Scan.WIN);
  assert.deepEqual(events, [`tap(${Scan.WIN})`]);
  assert.equal(sm.hasActiveModifier(), false);

  // The flag is read live: the same machine follows the host once it says it is a Mac.
  macHost = true;
  events.length = 0;
  sm.onModifierDown(Scan.WIN);
  sm.onModifierUp(Scan.WIN);
  assert.equal(states.get(Scan.WIN), KeyBarModState.Armed);
  assert.equal(events.length, 0);
});
