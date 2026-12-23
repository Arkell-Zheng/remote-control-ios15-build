import test from 'node:test';
import assert from 'node:assert/strict';
import { KbmBinding, KbmBlankTapMode, KbmCameraMode, KbmControl, KbmControlHaptic, KbmControlType, KbmGyroMode, KbmImportErrorCode as Err, KbmKeyCatalog, KbmLayouts, KbmMouseAction, KbmPillPositions, KbmProfile, KbmStickMode, KbmTriggerMode, KBM_BUILTIN_IDS, KBM_MAX_SHARE_BYTES as LIMIT } from '../../entry/src/main/ets/v2/input/VirtualKbmModels';
import { VirtualKbmStore as Store, VirtualKbmCodec as Codec, VirtualKbmTemplates as Templates } from '../../entry/src/main/ets/v2/input/VirtualKbmStore';
import type { KeyValueStore, PreferenceValue } from '../../entry/src/main/ets/v2/input/VirtualKbmStore';
class Prefs implements KeyValueStore {
  data = new Map<string, PreferenceValue>();
  get(key: string) { return this.data.get(key); }
  put(m: ReadonlyMap<string, PreferenceValue>) { for (const [k, v] of m)
    this.data.set(k, v); }
}
function share(land = '', port = ''): string {
  return '{"v":2,"name":"name","cameraMode":"fps_look","sensitivity":1.0,"opacity":0.75,"layouts":{"landscape":[' + land + '],"portrait":[' + port + ']}}';
}
function key(bind = '{"keyIds":["Ctrl","Z"]}'): string { return '{"id":"a","type":"key","x":11,"y":78,"binding":' + bind + '}'; }
function decode(raw: string): KbmProfile { const r = Codec.decodeShareCode(raw, () => 'fresh'); assert.ok(r.ok); return r.profile; }
function reject(code: Err, raw: string) { assert.deepEqual(Codec.decodeShareCode(raw, () => assert.fail('Unexpected ID')), { ok: false, code }); }
function control(raw: string): KbmControl { return decode(raw).layouts.landscape[0]; }
function profileWith(c: KbmControl) { return Templates.defaultProfile().copy({ layouts: new KbmLayouts({ landscape: [c] }) }); }
const keys = (ids: string[]) => new KbmBinding({ keyIds: ids });
const eq = assert.deepEqual;

test('input/VirtualKbmStoreTest.templatesRoundTripBothOrientationsWithoutTrustedIdentity', () => {
  const ps = Templates.builtinProfiles();
  eq(new Set(ps.map(p => p.id)), KBM_BUILTIN_IDS);
  eq(Templates.defaultProfile().id, 'fps');
  for (const p of ps) {
    assert.ok(p.builtin);
    eq(p, p.clamped());
    const raw = Codec.encodeShareCode(p);
    assert.ok(!raw.includes('"builtin"'));
    eq(decode(raw), p.copy({ id: 'fresh', builtin: false }));
    assert.notDeepEqual(p.layouts.landscape, p.layouts.portrait);
  }
});

test('input/VirtualKbmStoreTest.templatesMatchIntendedKeySetsAndModes', () => {
  const [f, m] = Templates.builtinProfiles();
  eq(f.cameraMode, KbmCameraMode.FPS_LOOK);
  eq(m.cameraMode, KbmCameraMode.PASSTHROUGH);
  for (const port of [false, true]) {
    const a = f.layouts.forOrientation(port), b = m.layouts.forOrientation(port);
    const labels = (g: KbmControl[], t: KbmTriggerMode) => g.filter(c => c.type === KbmControlType.KEY && c.triggerMode === t).map(c => c.binding!.displayText());
    const one = (g: KbmControl[], t: KbmControlType) => { const hits = g.filter(c => c.type === t); eq(hits.length, 1); return hits[0]; };
    const slots = (g: KbmControl[]) => one(g, KbmControlType.WHEEL).sectors.map(s => s.binding!.displayText());
    eq(one(a, KbmControlType.STICK).stickMode, KbmStickMode.FIXED);
    const fire = one(a, KbmControlType.FIRE_AIM);
    assert.ok(fire.scale > 1);
    eq(fire.binding!.mouseAction, KbmMouseAction.LMB);
    eq(labels(a, KbmTriggerMode.HOLD), ['RMB', 'Space', 'Ctrl', 'R']);
    eq(labels(a, KbmTriggerMode.TAP), []);
    eq(labels(a, KbmTriggerMode.TOGGLE), ['Shift']);
    eq(slots(a), ['1', '2', '3', '4', '5', '6']);
    eq(one(b, KbmControlType.STICK).stickMode, KbmStickMode.FREE);
    one(b, KbmControlType.LOOK_ORB);
    eq(labels(b, KbmTriggerMode.HOLD), ['1', '2', '3', '4', 'F', 'Space']);
    eq(labels(b, KbmTriggerMode.TOGGLE), ['Z']);
    eq(slots(b), ['5', '6', '7', '8', 'Q', 'E']);
  }
});

