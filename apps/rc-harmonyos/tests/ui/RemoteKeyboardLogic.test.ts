import test from 'node:test';
import assert from 'node:assert/strict';
import {
  ALL_MORPH_KEYS,
  CUSTOM_KEY_CHOICES,
  DEFAULT_MORPH_KEY_IDS,
  DirectImeConnections,
  KEYBOARD_TYPE_ALPHABETIC,
  KEYBOARD_TYPE_NONE,
  KEYBOARD_TYPE_NON_ALPHABETIC,
  KEYCODE_BACK,
  KEYCODE_DEL,
  KEYCODE_VOLUME_DOWN,
  KEY_FLAG_SOFT_KEYBOARD,
  KEY_REPEAT_INITIAL_DELAY_MS,
  KeyBarModState,
  MODIFIER_LOCK_WINDOW_MS,
  ModifierStateMachine,
  Scan,
  computeDraftDeleteRange,
  keyRepeatIntervalMs,
  selectedRangeForDeleteSurrounding,
  shouldForwardHardwareKeyToRemote,
  shouldHandleMouseBackKey,
  shouldSkipRedundantDirectImeShow,
} from '../../entry/src/main/ets/v2/ui/RemoteKeyboardLogic';
import type { CustomKeyChoice, MorphShortcutDef } from '../../entry/src/main/ets/v2/ui/RemoteKeyboardLogic';

test('ui/RemoteKeyboardLogicTest.discardingCompositionRetiresConnectionBeforeItsDelayedWorkCanReachNewField', () => {
  const connections = new DirectImeConnections();
  const old = connections.generation;
  const actions: string[] = [];
  const delayedRestart = (): void => {
    connections.runIfCurrent(old, (): void => {
      actions.push('old restart');
    });
  };
  connections.replace((): void => {
    actions.push('retire old');
    delayedRestart(); // A synchronous callback during retirement is already stale.
  });
  connections.discard();
  const fresh = connections.generation;
  connections.replace((): void => {
    actions.push('retire fresh');
  });
  delayedRestart(); // Old runnable dequeued after a fresh field opened.
  connections.runIfCurrent(fresh, (): void => {
    actions.push('fresh input');
  });
  connections.discard();
  connections.discard();
  assert.deepEqual(actions, ['retire old', 'fresh input', 'retire fresh']);
});

test('ui/RemoteKeyboardLogicTest.replacingKeyboardOnSameRouteRetiresPreviousConnectionWithoutDiscardingRoute', () => {
  const connections = new DirectImeConnections();
  const route = connections.generation;
  const retired: string[] = [];
  connections.replace((): void => {
    retired.push('first');
  });
  connections.replace((): void => {
    retired.push('second');
  });
  assert.deepEqual(retired, ['first']);
  assert.equal(connections.generation, route);
  connections.discard();
  assert.deepEqual(retired, ['first', 'second']);
});

test('ui/RemoteKeyboardLogicTest.redundantDirectImeShowIsSkippedOnlyWhenImeIsVisibleAndConnectionIsLive', () => {
  assert.equal(shouldSkipRedundantDirectImeShow(true, true), true);
  assert.equal(shouldSkipRedundantDirectImeShow(true, false), false);
  assert.equal(shouldSkipRedundantDirectImeShow(false, true), false);
  assert.equal(shouldSkipRedundantDirectImeShow(false, false), false);
});

