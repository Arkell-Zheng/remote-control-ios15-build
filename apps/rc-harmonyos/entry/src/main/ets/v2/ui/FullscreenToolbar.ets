import { common } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import { TouchMode } from '../model/Models';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import { FloatingGlass, RcMediaIcons, RcSymbols } from './DesignSystem';
import { GlassBackdrop } from './GlassBackdrop';
import { MotionParams, SCALE_PRESS_BUTTON } from './Motion';
import { DarkRcPalette, RcRadii } from './Theme';

export enum CapsuleShape {
  Horizontal = 'Horizontal',
  Vertical = 'Vertical',
}

export enum CapsuleEdge {
  Free = 'Free',
  Top = 'Top',
  Bottom = 'Bottom',
  Left = 'Left',
  Right = 'Right',
}

export interface CapsuleLayoutState {
  readonly shape: CapsuleShape;
  readonly edge: CapsuleEdge;
  readonly fracX: number;
  readonly fracY: number;
  readonly hidden: boolean;
}

const CAPSULE_PREF_NAME: string = 'rc_fullscreen_capsule_v2';
const KEY_PORTRAIT: string = 'capsule_portrait';
const KEY_LANDSCAPE: string = 'capsule_landscape';
const KEY_EDGE_AUTO_HIDE: string = 'capsule_edge_auto_hide';

const DRAG_SLOP_VP: number = 8;
const EDGE_MARGIN_VP: number = 10;
const DOCK_PREVIEW_THICKNESS_VP: number = 4;
const DOCK_PREVIEW_LENGTH_VP: number = 128;
const SNAP_EDGE_THRESHOLD_VP: number = 56;
const IDLE_DIM_DELAY_MS: number = 3500;
const HIDE_OVERSHOOT_VP: number = 38;

