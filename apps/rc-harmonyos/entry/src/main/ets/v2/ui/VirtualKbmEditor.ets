import { LengthMetrics } from '@kit.ArkUI';
import {
  baseDiameterDp,
  KBM_MAX_CONTROLS,
  KBM_MAX_LABEL_LEN,
  KBM_MAX_SCALE,
  KBM_MAX_TURBO_RATE_HZ,
  KBM_MIN_SCALE,
  KBM_MIN_TURBO_RATE_HZ,
  KbmBinding,
  KbmCameraMode,
  KbmComboPreset,
  KbmControl,
  KbmControlHaptic,
  KbmControlType,
  KbmKeyCatalog,
  KbmMouseAction,
  kbmMouseActionMeta,
  KbmProfile,
  KbmTriggerMode,
  KbmWheelSector,
} from '../input/VirtualKbmModels';
import type { KbmPillPos, KbmStrings } from '../input/VirtualKbmModels';
import { KbmHapticCue } from '../input/VirtualKbmEngine';
import { VirtualKbmHapticsPlayer } from '../input/VirtualKbmHaptics';
import { VirtualKbmTemplates } from '../input/VirtualKbmStore';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { kbmRedo, RcStrings, stringsFor } from './AppStrings';
import { FloatingGlass, HairlineDivider, LiquidRowPillButton } from './DesignSystem';
import { GlassBackdrop } from './GlassBackdrop';
import { MotionParams } from './Motion';
import { DarkRcPalette, RcRadii } from './Theme';
import {
  buildKeyComboBinding,
  buildMouseComboBinding,
  formatKbmPercent,
  initialArmedModifiers,
  kbmButtonLabelFontSizeSp,
  kbmControlHapticName,
  kbmControlModeName,
  kbmControlTypeName,
  kbmEditorControlLabel,
  KbmEditorState,
  PILL_SNAP_MARGIN_DP,
  resolveKbmPillOffsetPx,
  snapAndNormalizeKbmPillPos,
  toggleBindingModifier,
} from './VirtualKbmEditorLogic';

const PILL_WIDTH_VP: number = 96;
const PILL_HEIGHT_VP: number = 32;
const PILL_PORTRAIT_DEFAULT_TOP_Y_VP: number = 58;

const CONTROL_TYPES_TO_ADD: ReadonlyArray<KbmControlType> = [
  KbmControlType.KEY,
  KbmControlType.FIRE_AIM,
  KbmControlType.LOOK_ORB,
  KbmControlType.STICK,
  KbmControlType.WHEEL,
];

const HAPTIC_CYCLE: ReadonlyArray<KbmControlHaptic> = [
  KbmControlHaptic.OFF,
  KbmControlHaptic.LIGHT,
  KbmControlHaptic.MEDIUM,
  KbmControlHaptic.STRONG,
];

const MOUSE_ACTIONS: ReadonlyArray<KbmMouseAction> = [
  KbmMouseAction.LMB,
  KbmMouseAction.RMB,
  KbmMouseAction.MMB,
  KbmMouseAction.WHEEL_UP,
  KbmMouseAction.WHEEL_DOWN,
];

function nextControlHaptic(current: KbmControlHaptic): KbmControlHaptic {
  const idx = HAPTIC_CYCLE.indexOf(current);
  return HAPTIC_CYCLE[(idx + 1) % HAPTIC_CYCLE.length];
}

@ComponentV2
struct KbmBindingSheet {
  @Param control: KbmControl = new KbmControl({ id: 'k', type: KbmControlType.KEY, x: 50, y: 50 });
  @Param backdrop: GlassBackdrop | null = null;
  @Event onApplyBinding: (binding: KbmBinding | null) => void = () => {};
  @Event onApplyWheelSectors: (bindings: Array<KbmBinding | null>) => void = () => {};
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private pickerTab: number = 0; // 0 = Common, 1 = Full Keyboard
  @Local private activeSectorIdx: number = 0;
  @Local private draftBinding: KbmBinding | null = null;
  @Local private draftSectors: Array<KbmBinding | null> = [null, null, null, null, null, null];
  @Local private armedModifiers: string[] = [];
  @Local private labelText: string = '';
  private env: WindowEnvStore = windowEnv;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get kbmStrings(): KbmStrings {
    return this.strings.kbmStrings;
  }

  @Computed
  get isWheel(): boolean {
    return this.control.type === KbmControlType.WHEEL;
  }

  @Computed
  get currentBinding(): KbmBinding | null {
    return this.isWheel ? this.draftSectors[this.activeSectorIdx] : this.draftBinding;
  }

  aboutToAppear(): void {
    if (this.isWheel) {
      const normalized = this.control.normalizedSectors();
      const next: Array<KbmBinding | null> = [];
      for (let i = 0; i < 6; i++) {
        next.push(normalized[i].binding);
      }
      this.draftSectors = next;
      this.activeSectorIdx = 0;
      this.syncArmedFrom(next[0]);
    } else {
      this.draftBinding = this.control.binding;
      this.syncArmedFrom(this.control.binding);
    }
  }