test('ui/RemoteKeyboardLogicTest.hardwareKeyDispatchRejectsSoftKeyboardDeviceZeroAndFocusedEditText', () => {
  // Real external hardware keyboard in fullscreen with no EditText focused -> forward.
  assert.equal(
    shouldForwardHardwareKeyToRemote(true, false, 5, true, false, true, 0, KEYCODE_DEL),
    true,
  );
  // Draft EditText holds focus -> never steal Backspace or typing from local draft.
  assert.equal(
    shouldForwardHardwareKeyToRemote(true, true, 5, true, false, true, 0, KEYCODE_DEL),
    false,
  );
  // OEM IME 5/6-arg KeyEvent uses deviceId = 0 -> never hijack even if device 0 is non-virtual.
  assert.equal(
    shouldForwardHardwareKeyToRemote(true, false, 0, true, false, true, 0, KEYCODE_DEL),
    false,
  );
  // Soft keyboard flag set -> never hijack.
  assert.equal(
    shouldForwardHardwareKeyToRemote(true, false, 5, true, false, true, KEY_FLAG_SOFT_KEYBOARD, KEYCODE_DEL),
    false,
  );
  // Virtual device or non-keyboard source -> never hijack.
  assert.equal(
    shouldForwardHardwareKeyToRemote(true, false, -1, true, true, true, 0, KEYCODE_DEL),
    false,
  );
  assert.equal(
    shouldForwardHardwareKeyToRemote(true, false, 5, true, false, false, 0, KEYCODE_DEL),
    false,
  );
  // External / alphabetic keyboard KEYCODE_BACK (tablet keyboards mapping Esc -> Back) forwards as ESC.
  assert.equal(
    shouldForwardHardwareKeyToRemote(true, false, 5, true, false, true, 0, KEYCODE_BACK, true),
    true,
  );
  // Built-in non-alphabetic tablet Back / Volume keys remain local.
  assert.equal(
    shouldForwardHardwareKeyToRemote(true, false, 5, true, false, true, 0, KEYCODE_BACK, false),
    false,
  );
  assert.equal(
    shouldForwardHardwareKeyToRemote(true, false, 5, true, false, true, 0, KEYCODE_VOLUME_DOWN, true),
    false,
  );
});

test('ui/RemoteKeyboardLogicTest.mouseBackSideButtonRejectsComboDongleAndEscScanCode', () => {
  // Pure mouse side-button (non-alphabetic, scanCode != 1) -> handled as mouse back/right-click.
  assert.equal(shouldHandleMouseBackKey(275, KEYBOARD_TYPE_NONE), true);
  assert.equal(shouldHandleMouseBackKey(158, KEYBOARD_TYPE_NON_ALPHABETIC), true);
  // Combo keyboard+mouse dongle (alphabetic) -> must fall through to keyboard Esc forwarding.
  assert.equal(shouldHandleMouseBackKey(158, KEYBOARD_TYPE_ALPHABETIC), false);
  // Hardware Esc scanCode == 1 -> never treated as mouse right-click.
  assert.equal(shouldHandleMouseBackKey(1, KEYBOARD_TYPE_NONE), false);
});

test('ui/RemoteKeyboardLogicTest.computeDraftDeleteRangeHandlesCursorSelectionEmojiAndInvalidSelection', () => {
  // Cursor at end of "12#" -> deletes '#'.
  assert.deepEqual(computeDraftDeleteRange('12#', 3, 3, false), { start: 2, end: 3 });
  // Reversed or normal selection covering "12#" -> deletes whole selection.
  assert.deepEqual(computeDraftDeleteRange('12#', 0, 3, false), { start: 0, end: 3 });
  assert.deepEqual(computeDraftDeleteRange('12#', 3, 0, false), { start: 0, end: 3 });
  assert.deepEqual(computeDraftDeleteRange('12#', 0, 3, true), { start: 0, end: 3 });
  // Cursor at index 0 -> Backspace does nothing, Forward-Delete removes '1'.
  assert.equal(computeDraftDeleteRange('12#', 0, 0, false), null);
  assert.deepEqual(computeDraftDeleteRange('12#', 0, 0, true), { start: 0, end: 1 });
  // Invalid selection (-1, -1) -> safely deletes trailing/leading char instead of sticking.
  assert.deepEqual(computeDraftDeleteRange('12#', -1, -1, false), { start: 2, end: 3 });
  assert.deepEqual(computeDraftDeleteRange('12#', -1, -1, true), { start: 0, end: 1 });
  // Surrogate pair emoji (2 UTF-16 code units) deleted as a single code point.
  const emojiText = 'a\uD83D\uDE00';
  assert.deepEqual(computeDraftDeleteRange(emojiText, 3, 3, false), { start: 1, end: 3 });
  assert.deepEqual(computeDraftDeleteRange(emojiText, 1, 1, true), { start: 1, end: 3 });
  // Empty text -> null.
  assert.equal(computeDraftDeleteRange('', 0, 0, false), null);
});