test('input/VirtualKbmStoreTest.utf8LimitIsInclusiveNotCharacterCount', () => {
  eq(decode(share().padEnd(LIMIT)).id, 'fresh');
  reject(Err.TOO_LARGE, share().padEnd(LIMIT + 1));
  reject(Err.TOO_LARGE, share().replace('"name":"name"', '"name":"' + '字'.repeat(11000) + '"'));
});

test('input/VirtualKbmStoreTest.omittedDefaultsCannotExpandBeyondTheUtf8ExportLimit', () => {
  const raw = share(key()), base = Codec.encodeShareCode(decode(raw)), spare = LIMIT - Buffer.byteLength(base);
  const id = 'a' + '字'.repeat(Math.trunc(spare / 3)) + 'x'.repeat(spare % 3);
  const exact = decode(raw.replace('"a"', JSON.stringify(id)));
  const encoded = Codec.encodeShareCode(exact);
  eq(Buffer.byteLength(encoded), LIMIT);
  eq(exact, decode(encoded));
  const big = raw.replace('"a"', JSON.stringify(id + 'x'));
  assert.ok(Buffer.byteLength(big) < LIMIT);
  reject(Err.TOO_LARGE, big);
  assert.throws(() => Codec.encodeShareCode(exact.copy({ name: exact.name + 'x' })), { message: Err.TOO_LARGE });
});

test('input/VirtualKbmStoreTest.importedNamesAreTrimmedAndBlankNamesGetAPersistedFallback', () => {
  const named = (v: string) => share().replace('"name":"name"', '"name":' + JSON.stringify(v));
  eq(decode(named('  My layout  ')).name, 'My layout');
  const p = new Prefs(), s = new Store(p), r = s.importShareCode(named('  \t　 '));
  assert.ok(r.ok);
  eq(r.profile.name, 'Imported');
  eq(new Store(p).currentProfile, r.profile);
});

test('input/VirtualKbmStoreTest.invalidJsonIsNotCoercedOrPartiallyAccepted', () => {
  for (const raw of ['', '{', '[] true', share() + '!', share().replace('"v":2', '"v":2,"v":2'), ...['01', '1.', '+1', '1e', '.5'].map(n => share().replace('1.0', n)), share().replace('[]', '[1,]'), share().replace('fps_look', '\\x00'), share().replace('fps_look', '\\udfff'), share().replace('fps_look', 'bad\ntext'), '['.repeat(12000) + ']'.repeat(12000)])
    reject(Err.INVALID_JSON, raw);
});

test('input/VirtualKbmStoreTest.schemaErrorsAndNonFiniteNumbersAreDistinct', () => {
  reject(Err.UNSUPPORTED_VERSION, share().replace('"v":2', '"v":1'));
  for (const raw of [share().replace('"v":2,', ''), share().replace('fps_look', 'other'), share().replace('0.75', '"0.75"'), share().replace('"portrait":[]', '"portrait":null'), share(key().replace('"key"', '"no"')), share(key().replace('11', 'null')), share(key().replace('"x"', '"triggerMode":"repeat","x"')), share(key().replace('"x"', '"stickMode":"bad","x"'))])
    reject(Err.INVALID_SCHEMA, raw);
  for (const n of ['NaN', 'Infinity', '-Infinity', '1e999', '-1e99']) {
    reject(Err.INVALID_NUMBER, share().replace('1.0', n));
    reject(Err.INVALID_NUMBER, share(key().replace('78', n)));
  }
});

