import test from 'node:test';
import assert from 'node:assert/strict';

import {
  baseDiameterDp,
  clampControlPercent,
  KBM_BUILTIN_MMO_ID,
  KBM_DEFAULT_TURBO_RATE_HZ,
  KBM_MAX_CONTROLS,
  KBM_MAX_TURBO_RATE_HZ,
  KBM_MAX_X,
  KBM_MAX_Y,
  KBM_MIN_TURBO_RATE_HZ,
  KBM_MIN_X,
  KBM_MIN_Y,
  KbmBinding,
  KbmCameraMode,
  KbmControl,
  KbmControlHaptic,
  KbmControlType,
  KbmImportErrorCode,
  KbmLayouts,
  KbmMouseAction,
  KbmStickMode,
  KbmTriggerMode,
  KbmWheelSector,
} from '../../entry/src/main/ets/v2/input/VirtualKbmModels';
import { VirtualKbmTemplates } from '../../entry/src/main/ets/v2/input/VirtualKbmStore';
import {
  EnKbmStrings,
  kbmShareError,
  ZhKbmStrings,
} from '../../entry/src/main/ets/v2/ui/AppStrings';
import {
  buildKeyComboBinding,
  buildMouseComboBinding,
  canAdjustLookSensitivity,
  initialArmedModifiers,
  kbmButtonLabelFontSizeSp,
  KbmEditorState,
  resolveKbmPillOffsetPx,
  toggleArmedModifier,
  toggleBindingModifier,
} from '../../entry/src/main/ets/v2/ui/VirtualKbmEditorLogic';

function makeKey(): KbmControl {
  return new KbmControl({ id: 'key1', type: KbmControlType.KEY, x: 92, y: 75 });
}

function assertNear(actual: number, expected: number, eps: number): void {
  assert.ok(
    Math.abs(actual - expected) <= eps,
    `Expected ${actual} to be within ${eps} of ${expected}`,
  );
}

test('1. cloneUsesSmartOffsetAndAddRespectsCapacityAndUniqueIds', () => {
  const key = makeKey();
  // Near right edge (x > 85) offsets -8% left instead of clipping right.
  let editor = new KbmEditorState([key]).select(key.id).cloneSelected();
  assert.deepEqual(editor.selected, key.copy({ id: 'key2', x: 84 }));

  // Away from right edge (x <= 85) offsets +8% right.
  const leftKey = key.copy({ id: 'left1', x: 50 });
  const clonedRight = new KbmEditorState([leftKey]).select(leftKey.id).cloneSelected();
  assert.deepEqual(clonedRight.selected, leftKey.copy({ id: 'key1', x: 58 }));

  // Boundary at x == 85 still offsets +8% right (93).
  const edgeKey = key.copy({ id: 'edge1', x: 85 });
  const clonedEdge = new KbmEditorState([edgeKey]).select(edgeKey.id).cloneSelected();
  assert.deepEqual(clonedEdge.selected, edgeKey.copy({ id: 'key1', x: 93 }));

  editor = editor.deleteSelected();
  assert.equal(editor.selected, null);
  assert.deepEqual(editor.controls, [key]);
  for (let i = 0; i < KBM_MAX_CONTROLS - 1; i++) {
    editor = editor.addControl(KbmControlType.FIRE_AIM);
  }
  const uniqueIds = new Set(editor.controls.map((c: KbmControl): string => c.id));
  assert.equal(uniqueIds.size, KBM_MAX_CONTROLS);
  assert.strictEqual(editor.addControl(KbmControlType.KEY), editor);
  assert.strictEqual(editor.cloneSelected(), editor);
});

