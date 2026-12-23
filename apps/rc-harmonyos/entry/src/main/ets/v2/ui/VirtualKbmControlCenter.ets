import { LengthMetrics } from '@kit.ArkUI';
import {
  KBM_DEFAULT_PROFILE_ID,
  KBM_MAX_GYRO_SENSITIVITY,
  KBM_MAX_OPACITY,
  KBM_MAX_PROFILE_NAME_LEN,
  KBM_MAX_SENSITIVITY,
  KBM_MIN_GYRO_SENSITIVITY,
  KBM_MIN_OPACITY,
  KBM_MIN_SENSITIVITY,
  KbmBlankTapMode,
  KbmCameraMode,
  KbmGyroMode,
  KbmImportErrorCode,
  KbmProfile,
} from '../input/VirtualKbmModels';
import type { KbmImportError, KbmImportResult, KbmStrings } from '../input/VirtualKbmModels';
import { VirtualKbmTemplates } from '../input/VirtualKbmStore';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { kbmShareError, RcStrings, stringsFor } from './AppStrings';
import {
  BackArrowIcon,
  FloatingGlass,
  HairlineDivider,
  LiquidRowPillButton,
  RcSwitch,
  RcSymbols,
} from './DesignSystem';
import { GlassBackdrop } from './GlassBackdrop';
import { DarkRcPalette, RcRadii } from './Theme';
import {
  canAdjustLookSensitivity,
  formatKbmMultiplier,
  formatKbmPercent,
  kbmProfileDisplayName,
} from './VirtualKbmEditorLogic';

export interface KbmSegmentOption {
  readonly value: string;
  readonly label: string;
}

@ComponentV2
struct KbmSegmentedBar {
  @Param options: KbmSegmentOption[] = [];
  @Param selectedValue: string = '';
  @Event onSelect: (value: string) => void = () => {};

  build() {
    Row({ space: 4 }) {
      ForEach(
        this.options,
        (opt: KbmSegmentOption): void => {
          Stack({ alignContent: Alignment.Center }) {
            Text(opt.label)
              .fontSize(11)
              .fontWeight(this.selectedValue === opt.value ? FontWeight.Bold : FontWeight.Medium)
              .fontColor(this.selectedValue === opt.value ? '#FF141519' : DarkRcPalette.label)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
          .layoutWeight(1)
          .height(30)
          .borderRadius(RcRadii.pill)
          .backgroundColor(this.selectedValue === opt.value ? '#F2FFFFFF' : Color.Transparent)
          .onClick((): void => {
            if (this.selectedValue !== opt.value) {
              this.onSelect(opt.value);
            }
          })
        },
        (opt: KbmSegmentOption): string => `${opt.value}|${opt.label}`,
      )
    }
    .width('100%')
    .padding(3)
    .borderRadius(RcRadii.pill)
    .backgroundColor(DarkRcPalette.segTrack)
  }
}

@ComponentV2
struct KbmSliderRow {
  @Param label: string = '';
  @Param valueText: string = '';
  @Param value: number = 1;
  @Param minVal: number = 0;
  @Param maxVal: number = 1;
  @Param stepVal: number = 0.05;
  @Event onChangeValue: (val: number) => void = () => {};

