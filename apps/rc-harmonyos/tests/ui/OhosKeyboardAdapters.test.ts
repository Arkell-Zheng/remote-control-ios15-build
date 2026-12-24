import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { runInNewContext } from 'node:vm';
import { AutoIme } from '../../entry/src/main/ets/v2/ui/AutoIme';
import { charToScan, desktopKeyRoute, DesktopKeyRoute, OhosKeyboardType, MORPH_DRAFT_SENTINEL, MorphImeMode, Scan } from '../../entry/src/main/ets/v2/ui/RemoteKeyboardLogic';

// Run the production adapters without loading ArkUI components/decorated models in Node.
// Only SDK event values and the outgoing endpoints are supplied by this boundary test.
const root = new URL('../../entry/src/main/ets/v2/', import.meta.url);
function declaration(file: string, kind: string, name: string): string {
  const src = readFileSync(new URL(file, root), 'utf8');
  const start = src.indexOf(`export ${kind} ${name}`);
  assert.notEqual(start, -1, name);
  const end = src.indexOf('\n}', start);
  assert.notEqual(end, -1, name);
  return src.slice(start + 'export '.length, end + 2);
}

const KeyCode = {
  KEYCODE_BACK: 2, KEYCODE_A: 2017, KEYCODE_Z: 2042, KEYCODE_ESCAPE: 2070, KEYCODE_NUMPAD_1: 2104,
  KEYCODE_DPAD_UP: 2012, KEYCODE_DPAD_DOWN: 2013, KEYCODE_DPAD_LEFT: 2014, KEYCODE_DPAD_RIGHT: 2015,
};
const KeySource = { Unknown: 0, Keyboard: 1 };
const KeyType = { Down: 0, Up: 1 };
const adapters = [
  declaration('input/GamepadMap.ts', 'class', 'GamepadKeyCode'),
  declaration('input/GamepadController.ets', 'function', 'harmonyKeyCodeToGamepad'),
  declaration('ui/RemoteKeyboard.ets', 'function', 'harmonyKeyCodeToScan'),
  declaration('ui/RemoteKeyboard.ets', 'function', 'dispatchDesktopKey'),
].join('\n');
const dispatch = runInNewContext(stripTypeScriptTypes(adapters) + '\ndispatchDesktopKey',
  { charToScan, desktopKeyRoute, DesktopKeyRoute, Scan, KeySource, KeyType, KeyCode });

function device(type: number, keyboard: boolean, joystick: boolean) {
  return { keyboardType: type, hasKeyboardSource: keyboard, hasJoystickSource: joystick, isVirtual: false };
}
const devices = new Map([[0, device(OhosKeyboardType.Alphabetic, true, false)],
  [8, device(OhosKeyboardType.Unknown, false, true)], [4, device(OhosKeyboardType.Digital, false, false)]]);

function deliver(deviceId: number, keyCode: number, type: number, keySource = KeySource.Unknown) {
  const calls: unknown[][] = [];
  const consumed = dispatch({ deviceId, keyCode, type, keySource }, devices,
    (scan: number, down: boolean) => { calls.push(['scan', scan, down]); },
    (id: number, button: number, down: boolean) => { calls.push(['pad', id, button, down]); return true; });
  return { consumed, calls };
}

test('SDK-coded keyboard, keypad and physical Esc send a single down/up; system and unmapped events stay local', () => {
  for (const [id, code, scan] of [[0, 2017, 0x1e], [0, 2070, Scan.ESC], [4, KeyCode.KEYCODE_NUMPAD_1, 0x4f]]) {
    for (const source of [KeySource.Keyboard, KeySource.Unknown]) {
      for (const type of [KeyType.Down, KeyType.Up]) {
        assert.deepEqual(deliver(id, code, type, source), { consumed: true, calls: [['scan', scan, type === KeyType.Down]] });
      }
    }
  }
  for (const code of [2, 16, 17, 18, 22, 9999]) {
    for (const id of [0, 8]) assert.deepEqual(deliver(id, code, KeyType.Down), { consumed: false, calls: [] });
  }
  assert.deepEqual(deliver(0, 2017, -1), { consumed: false, calls: [] });
  assert.deepEqual(deliver(55, 2017, KeyType.Up), { consumed: false, calls: [] });
});