test('2. addControlUsesSpiralEmptySlotPlacement', () => {
  let editor = new KbmEditorState([]);
  editor = editor.addControl(KbmControlType.KEY);
  const first = editor.selected!;
  assertNear(first.x, 50, 1e-3);
  assertNear(first.y, 50, 1e-3);

  for (let i = 0; i < 6; i++) {
    const prev = editor.controls;
    editor = editor.addControl(KbmControlType.KEY);
    const added = editor.selected!;
    assert.ok(added.x >= KBM_MIN_X && added.x <= KBM_MAX_X);
    assert.ok(added.y >= KBM_MIN_Y && added.y <= KBM_MAX_Y);
    for (const existing of prev) {
      const dist = Math.hypot(added.x - existing.x, added.y - existing.y);
      assert.ok(dist >= 10.9, `Expected non-overlapping slot, got dist=${dist}`);
    }
  }
});

test('3. undoKeepsTenCommittedChangesNotSelectionsOrNoOps', () => {
  const key = makeKey();
  let editor = new KbmEditorState([key]).select(key.id);
  for (let i = 1; i <= 11; i++) {
    editor = editor.moveControl(key.id, i + 10, 50);
  }
  editor = editor.moveControl(key.id, 21, 50).select(null);
  for (let i = 0; i < 10; i++) {
    editor = editor.undo();
  }
  assert.deepEqual(editor.selected, key.copy({ x: 11, y: 50 }));
  assert.equal(editor.canUndo, false);
  assert.strictEqual(editor.undo(), editor);
});

test('4. snapRespectsSixDpPerAxisClosestCenterAndExcludesSelf', () => {
  const key = makeKey();
  const second = key.copy({ id: 'b', x: 51, y: 15 });
  const editor = new KbmEditorState([key, second]);
  assert.deepEqual(editor.snap(key.id, 52, 52, 600, 300), { x: 51, y: 50, guideX: 51, guideY: 50 });
  assert.deepEqual(editor.snap(key.id, 53, 53, 600, 300), { x: 53, y: 53, guideX: null, guideY: null });
  assert.deepEqual(editor.snap(key.id, 92, 75, 600, 300), { x: 92, y: 75, guideX: null, guideY: null });
  assert.deepEqual(editor.snap(key.id, -1, 110, 600, 300), { x: 4, y: 94, guideX: null, guideY: null });
});

test('5. radiusAwareClampingKeepsLargeControlsInsideSafeViewport', () => {
  const stick = new KbmControl({ id: 's1', type: KbmControlType.STICK, x: 50, y: 50, scale: 1.5 });
  const radiusDp = (baseDiameterDp(stick) * stick.scale) / 2;
  const editor = new KbmEditorState([stick]);

  const topLeft = editor.snap(stick.id, 0, 0, 800, 360, radiusDp);
  assertNear(topLeft.x, 11.0625, 1e-2);
  assertNear(topLeft.y, 24.5833, 1e-2);
  assert.equal(topLeft.guideX, null);
  assert.equal(topLeft.guideY, null);

  const bottomRight = editor.snap(stick.id, 100, 100, 800, 360, radiusDp);
  assertNear(bottomRight.x, 88.9375, 1e-2);
  assertNear(bottomRight.y, 75.4167, 1e-2);

  const centered = clampControlPercent(0, 100, 200, 300, 300);
  assertNear(centered[0], 50, 1e-3);
  assertNear(centered[1], 50, 1e-3);
});

test('6. scaleCommitsRadiusClampedCoordinatesInOneUndoStep', () => {
  const key = makeKey();
  const stick = key.copy({ type: KbmControlType.STICK, x: 8, y: 83 });
  const scaled = new KbmEditorState([stick]).select(stick.id).setScale(stick.id, 3, 800, 360);
  const result = scaled.selected!;
  assert.equal(result.scale, 1.5);
  assertNear(result.x, (88.5 / 800) * 100, 1e-3);
  assertNear(result.y, 100 - (88.5 / 360) * 100, 1e-3);
  assert.deepEqual(scaled.undo().selected, stick);
  assert.equal(scaled.undo().canUndo, false);

  const reset = new KbmEditorState([stick.copy({ scale: 0.65, x: 6, y: 10 })])
    .setScale(stick.id, 1, 360, 800)
    .controls[0];
  assertNear(reset.x, (59 / 360) * 100, 1e-3);
  assertNear(reset.y, 10, 1e-3);
});