test('ui/RemoteKeyboardLogicTest.selectedRangeForDeleteSurroundingRemovesSelectionWhenImeCallsDeleteSurrounding', () => {
  // "12#" fully selected (0..3) and OEM IME calls deleteSurroundingText(1, 0) -> delete 0..3.
  assert.deepEqual(selectedRangeForDeleteSurrounding(3, 0, 3, 1, 0), { start: 0, end: 3 });
  // Reversed selection (3..1) -> normalized to 1..3.
  assert.deepEqual(selectedRangeForDeleteSurrounding(3, 3, 1, 1, 0), { start: 1, end: 3 });
  // Collapsed cursor -> return null so standard BaseInputConnection handles surrounding deletion.
  assert.equal(selectedRangeForDeleteSurrounding(3, 3, 3, 1, 0), null);
  // Zero lengths -> no-op.
  assert.equal(selectedRangeForDeleteSurrounding(3, 0, 3, 0, 0), null);
});

test('ui/RemoteKeyboardLogicTest.globalReleaseForgetsLockedArmedAndInFlightFingersWithoutExtraPackets', () => {
  let nowMs = 1_000;
  const states: Map<number, KeyBarModState> = new Map<number, KeyBarModState>();
  const keys: Array<[number, boolean]> = [];
  const taps: number[] = [];
  const sm = new ModifierStateMachine({
    states,
    onSendKey: (scan: number, down: boolean): void => {
      keys.push([scan, down]);
    },
    onTapKey: (scan: number): void => {
      taps.push(scan);
    },
    clockMs: (): number => nowMs,
  });

  // Double-tap Ctrl within 380ms -> Locked (wire-down).
  sm.onModifierDown(Scan.CTRL);
  nowMs += 40;
  sm.onModifierUp(Scan.CTRL);
  nowMs += 120;
  sm.onModifierDown(Scan.CTRL);
  nowMs += 40;
  sm.onModifierUp(Scan.CTRL);
  assert.equal(states.get(Scan.CTRL), KeyBarModState.Locked);

  sm.onModifierDown(Scan.SHIFT);
  nowMs += 40;
  sm.onModifierUp(Scan.SHIFT); // Armed.
  sm.onModifierDown(Scan.ALT);
  sm.promoteHeldModifiersForChord(); // HoldChord on the wire.
  sm.onModifierDown(Scan.WIN); // Held finger.
  assert.deepEqual(keys, [[Scan.CTRL, true], [Scan.ALT, true]]);

  sm.resetAfterGlobalRelease();
  sm.resetAfterGlobalRelease(); // Repeated focus-loss notification.
  assert.equal(sm.hasActiveModifier(), false);
  assert.equal(sm.onModifierLongPress(Scan.WIN), false);
  for (const scan of [Scan.WIN, Scan.ALT, Scan.CTRL]) {
    sm.onModifierUp(scan);
  }
  sm.fireKey(Scan.TAB);
  sm.releaseAll(); // Disposal must not queue stale KeyUps.
  assert.deepEqual(taps, [Scan.TAB]);
  assert.deepEqual(keys, [[Scan.CTRL, true], [Scan.ALT, true]]);
  assert.equal(sm.hasActiveModifier(), false);

  // A real new double-tap after focus returns must send a fresh wire-down.
  sm.onModifierDown(Scan.CTRL);
  nowMs += 30;
  sm.onModifierUp(Scan.CTRL);
  nowMs += 100;
  sm.onModifierDown(Scan.CTRL);
  nowMs += 30;
  sm.onModifierUp(Scan.CTRL);
  assert.equal(states.get(Scan.CTRL), KeyBarModState.Locked);
  assert.deepEqual(keys, [[Scan.CTRL, true], [Scan.ALT, true], [Scan.CTRL, true]]);
});

test('ui/RemoteKeyboardLogicTest.oldGestureCannotAlterNewPressOfSameModifierAfterGlobalRelease', () => {
  let nowMs = 1_000;
  const states: Map<number, KeyBarModState> = new Map<number, KeyBarModState>();
  const keys: Array<[number, boolean]> = [];
  const sm = new ModifierStateMachine({
    states,
    onSendKey: (scan: number, down: boolean): void => {
      keys.push([scan, down]);
    },
    onTapKey: (_scan: number): void => {},
    clockMs: (): number => nowMs,
  });

  const oldGesture = sm.onModifierDown(Scan.CTRL);
  sm.resetAfterGlobalRelease();
  const newGesture = sm.onModifierDown(Scan.CTRL);
  sm.onModifierUp(Scan.CTRL, false, oldGesture);
  assert.equal(keys.length, 0);
  const stAfterOld = states.get(Scan.CTRL);
  assert.equal(stAfterOld !== undefined ? stAfterOld : KeyBarModState.Off, KeyBarModState.Off);

  nowMs += 40;
  sm.onModifierUp(Scan.CTRL, false, newGesture);
  assert.equal(states.get(Scan.CTRL), KeyBarModState.Armed);
  nowMs += 100;
  const lockGesture = sm.onModifierDown(Scan.CTRL);
  nowMs += 40;
  sm.onModifierUp(Scan.CTRL, false, lockGesture);
  assert.equal(states.get(Scan.CTRL), KeyBarModState.Locked);
  assert.deepEqual(keys, [[Scan.CTRL, true]]);
});