  private syncArmedFrom(binding: KbmBinding | null): void {
    this.armedModifiers = Array.from(initialArmedModifiers(binding));
    this.labelText = binding !== null ? binding.label : '';
  }

  private setCurrentBinding(binding: KbmBinding | null): void {
    if (this.isWheel) {
      const next = this.draftSectors.slice();
      next[this.activeSectorIdx] = binding;
      this.draftSectors = next;
    } else {
      this.draftBinding = binding;
    }
    this.labelText = binding !== null ? binding.label : '';
  }

  private onTapModifier(modId: string): void {
    this.onHaptic();
    const res = toggleBindingModifier(this.currentBinding, new Set<string>(this.armedModifiers), modId);
    this.setCurrentBinding(res[0]);
    this.armedModifiers = Array.from(res[1]);
  }

  private onTapKey(keyId: string): void {
    this.onHaptic();
    const next = buildKeyComboBinding(this.currentBinding, new Set<string>(this.armedModifiers), keyId);
    this.setCurrentBinding(next);
  }

  private onTapMouse(action: KbmMouseAction): void {
    this.onHaptic();
    const next = buildMouseComboBinding(this.currentBinding, new Set<string>(this.armedModifiers), action);
    this.setCurrentBinding(next);
  }

  private onTapPresetCombo(preset: KbmComboPreset): void {
    this.onHaptic();
    const next = new KbmBinding({
      keyIds: preset.keyIds,
      mouseAction: null,
      label: this.labelText,
    });
    this.setCurrentBinding(next);
    this.armedModifiers = Array.from(initialArmedModifiers(next));
  }