test('7. snapSuppressesOnlyGuidesPushedOutByRadius', () => {
  const key = makeKey();
  const anchor = key.copy({ id: 'edge', x: 4, y: 75 });
  const editor = new KbmEditorState([key, anchor]);
  const snap = editor.snap(key.id, 4.5, 74, 800, 360, 60);
  assertNear(snap.x, 7.5, 1e-3);
  assert.equal(snap.guideX, null);
  assertNear(snap.guideY!, 75, 1e-3);

  const bottom = editor.snap(key.id, 4.5, 74, 800, 360, 108);
  assertNear(bottom.y, 70, 1e-3);
  assert.equal(bottom.guideX, null);
  assert.equal(bottom.guideY, null);
});

test('8. triggerStickAndScaleEditsDoNotMutateOriginal', () => {
  const key = makeKey();
  const stick = key.copy({ id: 's', type: KbmControlType.STICK });
  let editor = new KbmEditorState([key, stick]).cycleMode(key.id).cycleMode(stick.id);
  assert.equal(editor.controls[0].triggerMode, KbmTriggerMode.TOGGLE);
  assert.equal(editor.controls[1].stickMode, KbmStickMode.FREE);

  editor = editor.setScale(key.id, 5).moveControl(key.id, -4, 110);
  assert.equal(editor.controls[0].scale, 1.5);
  assert.equal(editor.controls[0].x, 4);
  assert.equal(editor.controls[0].y, 94);
  assert.equal(key.triggerMode, KbmTriggerMode.HOLD);
  assert.equal(stick.stickMode, KbmStickMode.FIXED);
});

test('9. wheelEditNormalizesSparseSlotsWithoutChangingAdjacentBindings', () => {
  const key = makeKey();
  const jump = new KbmBinding({ keyIds: ['Space'] });
  const fire = new KbmBinding({ mouseAction: KbmMouseAction.LMB });
  const wheel = key.copy({ id: 'w', type: KbmControlType.WHEEL, sectors: [new KbmWheelSector(4, jump)] });
  const editor = new KbmEditorState([key, wheel])
    .updateBinding(key.id, jump)
    .updateWheelSector('w', 5, fire);
  assert.deepEqual(editor.controls[0].binding, jump);
  const sectors = editor.controls[1].sectors;
  assert.deepEqual(
    sectors.map((s: KbmWheelSector): number => s.index),
    [0, 1, 2, 3, 4, 5],
  );
  assert.deepEqual(sectors[4].binding, jump);
  assert.deepEqual(sectors[5].binding, fire);
  assert.equal(editor.updateWheelSector('w', 5, null).controls[1].sectors[5].binding, null);
  assert.deepEqual(editor.undo().controls[1], wheel);
});

test('10. allSixWheelSectorsAreOneUndoableAndRedoableEdit', () => {
  const key = makeKey();
  const old = new KbmBinding({ keyIds: ['Q'] });
  const wheel = key.copy({ id: 'w', type: KbmControlType.WHEEL, sectors: [new KbmWheelSector(2, old)] });
  const bindings: Array<KbmBinding | null> = [
    new KbmBinding({ keyIds: ['1'] }),
    null,
    null,
    old,
    null,
    new KbmBinding({ mouseAction: KbmMouseAction.LMB }),
  ];
  const before = new KbmEditorState([key, wheel]).select(wheel.id);
  const after = before.updateWheelSectors(wheel.id, bindings);
  assert.deepEqual(
    after.selected!.sectors.map((s: KbmWheelSector): KbmBinding | null => s.binding),
    bindings,
  );
  assert.deepEqual(after.controls[0], key);

  const undone = after.undo();
  assert.deepEqual(undone.selected, wheel);
  assert.equal(undone.canUndo, false);
  assert.deepEqual(undone.redo().selected, after.selected);
  assert.equal(undone.redo().canRedo, false);
  assert.equal(undone.deleteSelected().canRedo, false);
});