test('all four SDK D-pad and thirteen supported BUTTON_* events reach only their canonical slot/button', () => {
  const bindings = [
    [2012, 19], [2013, 20], [2014, 21], [2015, 22],
    [2301, 96], [2302, 97], [2304, 99], [2305, 100], [2307, 102], [2308, 103], [2309, 104], [2310, 105],
    [2311, 109], [2312, 108], [2313, 110], [2314, 106], [2315, 107], // SELECT, START, MODE, THUMBL, THUMBR
  ];
  for (const [code, button] of bindings) {
    for (const type of [KeyType.Down, KeyType.Up]) {
      assert.deepEqual(deliver(8, code, type), { consumed: true, calls: [['pad', 8, button, type === KeyType.Down]] });
    }
  }
});

function componentMethods(file: string, signatures: string[], bindings: object) {
  const src = readFileSync(new URL('ui/' + file + '.ets', root), 'utf8');
  const methods = signatures.map(sig => {
    const start = src.indexOf('\n  ' + sig);
    assert.notEqual(start, -1, sig);
    const end = src.indexOf('\n  }', start + 1);
    assert.notEqual(end, -1, sig);
    return src.slice(start, end + 4);
  });
  return runInNewContext(stripTypeScriptTypes('new class {' + methods.join('\n') + '\n}'), bindings);
}

test('local owners never dispatch; hotplug resets pending/automatic IME but preserves manual Direct', () => {
  const screen = componentMethods('FullscreenScreen', ['get desktopOwnsKeys(', 'get isImeActive(',
    'get isSheetCoveringDesktop(', 'private handleDesktopKey(', 'onTypingKeyboardChanged(',
    'private resetAutoIme(', 'private closeAutoIme('], {
    MorphImeMode, AppLayer: { Fullscreen: 2 }, dispatchDesktopKey: dispatch,
  });
  const sent: unknown[][] = [];
  Object.assign(screen, { store: { layer: 2, sendKey: (...args: unknown[]) => sent.push(args) },
    env: { pageVisible: true }, isConnected: true, imeHeightVp: 0, autoIme: new AutoIme(),
    hasHardwareKeyboard: true, inputDevices: devices, recomputeImeLift() {} });
  const event = { deviceId: 0, keyCode: 2017, keySource: KeySource.Keyboard, type: KeyType.Up };
  for (const mode of [MorphImeMode.Direct, MorphImeMode.Draft]) {
    screen.morphImeMode = mode;
    assert.equal(screen.handleDesktopKey(event), false);
    screen.onTypingKeyboardChanged();
    assert.equal(screen.morphImeMode, mode);
  }
  screen.morphImeMode = MorphImeMode.None;
  for (const localFlag of ['menuExpanded', 'unlockDialogOpen', 'appModalVisible', 'draftFocused']) {
    screen[localFlag] = true;
    assert.equal(screen.handleDesktopKey(event), false);
    screen[localFlag] = false;
  }
  screen.env.pageVisible = false;
  assert.equal(screen.handleDesktopKey(event), false);
  screen.env.pageVisible = true;
  screen.isConnected = false;
  assert.equal(screen.handleDesktopKey(event), false);
  assert.deepEqual(sent, []);
  screen.isConnected = true;
  assert.equal(screen.handleDesktopKey(event), true);
  assert.deepEqual(sent, [[0x1e, false]]);

  const ime: AutoIme = screen.autoIme;
  const tap = () => ime.confirm(ime.interaction, { x: 0.1, y: 0.2 }, 10, () => 42);
  assert.equal(tap(), true);
  screen.onTypingKeyboardChanged();
  assert.equal(ime.receive(42, 5, 20, true), false);
  assert.equal(tap(), true);
  assert.equal(ime.receive(42, 5, 20, true), true);
  screen.morphImeMode = MorphImeMode.Direct;
  screen.onTypingKeyboardChanged();
  assert.equal(screen.morphImeMode, MorphImeMode.None);
});