  build() {
    Column({ space: 4 }) {
      Row() {
        Text(this.label)
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor(DarkRcPalette.label)
        Blank()
        Text(this.valueText)
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor(DarkRcPalette.label2)
      }
      .width('100%')

      Slider({
        value: this.value,
        min: this.minVal,
        max: this.maxVal,
        step: this.stepVal,
        style: SliderStyle.OutSet,
      })
        .width('100%')
        .trackColor('#33FFFFFF')
        .selectedColor('#FFFFFFFF')
        .onChange((val: number): void => {
          this.onChangeValue(val);
        })
    }
    .width('100%')
  }
}

/**
 * Control Center sub-page for Virtual Keyboard & Mouse (KBM) settings.
 * Takes explicit @Param data and @Event callbacks (zero direct RcAppStore import).
 */
@ComponentV2
export struct ControlCenterKbmPage {
  @Param isEnabled: boolean = false;
  @Param activeProfile: KbmProfile = VirtualKbmTemplates.defaultProfile();
  @Param gyroSupported: boolean = false;
  @Param backdrop: GlassBackdrop | null = null;
  @Event onBack: () => void = () => {};
  @Event onToggleEnabled: (enabled: boolean) => void = () => {};
  @Event onOpenProfiles: () => void = () => {};
  @Event onOpenEditor: () => void = () => {};
  @Event onCameraModeChange: (mode: KbmCameraMode) => void = () => {};
  @Event onBlankTapModeChange: (mode: KbmBlankTapMode) => void = () => {};
  @Event onSensitivityChange: (value: number) => void = () => {};
  @Event onOpacityChange: (value: number) => void = () => {};
  @Event onGyroModeChange: (mode: KbmGyroMode) => void = () => {};
  @Event onGyroSensitivityChange: (value: number) => void = () => {};
  @Event onHaptic: () => void = () => {};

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
  get cameraOptions(): KbmSegmentOption[] {
    return [
      { value: KbmCameraMode.FPS_LOOK, label: this.kbmStrings.cameraFps },
      { value: KbmCameraMode.MMO_BLANK_RMB, label: this.kbmStrings.cameraMmoRmb },
      { value: KbmCameraMode.PASSTHROUGH, label: this.kbmStrings.cameraPassthrough },
    ];
  }

  @Computed
  get gyroOptions(): KbmSegmentOption[] {
    return [
      { value: KbmGyroMode.OFF, label: this.kbmStrings.gyroOff },
      { value: KbmGyroMode.ALWAYS, label: this.kbmStrings.gyroAlways },
      { value: KbmGyroMode.AIM_OR_FIRE, label: this.kbmStrings.gyroAimOrFire },
    ];
  }

  @Computed
  get showLookSensitivity(): boolean {
    return canAdjustLookSensitivity(this.activeProfile);
  }

  @Computed
  get showBlankTap(): boolean {
    return this.activeProfile.cameraMode !== KbmCameraMode.PASSTHROUGH;
  }

  build() {
    Column({ space: 10 }) {
      Row({ space: 8 }) {
        Stack({ alignContent: Alignment.Center }) {
          BackArrowIcon({ tint: DarkRcPalette.label, iconSize: 18 })
        }
        .width(32)
        .height(32)
        .borderRadius(16)
        .backgroundColor(DarkRcPalette.navBtnBg)
        .onClick((): void => {
          this.onHaptic();
          this.onBack();
        })

        Text(this.kbmStrings.title)
          .fontSize(15)
          .fontWeight(FontWeight.Bold)
          .fontColor(DarkRcPalette.label)
          .layoutWeight(1)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })

        RcSwitch({
          checked: this.isEnabled,
          darkOverlay: true,
          onCheckedChange: (checked: boolean): void => this.onToggleEnabled(checked),
          onHaptic: (): void => this.onHaptic(),
        })
      }
      .width('100%')
      .alignItems(VerticalAlign.Center)

      HairlineDivider({ darkOverlay: true })