test('11. savedDraftKeepsSelectionUndoAndRedoWithoutCrossingProfiles', () => {
  const profile = VirtualKbmTemplates.defaultProfile();
  const initial = new KbmEditorState(profile.layouts.landscape).select('wheel');
  const sixF: KbmBinding[] = [];
  for (let i = 0; i < 6; i++) {
    sixF.push(new KbmBinding({ keyIds: ['F'] }));
  }
  const draft = initial
    .updateWheelSectors('wheel', sixF)
    .moveControl('wheel', 50, 50);
  const saver = KbmEditorState.saver(profile.id);
  const saved = saver.save(draft.undo());
  assert.ok(saved !== null);
  const restored = saver.restore(saved);
  assert.ok(restored !== null);
  assert.deepEqual(restored!.selected, draft.undo().selected);
  assert.deepEqual(restored!.undo().controls, initial.controls);
  assert.deepEqual(restored!.redo().controls, draft.controls);
  assert.equal(KbmEditorState.saver(KBM_BUILTIN_MMO_ID).restore(saved), null);
});

test('12. wheelBindingsSkipToggleOnLoadRebindAndCycling', () => {
  const key = makeKey();
  const actions = [KbmMouseAction.WHEEL_UP, KbmMouseAction.WHEEL_DOWN];
  for (const action of actions) {
    const binding = new KbmBinding({ mouseAction: action });
    const toggle = key.copy({ triggerMode: KbmTriggerMode.TOGGLE });
    const loaded = new KbmEditorState([toggle.copy({ binding })]);
    assert.equal(loaded.controls[0].triggerMode, KbmTriggerMode.TAP);

    let edited = new KbmEditorState([toggle]).select(key.id).updateBinding(key.id, binding);
    assert.equal(edited.selected!.triggerMode, KbmTriggerMode.TAP);

    const expectedModes = [KbmTriggerMode.HOLD, KbmTriggerMode.TURBO, KbmTriggerMode.TAP];
    for (const expected of expectedModes) {
      edited = edited.cycleMode(key.id);
      assert.equal(edited.selected!.triggerMode, expected);
    }
    assert.equal(edited.updateBinding(key.id, null).selected!.binding, null);
  }
});

test('13. passthroughUsesLookSensitivityForEitherLayoutAndShareErrorsAreLocalized', () => {
  const mmo = VirtualKbmTemplates.builtinProfiles().find((p) => p.id === KBM_BUILTIN_MMO_ID)!;
  assert.equal(mmo.cameraMode, KbmCameraMode.PASSTHROUGH);
  assert.equal(
    canAdjustLookSensitivity(mmo.copy({ layouts: new KbmLayouts({ landscape: [], portrait: mmo.layouts.portrait }) })),
    true,
  );
  assert.equal(
    canAdjustLookSensitivity(mmo.copy({ layouts: new KbmLayouts({ landscape: mmo.layouts.landscape, portrait: [] }) })),
    true,
  );
  assert.equal(canAdjustLookSensitivity(mmo.copy({ layouts: new KbmLayouts() })), false);

  const errorCodes: KbmImportErrorCode[] = [
    KbmImportErrorCode.TOO_LARGE,
    KbmImportErrorCode.INVALID_JSON,
    KbmImportErrorCode.UNSUPPORTED_VERSION,
    KbmImportErrorCode.INVALID_SCHEMA,
    KbmImportErrorCode.TOO_MANY_CONTROLS,
    KbmImportErrorCode.INVALID_KEY_BINDING,
    KbmImportErrorCode.INVALID_NUMBER,
  ];
  for (const code of errorCodes) {
    const zh = kbmShareError(ZhKbmStrings, code);
    const en = kbmShareError(EnKbmStrings, code);
    assert.equal(zh.includes(code), false);
    assert.equal(en.includes(code), false);
    assert.notEqual(zh, en);
  }
});