test('ui/RemoteKeyboardLogicTest.modifierShortTapArmsWithoutPrematureKeyDownAndCancelsAfterWindow', () => {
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
    clockMs: (): number => nowMs,
  });

  // Tap Alt once -> Armed locally, zero wire packets (no Alt menu focus hijack).
  sm.onModifierDown(Scan.ALT);
  nowMs += 50;
  sm.onModifierUp(Scan.ALT);
  assert.equal(states.get(Scan.ALT), KeyBarModState.Armed);
  assert.equal(events.length, 0);

  // Tap Alt again after > 380ms -> cancels cleanly back to Off, still zero wire packets.
  nowMs += MODIFIER_LOCK_WINDOW_MS + 50;
  sm.onModifierDown(Scan.ALT);
  nowMs += 50;
  sm.onModifierUp(Scan.ALT);
  assert.equal(states.get(Scan.ALT), KeyBarModState.Off);
  assert.equal(events.length, 0);

  // Tap Ctrl once -> Armed -> tap C -> atomic Ctrl Down, tap C, Ctrl Up -> Off.
  sm.onModifierDown(Scan.CTRL);
  nowMs += 50;
  sm.onModifierUp(Scan.CTRL);
  sm.fireKey(0x2E); // C
  assert.deepEqual(events, [`key(${Scan.CTRL},D)`, `tap(${0x2E})`, `key(${Scan.CTRL},U)`]);
  assert.equal(states.get(Scan.CTRL), KeyBarModState.Off);
});

test('ui/RemoteKeyboardLogicTest.modifierDoubleTapLocksWithin380msAndHoldNeverAutoLocks', () => {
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
    clockMs: (): number => nowMs,
  });

  // Double-tap Ctrl within 380ms -> Locked + immediate KeyDown; stays held across C and V until unlocked.
  sm.onModifierDown(Scan.CTRL);
  nowMs += 40;
  sm.onModifierUp(Scan.CTRL);
  assert.equal(states.get(Scan.CTRL), KeyBarModState.Armed);
  nowMs += 150;
  sm.onModifierDown(Scan.CTRL);
  nowMs += 40;
  sm.onModifierUp(Scan.CTRL);
  assert.equal(states.get(Scan.CTRL), KeyBarModState.Locked);
  sm.fireKey(0x2E); // C
  sm.fireKey(0x2F); // V
  assert.equal(states.get(Scan.CTRL), KeyBarModState.Locked);
  // Unlock with a single tap
  nowMs += 100;
  sm.onModifierDown(Scan.CTRL);
  nowMs += 40;
  sm.onModifierUp(Scan.CTRL);
  assert.equal(states.get(Scan.CTRL), KeyBarModState.Off);
  assert.deepEqual(events, [`key(${Scan.CTRL},D)`, `tap(${0x2E})`, `tap(${0x2F})`, `key(${Scan.CTRL},U)`]);

  // Holding Ctrl alone for 1000ms without companion input does NOT lock or arm.
  events.length = 0;
  sm.onModifierDown(Scan.CTRL);
  nowMs += 1_000;
  assert.equal(sm.onModifierLongPress(Scan.CTRL), false);
  sm.onModifierUp(Scan.CTRL);
  assert.equal(states.get(Scan.CTRL), KeyBarModState.Off);
  assert.equal(events.length, 0);

  // Two-handed hold Alt for > 500ms + tap Tab x3 + lift Alt -> HoldChord, never locks!
  events.length = 0;
  sm.onModifierDown(Scan.ALT);
  nowMs += 600;
  sm.fireKey(Scan.TAB);
  sm.fireKey(Scan.TAB);
  sm.fireKey(Scan.TAB);
  sm.onModifierUp(Scan.ALT);
  assert.equal(states.get(Scan.ALT), KeyBarModState.Off);
  assert.deepEqual(events, [
    `key(${Scan.ALT},D)`,
    `tap(${Scan.TAB})`,
    `tap(${Scan.TAB})`,
    `tap(${Scan.TAB})`,
    `key(${Scan.ALT},U)`,
  ]);
});