      Scroll() {
        Column({ space: 12 }) {
          // Active profile selector row
          Row({ space: 8 }) {
            Column({ space: 2 }) {
              Text(this.kbmStrings.currentProfile)
                .fontSize(11)
                .fontColor(DarkRcPalette.label2)
              Text(kbmProfileDisplayName(this.activeProfile, this.kbmStrings))
                .fontSize(14)
                .fontWeight(FontWeight.Medium)
                .fontColor(DarkRcPalette.label)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)

            LiquidRowPillButton({
              text: this.kbmStrings.manageProfiles,
              darkOverlay: true,
              onAction: (): void => this.onOpenProfiles(),
              onHaptic: (): void => this.onHaptic(),
            })

            LiquidRowPillButton({
              text: this.kbmStrings.editLayoutTitle,
              primary: true,
              darkOverlay: true,
              onAction: (): void => this.onOpenEditor(),
              onHaptic: (): void => this.onHaptic(),
            })
          }
          .width('100%')
          .padding({ left: 10, right: 10, top: 8, bottom: 8 })
          .borderRadius(RcRadii.tile)
          .backgroundColor(DarkRcPalette.bgGrouped)
          .alignItems(VerticalAlign.Center)

          // Camera mode
          Column({ space: 6 }) {
            Text(this.kbmStrings.cameraModeLabel)
              .fontSize(12)
              .fontWeight(FontWeight.Medium)
              .fontColor(DarkRcPalette.label2)
              .width('100%')

            KbmSegmentedBar({
              options: this.cameraOptions,
              selectedValue: this.activeProfile.cameraMode,
              onSelect: (val: string): void => {
                this.onHaptic();
                if (val === KbmCameraMode.FPS_LOOK) {
                  this.onCameraModeChange(KbmCameraMode.FPS_LOOK);
                } else if (val === KbmCameraMode.MMO_BLANK_RMB) {
                  this.onCameraModeChange(KbmCameraMode.MMO_BLANK_RMB);
                } else {
                  this.onCameraModeChange(KbmCameraMode.PASSTHROUGH);
                }
              },
            })
          }
          .width('100%')

          // Blank-area tap toggle
          if (this.showBlankTap) {
            Row({ space: 8 }) {
              Column({ space: 2 }) {
                Text(this.kbmStrings.blankTapTitle)
                  .fontSize(12)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(DarkRcPalette.label)
                Text(this.kbmStrings.blankTapSubtitle)
                  .fontSize(10)
                  .fontColor(DarkRcPalette.label2)
                  .maxLines(2)
              }
              .alignItems(HorizontalAlign.Start)
              .layoutWeight(1)

              RcSwitch({
                checked: this.activeProfile.blankTapMode === KbmBlankTapMode.LEFT,
                darkOverlay: true,
                onCheckedChange: (checked: boolean): void => {
                  this.onBlankTapModeChange(checked ? KbmBlankTapMode.LEFT : KbmBlankTapMode.OFF);
                },
                onHaptic: (): void => this.onHaptic(),
              })
            }
            .width('100%')
            .alignItems(VerticalAlign.Center)
          }

          // Look sensitivity
          if (this.showLookSensitivity) {
            KbmSliderRow({
              label: this.kbmStrings.sensitivityLabel,
              valueText: formatKbmMultiplier(this.activeProfile.sensitivity),
              value: this.activeProfile.sensitivity,
              minVal: KBM_MIN_SENSITIVITY,
              maxVal: KBM_MAX_SENSITIVITY,
              stepVal: 0.1,
              onChangeValue: (val: number): void => this.onSensitivityChange(val),
            })
          }

          // Opacity
          KbmSliderRow({
            label: this.kbmStrings.opacityLabel,
            valueText: formatKbmPercent(this.activeProfile.opacity),
            value: this.activeProfile.opacity,
            minVal: KBM_MIN_OPACITY,
            maxVal: KBM_MAX_OPACITY,
            stepVal: 0.05,
            onChangeValue: (val: number): void => this.onOpacityChange(val),
          })

          // Gyro aiming
          if (this.gyroSupported) {
            HairlineDivider({ darkOverlay: true })

            Column({ space: 6 }) {
              Text(this.kbmStrings.gyroModeLabel)
                .fontSize(12)
                .fontWeight(FontWeight.Medium)
                .fontColor(DarkRcPalette.label2)
                .width('100%')

              KbmSegmentedBar({
                options: this.gyroOptions,
                selectedValue: this.activeProfile.gyroMode,
                onSelect: (val: string): void => {
                  this.onHaptic();
                  if (val === KbmGyroMode.ALWAYS) {
                    this.onGyroModeChange(KbmGyroMode.ALWAYS);
                  } else if (val === KbmGyroMode.AIM_OR_FIRE) {
                    this.onGyroModeChange(KbmGyroMode.AIM_OR_FIRE);
                  } else {
                    this.onGyroModeChange(KbmGyroMode.OFF);
                  }
                },
              })
            }
            .width('100%')

            if (this.activeProfile.gyroMode !== KbmGyroMode.OFF) {
              KbmSliderRow({
                label: this.kbmStrings.gyroSensitivityLabel,
                valueText: formatKbmMultiplier(this.activeProfile.gyroSensitivity),
                value: this.activeProfile.gyroSensitivity,
                minVal: KBM_MIN_GYRO_SENSITIVITY,
                maxVal: KBM_MAX_GYRO_SENSITIVITY,
                stepVal: 0.1,
                onChangeValue: (val: number): void => this.onGyroSensitivityChange(val),
              })
            }
          }
        }
        .width('100%')
        .padding({ bottom: 8 })
      }
      .layoutWeight(1)
      .scrollBar(BarState.Off)
    }
    .width('100%')
    .height('100%')
    .padding({
      top: 4,
      bottom: 4,
      left: 4,
      right: 4,
    })
  }
}