test('14. initialArmedModifiersPrePopulatesOnlyForComboBindings', () => {
  assert.deepEqual(initialArmedModifiers(null), new Set());
  assert.deepEqual(initialArmedModifiers(new KbmBinding({ keyIds: ['Space'] })), new Set());
  assert.deepEqual(initialArmedModifiers(new KbmBinding({ keyIds: ['Shift'] })), new Set());
  assert.deepEqual(initialArmedModifiers(new KbmBinding({ mouseAction: KbmMouseAction.LMB })), new Set());
  assert.deepEqual(initialArmedModifiers(new KbmBinding({ keyIds: ['Ctrl', 'C'] })), new Set(['Ctrl']));
  assert.deepEqual(
    initialArmedModifiers(new KbmBinding({ keyIds: ['Ctrl', 'Shift', 'X'] })),
    new Set(['Ctrl', 'Shift']),
  );
  assert.deepEqual(
    initialArmedModifiers(new KbmBinding({ keyIds: ['Ctrl'], mouseAction: KbmMouseAction.LMB })),
    new Set(['Ctrl']),
  );
});

test('15. toggleArmedModifierEnforcesValidModifiersAndComboCap', () => {
  let armed: Set<string> = new Set();
  armed = toggleArmedModifier(armed, 'Space');
  assert.deepEqual(armed, new Set());

  armed = toggleArmedModifier(armed, 'Ctrl');
  armed = toggleArmedModifier(armed, 'Shift');
  armed = toggleArmedModifier(armed, 'Alt');
  assert.deepEqual(armed, new Set(['Ctrl', 'Shift', 'Alt']));

  // Cap at KBM_MAX_COMBO_KEYS - 1 (3) modifiers so room remains for primary key/mouse action.
  armed = toggleArmedModifier(armed, 'Win');
  assert.deepEqual(armed, new Set(['Ctrl', 'Shift', 'Alt']));

  // Toggling an existing modifier removes it.
  armed = toggleArmedModifier(armed, 'Shift');
  assert.deepEqual(armed, new Set(['Ctrl', 'Alt']));
});

test('16. fourthModifierPreservesPrimaryKeyOrMouseAndLabel', () => {
  const mods = ['Ctrl', 'Shift', 'Alt'];
  const bindings = [
    new KbmBinding({ keyIds: [...mods, 'C'], label: 'Copy' }),
    new KbmBinding({ keyIds: mods, mouseAction: KbmMouseAction.RMB, label: 'Aim' }),
  ];
  for (const binding of bindings) {
    const armed = initialArmedModifiers(binding);
    const result = toggleBindingModifier(binding, armed, 'Win');
    assert.strictEqual(result[0], binding);
    assert.deepEqual(result[1], new Set(mods));
  }
});

test('17. comboBindingBuildersNormalizeDeduplicateAndPreserveLabel', () => {
  const base = new KbmBinding({ keyIds: ['Space'], mouseAction: KbmMouseAction.RMB, label: 'Act' });
  const keyCombo = buildKeyComboBinding(base, new Set(['Alt', 'Ctrl']), 'C');
  assert.deepEqual(keyCombo.keyIds, ['Ctrl', 'Alt', 'C']);
  assert.equal(keyCombo.mouseAction, null);
  assert.equal(keyCombo.label, 'Act');

  const mouseCombo = buildMouseComboBinding(base, new Set(['Win', 'Ctrl']), KbmMouseAction.LMB);
  assert.deepEqual(mouseCombo.keyIds, ['Ctrl', 'Win']);
  assert.equal(mouseCombo.mouseAction, KbmMouseAction.LMB);
  assert.equal(mouseCombo.label, 'Act');
});

