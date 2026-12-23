import {
  baseDiameterDp,
  clampControlPercent,
  KbmCameraMode,
  KbmControl,
  KbmControlHaptic,
  KbmControlType,
  KbmOverlaySnapshot,
  KbmProfile,
  KbmTriggerMode,
  KbmViewport,
  KbmWheelSector,
} from '../input/VirtualKbmModels';
import type { KbmPillPos, KbmStrings } from '../input/VirtualKbmModels';
import { DefaultKbmGestureEngine, KbmHapticCue } from '../input/VirtualKbmEngine';
import { VirtualKbmTemplates } from '../input/VirtualKbmStore';
import { VirtualKbmHapticsPlayer } from '../input/VirtualKbmHaptics';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import { FloatingGlass } from './DesignSystem';
import { GlassBackdrop } from './GlassBackdrop';
import { MotionParams } from './Motion';
import { DarkRcPalette, RcRadii } from './Theme';
import {
  kbmButtonLabelFontSizeSp,
  kbmEditorControlLabel,
  PILL_SNAP_MARGIN_DP,
  resolveKbmPillOffsetPx,
  snapAndNormalizeKbmPillPos,
} from './VirtualKbmEditorLogic';

const PILL_WIDTH_VP: number = 96;
const PILL_HEIGHT_VP: number = 32;
const PILL_PORTRAIT_DEFAULT_TOP_Y_VP: number = 58;
const WHEEL_RING_RADIUS_VP: number = 78;

@ComponentV2
struct KbmOverlayButton {
  @Param control: KbmControl = new KbmControl({ id: 'k', type: KbmControlType.KEY, x: 50, y: 50 });
  @Param opacityVal: number = 0.75;
  @Param pressed: boolean = false;
  @Param toggled: boolean = false;
  @Param turboActive: boolean = false;

  @Computed
  get diameterVp(): number {
    return baseDiameterDp(this.control) * this.control.scale;
  }

  @Computed
  get label(): string {
    return kbmEditorControlLabel(this.control);
  }

  @Computed
  get isLit(): boolean {
    return this.pressed || this.toggled || this.turboActive;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Column({ space: 1 }) {
        Text(this.label)
          .fontSize(kbmButtonLabelFontSizeSp(this.label, this.control.scale))
          .fontWeight(FontWeight.Bold)
          .fontColor(this.isLit ? '#FF111318' : '#F5FFFFFF')
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Clip })
          .textAlign(TextAlign.Center)

        if (this.control.triggerMode === KbmTriggerMode.TURBO) {
          Text(`${this.control.turboRateHz}Hz`)
            .fontSize(Math.max(7, 8 * this.control.scale))
            .fontWeight(FontWeight.Medium)
            .fontColor(this.isLit ? '#CC111318' : '#B3FFD60A')
        }
      }
      .padding({ left: 4, right: 4 })

      if (this.toggled) {
        Circle({ width: 6, height: 6 })
          .fill('#FF34C759')
          .position({ x: this.diameterVp - 10, y: 4 })
      }
    }
    .width(this.diameterVp)
    .height(this.diameterVp)
    .borderRadius(this.diameterVp / 2)
    .backgroundColor(
      this.turboActive
        ? '#E6FFD60A'
        : this.isLit
          ? '#E6FFFFFF'
          : this.control.type === KbmControlType.FIRE_AIM
            ? '#4D2B1618'
            : '#40141720',
    )
    .border({
      width: this.isLit ? 1.8 : 1.2,
      color: this.turboActive
        ? '#FFFFD60A'
        : this.toggled
          ? '#FF34C759'
          : this.isLit
            ? '#FFFFFFFF'
            : this.control.type === KbmControlType.FIRE_AIM
              ? '#80FF6B6B'
              : '#59FFFFFF',
    })
    .opacity(this.opacityVal)
    .scale({ x: this.pressed ? 0.92 : 1, y: this.pressed ? 0.92 : 1 })
    .hitTestBehavior(HitTestMode.None)
  }
}

@ComponentV2
struct KbmOverlayLookOrb {
  @Param control: KbmControl = new KbmControl({ id: 'look', type: KbmControlType.LOOK_ORB, x: 75, y: 50 });
  @Param opacityVal: number = 0.75;
  @Param active: boolean = false;