test('ui/RemoteKeyboardLogicTest.winKeyShortTapOpensStartMenuAndHoldChordsWorkWithoutAutoLock', () => {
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
    clockMs: (): number => nowMs,
  });

  // Short tap Win -> atomic Start Menu tap, stays Off.
  sm.onModifierDown(Scan.WIN);
  nowMs += 50;
  sm.onModifierUp(Scan.WIN);
  assert.deepEqual(events, [`tap(${Scan.WIN})`]);
  const st1 = states.get(Scan.WIN);
  assert.equal(st1 !== undefined ? st1 : KeyBarModState.Off, KeyBarModState.Off);

  // Long hold Win alone (>= 380ms) -> cancels cleanly, no Start Menu, no lock.
  events.length = 0;
  sm.onModifierDown(Scan.WIN);
  nowMs += 500;
  assert.equal(sm.onModifierLongPress(Scan.WIN), false);
  sm.onModifierUp(Scan.WIN);
  assert.equal(events.length, 0);
  const st2 = states.get(Scan.WIN);
  assert.equal(st2 !== undefined ? st2 : KeyBarModState.Off, KeyBarModState.Off);

  // Two-handed hold Win + tap E -> live chord, no Start Menu on lift.
  events.length = 0;
  sm.onModifierDown(Scan.WIN);
  nowMs += 400;
  sm.fireKey(0x12); // E
  sm.onModifierUp(Scan.WIN);
  assert.deepEqual(events, [`key(${Scan.WIN},D)`, `tap(${0x12})`, `key(${Scan.WIN},U)`]);
  assert.equal(states.get(Scan.WIN), KeyBarModState.Off);
});

test('ui/RemoteKeyboardLogicTest.windowsShortcutPoolAndCustomPunctuationAndRepeatCurveMatchSpec', () => {
  const byId: Map<string, MorphShortcutDef> = new Map<string, MorphShortcutDef>(
    ALL_MORPH_KEYS.map((k: MorphShortcutDef): [string, MorphShortcutDef] => [k.id, k]),
  );
  const getKey = (id: string): MorphShortcutDef => {
    const found = byId.get(id);
    assert.ok(found !== undefined, `Missing key ${id}`);
    return found;
  };
  assert.deepEqual(getKey('redo_shift').mods, [Scan.CTRL, Scan.SHIFT]);
  assert.equal(getKey('redo_shift').scan, 0x2C);
  assert.deepEqual(getKey('win_space').mods, [Scan.WIN]);
  assert.equal(getKey('win_space').scan, Scan.SPACE);
  assert.deepEqual(getKey('win_up').mods, [Scan.WIN]);
  assert.equal(getKey('win_up').scan, Scan.UP);
  assert.deepEqual(getKey('ctrl_tab').mods, [Scan.CTRL]);
  assert.equal(getKey('ctrl_tab').scan, Scan.TAB);

  // Default shortcut bar order remains unchanged (D1 deferred).
  assert.deepEqual(DEFAULT_MORPH_KEY_IDS, ['copy', 'paste', 'enter', 'bksp', 'all', 'del', 'undo']);

  // Custom builder includes punctuation keys with valid PC set-1 scan codes.
  const choiceByLabel: Map<string, CustomKeyChoice> = new Map<string, CustomKeyChoice>(
    CUSTOM_KEY_CHOICES.map((c: CustomKeyChoice): [string, CustomKeyChoice] => [c.label, c]),
  );
  const punct = ',./;\'[]\\`-=';
  for (let i = 0; i < punct.length; i++) {
    const ch = punct[i];
    const choice = choiceByLabel.get(ch);
    assert.ok(choice !== undefined && choice.scan !== 0, `Missing punctuation choice ${ch}`);
  }

  // Unified key-repeat curve: 320ms initial, then 110 - step*11 floored at 55ms.
  assert.equal(KEY_REPEAT_INITIAL_DELAY_MS, 320);
  assert.equal(keyRepeatIntervalMs(0), 110);
  assert.equal(keyRepeatIntervalMs(1), 99);
  assert.equal(keyRepeatIntervalMs(5), 55);
  assert.equal(keyRepeatIntervalMs(20), 55);
});