test('18. compactDisplayTextAndButtonFontSizeFitCombosCleanly', () => {
  assert.equal(new KbmBinding({ keyIds: ['Ctrl', 'C'] }).compactDisplayText(), 'Ctrl+C');
  assert.equal(new KbmBinding({ keyIds: ['Alt', 'Tab'] }).compactDisplayText(), 'Alt+Tab');
  assert.equal(new KbmBinding({ keyIds: ['Ctrl'], mouseAction: KbmMouseAction.LMB }).compactDisplayText(), 'Ctrl+LMB');
  assert.equal(new KbmBinding({ keyIds: ['Ctrl', 'Shift', 'X'] }).compactDisplayText(), 'C+S+X');
  assert.equal(
    new KbmBinding({ keyIds: ['Ctrl', 'Shift'], mouseAction: KbmMouseAction.LMB }).compactDisplayText(),
    'C+S+LMB',
  );
  assert.equal(
    new KbmBinding({ keyIds: ['Ctrl', 'Shift', 'X'], label: 'Custom' }).compactDisplayText(),
    'Custom',
  );

  const f1 = kbmButtonLabelFontSizeSp('W', 1);
  const f3 = kbmButtonLabelFontSizeSp('Esc', 1);
  const f5 = kbmButtonLabelFontSizeSp('Space', 1);
  const f6 = kbmButtonLabelFontSizeSp('Ctrl+C', 1);
  const f8 = kbmButtonLabelFontSizeSp('Ctrl+LMB', 1);
  assert.ok(f1 > f3 && f3 > f5 && f5 > f6 && f6 > f8);
  assertNear(kbmButtonLabelFontSizeSp('Ctrl+C', 1.25), f6 * 1.25, 1e-4);
});

test('19. turboTriggerModeCyclesClampsRateSupportsUndoAndClones', () => {
  const key = makeKey();
  let editor = new KbmEditorState([key]).select(key.id);
  // HOLD -> TOGGLE -> TURBO -> TAP -> HOLD
  editor = editor.cycleMode(key.id);
  assert.equal(editor.selected?.triggerMode, KbmTriggerMode.TOGGLE);
  editor = editor.cycleMode(key.id);
  assert.equal(editor.selected?.triggerMode, KbmTriggerMode.TURBO);
  assert.equal(editor.selected?.turboRateHz, KBM_DEFAULT_TURBO_RATE_HZ);

  // setTurboRate clamps and ignores no-ops.
  const beforeRate = editor;
  editor = editor.setTurboRate(key.id, KBM_DEFAULT_TURBO_RATE_HZ);
  assert.strictEqual(editor, beforeRate);

  editor = editor.setTurboRate(key.id, 1);
  assert.equal(editor.selected?.turboRateHz, KBM_MIN_TURBO_RATE_HZ);
  editor = editor.setTurboRate(key.id, 99);
  assert.equal(editor.selected?.turboRateHz, KBM_MAX_TURBO_RATE_HZ);
  editor = editor.setTurboRate(key.id, 10);
  assert.equal(editor.selected?.turboRateHz, 10);

  // Cloning preserves TURBO mode and rate.
  const cloned = editor.cloneSelected();
  assert.equal(cloned.selected?.triggerMode, KbmTriggerMode.TURBO);
  assert.equal(cloned.selected?.turboRateHz, 10);

  // Undo reverts the last rate edit.
  const undone = editor.undo();
  assert.equal(undone.selected?.turboRateHz, KBM_MAX_TURBO_RATE_HZ);

  // Remaining cycle: TURBO -> TAP -> HOLD
  editor = editor.cycleMode(key.id);
  assert.equal(editor.selected?.triggerMode, KbmTriggerMode.TAP);
  editor = editor.cycleMode(key.id);
  assert.equal(editor.selected?.triggerMode, KbmTriggerMode.HOLD);
});