test('input/VirtualKbmStoreTest.bindingsRejectDuplicatesUnknownKeysConflictsAndWrongTypes', () => {
  for (const a of ['[]', '["A","A"]', '["Ctrl","Shift","Alt","Win","A"]', '["a"]', '["A",null]', '[""]', '["Ctrl","Invalid"]', '[30]', '42'])
    reject(Err.INVALID_KEY_BINDING, share(key('{"keyIds":' + a + '}')));
  for (const b of ['{}', '{"keyIds":["A"],"mouseAction":"LMB"}', '{"keyIds":["Ctrl","Shift","Alt","Win"],"mouseAction":"LMB"}', '{"keyIds":["Ctrl","Ctrl"],"mouseAction":"LMB"}'])
    reject(Err.INVALID_KEY_BINDING, share(key(b)));
  reject(Err.INVALID_SCHEMA, share(key('{"mouseAction":"Nope"}')));
  eq(control(share(key('{"keyIds":["Ctrl","Alt","A"]}'))).binding!.keyIds, ['Ctrl', 'Alt', 'A']);
  eq(control(share(key('{"keyIds":["A","Alt","Shift","Ctrl"]}'))).binding!.keyIds, ['Ctrl', 'Shift', 'Alt', 'A']);
});

test('input/VirtualKbmStoreTest.controlLimitsAndIdsArePerOrientation', () => {
  const cs = Array.from({ length: 24 }, (_, i) => key().replace('"a"', '"a' + i + '"')).join(',');
  eq(decode(share(cs, cs)).layouts.portrait.length, 24);
  reject(Err.TOO_MANY_CONTROLS, share(cs + ',' + key()));
  reject(Err.TOO_MANY_CONTROLS, share('', cs + ',' + key()));
  reject(Err.INVALID_SCHEMA, share(key().replace('"a"', '" "')));
  reject(Err.INVALID_SCHEMA, share(key() + ',' + key()));
});

test('input/VirtualKbmStoreTest.wheelUsesSixOrderedSlotsAndValidatesNestedBindings', () => {
  const wheel = (slots: string) => share('{"id":"w","type":"wheel","x":90,"y":20,"sectors":[' + slots + ']}');
  const slot = '{"index":4,"binding":{"mouseAction":"WheelUp"}}';
  const ss = control(wheel(slot)).sectors;
  eq(ss.map(s => s.index), [0, 1, 2, 3, 4, 5]);
  eq(ss[4].binding!.mouseAction, KbmMouseAction.WHEEL_UP);
  eq(ss.filter(s => !s.binding).length, 5);
  for (const x of [slot + ',' + slot, slot.replace('4', '4.2'), slot.replace('4', '6')])
    reject(Err.INVALID_SCHEMA, wheel(x));
  reject(Err.INVALID_KEY_BINDING, wheel('{"index":0,"binding":{"keyIds":["Nope"]}}'));
});

test('input/VirtualKbmStoreTest.importClampsStripsControlsAndPreservesEscapedUnicode', () => {
  const raw = share(key('{"keyIds":["A"],"label":"\\n\\u007fabcdefghijklmn"}').replace('"x":11,"y":78', '"x":-11,"y":120,"scale":50')).replace('"name":"name"', '"name":"\\t\\u0000\\ud83d\\ude00' + 'a'.repeat(40) + '"').replace('1.0,', '50,').replace('0.75', '-4');
  const p = decode(raw), c = p.layouts.landscape[0];
  eq(p.name, '😀' + 'a'.repeat(30));
  eq(p.sensitivity, 3);
  eq(p.opacity, .2);
  eq(c.x, 4);
  eq(c.y, 94);
  eq(c.scale, 1.5);
  eq(c.binding!.label, 'abcdefghijkl');
  eq(decode(Codec.encodeShareCode(p)), p);
});