test('Direct pre-IME handles only system Back; preview edits, accepted text and explicit submit use distinct paths', () => {
  const sink = componentMethods('RemoteKeyboard', ['private handleSystemBack(', 'private handleTextChange(',
    'private stripSentinel(', 'private commitDelta(', 'private resetToSentinel(', 'private submitEnter('],
    { KeyCode, KeyType, Scan, MORPH_DRAFT_SENTINEL });
  const sent: unknown[][] = [];
  Object.assign(sink, { effectivelyActive: true, buffer: MORPH_DRAFT_SENTINEL, placeCaretAtEnd() {},
    onCommitText: (...args: unknown[]) => sent.push(['text', ...args]),
    onKey: (scan: number) => sent.push(['key', scan]), onBackPressedPreIme: () => sent.push(['back']) });
  for (const code of [2050, 2054, 2055, 2070, 2012, 2013, 2014, 2015]) {
    for (const type of [KeyType.Down, KeyType.Up]) assert.equal(sink.handleSystemBack({ keyCode: code, type }), false);
  }
  for (const preview of ['n', 'ni', 'n']) {
    sink.handleTextChange(MORPH_DRAFT_SENTINEL + preview, { value: preview });
    sink.submitEnter(); // preview must never be flushed by Submit
  }
  assert.deepEqual(sent, []);
  sink.handleTextChange(MORPH_DRAFT_SENTINEL + '你', { value: '' });
  sink.handleTextChange(MORPH_DRAFT_SENTINEL);
  sink.submitEnter();
  sink.handleTextChange('');
  assert.equal(sink.handleSystemBack({ keyCode: 2, type: KeyType.Down }), true);
  assert.equal(sink.handleSystemBack({ keyCode: 2, type: KeyType.Up }), true);
  assert.deepEqual(sent, [['text', '你', false], ['key', Scan.ENTER], ['key', Scan.BACKSPACE], ['back']]);
});

test('desktop recovery waits a frame, coalesces requests and rechecks the owner after mounting', () => {
  const frames: { onFrame: () => void }[] = [];
  class DesktopFocusFrame { constructor(readonly onFrame: () => void) {} }
  const screen = componentMethods('FullscreenScreen', ['private scheduleDesktopFocus(', 'onDesktopOwnerChanged('],
    { DesktopFocusFrame });
  let focused = 0;
  Object.assign(screen, { mounted: true, desktopOwnsKeys: true,
    getUIContext: () => ({ postFrameCallback: (frame: DesktopFocusFrame) => frames.push(frame) }),
    gesturesController: { requestDesktopFocus: () => focused++ } });
  screen.scheduleDesktopFocus();
  screen.onDesktopOwnerChanged();
  assert.equal(focused, 0);
  assert.equal(frames.length, 1);
  screen.desktopOwnsKeys = false;
  frames.shift()!.onFrame();
  assert.equal(focused, 0);
  screen.desktopOwnsKeys = true;
  screen.onDesktopOwnerChanged();
  frames.shift()!.onFrame();
  assert.equal(focused, 1);
  screen.scheduleDesktopFocus();
  screen.mounted = false;
  frames.shift()!.onFrame();
  assert.equal(focused, 1);
  assert.equal(frames.length, 0);
});

test('height zero updates layout without dismissing the hardware-backed manual editor', () => {
  const sink = componentMethods('RemoteKeyboard', ['private readonly keyboardHeightListener ='], {});
  const heights: number[] = [];
  let dismissals = 0;
  Object.assign(sink, { effectivelyActive: true, lastKeyboardHeightVp: 200, hasHardwareKeyboard: true,
    onImeHeightChange: (height: number) => heights.push(height), onImeHiddenByUser: () => dismissals++ });
  sink.keyboardHeightListener(0);
  assert.deepEqual(heights, [0]);
  assert.equal(dismissals, 0);
  sink.hasHardwareKeyboard = false;
  sink.lastKeyboardHeightVp = 200;
  sink.keyboardHeightListener(0);
  assert.equal(dismissals, 1);
});