  @Computed
  get diameterVp(): number {
    return baseDiameterDp(this.control) * this.control.scale;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Circle({ width: this.diameterVp, height: this.diameterVp })
        .fill(this.active ? '#4D5AC8FA' : '#33141720')
        .stroke(this.active ? '#FF5AC8FA' : '#59FFFFFF')
        .strokeWidth(this.active ? 2 : 1.2)

      Circle({ width: this.diameterVp * 0.28, height: this.diameterVp * 0.28 })
        .fill(this.active ? '#FFFFFFFF' : '#80FFFFFF')
    }
    .width(this.diameterVp)
    .height(this.diameterVp)
    .opacity(this.opacityVal)
    .hitTestBehavior(HitTestMode.None)
  }
}

@ComponentV2
struct KbmOverlayStick {
  @Param control: KbmControl = new KbmControl({ id: 'stick', type: KbmControlType.STICK, x: 18, y: 72 });
  @Param opacityVal: number = 0.75;
  @Param active: boolean = false;
  @Param offsetX: number = 0;
  @Param offsetY: number = 0;

  @Computed
  get diameterVp(): number {
    return baseDiameterDp(this.control) * this.control.scale;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Circle({ width: this.diameterVp, height: this.diameterVp })
        .fill(this.active ? '#33242A38' : '#26141720')
        .stroke(this.active ? '#8CFFFFFF' : '#47FFFFFF')
        .strokeWidth(1.5)

      Circle({ width: this.diameterVp * 0.4, height: this.diameterVp * 0.4 })
        .fill(this.active ? '#D9FFFFFF' : '#80E5E8F0')
        .stroke('#99FFFFFF')
        .strokeWidth(1)
        .translate({ x: this.offsetX, y: this.offsetY })

      Text('WASD')
        .fontSize(Math.max(8, 10 * this.control.scale))
        .fontWeight(FontWeight.Bold)
        .fontColor(this.active ? '#FF141519' : '#CCFFFFFF')
        .translate({ x: this.offsetX, y: this.offsetY })
    }
    .width(this.diameterVp)
    .height(this.diameterVp)
    .opacity(this.opacityVal)
    .hitTestBehavior(HitTestMode.None)
  }
}

@ComponentV2
struct KbmOverlayWheel {
  @Param control: KbmControl = new KbmControl({ id: 'wheel', type: KbmControlType.WHEEL, x: 50, y: 50 });
  @Param opacityVal: number = 0.75;
  @Param isOpen: boolean = false;
  @Param highlightedSector: number | null = null;

  @Computed
  get diameterVp(): number {
    return baseDiameterDp(this.control) * this.control.scale;
  }

  @Computed
  get sectors(): KbmWheelSector[] {
    return this.control.normalizedSectors();
  }

  private sectorOffsetX(index: number): number {
    const angle = (-90 + index * 60) * (Math.PI / 180);
    return Math.cos(angle) * WHEEL_RING_RADIUS_VP * this.control.scale;
  }

  private sectorOffsetY(index: number): number {
    const angle = (-90 + index * 60) * (Math.PI / 180);
    return Math.sin(angle) * WHEEL_RING_RADIUS_VP * this.control.scale;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      if (this.isOpen) {
        ForEach(
          this.sectors,
          (sector: KbmWheelSector): void => {
            Stack({ alignContent: Alignment.Center }) {
              Text(
                sector.binding !== null && !sector.binding.isEmpty()
                  ? sector.binding.compactDisplayText()
                  : `${sector.index + 1}`,
              )
                .fontSize(10)
                .fontWeight(FontWeight.Bold)
                .fontColor(this.highlightedSector === sector.index ? '#FF111318' : '#F2FFFFFF')
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
            .width(46)
            .height(34)
            .borderRadius(17)
            .backgroundColor(
              this.highlightedSector === sector.index ? '#F2FFFFFF' : '#CC181B24',
            )
            .border({
              width: this.highlightedSector === sector.index ? 1.8 : 1,
              color: this.highlightedSector === sector.index ? '#FFFFFFFF' : '#66FFFFFF',
            })
            .translate({
              x: this.sectorOffsetX(sector.index),
              y: this.sectorOffsetY(sector.index),
            })
          },
          (sector: KbmWheelSector): string => `${this.control.id}_s_${sector.index}`,
        )
      }

      Stack({ alignContent: Alignment.Center }) {
        Text('WHEEL')
          .fontSize(Math.max(8, 9 * this.control.scale))
          .fontWeight(FontWeight.Bold)
          .fontColor(this.isOpen ? '#FF111318' : '#F2FFFFFF')
      }
      .width(this.diameterVp)
      .height(this.diameterVp)
      .borderRadius(this.diameterVp / 2)
      .backgroundColor(this.isOpen ? '#E6FFFFFF' : '#40141720')
      .border({
        width: this.isOpen ? 1.8 : 1.2,
        color: this.isOpen ? '#FFFFFFFF' : '#59FFFFFF',
      })
      .opacity(this.opacityVal)
    }
    .hitTestBehavior(HitTestMode.None)
  }
}