test('input/VirtualKbmStoreTest.shareNeverRestoresClaimedIdentityOrBuiltinStatus', () => {
  for (const id of [...KBM_BUILTIN_IDS, '']) {
    const r = Codec.decodeShareCode(share().replace('"v":2', '"v":2,"id":"fps","builtin":true'), () => id);
    assert.ok(r.ok);
    assert.ok(!r.profile.builtin && r.profile.id.trim() && !KBM_BUILTIN_IDS.has(r.profile.id));
  }
});

test('input/VirtualKbmStoreTest.localStoragePreservesCustomIdentityEscapesAndOrder', () => {
  const ps = Templates.builtinProfiles().map(p => Templates.forkFrom(p, ' "\\自定义', () => 'custom-' + p.id)), raw = Codec.encodeCustomProfiles(ps);
  eq(Codec.decodeCustomProfiles(raw), ps);
  eq(Codec.decodeCustomProfiles('[]'), []);
  for (const id of ['fps', 'custom-fps'])
    assert.throws(() => Codec.decodeCustomProfiles(raw.replace('custom-mmo', id)));
});

test('input/VirtualKbmStoreTest.corruptCustomEntryDoesNotClaimAnIdOrEraseItsNeighboursOnSave', () => {
  const first = decode(share()).copy({ id: 'first' }), last = decode(share(key())).copy({ id: 'last' }), valid = [first, last], raw = Codec.encodeCustomProfiles(valid), bad = share(key('{"keyIds":["Unknown"]}')).replace('{', '{"id":"last",');
  const mixed = raw.replace('},{', '},' + bad + ',{');
  eq(Codec.decodeCustomProfiles(mixed), valid);
  const p = new Prefs();
  p.data.set('custom_v2', mixed);
  p.data.set('selected', last.id);
  const s = new Store(p);
  eq(s.profiles.filter(p => !p.builtin), valid);
  eq(s.currentProfile, last);
  const added = s.create('third');
  eq(new Store(p).profiles.filter(p => !p.builtin), [...valid, added]);
});

test('input/VirtualKbmStoreTest.preferencesRecoverTheFirstValidOwnerOfEachNonBuiltinId', () => {
  const first = decode(share()).copy({ id: 'first' }), last = first.copy({ id: 'last' }), raw = Codec.encodeCustomProfiles([first, first.copy({ id: 'bad', name: 'duplicate' }), last]);
  for (const conflict of [first.id, 'fps']) {
    const p = new Prefs();
    p.data.set('custom_v2', raw.replace('"bad"', JSON.stringify(conflict)));
    eq(new Store(p).profiles.filter(p => !p.builtin), [first, last]);
  }
});

test('input/VirtualKbmStoreTest.editingTemplateForksOnlyItsLayoutAndKeepsTuningIndependent', () => {
  const s = new Store(), o = s.currentProfile, adj = s.updateSettings(o.id, KbmCameraMode.MMO_BLANK_RMB, 1.6, .8);
  assert.ok(adj.builtin);
  eq(adj.layouts, o.layouts);
  eq(s.profiles.length, 2);
  const fork = s.updateLayout(o.id, true, [], ' (copy)');
  eq(fork.name, 'FPS (copy)');
  assert.ok(!fork.builtin);
  eq(s.currentProfile, fork);
  eq(adj.cameraMode, fork.cameraMode);
  eq(adj.layouts.landscape, fork.layouts.landscape);
  eq(fork.layouts.portrait, []);
  eq(s.select(o.id), adj);
  eq(Templates.defaultProfile(), o);
  eq(s.delete(o.id, 0), false);
  assert.throws(() => s.rename(o.id, 'changed'));
});