/**
 * Control Center sub-page for managing, duplicating, renaming, deleting, importing, and exporting KBM profiles.
 */
@ComponentV2
export struct ControlCenterKbmProfilesPage {
  @Param profiles: KbmProfile[] = VirtualKbmTemplates.builtinProfiles();
  @Param activeProfileId: string = KBM_DEFAULT_PROFILE_ID;
  @Param backdrop: GlassBackdrop | null = null;
  @Event onBack: () => void = () => {};
  @Event onSelectProfile: (id: string) => void = () => {};
  @Event onDuplicateProfile: (id: string) => void = () => {};
  @Event onRenameProfile: (id: string, name: string) => void = () => {};
  @Event onDeleteProfile: (id: string) => void = () => {};
  @Event onResetBuiltin: (id: string) => void = () => {};
  @Event onExportShareCode: (profile: KbmProfile) => void = () => {};
  @Event onImportShareCode: (code: string) => KbmImportResult = (): KbmImportResult => ({
    ok: false,
    code: KbmImportErrorCode.INVALID_JSON,
  });
  @Event onHaptic: () => void = () => {};

  @Local private renamingId: string | null = null;
  @Local private renameDraft: string = '';
  @Local private importOpen: boolean = false;
  @Local private importDraft: string = '';
  @Local private importError: string = '';
  private env: WindowEnvStore = windowEnv;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get kbmStrings(): KbmStrings {
    return this.strings.kbmStrings;
  }

  @Builder
  private renderProfileRow(profile: KbmProfile) {
    Column({ space: 6 }) {
      Row({ space: 8 }) {
        Column({ space: 2 }) {
          Row({ space: 6 }) {
            Text(kbmProfileDisplayName(profile, this.kbmStrings))
              .fontSize(13)
              .fontWeight(profile.id === this.activeProfileId ? FontWeight.Bold : FontWeight.Medium)
              .fontColor(DarkRcPalette.label)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })

            if (profile.builtin) {
              Text(this.kbmStrings.templatesSection)
                .fontSize(9)
                .fontColor(DarkRcPalette.label2)
                .padding({ left: 6, right: 6, top: 2, bottom: 2 })
                .borderRadius(RcRadii.pill)
                .backgroundColor(DarkRcPalette.accentTint)
            }
          }

          Text(
            `${profile.layouts.landscape.length} / ${profile.layouts.portrait.length}`,
          )
            .fontSize(10)
            .fontColor(DarkRcPalette.label2)
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)

        if (profile.id === this.activeProfileId) {
          SymbolGlyph(RcSymbols.CHECK)
            .fontSize(16)
            .fontColor([DarkRcPalette.green])
            .accessibilityLevel('no')
        }
      }
      .width('100%')
      .onClick((): void => {
        this.onHaptic();
        this.onSelectProfile(profile.id);
      })