  @Builder
  private renderKeyChip(keyId: string) {
    Stack({ alignContent: Alignment.Center }) {
      Text(KbmKeyCatalog.shortLabel(keyId))
        .fontSize(11)
        .fontWeight(FontWeight.Medium)
        .fontColor(
          this.currentBinding !== null && this.currentBinding.keyIds.includes(keyId)
            ? '#FF141519'
            : DarkRcPalette.label,
        )
        .maxLines(1)
    }
    .padding({ left: 10, right: 10, top: 6, bottom: 6 })
    .borderRadius(8)
    .backgroundColor(
      this.currentBinding !== null && this.currentBinding.keyIds.includes(keyId)
        ? '#F2FFFFFF'
        : DarkRcPalette.bgGrouped,
    )
    .border({ width: 1, color: '#33FFFFFF' })
    .onClick((): void => this.onTapKey(keyId))
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Column() {
        FloatingGlass({
          cornerRadius: RcRadii.card,
          darkOverlay: true,
          backdrop: this.backdrop ?? undefined,
        }) {
          Column({ space: 10 }) {
            Scroll() {
              Column({ space: 10 }) {
                // Header
                Row({ space: 8 }) {
                  Text(
                    this.isWheel
                      ? `${this.kbmStrings.typeWheel} (${this.activeSectorIdx + 1}/6)`
                      : this.kbmStrings.propBind,
                  )
                    .fontSize(14)
                    .fontWeight(FontWeight.Bold)
                    .fontColor(DarkRcPalette.label)
                    .layoutWeight(1)

                  Text(
                    this.currentBinding !== null && !this.currentBinding.isEmpty()
                      ? this.currentBinding.displayText()
                      : this.kbmStrings.pickerNoKey,
                  )
                    .fontSize(12)
                    .fontWeight(FontWeight.Medium)
                    .fontColor('#FF5AC8FA')

                  LiquidRowPillButton({
                    text: this.kbmStrings.pickerClear,
                    darkOverlay: true,
                    onAction: (): void => {
                      this.setCurrentBinding(null);
                      this.armedModifiers = [];
                    },
                    onHaptic: (): void => this.onHaptic(),
                  })
                }
                .width('100%')
                .alignItems(VerticalAlign.Center)

                // Wheel 6-sector selector
                if (this.isWheel) {
                  Row({ space: 4 }) {
                    ForEach(
                      [0, 1, 2, 3, 4, 5],
                      (idx: number): void => {
                        Stack({ alignContent: Alignment.Center }) {
                          Text(
                            this.draftSectors[idx] !== null && !this.draftSectors[idx]!.isEmpty()
                              ? this.draftSectors[idx]!.compactDisplayText()
                              : `${idx + 1}`,
                          )
                            .fontSize(10)
                            .fontWeight(this.activeSectorIdx === idx ? FontWeight.Bold : FontWeight.Medium)
                            .fontColor(this.activeSectorIdx === idx ? '#FF141519' : DarkRcPalette.label)
                            .maxLines(1)
                            .textOverflow({ overflow: TextOverflow.Ellipsis })
                        }
                        .layoutWeight(1)
                        .height(30)
                        .borderRadius(RcRadii.pill)
                        .backgroundColor(
                          this.activeSectorIdx === idx ? '#F2FFFFFF' : DarkRcPalette.bgGrouped,
                        )
                        .onClick((): void => {
                          this.onHaptic();
                          this.activeSectorIdx = idx;
                          this.syncArmedFrom(this.draftSectors[idx]);
                        })
                      },
                      (idx: number): string => `sec_${idx}`,
                    )
                  }
                  .width('100%')
                }

                // Modifier arming strip
                Row({ space: 6 }) {
                  ForEach(
                    KbmKeyCatalog.modifierIds as string[],
                    (modId: string): void => {
                      Stack({ alignContent: Alignment.Center }) {
                        Text(modId)
                          .fontSize(11)
                          .fontWeight(FontWeight.Bold)
                          .fontColor(this.armedModifiers.includes(modId) ? '#FF141519' : DarkRcPalette.label)
                      }
                      .layoutWeight(1)
                      .height(28)
                      .borderRadius(RcRadii.pill)
                      .backgroundColor(
                        this.armedModifiers.includes(modId) ? '#FF5AC8FA' : DarkRcPalette.bgGrouped,
                      )
                      .onClick((): void => this.onTapModifier(modId))
                    },
                    (modId: string): string => modId,
                  )
                }
                .width('100%')

                // Custom label field
                TextInput({ text: this.labelText, placeholder: this.kbmStrings.pickerLabelPlaceholder })
                  .maxLength(KBM_MAX_LABEL_LEN)
                  .height(34)
                  .fontSize(12)
                  .fontColor(DarkRcPalette.label)
                  .placeholderColor(DarkRcPalette.label3)
                  .backgroundColor(DarkRcPalette.bgField)
                  .borderRadius(RcRadii.chip)
                  .onChange((val: string): void => {
                    this.labelText = val;
                    const cur = this.currentBinding;
                    if (cur !== null) {
                      this.setCurrentBinding(cur.copy({ label: val }));
                    }
                  })

                // Picker mode tabs (Common vs Full keyboard)
                Row({ space: 4 }) {
                  Stack({ alignContent: Alignment.Center }) {
                    Text(this.kbmStrings.pickerTabCommon)
                      .fontSize(11)
                      .fontWeight(this.pickerTab === 0 ? FontWeight.Bold : FontWeight.Medium)
                      .fontColor(this.pickerTab === 0 ? '#FF141519' : DarkRcPalette.label)
                  }
                  .layoutWeight(1)
                  .height(28)
                  .borderRadius(RcRadii.pill)
                  .backgroundColor(this.pickerTab === 0 ? '#F2FFFFFF' : Color.Transparent)
                  .onClick((): void => {
                    this.pickerTab = 0;
                  })

                  Stack({ alignContent: Alignment.Center }) {
                    Text(this.kbmStrings.pickerTabFull)
                      .fontSize(11)
                      .fontWeight(this.pickerTab === 1 ? FontWeight.Bold : FontWeight.Medium)
                      .fontColor(this.pickerTab === 1 ? '#FF141519' : DarkRcPalette.label)
                  }
                  .layoutWeight(1)
                  .height(28)
                  .borderRadius(RcRadii.pill)
                  .backgroundColor(this.pickerTab === 1 ? '#F2FFFFFF' : Color.Transparent)
                  .onClick((): void => {
                    this.pickerTab = 1;
                  })
                }
                .width('100%')
                .padding(3)
                .borderRadius(RcRadii.pill)
                .backgroundColor(DarkRcPalette.segTrack)

                // Key & Mouse Picker content
                if (this.pickerTab === 0) {
                  // Mouse actions
                  Row({ space: 6 }) {
                    ForEach(
                      MOUSE_ACTIONS as KbmMouseAction[],
                      (action: KbmMouseAction): void => {
                        Stack({ alignContent: Alignment.Center }) {
                          Text(kbmMouseActionMeta(action).shortLabel)
                            .fontSize(11)
                            .fontWeight(FontWeight.Medium)
                            .fontColor(
                              this.currentBinding !== null && this.currentBinding.mouseAction === action
                                ? '#FF141519'
                                : DarkRcPalette.label,
                            )
                        }
                        .layoutWeight(1)
                        .height(30)
                        .borderRadius(8)
                        .backgroundColor(
                          this.currentBinding !== null && this.currentBinding.mouseAction === action
                            ? '#F2FFFFFF'
                            : DarkRcPalette.bgGrouped,
                        )
                        .border({ width: 1, color: '#33FFFFFF' })
                        .onClick((): void => this.onTapMouse(action))
                      },
                      (action: KbmMouseAction): string => action,
                    )
                  }
                  .width('100%')

                  // Common combos
                  Row({ space: 6 }) {
                    ForEach(
                      KbmKeyCatalog.commonCombos as KbmComboPreset[],
                      (preset: KbmComboPreset): void => {
                        Stack({ alignContent: Alignment.Center }) {
                          Text(preset.label)
                            .fontSize(10)
                            .fontWeight(FontWeight.Medium)
                            .fontColor(DarkRcPalette.label)
                            .maxLines(1)
                        }
                        .layoutWeight(1)
                        .height(28)
                        .borderRadius(8)
                        .backgroundColor(DarkRcPalette.bgGrouped)
                        .onClick((): void => this.onTapPresetCombo(preset))
                      },
                      (preset: KbmComboPreset): string => preset.label,
                    )
                  }
                  .width('100%')

                  // Common game keys grid
                  Flex({ wrap: FlexWrap.Wrap, space: { main: LengthMetrics.vp(6), cross: LengthMetrics.vp(6) } }) {
                    ForEach(
                      KbmKeyCatalog.commonGameKeyIds as string[],
                      (keyId: string): void => {
                        this.renderKeyChip(keyId)
                      },
                      (keyId: string): string => keyId,
                    )
                  }
                  .width('100%')
                } else {
                  // Full keyboard rows
                  ForEach(
                    KbmKeyCatalog.fullKeyboardRows as string[][],
                    (rowKeys: string[], rowIdx: number): void => {
                      Scroll() {
                        Row({ space: 4 }) {
                          ForEach(
                            rowKeys,
                            (keyId: string): void => {
                              this.renderKeyChip(keyId)
                            },
                            (keyId: string): string => `${rowIdx}_${keyId}`,
                          )
                        }
                      }
                      .scrollable(ScrollDirection.Horizontal)
                      .scrollBar(BarState.Off)
                      .width('100%')
                    },
                    (_rowKeys: string[], rowIdx: number): string => `kb_row_${rowIdx}`,
                  )
                }
              }
              .width('100%')
            }
            .flexShrink(1)
            .scrollBar(BarState.Off)

            HairlineDivider({ darkOverlay: true })

            // Footer buttons
            Row({ space: 8 }) {
              Blank()
              LiquidRowPillButton({
                text: this.kbmStrings.cancel,
                darkOverlay: true,
                onAction: (): void => this.onDismiss(),
                onHaptic: (): void => this.onHaptic(),
              })
              LiquidRowPillButton({
                text: this.kbmStrings.done,
                primary: true,
                darkOverlay: true,
                onAction: (): void => {
                  if (this.isWheel) {
                    this.onApplyWheelSectors(this.draftSectors);
                  } else {
                    this.onApplyBinding(this.draftBinding);
                  }
                },
                onHaptic: (): void => this.onHaptic(),
              })
            }
            .width('100%')
          }
          .constraintSize({ maxHeight: '100%' })
          .padding(14)
        }
      }
      .width('94%')
      .constraintSize({ maxWidth: 520, maxHeight: '94%' })
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#A605060A')
  }
}