test('input/VirtualKbmStoreTest.customLifecycleRestoresIndexAndSelectionWithinThreeSecondsOnly', () => {
  const s = new Store(), a = s.create('one'), b = s.duplicate(a.id, ' copy');
  assert.notEqual(a.id, b.id);
  eq(s.rename(b.id, 'two').name, 'two');
  s.select(a.id);
  const before = s.profiles;
  eq(s.delete(a.id, 1000), true);
  eq(s.currentProfile.id, 'fps');
  eq(s.undoDelete(3999), true);
  eq(s.profiles, before);
  eq(s.currentProfile, a);
  eq(s.undoDelete(3999), false);
  eq(s.delete(b.id, 5000), true);
  eq(s.currentProfile, a);
  eq(s.undoDelete(8000), false);
  eq(s.profiles.some(p => p.id === b.id), false);
});

test('input/VirtualKbmStoreTest.clearedKeySurvivesStorageAndSharingWithoutAcceptingEmptyKeyArrays', () => {
  const c = new KbmControl({ id: 'empty', x: 50, y: 50, type: KbmControlType.KEY }), s = new Store(), p = s.updateLayout('fps', false, [c], ' copy');
  eq(Codec.decodeCustomProfiles(Codec.encodeCustomProfiles([p])), [p]);
  eq(decode(Codec.encodeShareCode(p)).layouts, p.layouts);
  reject(Err.INVALID_SCHEMA, share('{"id":"a","type":"key","x":50,"y":50}'));
  reject(Err.INVALID_SCHEMA, share(key().replace('"x":11', '"x":11,"scan":42')));
  reject(Err.INVALID_KEY_BINDING, share(key('{"keyIds":[]}')));
});

test('input/VirtualKbmStoreTest.failedImportDoesNotChangeStoreAndRepeatedImportsAreIndependent', () => {
  const s = new Store(), initial = s.currentProfile;
  eq(s.importShareCode('{'), { ok: false, code: Err.INVALID_JSON });
  eq(s.currentProfile, initial);
  const a = s.importShareCode(share()), b = s.importShareCode(share());
  assert.ok(a.ok && b.ok);
  assert.notEqual(a.profile.id, b.profile.id);
  eq(s.currentProfile, b.profile);
  eq(s.profiles.length, 4);
});

test('input/VirtualKbmStoreTest.malformedNestedImportLeavesSelectionProfilesAndPreferencesUntouched', () => {
  const p = new Prefs(), s = new Store(p), selected = s.create('keep'), before = s.profiles, saved = new Map(p.data);
  eq(s.importShareCode(share(key(), key('{"keyIds":["Ctrl",]}'))), { ok: false, code: Err.INVALID_JSON });
  eq(s.currentProfile, selected);
  eq(s.profiles, before);
  eq(p.data, saved);
});

test('input/VirtualKbmStoreTest.blankTapModeCodecRoundTripDefaultAndValidation', () => {
  eq(decode(share()).blankTapMode, KbmBlankTapMode.OFF);
  for (const m of Object.values(KbmBlankTapMode)) {
    const p = Templates.defaultProfile().copy({ blankTapMode: m }), raw = Codec.encodeShareCode(p);
    assert.ok(raw.includes('"blankTapMode":"' + m + '"'));
    eq(decode(raw).blankTapMode, m);
  }
  for (const v of ['"unknown"', 'null', '1'])
    reject(Err.INVALID_SCHEMA, share().replace('"v":2', '"v":2,"blankTapMode":' + v));
});

test('input/VirtualKbmStoreTest.blankTapModeAndPillPositionsPersistAcrossStoreReloads', () => {
  const p = new Prefs(), s = new Store(p);
  eq(s.currentProfile.blankTapMode, KbmBlankTapMode.OFF);
  eq(s.pillPositions(), new KbmPillPositions());
  const u = s.updateBlankTapMode(KbmBlankTapMode.LEFT);
  assert.ok(u.builtin);
  eq(u.blankTapMode, KbmBlankTapMode.LEFT);
  eq(s.updateSettings(u.id, KbmCameraMode.FPS_LOOK, 1.5, .9).blankTapMode, KbmBlankTapMode.LEFT);
  const c = s.create('mine'), v = s.updateBlankTapMode(KbmBlankTapMode.LEFT);
  eq(v.id, c.id);
  eq(v.blankTapMode, KbmBlankTapMode.LEFT);
  const land = s.savePillPos(false, { x: 1.5, y: -.25 });
  eq(land.landscape, { x: 1, y: 0 });
  eq(land.portrait, null);
  const port = s.savePillPos(true, { x: .3, y: .7 });
  eq(port.landscape, { x: 1, y: 0 });
  eq(port.portrait, { x: .3, y: .7 });
  const r = new Store(p);
  eq(r.currentProfile.id, c.id);
  eq(r.currentProfile.blankTapMode, KbmBlankTapMode.LEFT);
  eq(r.select('fps').blankTapMode, KbmBlankTapMode.LEFT);
  eq(r.pillPositions(), new KbmPillPositions({ landscape: { x: 1, y: 0 }, portrait: { x: .3, y: .7 } }));
});