function clampNumber(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

export class CapsuleLayoutStore {
  static defaultState(): CapsuleLayoutState {
    return {
      shape: CapsuleShape.Horizontal,
      edge: CapsuleEdge.Top,
      fracX: 0.5,
      fracY: 0.0,
      hidden: false,
    };
  }

  private static getPrefs(context: common.Context | undefined): preferences.Preferences | null {
    if (context === undefined) {
      return null;
    }
    try {
      return preferences.getPreferencesSync(context, { name: CAPSULE_PREF_NAME });
    } catch {
      return null;
    }
  }

  static load(context: common.Context | undefined, landscape: boolean): CapsuleLayoutState {
    const fallback: CapsuleLayoutState = CapsuleLayoutStore.defaultState();
    const prefs = CapsuleLayoutStore.getPrefs(context);
    if (prefs === null) {
      return fallback;
    }
    try {
      const raw: string = prefs.getSync(landscape ? KEY_LANDSCAPE : KEY_PORTRAIT, '') as string;
      if (raw.length === 0) {
        return fallback;
      }
      const parts: string[] = raw.split(',');
      if (parts.length < 4) {
        return fallback;
      }
      const shape: CapsuleShape = parts[0] === CapsuleShape.Vertical ? CapsuleShape.Vertical : CapsuleShape.Horizontal;
      let edge: CapsuleEdge = CapsuleEdge.Top;
      if (parts[1] === CapsuleEdge.Free) {
        edge = CapsuleEdge.Free;
      } else if (parts[1] === CapsuleEdge.Bottom) {
        edge = CapsuleEdge.Bottom;
      } else if (parts[1] === CapsuleEdge.Left) {
        edge = CapsuleEdge.Left;
      } else if (parts[1] === CapsuleEdge.Right) {
        edge = CapsuleEdge.Right;
      }
      const fx: number = Number(parts[2]);
      const fy: number = Number(parts[3]);
      const hidden: boolean = parts.length >= 5 && parts[4] === '1';
      return {
        shape: shape,
        edge: edge,
        fracX: Number.isFinite(fx) ? clampNumber(fx, 0, 1) : 0.5,
        fracY: Number.isFinite(fy) ? clampNumber(fy, 0, 1) : 0.0,
        hidden: hidden,
      };
    } catch {
      return fallback;
    }
  }

  static save(context: common.Context | undefined, landscape: boolean, state: CapsuleLayoutState): void {
    const prefs = CapsuleLayoutStore.getPrefs(context);
    if (prefs === null) {
      return;
    }
    try {
      const encoded: string =
        `${state.shape},${state.edge},${state.fracX.toFixed(4)},${state.fracY.toFixed(4)},${state.hidden ? '1' : '0'}`;
      prefs.putSync(landscape ? KEY_LANDSCAPE : KEY_PORTRAIT, encoded);
      prefs.flush();
    } catch {
      // Ignore persistence failures.
    }
  }

  static loadEdgeAutoHide(context: common.Context | undefined): boolean {
    const prefs = CapsuleLayoutStore.getPrefs(context);
    if (prefs === null) {
      return true;
    }
    try {
      return prefs.getSync(KEY_EDGE_AUTO_HIDE, true) as boolean;
    } catch {
      return true;
    }
  }

  static saveEdgeAutoHide(context: common.Context | undefined, enabled: boolean): void {
    const prefs = CapsuleLayoutStore.getPrefs(context);
    if (prefs === null) {
      return;
    }
    try {
      prefs.putSync(KEY_EDGE_AUTO_HIDE, enabled);
      prefs.flush();
    } catch {
      // Ignore persistence failures.
    }
  }
}

@ComponentV2
struct CapsuleIconButton {
  @Param symbol: Resource = RcSymbols.MORE;
  @Param mediaIcon: Resource | undefined = undefined;
  @Param iconSize: number = 17;
  @Param active: boolean = false;
  @Param showDotBadge: boolean = false;
  @Param accessibilityLabel: string = '';
  @Param suppressClick: () => boolean = (): boolean => false;
  @Event onAction: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private pressed: boolean = false;

  build() {
    Stack({ alignContent: Alignment.Center }) {
      if (this.mediaIcon !== undefined) {
        Image(this.mediaIcon)
          .width(this.iconSize)
          .height(this.iconSize)
          .objectFit(ImageFit.Contain)
          .fillColor(this.active ? DarkRcPalette.onPrimary : '#F2FFFFFF')
          .draggable(false)
      } else {
        SymbolGlyph(this.symbol)
          .fontSize(this.iconSize)
          .fontColor([this.active ? DarkRcPalette.onPrimary : '#F2FFFFFF'])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      }

      if (this.showDotBadge) {
        Circle({ width: 6, height: 6 })
          .fill(DarkRcPalette.warn)
          .position({ x: 25, y: 5 })
          .hitTestBehavior(HitTestMode.None)
      }
    }
    .width(36)
    .height(36)
    .borderRadius(RcRadii.pill)
    .clip(true)
    .backgroundColor(this.active ? DarkRcPalette.accent : '#00000000')
    .scale({
      x: this.pressed ? SCALE_PRESS_BUTTON : 1.0,
      y: this.pressed ? SCALE_PRESS_BUTTON : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .accessibilityText(this.accessibilityLabel)
    .onTouch((event: TouchEvent) => {
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      if (this.suppressClick()) {
        return;
      }
      this.onHaptic();
      this.onAction();
    })
  }
}

/**
 * Floating Liquid Glass capsule toolbar for Fullscreen mode.
 *
 * - Keeps a standalone top-level Rotate Screen button directly on the capsule.
 * - Outer container uses `HitTestMode.None` so empty areas pass through while the capsule consumes touches.
 * - Zero-lag drag: `.translate({ x: posX, y: posY })` is placed AFTER `.animation(...)`,
 *   snapping to the nearest edge on release with `this.getUIContext().animateTo(MotionParams.capsuleSnap())`.
 * - Tracks pressing pointer ID and suppresses button clicks via `wasDraggingThisGesture` (no `setTimeout` hack).
 */
@ComponentV2
export struct FullscreenToolbar {
  @Param touchMode: TouchMode = TouchMode.Trackpad;
  @Param zoomScale: number = 1;
  @Param inputBarOpen: boolean = false;
  @Param hasUnsentDraft: boolean = false;
  @Param virtualGamepadOpen: boolean = false;
  @Param virtualKbmOpen: boolean = false;
  @Param menuExpanded: boolean = false;
  @Param gamepadPageActive: boolean = false;
  @Param kbmPageActive: boolean = false;
  @Param edgeAutoHide: boolean = true;
  @Param dimTrigger: number = 0;
  @Param backdrop: GlassBackdrop | undefined = undefined;

  @Event onBack: () => void = () => {};
  @Event onToggleTouchMode: () => void = () => {};
  @Event onResetZoom: () => void = () => {};
  @Event onToggleKeyboard: () => void = () => {};
  @Event onToggleGamepad: () => void = () => {};
  @Event onToggleKbm: () => void = () => {};
  @Event onRotateScreen: () => void = () => {};
  @Event onToggleMenu: () => void = () => {};
  @Event onCapsuleRectChange: (x: number, y: number, w: number, h: number) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private posX: number = 0;
  @Local private posY: number = 0;
  @Local private shape: CapsuleShape = CapsuleShape.Horizontal;
  @Local private dockedEdge: CapsuleEdge = CapsuleEdge.Top;
  @Local private edgeHidden: boolean = false;
  @Local private dragging: boolean = false;
  @Local private previewEdge: CapsuleEdge | null = null;
  @Local private dimmed: boolean = false;

  private readonly env: WindowEnvStore = windowEnv;
  private containerW: number = 0;
  private containerH: number = 0;
  private capsuleW: number = 240;
  private capsuleH: number = 46;
  private positionedOnce: boolean = false;
  private lastLandscape: boolean = false;

  // Pointer-ID tracked drag state (zero-lag, zero setTimeout click hacks)
  private activePointerId: number = -1;
  private downWindowX: number = 0;
  private downWindowY: number = 0;
  private startPosX: number = 0;
  private startPosY: number = 0;
  private wasDraggingThisGesture: boolean = false;
  private dimTimerId: number = -1;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get showZoomPill(): boolean {
    return this.zoomScale > 1.02;
  }

  @Computed
  get isVertical(): boolean {
    return this.shape === CapsuleShape.Vertical;
  }

  @Computed
  get isCollapsedEdgeTab(): boolean {
    if (!this.edgeAutoHide || this.dragging || this.menuExpanded || this.inputBarOpen) {
      return false;
    }
    return this.edgeHidden || (this.dimmed && this.isDockedToEdge());
  }

  @Monitor('dimTrigger')
  onExternalDimTrigger(): void {
    if (!this.menuExpanded && !this.inputBarOpen && !this.dragging && !this.edgeHidden) {
      this.dimmed = true;
      this.clearDimTimer();
      this.emitBlockedRect();
    }
  }

  @Monitor('menuExpanded')
  onMenuExpandedChanged(): void {
    if (this.menuExpanded) {
      this.dimmed = false;
      this.clearDimTimer();
      this.emitBlockedRect();
    } else {
      this.scheduleIdleDim();
    }
  }

  @Monitor('inputBarOpen')
  onInputBarOpenChanged(): void {
    if (this.inputBarOpen) {
      this.dimmed = false;
      this.clearDimTimer();
      this.emitBlockedRect();
    } else {
      this.scheduleIdleDim();
    }
  }

  @Monitor('edgeAutoHide')
  onEdgeAutoHideChanged(): void {
    if (!this.edgeAutoHide) {
      if (this.edgeHidden) {
        this.revealFromEdge(false);
      } else {
        this.emitBlockedRect();
      }
    } else {
      this.emitBlockedRect();
    }
  }

  aboutToAppear(): void {
    this.scheduleIdleDim();
  }

  aboutToDisappear(): void {
    this.clearDimTimer();
  }

  private clearDimTimer(): void {
    if (this.dimTimerId >= 0) {
      clearTimeout(this.dimTimerId);
      this.dimTimerId = -1;
    }
  }

  private isDockedToEdge(): boolean {
    if (this.containerW <= 0 || this.containerH <= 0) {
      return false;
    }
    const minX: number = this.safeMinX();
    const maxX: number = this.safeMaxX(this.capsuleW);
    const minY: number = this.safeMinY();
    const maxY: number = this.safeMaxY(this.capsuleH);
    const tol: number = 6;
    if (this.isVertical) {
      if (this.dockedEdge === CapsuleEdge.Left) {
        return this.posX <= minX + tol;
      }
      if (this.dockedEdge === CapsuleEdge.Right) {
        return this.posX >= maxX - tol;
      }
      return false;
    }
    if (this.dockedEdge === CapsuleEdge.Top) {
      return this.posY <= minY + tol;
    }
    if (this.dockedEdge === CapsuleEdge.Bottom) {
      return this.posY >= maxY - tol;
    }
    return false;
  }

  private scheduleIdleDim(): void {
    this.clearDimTimer();
    if (this.menuExpanded || this.inputBarOpen || this.dragging || this.edgeHidden) {
      return;
    }
    this.dimTimerId = setTimeout(() => {
      this.dimTimerId = -1;
      if (!this.menuExpanded && !this.inputBarOpen && !this.dragging && !this.edgeHidden) {
        try {
          this.getUIContext().animateTo(MotionParams.fade(240), () => {
            this.dimmed = true;
          });
        } catch {
          this.dimmed = true;
        }
        this.emitBlockedRect();
      }
    }, IDLE_DIM_DELAY_MS);
  }

  private wakeCapsule(): void {
    if (this.dimmed) {
      this.dimmed = false;
      this.emitBlockedRect();
    }
    this.scheduleIdleDim();
  }

  private safeMinX(): number {
    return this.env.safeLeft + EDGE_MARGIN_VP;
  }

  private safeMaxX(w: number): number {
    return Math.max(this.safeMinX(), this.containerW - this.env.safeRight - EDGE_MARGIN_VP - w);
  }

  private safeMinY(): number {
    return this.env.safeTop + EDGE_MARGIN_VP;
  }

  private safeMaxY(h: number): number {
    return Math.max(this.safeMinY(), this.containerH - this.env.safeBottom - EDGE_MARGIN_VP - h);
  }

  private getHostContext(): common.Context | undefined {
    try {
      return this.getUIContext().getHostContext();
    } catch {
      return undefined;
    }
  }

  private applyLoadedLayout(): void {
    if (this.containerW <= 0 || this.containerH <= 0) {
      return;
    }
    const landscape: boolean = this.containerW > this.containerH;
    this.lastLandscape = landscape;
    const saved: CapsuleLayoutState = CapsuleLayoutStore.load(this.getHostContext(), landscape);
    this.shape = saved.shape;
    this.dockedEdge = saved.edge;
    this.edgeHidden = this.edgeAutoHide && saved.hidden;

    const wantVertical: boolean = saved.shape === CapsuleShape.Vertical;
    if ((wantVertical && this.capsuleW > this.capsuleH) || (!wantVertical && this.capsuleH > this.capsuleW)) {
      const prevW: number = this.capsuleW;
      this.capsuleW = this.capsuleH;
      this.capsuleH = prevW;
    }

    const minX: number = this.safeMinX();
    const maxX: number = this.safeMaxX(this.capsuleW);
    const minY: number = this.safeMinY();
    const maxY: number = this.safeMaxY(this.capsuleH);

    let x: number = minX + (maxX - minX) * saved.fracX;
    let y: number = minY + (maxY - minY) * saved.fracY;
    if (saved.edge === CapsuleEdge.Top) {
      y = minY;
    } else if (saved.edge === CapsuleEdge.Bottom) {
      y = maxY;
    } else if (saved.edge === CapsuleEdge.Left) {
      x = minX;
    } else if (saved.edge === CapsuleEdge.Right) {
      x = maxX;
    }
    this.posX = clampNumber(x, minX, maxX);
    this.posY = clampNumber(y, minY, maxY);
    this.positionedOnce = true;
    this.emitBlockedRect();
  }

  private emitBlockedRect(): void {
    if (this.isCollapsedEdgeTab) {
      if (this.dockedEdge === CapsuleEdge.Left || this.dockedEdge === CapsuleEdge.Right) {
        const x: number = this.dockedEdge === CapsuleEdge.Left
          ? this.env.safeLeft + 2
          : Math.max(0, this.containerW - this.env.safeRight - 20);
        const y: number = clampNumber(
          this.posY,
          this.safeMinY(),
          Math.max(this.safeMinY(), this.containerH - this.env.safeBottom - 64),
        );
        this.onCapsuleRectChange(x, y, 18, 54);
      } else {
        const x: number = clampNumber(
          this.posX,
          this.safeMinX(),
          Math.max(this.safeMinX(), this.containerW - this.env.safeRight - 64),
        );
        const y: number = this.dockedEdge === CapsuleEdge.Top
          ? this.env.safeTop + 2
          : Math.max(0, this.containerH - this.env.safeBottom - 20);
        this.onCapsuleRectChange(x, y, 54, 18);
      }
      return;
    }
    this.onCapsuleRectChange(this.posX, this.posY, this.capsuleW, this.capsuleH);
  }

  private persistCurrentLayout(): void {
    if (this.containerW <= 0 || this.containerH <= 0) {
      return;
    }
    const minX: number = this.safeMinX();
    const maxX: number = this.safeMaxX(this.capsuleW);
    const minY: number = this.safeMinY();
    const maxY: number = this.safeMaxY(this.capsuleH);
    const fracX: number = maxX > minX ? clampNumber((this.posX - minX) / (maxX - minX), 0, 1) : 0.5;
    const fracY: number = maxY > minY ? clampNumber((this.posY - minY) / (maxY - minY), 0, 1) : 0.0;
    const landscape: boolean = this.containerW > this.containerH;
    CapsuleLayoutStore.save(this.getHostContext(), landscape, {
      shape: this.shape,
      edge: this.dockedEdge,
      fracX: fracX,
      fracY: fracY,
      hidden: this.edgeHidden,
    });
  }

  private detectSnapEdge(fingerX: number, fingerY: number, capX: number, capY: number): CapsuleEdge | null {
    const dLeft: number = Math.min(
      Math.max(0, capX - this.env.safeLeft),
      Math.max(0, fingerX - this.env.safeLeft),
    );
    const dRight: number = Math.min(
      Math.max(0, this.containerW - this.env.safeRight - (capX + this.capsuleW)),
      Math.max(0, this.containerW - this.env.safeRight - fingerX),
    );
    const dTop: number = Math.min(
      Math.max(0, capY - this.env.safeTop),
      Math.max(0, fingerY - this.env.safeTop),
    );
    const dBottom: number = Math.min(
      Math.max(0, this.containerH - this.env.safeBottom - (capY + this.capsuleH)),
      Math.max(0, this.containerH - this.env.safeBottom - fingerY),
    );

    let best: CapsuleEdge = CapsuleEdge.Top;
    let bestDist: number = dTop;
    if (dBottom < bestDist) {
      bestDist = dBottom;
      best = CapsuleEdge.Bottom;
    }
    if (dLeft < bestDist) {
      bestDist = dLeft;
      best = CapsuleEdge.Left;
    }
    if (dRight < bestDist) {
      bestDist = dRight;
      best = CapsuleEdge.Right;
    }
    return bestDist <= SNAP_EDGE_THRESHOLD_VP ? best : null;
  }

  private hasChangedTouch(event: TouchEvent, pointerId: number): boolean {
    const changed: TouchObject[] = event.changedTouches;
    for (let i = 0; i < changed.length; i++) {
      if (changed[i].id === pointerId) {
        return true;
      }
    }
    return false;
  }

  private findTouchById(event: TouchEvent, pointerId: number): TouchObject | null {
    const changed: TouchObject[] = event.changedTouches;
    for (let i = 0; i < changed.length; i++) {
      if (changed[i].id === pointerId) {
        return changed[i];
      }
    }
    const all: TouchObject[] = event.touches;
    for (let i = 0; i < all.length; i++) {
      if (all[i].id === pointerId) {
        return all[i];
      }
    }
    return null;
  }

  private handleCapsuleTouch(event: TouchEvent): void {
    if (event.type === TouchType.Down) {
      if (this.activePointerId !== -1) {
        return;
      }
      const first: TouchObject | null =
        event.changedTouches.length > 0
          ? event.changedTouches[0]
          : (event.touches.length > 0 ? event.touches[0] : null);
      if (first === null) {
        return;
      }
      this.activePointerId = first.id;
      this.downWindowX = first.windowX;
      this.downWindowY = first.windowY;
      this.startPosX = this.posX;
      this.startPosY = this.posY;
      this.wasDraggingThisGesture = false;
      this.wakeCapsule();
      return;
    }

    if (this.activePointerId === -1) {
      return;
    }

    const pt: TouchObject | null = this.findTouchById(event, this.activePointerId);
    if (event.type === TouchType.Move) {
      if (pt === null) {
        return;
      }
      const dx: number = pt.windowX - this.downWindowX;
      const dy: number = pt.windowY - this.downWindowY;
      if (!this.dragging && Math.hypot(dx, dy) > DRAG_SLOP_VP) {
        this.dragging = true;
        this.wasDraggingThisGesture = true;
        this.clearDimTimer();
        this.onHaptic();
      }
      if (this.dragging) {
        const rawX: number = this.startPosX + dx;
        const rawY: number = this.startPosY + dy;
        const overshoot: number = this.edgeAutoHide ? (HIDE_OVERSHOOT_VP + 12) : 0;
        const minX: number = this.safeMinX() - overshoot;
        const maxX: number = this.safeMaxX(this.capsuleW) + overshoot;
        const minY: number = this.safeMinY() - overshoot;
        const maxY: number = this.safeMaxY(this.capsuleH) + overshoot;
        this.posX = clampNumber(rawX, minX, maxX);
        this.posY = clampNumber(rawY, minY, maxY);
        const nextPreview: CapsuleEdge | null = this.detectSnapEdge(pt.windowX, pt.windowY, this.posX, this.posY);
        if (nextPreview !== null && nextPreview !== this.previewEdge) {
          this.onHaptic();
        }
        this.previewEdge = nextPreview;
      }
      return;
    }

    if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      if (event.type === TouchType.Up && !this.hasChangedTouch(event, this.activePointerId)) {
        return;
      }
      const wasDragging: boolean = this.dragging;
      const snapEdge: CapsuleEdge | null = this.previewEdge;
      this.activePointerId = -1;
      this.dragging = false;
      this.previewEdge = null;
      if (wasDragging) {
        this.snapToEdge(snapEdge);
      }
      this.scheduleIdleDim();
    }
  }

  private snapToEdge(edge: CapsuleEdge | null): void {
    const nextShape: CapsuleShape = edge === null
      ? this.shape
      : (edge === CapsuleEdge.Left || edge === CapsuleEdge.Right
        ? CapsuleShape.Vertical
        : CapsuleShape.Horizontal);

    const shapeChanged: boolean = nextShape !== this.shape;
    const targetW: number = shapeChanged ? this.capsuleH : this.capsuleW;
    const targetH: number = shapeChanged ? this.capsuleW : this.capsuleH;

    const curMinX: number = this.safeMinX();
    const curMaxX: number = this.safeMaxX(this.capsuleW);
    const curMinY: number = this.safeMinY();
    const curMaxY: number = this.safeMaxY(this.capsuleH);

    // Detect intentional push past bezel to tuck into edge tab (only when edgeAutoHide is enabled)
    const shouldHide: boolean = this.edgeAutoHide && edge !== null && (
      (edge === CapsuleEdge.Left && this.posX < curMinX - HIDE_OVERSHOOT_VP) ||
      (edge === CapsuleEdge.Right && this.posX > curMaxX + HIDE_OVERSHOOT_VP) ||
      (edge === CapsuleEdge.Top && this.posY < curMinY - HIDE_OVERSHOOT_VP) ||
      (edge === CapsuleEdge.Bottom && this.posY > curMaxY + HIDE_OVERSHOOT_VP)
    );

    const minX: number = this.safeMinX();
    const maxX: number = this.safeMaxX(targetW);
    const minY: number = this.safeMinY();
    const maxY: number = this.safeMaxY(targetH);

    const cx: number = this.posX + this.capsuleW * 0.5;
    const cy: number = this.posY + this.capsuleH * 0.5;
    let targetX: number = clampNumber(shapeChanged ? cx - targetW * 0.5 : this.posX, minX, maxX);
    let targetY: number = clampNumber(shapeChanged ? cy - targetH * 0.5 : this.posY, minY, maxY);
    if (edge === CapsuleEdge.Top) {
      targetY = minY;
    } else if (edge === CapsuleEdge.Bottom) {
      targetY = maxY;
    } else if (edge === CapsuleEdge.Left) {
      targetX = minX;
    } else if (edge === CapsuleEdge.Right) {
      targetX = maxX;
    }

    this.dockedEdge = edge ?? CapsuleEdge.Free;
    if (edge !== null) {
      this.onHaptic();
    }
    try {
      this.getUIContext().animateTo(MotionParams.capsuleSnap(), () => {
        this.shape = nextShape;
        this.posX = targetX;
        this.posY = targetY;
        this.edgeHidden = shouldHide;
      });
    } catch {
      this.shape = nextShape;
      this.posX = targetX;
      this.posY = targetY;
      this.edgeHidden = shouldHide;
    }
    if (shapeChanged) {
      this.capsuleW = targetW;
      this.capsuleH = targetH;
    }
    this.emitBlockedRect();
    this.persistCurrentLayout();
  }

  private revealFromEdge(triggerHaptic: boolean = true): void {
    if (triggerHaptic) {
      this.onHaptic();
    }
    this.dimmed = false;
    try {
      this.getUIContext().animateTo(MotionParams.capsuleSnap(), () => {
        this.edgeHidden = false;
      });
    } catch {
      this.edgeHidden = false;
    }
    this.emitBlockedRect();
    this.persistCurrentLayout();
    this.scheduleIdleDim();
  }

  private isClickSuppressed = (): boolean => {
    return this.wasDraggingThisGesture;
  };

  @Builder
  private buildZoomResetPill(): void {
    Stack({ alignContent: Alignment.Center }) {
      Text(`${this.zoomScale.toFixed(1)}×`)
        .fontSize(11)
        .fontWeight(FontWeight.Medium)
        .fontColor(DarkRcPalette.onPrimary)
        .maxLines(1)
    }
    .height(26)
    .padding({ left: 8, right: 8 })
    .borderRadius(RcRadii.pill)
    .backgroundColor(DarkRcPalette.accent)
    .onClick(() => {
      if (this.wasDraggingThisGesture) {
        return;
      }
      this.onHaptic();
      this.onResetZoom();
    })
  }

  @Builder
  private buildCapsuleButtons(): void {
    // 1. Back to Hub
    CapsuleIconButton({
      symbol: RcSymbols.BACK,
      active: false,
      accessibilityLabel: this.strings.fsReturnHub,
      suppressClick: this.isClickSuppressed,
      onAction: () => this.onBack(),
      onHaptic: () => this.onHaptic(),
    })

    // 2. Touch Mode toggle (Trackpad mouse icon <-> Direct Touch hand icon)
    CapsuleIconButton({
      symbol: RcSymbols.TOUCHPAD,
      mediaIcon: this.touchMode === TouchMode.Trackpad ? RcMediaIcons.MOUSE : undefined,
      iconSize: this.touchMode === TouchMode.Trackpad ? 18 : 17,
      active: false,
      accessibilityLabel: this.touchMode === TouchMode.Direct ? this.strings.fsDirectTouch : this.strings.fsTrackpad,
      suppressClick: this.isClickSuppressed,
      onAction: () => this.onToggleTouchMode(),
      onHaptic: () => this.onHaptic(),
    })

    // 3. Optional Zoom Reset pill when zoomed in
    if (this.showZoomPill) {
      this.buildZoomResetPill()
    }

    // 4. Keyboard bar toggle (with unsent draft indicator)
    CapsuleIconButton({
      symbol: RcSymbols.KEYBOARD,
      active: this.inputBarOpen,
      showDotBadge: this.hasUnsentDraft && !this.inputBarOpen,
      accessibilityLabel: this.strings.fsKeyboard,
      suppressClick: this.isClickSuppressed,
      onAction: () => this.onToggleKeyboard(),
      onHaptic: () => this.onHaptic(),
    })

    // 5. Standalone top-level Rotate Screen button (HARD PRODUCT RULE: never tucked into More)
    CapsuleIconButton({
      mediaIcon: RcMediaIcons.ROTATE_SCREEN,
      iconSize: 17,
      active: false,
      accessibilityLabel: this.strings.rotateScreen,
      suppressClick: this.isClickSuppressed,
      onAction: () => this.onRotateScreen(),
      onHaptic: () => this.onHaptic(),
    })

    // 6. Control Center (More)
    CapsuleIconButton({
      mediaIcon: RcMediaIcons.MORE_HORIZ,
      iconSize: 18,
      active: this.menuExpanded && !this.gamepadPageActive && !this.kbmPageActive,
      accessibilityLabel: this.strings.fsMenu,
      suppressClick: this.isClickSuppressed,
      onAction: () => this.onToggleMenu(),
      onHaptic: () => this.onHaptic(),
    })

    // 7. Quick-access Gamepad / KBM subpage button to the right of "..." (matching Android)
    if (this.virtualGamepadOpen || this.virtualKbmOpen) {
      Column()
        .width(this.shape === CapsuleShape.Vertical ? 16 : 0.75)
        .height(this.shape === CapsuleShape.Vertical ? 0.75 : 16)
        .backgroundColor('#2EFFFFFF')
        .margin(this.shape === CapsuleShape.Vertical ? { top: 2, bottom: 2 } : { left: 2, right: 2 })

      if (this.virtualGamepadOpen) {
        CapsuleIconButton({
          symbol: RcSymbols.GAMEPAD,
          active: this.gamepadPageActive,
          accessibilityLabel: this.strings.fsGamepad,
          suppressClick: this.isClickSuppressed,
          onAction: () => this.onToggleGamepad(),
          onHaptic: () => this.onHaptic(),
        })
      } else {
        CapsuleIconButton({
          symbol: RcSymbols.GAMEPAD,
          active: this.kbmPageActive,
          accessibilityLabel: this.strings.kbmStrings.title,
          suppressClick: this.isClickSuppressed,
          onAction: () => this.onToggleKbm(),
          onHaptic: () => this.onHaptic(),
        })
      }
    }
  }

  @Builder
  private buildDockPreview(): void {
    if (this.dragging && this.previewEdge !== null) {
      if (this.previewEdge === CapsuleEdge.Top || this.previewEdge === CapsuleEdge.Bottom) {
        Column()
          .width(DOCK_PREVIEW_LENGTH_VP)
          .height(DOCK_PREVIEW_THICKNESS_VP)
          .borderRadius(RcRadii.pill)
          .backgroundColor('#E6FFFFFF')
          .border({ width: 0.5, color: '#FFFFFFFF', radius: RcRadii.pill })
          .shadow({ radius: 14, color: '#B378C8FF', offsetX: 0, offsetY: 0 })
          .hitTestBehavior(HitTestMode.None)
          .position({
            x: clampNumber(
              this.posX + (this.capsuleW - DOCK_PREVIEW_LENGTH_VP) * 0.5,
              this.safeMinX(),
              Math.max(this.safeMinX(), this.containerW - this.env.safeRight - EDGE_MARGIN_VP - DOCK_PREVIEW_LENGTH_VP),
            ),
            y: this.previewEdge === CapsuleEdge.Top
              ? this.env.safeTop + 4
              : Math.max(0, this.containerH - this.env.safeBottom - 8),
          })
      } else {
        Column()
          .width(DOCK_PREVIEW_THICKNESS_VP)
          .height(DOCK_PREVIEW_LENGTH_VP)
          .borderRadius(RcRadii.pill)
          .backgroundColor('#E6FFFFFF')
          .border({ width: 0.5, color: '#FFFFFFFF', radius: RcRadii.pill })
          .shadow({ radius: 14, color: '#B378C8FF', offsetX: 0, offsetY: 0 })
          .hitTestBehavior(HitTestMode.None)
          .position({
            x: this.previewEdge === CapsuleEdge.Left
              ? this.env.safeLeft + 4
              : Math.max(0, this.containerW - this.env.safeRight - 8),
            y: clampNumber(
              this.posY + (this.capsuleH - DOCK_PREVIEW_LENGTH_VP) * 0.5,
              this.safeMinY(),
              Math.max(this.safeMinY(), this.containerH - this.env.safeBottom - EDGE_MARGIN_VP - DOCK_PREVIEW_LENGTH_VP),
            ),
          })
      }
    }
  }

  @Builder
  private buildEdgeHiddenTab(): void {
    if (this.dockedEdge === CapsuleEdge.Left || this.dockedEdge === CapsuleEdge.Right) {
      Stack({ alignContent: Alignment.Center }) {
        Column()
          .width(4)
          .height(34)
          .borderRadius(RcRadii.pill)
          .backgroundColor('#CCFFFFFF')
      }
      .width(18)
      .height(54)
      .borderRadius(RcRadii.pill)
      .backgroundColor('#9914151B')
      .border({ width: 0.6, color: '#38FFFFFF', radius: RcRadii.pill })
      .position({
        x: this.dockedEdge === CapsuleEdge.Left ? this.env.safeLeft + 2 : Math.max(0, this.containerW - this.env.safeRight - 20),
        y: clampNumber(this.posY, this.safeMinY(), Math.max(this.safeMinY(), this.containerH - this.env.safeBottom - 64)),
      })
      .hitTestBehavior(HitTestMode.Block)
      .onTouch((event: TouchEvent) => {
        event.stopPropagation();
      })
      .onClick(() => {
        this.revealFromEdge();
      })
    } else {
      Stack({ alignContent: Alignment.Center }) {
        Column()
          .width(34)
          .height(4)
          .borderRadius(RcRadii.pill)
          .backgroundColor('#CCFFFFFF')
      }
      .width(54)
      .height(18)
      .borderRadius(RcRadii.pill)
      .backgroundColor('#9914151B')
      .border({ width: 0.6, color: '#38FFFFFF', radius: RcRadii.pill })
      .position({
        x: clampNumber(this.posX, this.safeMinX(), Math.max(this.safeMinX(), this.containerW - this.env.safeRight - 64)),
        y: this.dockedEdge === CapsuleEdge.Top ? this.env.safeTop + 2 : Math.max(0, this.containerH - this.env.safeBottom - 20),
      })
      .hitTestBehavior(HitTestMode.Block)
      .onTouch((event: TouchEvent) => {
        event.stopPropagation();
      })
      .onClick(() => {
        this.revealFromEdge();
      })
    }
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      this.buildDockPreview()

      if (this.isCollapsedEdgeTab) {
        this.buildEdgeHiddenTab()
      } else {
        Column() {
          FloatingGlass({
            cornerRadius: RcRadii.pill,
            darkOverlay: true,
            translucent: true,
            elevation: this.dragging ? 18 : 12,
            backdrop: this.backdrop,
          }) {
            if (this.isVertical) {
              Column({ space: 4 }) {
                this.buildCapsuleButtons()
              }
              .padding({ left: 5, right: 5, top: 6, bottom: 6 })
              .alignItems(HorizontalAlign.Center)
            } else {
              Row({ space: 4 }) {
                this.buildCapsuleButtons()
              }
              .padding({ left: 6, right: 6, top: 5, bottom: 5 })
              .alignItems(VerticalAlign.Center)
            }
          }
        }
        .opacity(this.dimmed && !this.dragging && !this.menuExpanded ? 0.58 : 1.0)
        .scale({
          x: this.dragging ? 1.04 : 1.0,
          y: this.dragging ? 1.04 : 1.0,
        })
        .animation(MotionParams.fade(160))
        // Use .position() (NOT .translate()) so ArkUI child button hit-test rects stay aligned at any dragged coordinate.
        // Placed AFTER .animation so drag coordinates follow the finger with zero lag.
        .position({ x: this.posX, y: this.posY })
        .onAreaChange((_oldArea: Area, newArea: Area) => {
          const w: number = typeof newArea.width === 'number' ? newArea.width : this.capsuleW;
          const h: number = typeof newArea.height === 'number' ? newArea.height : this.capsuleH;
          if (w > 0 && h > 0 && (Math.abs(w - this.capsuleW) > 0.5 || Math.abs(h - this.capsuleH) > 0.5)) {
            const prevW: number = this.capsuleW;
            const prevH: number = this.capsuleH;
            const wasPinnedRight: boolean = this.dockedEdge === CapsuleEdge.Right &&
              Math.abs(this.posX - this.safeMaxX(prevW)) <= 2;
            const wasPinnedBottom: boolean = this.dockedEdge === CapsuleEdge.Bottom &&
              Math.abs(this.posY - this.safeMaxY(prevH)) <= 2;
            this.capsuleW = w;
            this.capsuleH = h;
            if (!this.positionedOnce) {
              this.applyLoadedLayout();
            } else if (!this.dragging && this.containerW > 0 && this.containerH > 0) {
              this.posX = wasPinnedRight
                ? this.safeMaxX(w)
                : clampNumber(this.posX, this.safeMinX(), this.safeMaxX(w));
              this.posY = wasPinnedBottom
                ? this.safeMaxY(h)
                : clampNumber(this.posY, this.safeMinY(), this.safeMaxY(h));
              this.emitBlockedRect();
            }
          }
        })
        .hitTestBehavior(HitTestMode.Default)
        .onTouch((event: TouchEvent) => {
          event.stopPropagation();
          this.handleCapsuleTouch(event);
        })
      }
    }
    .width('100%')
    .height('100%')
    .hitTestBehavior(HitTestMode.None)
    .onAreaChange((_oldArea: Area, newArea: Area) => {
      const w: number = typeof newArea.width === 'number' ? newArea.width : 0;
      const h: number = typeof newArea.height === 'number' ? newArea.height : 0;
      if (w > 0 && h > 0 && (Math.abs(w - this.containerW) > 0.5 || Math.abs(h - this.containerH) > 0.5)) {
        const landscape: boolean = w > h;
        const orientationChanged: boolean = this.positionedOnce && landscape !== this.lastLandscape;
        this.containerW = w;
        this.containerH = h;
        if (!this.positionedOnce || orientationChanged) {
          this.applyLoadedLayout();
        } else {
          this.posX = clampNumber(this.posX, this.safeMinX(), this.safeMaxX(this.capsuleW));
          this.posY = clampNumber(this.posY, this.safeMinY(), this.safeMaxY(this.capsuleH));
          this.emitBlockedRect();
        }
      }
    })
  }
}