/**
 * Full-screen Virtual Keyboard & Mouse layout editor with snap alignment guides,
 * 10-step undo/redo, radius-aware scaling, per-control haptic preview, and 2-tab binding sheet.
 */
@ComponentV2
export struct VirtualKbmEditor {
  @Param profile: KbmProfile = VirtualKbmTemplates.defaultProfile();
  @Param isPortrait: boolean = false;
  @Param pillPos: KbmPillPos | null = null;
  @Param backdrop: GlassBackdrop | null = null;
  @Param haptics: VirtualKbmHapticsPlayer | null = null;
  @Event onSave: (landscape: KbmControl[], portrait: KbmControl[], pillPos: KbmPillPos | null) => void = () => {};
  @Event onCancel: () => void = () => {};
  @Event onHaptic: (level: KbmControlHaptic, cue?: KbmHapticCue) => void = () => {};

  @Local private editor: KbmEditorState = new KbmEditorState([]);
  @Local private innerW: number = 0;
  @Local private innerH: number = 0;
  @Local private dragControlId: string | null = null;
  @Local private dragX: number = 50;
  @Local private dragY: number = 50;
  @Local private guideX: number | null = null;
  @Local private guideY: number | null = null;
  @Local private addMenuOpen: boolean = false;
  @Local private bindingSheetOpen: boolean = false;
  @Local private draftPillPos: KbmPillPos | null = null;
  @Local private pillDragging: boolean = false;
  @Local private pillDragX: number = 0;
  @Local private pillDragY: number = 0;
  private dragStartPctX: number = 50;
  private dragStartPctY: number = 50;
  private pillStartX: number = 0;
  private pillStartY: number = 0;
  private editingPortrait: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get kbmStrings(): KbmStrings {
    return this.strings.kbmStrings;
  }

  @Computed
  get selectedControl(): KbmControl | null {
    return this.editor.selected;
  }

  aboutToAppear(): void {
    this.editingPortrait = this.isPortrait;
    const initialControls = this.profile.layouts.forOrientation(this.editingPortrait);
    this.editor = new KbmEditorState(initialControls);
    this.draftPillPos = this.pillPos;
  }