test('input/VirtualKbmStoreTest.gyroCodecRoundTripDefaultsClampingAndValidation', () => {
  const legacy = decode(share());
  eq(legacy.gyroMode, KbmGyroMode.OFF);
  eq(legacy.gyroSensitivity, 1);
  for (const m of Object.values(KbmGyroMode)) {
    const raw = Codec.encodeShareCode(Templates.defaultProfile().copy({ gyroMode: m, gyroSensitivity: 2.25 }));
    assert.ok(raw.includes('"gyroMode":"' + m + '"') && raw.includes('"gyroSensitivity":2.25'));
    const p = decode(raw);
    eq(p.gyroMode, m);
    eq(p.gyroSensitivity, 2.25);
  }
  const field = (s: string) => share().replace('"v":2', '"v":2,' + s);
  eq(decode(field('"gyroSensitivity":99.0')).gyroSensitivity, 3);
  eq(decode(field('"gyroSensitivity":-5.0')).gyroSensitivity, .2);
  for (const s of ['"gyroMode":"invalid"', '"gyroMode":null', '"gyroSensitivity":"1.0"', '"gyroSensitivity":null'])
    reject(Err.INVALID_SCHEMA, field(s));
  reject(Err.INVALID_NUMBER, field('"gyroSensitivity":NaN'));
});

test('input/VirtualKbmStoreTest.gyroSettingsPersistAcrossStoreReloadsForBuiltinsAndCustoms', () => {
  const p = new Prefs(), s = new Store(p);
  eq(s.currentProfile.gyroMode, KbmGyroMode.OFF);
  eq(s.currentProfile.gyroSensitivity, 1);
  const u = s.updateGyro(KbmGyroMode.AIM_OR_FIRE, 2.4);
  assert.ok(u.builtin);
  eq(u.gyroMode, KbmGyroMode.AIM_OR_FIRE);
  eq(u.gyroSensitivity, 2.4);
  const kept = s.updateSettings(u.id, KbmCameraMode.FPS_LOOK, 1.5, .8);
  eq(kept.gyroMode, u.gyroMode);
  eq(kept.gyroSensitivity, 2.4);
  const c = s.create('gyro-custom'), cu = s.updateGyro(KbmGyroMode.ALWAYS, 5);
  eq(cu.id, c.id);
  eq(cu.gyroMode, KbmGyroMode.ALWAYS);
  eq(cu.gyroSensitivity, 3);
  const r = new Store(p);
  eq(r.currentProfile.id, c.id);
  eq(r.currentProfile.gyroMode, KbmGyroMode.ALWAYS);
  eq(r.currentProfile.gyroSensitivity, 3);
  const t = r.select('fps');
  eq(t.gyroMode, KbmGyroMode.AIM_OR_FIRE);
  eq(t.gyroSensitivity, 2.4);
});