/**
 * Live Virtual Keyboard & Mouse (KBM) overlay.
 * Consumes [DefaultKbmGestureEngine] for multi-touch routing, draws active controls and radial wheel,
 * and provides the edge-snapping cursor-unlock pill.
 */
@ComponentV2
export struct VirtualKbmOverlay {
  @Param profile: KbmProfile = VirtualKbmTemplates.defaultProfile();
  @Param isPortrait: boolean = false;
  @Param pillPos: KbmPillPos | null = null;
  @Param gyroActive: boolean = false;
  @Param engine: DefaultKbmGestureEngine | null = null;
  @Param haptics: VirtualKbmHapticsPlayer | null = null;
  @Param backdrop: GlassBackdrop | null = null;
  @Event onPillPosChange: (pos: KbmPillPos) => void = () => {};
  @Event onToggleManualCursorUnlock: () => void = () => {};
  @Event onCursorUnlockedChange: (unlocked: boolean) => void = () => {};
  @Event onOpenEditor: () => void = () => {};
  @Event onHaptic: (level: KbmControlHaptic, cue?: KbmHapticCue) => void = () => {};
  @Event onClaimTouch: (id: number, claimed: boolean) => void = () => {};

  @Local private innerW: number = 0;
  @Local private innerH: number = 0;
  @Local private snapshot: KbmOverlaySnapshot = new KbmOverlaySnapshot();
  @Local private pillDragging: boolean = false;
  @Local private pillDragX: number = 0;
  @Local private pillDragY: number = 0;
  private pillStartX: number = 0;
  private pillStartY: number = 0;
  private lastCursorUnlocked: boolean = false;
  private readonly claimedTouchIds: Set<number> = new Set<number>();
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
  get activeControls(): KbmControl[] {
    return this.profile.layouts.forOrientation(this.isPortrait);
  }

  @Computed
  get showCursorPill(): boolean {
    return this.profile.cameraMode !== KbmCameraMode.PASSTHROUGH;
  }

  @Monitor('profile', 'isPortrait')
  onConfigChanged(): void {
    this.syncEngineConfig();
  }

  aboutToAppear(): void {
    if (this.engine !== null) {
      this.engine.onStateChange = (): void => {
        this.refreshSnapshot();
      };
    }
    this.syncEngineConfig();
  }

  aboutToDisappear(): void {
    if (this.engine !== null) {
      this.engine.onStateChange = undefined;
    }
    this.claimedTouchIds.forEach((id: number): void => {
      this.onClaimTouch(id, false);
    });
    this.claimedTouchIds.clear();
  }

  private syncEngineConfig(): void {
    if (this.engine !== null) {
      this.engine.onStateChange = (): void => {
        this.refreshSnapshot();
      };
    }
    if (this.engine === null || this.innerW <= 0 || this.innerH <= 0) {
      return;
    }
    const viewport: KbmViewport = {
      widthPx: this.innerW,
      heightPx: this.innerH,
      density: 1,
      isPortrait: this.isPortrait,
    };
    this.engine.updateConfig(this.profile, viewport, false);
    this.refreshSnapshot();
  }

  private refreshSnapshot(): void {
    if (this.engine !== null) {
      this.snapshot = this.engine.getSnapshot();
      const unlocked = this.snapshot.effectiveCursorUnlocked;
      if (unlocked !== this.lastCursorUnlocked) {
        this.lastCursorUnlocked = unlocked;
        this.onCursorUnlockedChange(unlocked);
      }
    }
  }