  private playFeedback(level: KbmControlHaptic, cue: KbmHapticCue = KbmHapticCue.KEY_CLICK): void {
    if (this.haptics !== null) {
      this.haptics.playPreview(level, cue);
    } else {
      this.onHaptic(level, cue);
    }
  }

  private controlDisplayX(control: KbmControl): number {
    const pct = this.dragControlId === control.id ? this.dragX : control.x;
    return (pct / 100) * this.innerW;
  }

  private controlDisplayY(control: KbmControl): number {
    const pct = this.dragControlId === control.id ? this.dragY : control.y;
    return (pct / 100) * this.innerH;
  }

  private pillOffset(): [number, number] {
    if (this.pillDragging) {
      return [this.pillDragX, this.pillDragY];
    }
    return resolveKbmPillOffsetPx(
      this.draftPillPos,
      this.innerW,
      this.innerH,
      PILL_WIDTH_VP,
      PILL_HEIGHT_VP,
      PILL_SNAP_MARGIN_DP,
      this.editingPortrait ? PILL_PORTRAIT_DEFAULT_TOP_Y_VP : PILL_SNAP_MARGIN_DP,
    );
  }

  private commitSave(): void {
    const landscape = this.editingPortrait ? this.profile.layouts.landscape : this.editor.controls;
    const portrait = this.editingPortrait ? this.editor.controls : this.profile.layouts.portrait;
    this.onSave(landscape, portrait, this.draftPillPos);
  }

  @Builder
  private renderTopBar() {
    Column() {
      FloatingGlass({
        cornerRadius: RcRadii.pill,
        darkOverlay: true,
        backdrop: this.backdrop ?? undefined,
      }) {
        Row({ space: 6 }) {
          Scroll() {
            Row({ space: 6 }) {
              LiquidRowPillButton({
                text: this.kbmStrings.undo,
                darkOverlay: true,
                onAction: (): void => {
                  if (this.editor.canUndo) {
                    this.editor = this.editor.undo();
                    this.playFeedback(KbmControlHaptic.LIGHT);
                  }
                },
              })
                .opacity(this.editor.canUndo ? 1 : 0.4)

              LiquidRowPillButton({
                text: kbmRedo(this.kbmStrings),
                darkOverlay: true,
                onAction: (): void => {
                  if (this.editor.canRedo) {
                    this.editor = this.editor.redo();
                    this.playFeedback(KbmControlHaptic.LIGHT);
                  }
                },
              })
                .opacity(this.editor.canRedo ? 1 : 0.4)

              LiquidRowPillButton({
                text: `+ ${this.kbmStrings.addControl}`,
                darkOverlay: true,
                onAction: (): void => {
                  if (this.editor.controls.length < KBM_MAX_CONTROLS) {
                    this.addMenuOpen = !this.addMenuOpen;
                    this.playFeedback(KbmControlHaptic.LIGHT);
                  }
                },
              })
                .opacity(this.editor.controls.length < KBM_MAX_CONTROLS ? 1 : 0.4)
            }
          }
          .scrollable(ScrollDirection.Horizontal)
          .scrollBar(BarState.Off)
          .align(Alignment.Start)
          .layoutWeight(1)

          LiquidRowPillButton({
            text: this.kbmStrings.cancel,
            darkOverlay: true,
            onAction: (): void => {
              this.playFeedback(KbmControlHaptic.LIGHT);
              this.onCancel();
            },
          })

          LiquidRowPillButton({
            text: this.kbmStrings.done,
            primary: true,
            darkOverlay: true,
            onAction: (): void => {
              this.playFeedback(KbmControlHaptic.MEDIUM);
              this.commitSave();
            },
          })
        }
        .width('100%')
        .padding({ left: 10, right: 10, top: 6, bottom: 6 })
        .alignItems(VerticalAlign.Center)
      }
    }
    .width('94%')
    .constraintSize({ maxWidth: 560 })
    .margin({ top: 8 })
  }

  @Builder
  private renderAddMenu() {
    Column() {
      FloatingGlass({
        cornerRadius: RcRadii.card,
        darkOverlay: true,
        backdrop: this.backdrop ?? undefined,
      }) {
        Flex({ wrap: FlexWrap.Wrap, space: { main: LengthMetrics.vp(6), cross: LengthMetrics.vp(6) } }) {
          ForEach(
            CONTROL_TYPES_TO_ADD as KbmControlType[],
            (type: KbmControlType): void => {
              LiquidRowPillButton({
                text: kbmControlTypeName(this.kbmStrings, type),
                darkOverlay: true,
                onAction: (): void => {
                  this.editor = this.editor.addControl(type);
                  this.addMenuOpen = false;
                  this.playFeedback(KbmControlHaptic.MEDIUM);
                },
              })
            },
            (type: KbmControlType): string => type,
          )
        }
        .width('100%')
        .padding({ left: 10, right: 10, top: 8, bottom: 8 })
      }
    }
    .width('94%')
    .constraintSize({ maxWidth: 560 })
    .margin({ top: 56 })
  }