test('input/VirtualKbmStoreTest.modifierMouseCombosAndCompactLabels', () => {
  const make = (id: string, binding: KbmBinding) => new KbmControl({ id, type: KbmControlType.KEY, x: 50, y: 50, binding });
  const plain = make('m', new KbmBinding({ mouseAction: KbmMouseAction.LMB })), p = Codec.encodeShareCode(profileWith(plain));
  assert.ok(!p.includes('"keyIds"'));
  eq(control(p).binding, plain.binding);
  const combo = make('cm', new KbmBinding({ keyIds: ['Alt', 'Ctrl'], mouseAction: KbmMouseAction.WHEEL_UP })), v = control(Codec.encodeShareCode(profileWith(combo))).binding!;
  eq(v.keyIds, ['Ctrl', 'Alt']);
  eq(v.mouseAction, KbmMouseAction.WHEEL_UP);
  const e = control(share(key('{"keyIds":[],"mouseAction":"RMB"}'))).binding!;
  eq(e.keyIds, []);
  eq(e.mouseAction, KbmMouseAction.RMB);
  eq(keys(['C', 'Ctrl']).displayText(), 'Ctrl+C');
  eq(keys(['C', 'Ctrl']).compactDisplayText(), 'Ctrl+C');
  eq(keys(['Alt', 'Tab']).compactDisplayText(), 'Alt+Tab');
  eq(new KbmBinding({ keyIds: ['Ctrl'], mouseAction: KbmMouseAction.LMB }).compactDisplayText(), 'Ctrl+LMB');
  eq(keys(['Shift', 'X', 'Ctrl']).displayText(), 'Ctrl+Shift+X');
  eq(keys(['Shift', 'X', 'Ctrl']).compactDisplayText(), 'C+S+X');
  eq(keys(['Shift', 'Space']).compactDisplayText(), 'S+Space');
  eq(new KbmBinding({ keyIds: ['Shift', 'Ctrl'], mouseAction: KbmMouseAction.LMB }).compactDisplayText(), 'C+S+LMB');
  eq(new KbmBinding({ keyIds: ['Ctrl', 'Shift', 'X'], label: ' Custom ' }).compactDisplayText(), 'Custom');
  eq(KbmKeyCatalog.normalizeComboKeyIds(['Win', 'Alt', 'Shift', 'Ctrl', 'A'], true), ['Ctrl', 'Shift', 'Alt']);
});

test('input/VirtualKbmStoreTest.turboModeAndRateCodecRoundTripDefaultsClampingAndValidation', () => {
  const legacy = control(share(key()));
  eq(legacy.triggerMode, KbmTriggerMode.HOLD);
  eq(legacy.turboRateHz, 8);
  const c = new KbmControl({ id: 'h', type: KbmControlType.KEY, x: 50, y: 50, binding: keys(['E']) });
  const enc = (c: KbmControl) => Codec.encodeShareCode(profileWith(c));
  assert.ok(!enc(c).includes('"turboRateHz"'));
  const turbo = c.copy({ id: 't', triggerMode: KbmTriggerMode.TURBO, binding: keys(['F']) }), raw = enc(turbo);
  assert.ok(raw.includes('"triggerMode":"turbo"') && raw.includes('"turboRateHz":8'));
  eq(control(raw).triggerMode, KbmTriggerMode.TURBO);
  eq(control(raw).turboRateHz, 8);
  const hold = enc(turbo.copy({ triggerMode: KbmTriggerMode.HOLD, turboRateHz: 11 }));
  assert.ok(hold.includes('"turboRateHz":11'));
  eq(control(hold).turboRateHz, 11);
  const field = (v: string) => share(key().replace('"x":11', '"triggerMode":"turbo","turboRateHz":' + v + ',"x":11'));
  eq(control(field('99')).turboRateHz, 12);
  eq(control(field('1')).turboRateHz, 4);
  for (const v of ['8.5', '"8"', 'null'])
    reject(Err.INVALID_SCHEMA, field(v));
  reject(Err.INVALID_NUMBER, field('NaN'));
});

test('input/VirtualKbmStoreTest.riskNoticeAcknowledgedPersistsAcrossReloadsAndNeverLeaksIntoShareCodes', () => {
  const m = new Store();
  eq(m.riskNoticeAcknowledged, false);
  m.acknowledgeRiskNotice();
  eq(m.riskNoticeAcknowledged, true);
  const p = new Prefs(), s = new Store(p);
  eq(s.riskNoticeAcknowledged, false);
  s.acknowledgeRiskNotice();
  eq(s.riskNoticeAcknowledged, true);
  const r = new Store(p);
  eq(r.riskNoticeAcknowledged, true);
  const c = r.create('shared');
  for (const raw of [Codec.encodeShareCode(c), Codec.encodeCustomProfiles([c])]) {
    assert.ok(!raw.includes('risk_notice') && !raw.includes('riskNotice'));
  }
  reject(Err.INVALID_SCHEMA, share().replace('"v":2', '"v":2,"riskNoticeAcknowledged":true'));
});