  private resolveControlCenter(control: KbmControl): [number, number] {
    if (control.type === KbmControlType.STICK && this.snapshot.pressedControlIds.has(control.id) &&
      this.snapshot.stickCenterPx !== null) {
      return this.snapshot.stickCenterPx;
    }
    if (
      control.type === KbmControlType.WHEEL &&
      this.snapshot.expandedWheelControlId === control.id &&
      this.snapshot.wheelCenterPx !== null
    ) {
      return this.snapshot.wheelCenterPx;
    }
    const radius = (baseDiameterDp(control) * control.scale) / 2;
    const clamped = clampControlPercent(control.x, control.y, radius, this.innerW, this.innerH);
    return [(clamped[0] / 100) * this.innerW, (clamped[1] / 100) * this.innerH];
  }

  private pillOffset(): [number, number] {
    if (this.pillDragging) {
      return [this.pillDragX, this.pillDragY];
    }
    return resolveKbmPillOffsetPx(
      this.pillPos,
      this.innerW,
      this.innerH,
      PILL_WIDTH_VP,
      PILL_HEIGHT_VP,
      PILL_SNAP_MARGIN_DP,
      this.isPortrait ? PILL_PORTRAIT_DEFAULT_TOP_Y_VP : PILL_SNAP_MARGIN_DP,
    );
  }

  @Builder
  private renderControl(control: KbmControl) {
    if (control.type === KbmControlType.KEY || control.type === KbmControlType.FIRE_AIM) {
      KbmOverlayButton({
        control: control,
        opacityVal: this.profile.opacity,
        pressed: this.snapshot.pressedControlIds.has(control.id),
        toggled: this.snapshot.activeToggleIds.has(control.id),
        turboActive:
          control.triggerMode === KbmTriggerMode.TURBO &&
          this.snapshot.pressedControlIds.has(control.id),
      })
        .position({
          x: this.resolveControlCenter(control)[0],
          y: this.resolveControlCenter(control)[1],
        })
        .markAnchor({ x: '50%', y: '50%' })
    } else if (control.type === KbmControlType.LOOK_ORB) {
      KbmOverlayLookOrb({
        control: control,
        opacityVal: this.profile.opacity,
        active: this.snapshot.pressedControlIds.has(control.id),
      })
        .position({
          x: this.resolveControlCenter(control)[0],
          y: this.resolveControlCenter(control)[1],
        })
        .markAnchor({ x: '50%', y: '50%' })
    } else if (control.type === KbmControlType.STICK) {
      KbmOverlayStick({
        control: control,
        opacityVal: this.profile.opacity,
        active: this.snapshot.pressedControlIds.has(control.id),
        offsetX: this.snapshot.pressedControlIds.has(control.id) ? this.snapshot.stickKnobOffsetPx[0] : 0,
        offsetY: this.snapshot.pressedControlIds.has(control.id) ? this.snapshot.stickKnobOffsetPx[1] : 0,
      })
        .position({
          x: this.resolveControlCenter(control)[0],
          y: this.resolveControlCenter(control)[1],
        })
        .markAnchor({ x: '50%', y: '50%' })
    } else if (control.type === KbmControlType.WHEEL) {
      KbmOverlayWheel({
        control: control,
        opacityVal: this.profile.opacity,
        isOpen: this.snapshot.expandedWheelControlId === control.id,
        highlightedSector:
          this.snapshot.expandedWheelControlId === control.id
            ? this.snapshot.wheelHighlightSector
            : null,
      })
        .position({
          x: this.resolveControlCenter(control)[0],
          y: this.resolveControlCenter(control)[1],
        })
        .markAnchor({ x: '50%', y: '50%' })
    }
  }