test('20. setHapticUpdatesPerControlLevelSupportsUndoAndClones', () => {
  const key = makeKey();
  let editor = new KbmEditorState([key]).select(key.id);
  assert.equal(editor.selected?.haptic, KbmControlHaptic.MEDIUM);

  // Setting the same haptic level is a no-op.
  assert.strictEqual(editor.setHaptic(key.id, KbmControlHaptic.MEDIUM), editor);

  editor = editor.setHaptic(key.id, KbmControlHaptic.STRONG);
  assert.equal(editor.selected?.haptic, KbmControlHaptic.STRONG);

  // Cloning preserves the per-control haptic level.
  const cloned = editor.cloneSelected();
  assert.equal(cloned.selected?.haptic, KbmControlHaptic.STRONG);

  // Updating again and undoing restores previous level.
  editor = editor.setHaptic(key.id, KbmControlHaptic.OFF);
  assert.equal(editor.selected?.haptic, KbmControlHaptic.OFF);
  assert.equal(editor.undo().selected?.haptic, KbmControlHaptic.STRONG);
  assert.equal(editor.undo().undo().selected?.haptic, KbmControlHaptic.MEDIUM);
});

test('21. addControlAssignsSensibleDefaultHapticsPerType', () => {
  let editor = new KbmEditorState([]);
  editor = editor.addControl(KbmControlType.FIRE_AIM);
  assert.equal(editor.selected?.haptic, KbmControlHaptic.STRONG);

  editor = editor.addControl(KbmControlType.STICK);
  assert.equal(editor.selected?.haptic, KbmControlHaptic.LIGHT);

  editor = editor.addControl(KbmControlType.LOOK_ORB);
  assert.equal(editor.selected?.haptic, KbmControlHaptic.LIGHT);

  editor = editor.addControl(KbmControlType.KEY);
  assert.equal(editor.selected?.haptic, KbmControlHaptic.MEDIUM);

  editor = editor.addControl(KbmControlType.WHEEL);
  assert.equal(editor.selected?.haptic, KbmControlHaptic.MEDIUM);
});

test('22. fireAimSupportsAllFourTriggerModesAndTurboRate', () => {
  const fire = new KbmControl({
    id: 'fire1',
    type: KbmControlType.FIRE_AIM,
    x: 85,
    y: 70,
    binding: new KbmBinding({ mouseAction: KbmMouseAction.LMB }),
  });
  let editor = new KbmEditorState([fire]).select(fire.id);
  assert.equal(editor.selected?.triggerMode, KbmTriggerMode.HOLD);

  editor = editor.cycleMode(fire.id);
  assert.equal(editor.selected?.triggerMode, KbmTriggerMode.TOGGLE);

  editor = editor.cycleMode(fire.id);
  assert.equal(editor.selected?.triggerMode, KbmTriggerMode.TURBO);

  editor = editor.setTurboRate(fire.id, 11);
  assert.equal(editor.selected?.turboRateHz, 11);

  editor = editor.cycleMode(fire.id);
  assert.equal(editor.selected?.triggerMode, KbmTriggerMode.TAP);

  editor = editor.cycleMode(fire.id);
  assert.equal(editor.selected?.triggerMode, KbmTriggerMode.HOLD);
});

test('23. resolveKbmPillOffsetPxRespectsDefaultTopYOnlyWhenUnsaved', () => {
  // Default (landscape): uses margin (12).
  assert.deepEqual(resolveKbmPillOffsetPx(null, 360, 780, 96, 32), [252, 12]);
  // Portrait: uses explicit defaultTopY (58).
  assert.deepEqual(resolveKbmPillOffsetPx(null, 360, 780, 96, 32, 12, 58), [252, 58]);
  // Clamps defaultTopY to [margin, maxY].
  assert.deepEqual(resolveKbmPillOffsetPx(null, 360, 780, 96, 32, 12, 4), [252, 12]);
  assert.deepEqual(resolveKbmPillOffsetPx(null, 360, 90, 96, 32, 12, 58), [252, 46]);
  // Saved position ignores defaultTopY and keeps normal clamping.
  assert.deepEqual(resolveKbmPillOffsetPx({ x: 0, y: 0 }, 360, 780, 96, 32, 12, 58), [12, 12]);
  assert.deepEqual(resolveKbmPillOffsetPx({ x: 1, y: 0.5 }, 360, 780, 96, 32, 12, 58), [252, 374]);
});