  @Builder
  private renderEditableControl(control: KbmControl) {
    Stack({ alignContent: Alignment.Center }) {
      Column({ space: 2 }) {
        Text(kbmEditorControlLabel(control))
          .fontSize(kbmButtonLabelFontSizeSp(kbmEditorControlLabel(control), control.scale))
          .fontWeight(FontWeight.Bold)
          .fontColor(this.editor.selectedId === control.id ? '#FF111318' : '#F2FFFFFF')
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Clip })

        if (control.type === KbmControlType.KEY || control.type === KbmControlType.FIRE_AIM) {
          Text(kbmControlModeName(this.kbmStrings, control))
            .fontSize(Math.max(7, 8 * control.scale))
            .fontColor(this.editor.selectedId === control.id ? '#CC111318' : '#B3FFFFFF')
        }
      }
    }
    .width(baseDiameterDp(control) * control.scale)
    .height(baseDiameterDp(control) * control.scale)
    .borderRadius((baseDiameterDp(control) * control.scale) / 2)
    .backgroundColor(
      this.editor.selectedId === control.id
        ? '#E6FFFFFF'
        : control.type === KbmControlType.FIRE_AIM
          ? '#592B1618'
          : '#4D141720',
    )
    .border({
      width: this.editor.selectedId === control.id ? 2.2 : 1.2,
      color: this.editor.selectedId === control.id ? '#FF5AC8FA' : '#66FFFFFF',
    })
    .position({
      x: this.controlDisplayX(control),
      y: this.controlDisplayY(control),
    })
    .markAnchor({ x: '50%', y: '50%' })
    .onClick((): void => {
      this.addMenuOpen = false;
      this.editor = this.editor.select(control.id);
      this.playFeedback(KbmControlHaptic.LIGHT);
    })
    .gesture(
      PanGesture({ fingers: 1, distance: 1 })
        .onActionStart((): void => {
          this.addMenuOpen = false;
          this.editor = this.editor.select(control.id);
          this.dragControlId = control.id;
          this.dragStartPctX = control.x;
          this.dragStartPctY = control.y;
          this.dragX = control.x;
          this.dragY = control.y;
        })
        .onActionUpdate((event: GestureEvent): void => {
          if (this.innerW <= 0 || this.innerH <= 0) {
            return;
          }
          const rawX = this.dragStartPctX + (event.offsetX / this.innerW) * 100;
          const rawY = this.dragStartPctY + (event.offsetY / this.innerH) * 100;
          const radiusDp = (baseDiameterDp(control) * control.scale) / 2;
          const snapped = this.editor.snap(control.id, rawX, rawY, this.innerW, this.innerH, radiusDp);
          this.dragX = snapped.x;
          this.dragY = snapped.y;
          this.guideX = snapped.guideX;
          this.guideY = snapped.guideY;
        })
        .onActionEnd((): void => {
          if (this.dragControlId === control.id) {
            this.editor = this.editor.moveControl(control.id, this.dragX, this.dragY);
            this.dragControlId = null;
            this.guideX = null;
            this.guideY = null;
          }
        })
        .onActionCancel((): void => {
          if (this.dragControlId === control.id) {
            this.dragControlId = null;
            this.guideX = null;
            this.guideY = null;
          }
        }),
    )
  }

  @Builder
  private renderEditorUnlockPill() {
    Stack() {
      FloatingGlass({
        cornerRadius: RcRadii.pill,
        darkOverlay: true,
        backdrop: this.backdrop ?? undefined,
      }) {
        Row({ space: 6 }) {
          Circle({ width: 7, height: 7 })
            .fill(DarkRcPalette.green)
          Text(this.kbmStrings.unlockCursor)
            .fontSize(11)
            .fontWeight(FontWeight.Medium)
            .fontColor(DarkRcPalette.label)
        }
        .padding({ left: 10, right: 10, top: 6, bottom: 6 })
      }
    }
    .height(PILL_HEIGHT_VP)
    .border({ width: 1, color: '#805AC8FA' })
    .borderRadius(RcRadii.pill)
    .position({
      x: this.pillOffset()[0],
      y: this.pillOffset()[1],
    })
    .gesture(
      PanGesture({ fingers: 1, distance: 2 })
        .onActionStart((): void => {
          const cur = resolveKbmPillOffsetPx(
            this.draftPillPos,
            this.innerW,
            this.innerH,
            PILL_WIDTH_VP,
            PILL_HEIGHT_VP,
            PILL_SNAP_MARGIN_DP,
            this.editingPortrait ? PILL_PORTRAIT_DEFAULT_TOP_Y_VP : PILL_SNAP_MARGIN_DP,
          );
          this.pillStartX = cur[0];
          this.pillStartY = cur[1];
          this.pillDragX = cur[0];
          this.pillDragY = cur[1];
          this.pillDragging = true;
        })
        .onActionUpdate((event: GestureEvent): void => {
          this.pillDragX = this.pillStartX + event.offsetX;
          this.pillDragY = this.pillStartY + event.offsetY;
        })
        .onActionEnd((): void => {
          const snapped = snapAndNormalizeKbmPillPos(
            this.pillDragX,
            this.pillDragY,
            this.innerW,
            this.innerH,
            PILL_WIDTH_VP,
            PILL_HEIGHT_VP,
          );
          this.getUIContext().animateTo(
            MotionParams.capsuleSnap(),
            (): void => {
              this.pillDragging = false;
              this.draftPillPos = snapped;
            },
          );
        })
        .onActionCancel((): void => {
          this.pillDragging = false;
        }),
    )
  }

  @Builder
  private renderInspector() {
    if (this.selectedControl !== null) {
      Column() {
        FloatingGlass({
          cornerRadius: RcRadii.card,
          darkOverlay: true,
          backdrop: this.backdrop ?? undefined,
        }) {
          Column({ space: 8 }) {
            Scroll() {
              Row({ space: 6 }) {
                Text(`${kbmControlTypeName(this.kbmStrings, this.selectedControl!.type)} · ${kbmEditorControlLabel(this.selectedControl!)}`)
                  .fontSize(12)
                  .fontWeight(FontWeight.Bold)
                  .fontColor(DarkRcPalette.label)
                  .margin({ right: 4 })

                if (
                  this.selectedControl!.type === KbmControlType.KEY ||
                  this.selectedControl!.type === KbmControlType.FIRE_AIM ||
                  this.selectedControl!.type === KbmControlType.WHEEL
                ) {
                  LiquidRowPillButton({
                    text: this.selectedControl!.type === KbmControlType.WHEEL ? this.kbmStrings.propSectors : this.kbmStrings.propBind,
                    primary: true,
                    darkOverlay: true,
                    onAction: (): void => {
                      this.bindingSheetOpen = true;
                      this.playFeedback(KbmControlHaptic.LIGHT);
                    },
                  })
                }

                if (
                  this.selectedControl!.type === KbmControlType.KEY ||
                  this.selectedControl!.type === KbmControlType.FIRE_AIM ||
                  this.selectedControl!.type === KbmControlType.STICK
                ) {
                  LiquidRowPillButton({
                    text: kbmControlModeName(this.kbmStrings, this.selectedControl!),
                    darkOverlay: true,
                    onAction: (): void => {
                      const target = this.selectedControl;
                      if (target !== null) {
                        this.editor = this.editor.cycleMode(target.id);
                        this.playFeedback(KbmControlHaptic.LIGHT);
                      }
                    },
                  })
                }

                LiquidRowPillButton({
                  text: `${this.kbmStrings.editorHapticLabel}: ${kbmControlHapticName(this.kbmStrings, this.selectedControl!.haptic)}`,
                  darkOverlay: true,
                  onAction: (): void => {
                    const target = this.selectedControl;
                    if (target !== null) {
                      const next = nextControlHaptic(target.haptic);
                      this.editor = this.editor.setHaptic(target.id, next);
                      this.playFeedback(next, KbmHapticCue.KEY_CLICK);
                    }
                  },
                })

                LiquidRowPillButton({
                  text: this.kbmStrings.propClone,
                  darkOverlay: true,
                  onAction: (): void => {
                    this.editor = this.editor.cloneSelected();
                    this.playFeedback(KbmControlHaptic.LIGHT);
                  },
                })
                  .opacity(this.editor.controls.length < KBM_MAX_CONTROLS ? 1 : 0.4)

                LiquidRowPillButton({
                  text: this.kbmStrings.delete,
                  darkOverlay: true,
                  onAction: (): void => {
                    this.editor = this.editor.deleteSelected();
                    this.playFeedback(KbmControlHaptic.MEDIUM);
                  },
                })
              }
              .alignItems(VerticalAlign.Center)
            }
            .scrollable(ScrollDirection.Horizontal)
            .scrollBar(BarState.Off)
            .width('100%')

            // Scale slider
            Row({ space: 8 }) {
              Text(this.kbmStrings.editorSizeLabel)
                .fontSize(11)
                .fontColor(DarkRcPalette.label2)

              Slider({
                value: this.selectedControl!.scale,
                min: KBM_MIN_SCALE,
                max: KBM_MAX_SCALE,
                step: 0.05,
                style: SliderStyle.OutSet,
              })
                .layoutWeight(1)
                .trackColor('#33FFFFFF')
                .selectedColor('#FFFFFFFF')
                .onChange((val: number): void => {
                  const target = this.selectedControl;
                  if (target !== null) {
                    this.editor = this.editor.setScale(target.id, val, this.innerW, this.innerH);
                  }
                })

              Text(formatKbmPercent(this.selectedControl!.scale))
                .fontSize(11)
                .fontColor(DarkRcPalette.label2)
                .width(38)
                .textAlign(TextAlign.End)
            }
            .width('100%')
            .alignItems(VerticalAlign.Center)

            // Turbo rate slider
            if (
              (this.selectedControl!.type === KbmControlType.KEY || this.selectedControl!.type === KbmControlType.FIRE_AIM) &&
              this.selectedControl!.triggerMode === KbmTriggerMode.TURBO
            ) {
              Row({ space: 8 }) {
                Text(this.kbmStrings.turboRateLabel)
                  .fontSize(11)
                  .fontColor(DarkRcPalette.label2)

                Slider({
                  value: this.selectedControl!.turboRateHz,
                  min: KBM_MIN_TURBO_RATE_HZ,
                  max: KBM_MAX_TURBO_RATE_HZ,
                  step: 1,
                  style: SliderStyle.OutSet,
                })
                  .layoutWeight(1)
                  .trackColor('#33FFFFFF')
                  .selectedColor('#FFFFD60A')
                  .onChange((val: number): void => {
                    const target = this.selectedControl;
                    if (target !== null) {
                      this.editor = this.editor.setTurboRate(target.id, Math.round(val));
                    }
                  })

                Text(`${this.selectedControl!.turboRateHz}Hz`)
                  .fontSize(11)
                  .fontColor('#FFFFD60A')
                  .width(38)
                  .textAlign(TextAlign.End)
              }
              .width('100%')
              .alignItems(VerticalAlign.Center)
            }
          }
          .padding({ left: 12, right: 12, top: 10, bottom: 10 })
        }
      }
      .width('94%')
      .constraintSize({ maxWidth: 560 })
      .margin({ bottom: 8 })
    }
  }

  build() {
    Column() {
      Stack({ alignContent: Alignment.Top }) {
        // Canvas background click clears selection
        Stack({ alignContent: Alignment.TopStart }) {
          if (this.innerW > 0 && this.innerH > 0) {
            // Vertical snap guide
            if (this.guideX !== null) {
              Rect()
                .width(1)
                .height(this.innerH)
                .fill('#CC5AC8FA')
                .position({ x: (this.guideX / 100) * this.innerW, y: 0 })
                .hitTestBehavior(HitTestMode.None)
            }

            // Horizontal snap guide
            if (this.guideY !== null) {
              Rect()
                .width(this.innerW)
                .height(1)
                .fill('#CC5AC8FA')
                .position({ x: 0, y: (this.guideY / 100) * this.innerH })
                .hitTestBehavior(HitTestMode.None)
            }

            // Editable controls
            ForEach(
              this.editor.controls,
              (control: KbmControl): void => {
                this.renderEditableControl(control)
              },
              (control: KbmControl): string =>
                `${control.id}|${control.x}|${control.y}|${control.scale}|${control.triggerMode}|${control.turboRateHz}|${kbmEditorControlLabel(control)}`,
            )

            // Cursor unlock pill preview
            if (this.profile.cameraMode !== KbmCameraMode.PASSTHROUGH) {
              this.renderEditorUnlockPill()
            }
          }
        }
        .width('100%')
        .height('100%')
        .backgroundColor('#7305060A')
        .onClick((): void => {
          this.addMenuOpen = false;
          this.editor = this.editor.select(null);
        })
        .onAreaChange((_oldArea: Area, newArea: Area): void => {
          const w = Number(newArea.width);
          const h = Number(newArea.height);
          if (Number.isFinite(w) && Number.isFinite(h) && (w !== this.innerW || h !== this.innerH)) {
            this.innerW = w;
            this.innerH = h;
          }
        })

        // Top toolbar
        this.renderTopBar()

        if (this.addMenuOpen) {
          this.renderAddMenu()
        }

        // Bottom inspector
        if (this.selectedControl !== null) {
          Column() {
            Blank()
            this.renderInspector()
          }
          .width('100%')
          .height('100%')
          .alignItems(HorizontalAlign.Center)
          .hitTestBehavior(HitTestMode.Transparent)
        }

        // Binding sheet overlay
        if (this.bindingSheetOpen && this.selectedControl !== null) {
          KbmBindingSheet({
            control: this.selectedControl,
            backdrop: this.backdrop,
            onApplyBinding: (binding: KbmBinding | null): void => {
              const target = this.selectedControl;
              if (target !== null) {
                this.editor = this.editor.updateBinding(target.id, binding);
              }
              this.bindingSheetOpen = false;
            },
            onApplyWheelSectors: (bindings: Array<KbmBinding | null>): void => {
              const target = this.selectedControl;
              if (target !== null) {
                this.editor = this.editor.updateWheelSectors(target.id, bindings);
              }
              this.bindingSheetOpen = false;
            },
            onDismiss: (): void => {
              this.bindingSheetOpen = false;
            },
            onHaptic: (): void => this.playFeedback(KbmControlHaptic.LIGHT),
          })
        }
      }
      .width('100%')
      .height('100%')
    }
    .width('100%')
    .height('100%')
    .padding({
      top: this.env.safeTop,
      bottom: this.env.safeBottom,
      left: this.env.safeLeft,
      right: this.env.safeRight,
    })
  }
}