  @Builder
  private renderCursorUnlockPill() {
    Stack() {
      FloatingGlass({
        cornerRadius: RcRadii.pill,
        darkOverlay: true,
        backdrop: this.backdrop ?? undefined,
      }) {
        Row({ space: 6 }) {
          Circle({ width: 7, height: 7 })
            .fill(this.snapshot.effectiveCursorUnlocked ? DarkRcPalette.warn : DarkRcPalette.green)

          Text(
            this.snapshot.effectiveCursorUnlocked
              ? this.kbmStrings.restoreKbm
              : this.kbmStrings.unlockCursor,
          )
            .fontSize(11)
            .fontWeight(FontWeight.Medium)
            .fontColor(DarkRcPalette.label)
            .maxLines(1)

          if (this.gyroActive) {
            Text('G')
              .fontSize(9)
              .fontWeight(FontWeight.Bold)
              .fontColor('#FF5AC8FA')
          }
        }
        .padding({ left: 10, right: 10, top: 6, bottom: 6 })
        .alignItems(VerticalAlign.Center)
      }
    }
    .height(PILL_HEIGHT_VP)
    .position({
      x: this.pillOffset()[0],
      y: this.pillOffset()[1],
    })
    .hitTestBehavior(HitTestMode.Block)
    .onTouch((event: TouchEvent): void => { event.stopPropagation(); })
    .onClick((): void => {
      if (this.engine !== null) {
        this.engine.toggleManualCursorUnlock();
        this.refreshSnapshot();
      }
      if (this.haptics !== null) {
        this.haptics.play(KbmControlHaptic.LIGHT, KbmHapticCue.KEY_CLICK);
      } else {
        this.onHaptic(KbmControlHaptic.LIGHT, KbmHapticCue.KEY_CLICK);
      }
      this.onToggleManualCursorUnlock();
    })
    .gesture(
      PanGesture({ fingers: 1, distance: 4 })
        .onActionStart((): void => {
          const cur = resolveKbmPillOffsetPx(
            this.pillPos,
            this.innerW,
            this.innerH,
            PILL_WIDTH_VP,
            PILL_HEIGHT_VP,
            PILL_SNAP_MARGIN_DP,
            this.isPortrait ? PILL_PORTRAIT_DEFAULT_TOP_Y_VP : PILL_SNAP_MARGIN_DP,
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
            },
          );
          this.onPillPosChange(snapped);
        })
        .onActionCancel((): void => {
          this.pillDragging = false;
        }),
    )
  }

  build() {
    Column() {
      Stack({ alignContent: Alignment.TopStart }) {
        if (this.innerW > 0 && this.innerH > 0) {
          if (!this.snapshot.effectiveCursorUnlocked) {
            ForEach(
              this.activeControls,
              (control: KbmControl): void => {
                this.renderControl(control)
              },
              (control: KbmControl): string =>
                `${this.isPortrait ? 'p' : 'l'}|${Math.round(this.innerW)}x${Math.round(this.innerH)}|${control.id}|${control.x}|${control.y}|${control.scale}|${control.triggerMode}|${control.turboRateHz}|${kbmEditorControlLabel(control)}`,
            )
          }

          if (this.showCursorPill) {
            this.renderCursorUnlockPill()
          }
        }
      }
      .width('100%')
      .height('100%')
      .hitTestBehavior(
        this.snapshot.effectiveCursorUnlocked
          ? HitTestMode.None
          : this.profile.cameraMode === KbmCameraMode.PASSTHROUGH
            ? HitTestMode.Transparent
            : HitTestMode.Default,
      )
      .onAreaChange((_oldArea: Area, newArea: Area): void => {
        const w = Number(newArea.width);
        const h = Number(newArea.height);
        if (Number.isFinite(w) && Number.isFinite(h) && (w !== this.innerW || h !== this.innerH)) {
          this.innerW = w;
          this.innerH = h;
          this.syncEngineConfig();
        }
      })
      .onTouch((event: TouchEvent): void => {
        if (this.engine === null) {
          return;
        }
        const nowMs = Date.now();
        for (let i = 0; i < event.changedTouches.length; i++) {
          const touch = event.changedTouches[i];
          if (touch.type === TouchType.Down) {
            const consumed = this.engine.onPointerDown(touch.id, touch.x, touch.y, nowMs);
            if (consumed) {
              this.claimedTouchIds.add(touch.id);
              this.onClaimTouch(touch.id, true);
            }
          } else if (touch.type === TouchType.Move) {
            this.engine.onPointerMove(touch.id, touch.x, touch.y, nowMs);
          } else if (touch.type === TouchType.Up) {
            this.engine.onPointerUp(touch.id, touch.x, touch.y, nowMs);
            if (this.claimedTouchIds.delete(touch.id)) {
              this.onClaimTouch(touch.id, false);
            }
          } else if (touch.type === TouchType.Cancel) {
            this.engine.onPointerCancel(touch.id);
            if (this.claimedTouchIds.delete(touch.id)) {
              this.onClaimTouch(touch.id, false);
            }
          }
        }
        this.refreshSnapshot();
      })
    }
    .width('100%')
    .height('100%')
    .padding({
      top: this.env.safeTop,
      bottom: this.env.safeBottom,
      left: this.env.safeLeft,
      right: this.env.safeRight,
    })
    .hitTestBehavior(HitTestMode.Transparent)
  }
}