      Flex({ wrap: FlexWrap.Wrap, space: { main: LengthMetrics.vp(6), cross: LengthMetrics.vp(6) } }) {
        LiquidRowPillButton({
          text: this.kbmStrings.duplicate,
          darkOverlay: true,
          onAction: (): void => this.onDuplicateProfile(profile.id),
          onHaptic: (): void => this.onHaptic(),
        })

        LiquidRowPillButton({
          text: this.kbmStrings.copyShareCode,
          darkOverlay: true,
          onAction: (): void => {
            const latest = this.profiles.find((p: KbmProfile): boolean => p.id === profile.id) ?? profile;
            this.onExportShareCode(latest);
          },
          onHaptic: (): void => this.onHaptic(),
        })

        if (profile.builtin) {
          LiquidRowPillButton({
            text: this.kbmStrings.editorResetLabel,
            darkOverlay: true,
            onAction: (): void => this.onResetBuiltin(profile.id),
            onHaptic: (): void => this.onHaptic(),
          })
        } else {
          LiquidRowPillButton({
            text: this.kbmStrings.rename,
            darkOverlay: true,
            onAction: (): void => {
              const latest = this.profiles.find((p: KbmProfile): boolean => p.id === profile.id) ?? profile;
              this.renamingId = latest.id;
              this.renameDraft = latest.name;
            },
            onHaptic: (): void => this.onHaptic(),
          })

          LiquidRowPillButton({
            text: this.kbmStrings.delete,
            darkOverlay: true,
            onAction: (): void => this.onDeleteProfile(profile.id),
            onHaptic: (): void => this.onHaptic(),
          })
        }
      }
      .width('100%')
    }
    .width('100%')
    .padding(10)
    .borderRadius(RcRadii.tile)
    .backgroundColor(
      profile.id === this.activeProfileId ? DarkRcPalette.accentTint : DarkRcPalette.bgGrouped,
    )
    .border({
      width: profile.id === this.activeProfileId ? 1 : 0,
      color: '#4DFFFFFF',
    })
  }

  @Builder
  private renderRenameModal() {
    Stack({ alignContent: Alignment.Center }) {
      Column() {
        FloatingGlass({
          cornerRadius: RcRadii.card,
          darkOverlay: true,
          backdrop: this.backdrop ?? undefined,
        }) {
          Column({ space: 10 }) {
            Text(this.kbmStrings.rename)
              .fontSize(14)
              .fontWeight(FontWeight.Bold)
              .fontColor(DarkRcPalette.label)
              .width('100%')

            TextInput({ text: this.renameDraft, placeholder: this.kbmStrings.rename })
              .maxLength(KBM_MAX_PROFILE_NAME_LEN)
              .fontColor(DarkRcPalette.label)
              .placeholderColor(DarkRcPalette.label3)
              .backgroundColor(DarkRcPalette.bgField)
              .borderRadius(RcRadii.chip)
              .onChange((val: string): void => {
                this.renameDraft = val;
              })

            Row({ space: 8 }) {
              Blank()
              LiquidRowPillButton({
                text: this.kbmStrings.cancel,
                darkOverlay: true,
                onAction: (): void => {
                  this.renamingId = null;
                },
                onHaptic: (): void => this.onHaptic(),
              })
              LiquidRowPillButton({
                text: this.kbmStrings.confirm,
                primary: true,
                darkOverlay: true,
                onAction: (): void => {
                  const targetId = this.renamingId;
                  const trimmed = this.renameDraft.trim();
                  if (targetId !== null && trimmed.length > 0) {
                    this.onRenameProfile(targetId, trimmed);
                  }
                  this.renamingId = null;
                },
                onHaptic: (): void => this.onHaptic(),
              })
            }
            .width('100%')
          }
          .padding(14)
        }
      }
      .width('92%')
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#9905060A')
  }

  @Builder
  private renderImportModal() {
    Stack({ alignContent: Alignment.Center }) {
      Column() {
        FloatingGlass({
          cornerRadius: RcRadii.card,
          darkOverlay: true,
          backdrop: this.backdrop ?? undefined,
        }) {
          Column({ space: 10 }) {
            Text(this.kbmStrings.importDialogTitle)
              .fontSize(14)
              .fontWeight(FontWeight.Bold)
              .fontColor(DarkRcPalette.label)
              .width('100%')

            TextArea({ text: this.importDraft, placeholder: this.kbmStrings.importDialogPlaceholder })
              .height(84)
              .fontSize(12)
              .fontColor(DarkRcPalette.label)
              .placeholderColor(DarkRcPalette.label3)
              .backgroundColor(DarkRcPalette.bgField)
              .borderRadius(RcRadii.chip)
              .onChange((val: string): void => {
                this.importDraft = val;
                this.importError = '';
              })

            if (this.importError.length > 0) {
              Text(this.importError)
                .fontSize(11)
                .fontColor(DarkRcPalette.redText)
                .width('100%')
            }

            Row({ space: 8 }) {
              Blank()
              LiquidRowPillButton({
                text: this.kbmStrings.cancel,
                darkOverlay: true,
                onAction: (): void => {
                  this.importOpen = false;
                  this.importError = '';
                },
                onHaptic: (): void => this.onHaptic(),
              })
              LiquidRowPillButton({
                text: this.kbmStrings.confirm,
                primary: true,
                darkOverlay: true,
                onAction: (): void => {
                  const res = this.onImportShareCode(this.importDraft.trim());
                  if (res.ok) {
                    this.importOpen = false;
                    this.importDraft = '';
                    this.importError = '';
                  } else {
                    const err = res as KbmImportError;
                    this.importError = kbmShareError(this.kbmStrings, err.code);
                  }
                },
                onHaptic: (): void => this.onHaptic(),
              })
            }
            .width('100%')
          }
          .padding(14)
        }
      }
      .width('92%')
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#9905060A')
  }

  build() {
    Stack({ alignContent: Alignment.Top }) {
      Column({ space: 10 }) {
        Row({ space: 8 }) {
          Stack({ alignContent: Alignment.Center }) {
            BackArrowIcon({ tint: DarkRcPalette.label, iconSize: 18 })
          }
          .width(32)
          .height(32)
          .borderRadius(16)
          .backgroundColor(DarkRcPalette.navBtnBg)
          .onClick((): void => {
            this.onHaptic();
            this.onBack();
          })

          Text(this.kbmStrings.profilesTitle)
            .fontSize(15)
            .fontWeight(FontWeight.Bold)
            .fontColor(DarkRcPalette.label)
            .layoutWeight(1)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })

          LiquidRowPillButton({
            text: this.kbmStrings.importShareCode,
            primary: true,
            darkOverlay: true,
            onAction: (): void => {
              this.importDraft = '';
              this.importError = '';
              this.importOpen = true;
            },
            onHaptic: (): void => this.onHaptic(),
          })
        }
        .width('100%')
        .alignItems(VerticalAlign.Center)

        HairlineDivider({ darkOverlay: true })

        Scroll() {
          Column({ space: 8 }) {
            ForEach(
              this.profiles,
              (profile: KbmProfile): void => {
                this.renderProfileRow(profile)
              },
              (profile: KbmProfile): string =>
                `${profile.id}|${profile.name}|${profile.layouts.landscape.length}|${profile.layouts.portrait.length}`,
            )
          }
          .width('100%')
          .padding({ bottom: 8 })
        }
        .layoutWeight(1)
        .scrollBar(BarState.Off)
      }
      .width('100%')
      .height('100%')
      .padding(4)

      if (this.renamingId !== null) {
        this.renderRenameModal()
      }

      if (this.importOpen) {
        this.renderImportModal()
      }
    }
    .width('100%')
    .height('100%')
  }
}