test('input/VirtualKbmStoreTest.hapticTemplatesCodecRoundTripDefaultsAndLegacyCompat', () => {
  const [f, m] = Templates.builtinProfiles();
  for (const port of [false, true]) {
    const h = (p: KbmProfile, id: string) => p.layouts.forOrientation(port).find(c => c.id === id)!.haptic;
    eq(h(f, 'fire'), KbmControlHaptic.STRONG);
    eq(h(f, 'wasd'), KbmControlHaptic.LIGHT);
    for (const id of ['aim', 'Space', 'Ctrl', 'R', 'Shift', 'wheel'])
      eq(h(f, id), KbmControlHaptic.MEDIUM);
    for (const id of ['wasd', 'look'])
      eq(h(m, id), KbmControlHaptic.LIGHT);
    for (const id of ['1', '2', '3', '4', 'F', 'Space', 'Z', 'wheel'])
      eq(h(m, id), KbmControlHaptic.MEDIUM);
  }
  assert.ok(!Codec.encodeShareCode(f).includes('"hapticLevel"'));
  eq(control(share(key())).haptic, KbmControlHaptic.MEDIUM);
  const field = (v: string) => share(key().replace('"x":11', '"haptic":' + v + ',"x":11'));
  eq(control(field('"follow"').replace('"v":2', '"v":2,"hapticLevel":"strong"')).haptic, KbmControlHaptic.MEDIUM);
  const base = new KbmControl({ id: 'f', type: KbmControlType.KEY, x: 50, y: 50, binding: keys(['E']) });
  for (const level of Object.values(KbmControlHaptic)) {
    const raw = Codec.encodeShareCode(profileWith(base.copy({ haptic: level })));
    assert.ok(raw.includes('"haptic":"' + level + '"'));
    eq(control(raw).haptic, level);
  }
  const raw = Codec.encodeShareCode(profileWith(base.copy({ id: 'fire', type: KbmControlType.FIRE_AIM, x: 80, y: 65, binding: new KbmBinding({ mouseAction: KbmMouseAction.LMB }), triggerMode: KbmTriggerMode.TURBO, turboRateHz: 10, haptic: KbmControlHaptic.STRONG })));
  assert.ok(raw.includes('"turboRateHz":10'));
  const fire = control(raw);
  eq(fire.triggerMode, KbmTriggerMode.TURBO);
  eq(fire.turboRateHz, 10);
  eq(fire.haptic, KbmControlHaptic.STRONG);
  for (const v of ['"ultra"', 'null', '1'])
    reject(Err.INVALID_SCHEMA, field(v));
});

test('input/VirtualKbmStoreTest.controlHapticPersistsAcrossStoreReloads', () => {
  const p = new Prefs(), s = new Store(p), c = s.create('haptic-custom');
  const a = new KbmControl({ id: 'k1', type: KbmControlType.KEY, x: 50, y: 50, binding: keys(['Space']), haptic: KbmControlHaptic.OFF });
  const b = new KbmControl({ id: 'k2', type: KbmControlType.FIRE_AIM, x: 70, y: 60, binding: new KbmBinding({ mouseAction: KbmMouseAction.LMB }), triggerMode: KbmTriggerMode.TURBO, turboRateHz: 9, haptic: KbmControlHaptic.STRONG });
  s.updateLayout(c.id, false, [a, b], ' copy');
  const r = new Store(p);
  eq(r.currentProfile.id, c.id);
  const [k1, k2] = r.currentProfile.layouts.landscape;
  eq(k1.haptic, KbmControlHaptic.OFF);
  eq(k2.haptic, KbmControlHaptic.STRONG);
  eq(k2.triggerMode, KbmTriggerMode.TURBO);
});