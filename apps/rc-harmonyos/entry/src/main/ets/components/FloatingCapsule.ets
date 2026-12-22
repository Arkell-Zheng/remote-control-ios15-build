import { preferences } from '@kit.ArkData';
import { curves } from '@kit.ArkUI';
import { TouchMode } from '../core/Models';
import { haptics } from '../core/Services';
import { getActiveAbilityContext } from '../entryability/EntryAbility';
import { FloatingGlassBox, RcSymbols } from '../theme/DesignSystem';
import { MotionParams, SCALE_PRESS_BUTTON } from '../theme/Motion';
import { isEnglish, t } from '../theme/Strings';
import { RC_INK, RC_RADII } from '../theme/Theme';

export type CapsuleEdge = 'top' | 'bottom' | 'left' | 'right';
export type CapsuleShape = 'horizontal' | 'vertical';

interface CapsuleLayoutState {
  nx: number;
  ny: number;
  shape: CapsuleShape;
}

const CAPSULE_PREFS_NAME: string = 'rc_fullscreen_capsule';
const LONG_PRESS_DRAG_MS: number = 350;
const DRAG_SLOP_VP: number = 8;
const IDLE_DIM_MS: number = 3500;

const TOP_BOTTOM_FINGER_BAND_VP: number = 22;
const TOP_BOTTOM_CAP_PROXIMITY_VP: number = 10;
const SIDE_VERTICAL_GUARD_VP: number = 36;
const SIDE_CAP_PROXIMITY_VP: number = 14;
const SIDE_FINGER_THRESHOLD_VP: number = 48;

const DEFAULT_PORTRAIT_STATE: CapsuleLayoutState = {
  nx: 0.5,
  ny: 0.065,
  shape: 'horizontal',
};

const DEFAULT_LANDSCAPE_STATE: CapsuleLayoutState = {
  nx: 0.5,
  ny: 0.08,
  shape: 'horizontal',
};

function clampNumber(v: number, lo: number, hi: number): number {
  if (v < lo) {
    return lo;
  }
  if (v > hi) {
    return hi;
  }
  return v;
}

/**
 * Draggable Liquid Glass Floating Capsule with 1:1 Android parity (FullscreenToolbar.kt).
 *
 * HARD PRODUCT RULE:
 * - Keeps the STANDALONE screen-rotation button directly on the top-level capsule
 *   (NEVER buried inside Control Center or "...").
 *
 * Features:
 * - 350ms long-press drag initiation anywhere on capsule (8vp slop, ignores mouse).
 * - Free-floating placement anywhere on screen + 4-edge bezel snap bands.
 * - Per-orientation (nx, ny, shape) persistence in preferences + AppStorage.
 * - Flush-bezel Liquid Glass Edge Auto-Hide grabber tab when docked + dimmed + edgeAutoHide.
 * - Hides cleanly when keyboard bar is open (morphed into KeyBar).
 */
@Component
export struct FloatingCapsule {
  @StorageProp('rcSafeTop') @Watch('onViewportChanged') safeTop: number = 0;
  @StorageProp('rcSafeBottom') @Watch('onViewportChanged') safeBottom: number = 0;
  @StorageProp('rcSafeLeft') @Watch('onViewportChanged') safeLeft: number = 0;
  @StorageProp('rcSafeRight') @Watch('onViewportChanged') safeRight: number = 0;
  @StorageProp('rcWindowWidthVp') @Watch('onViewportChanged') windowWidthVp: number = 390;
  @StorageProp('rcWindowHeightVp') @Watch('onViewportChanged') windowHeightVp: number = 844;
  @StorageProp('rcHostMac') hostMac: boolean = false;

  @Prop touchMode: TouchMode = 'trackpad';
  @Prop @Watch('onOverlayActiveChanged') keyboardOpen: boolean = false;
  @Prop @Watch('onOverlayActiveChanged') controlCenterOpen: boolean = false;
  @Prop @Watch('onEdgeAutoHideChanged') edgeAutoHide: boolean = false;
  @Prop zoomScale: number = 1.0;
  @Prop hasUnsentDraft: boolean = false;
  @Prop virtualGamepadOpen: boolean = false;
  @Prop virtualKbmOpen: boolean = false;
  @Prop activeSubPage: string = 'root';

  onReturnToHub: () => void = () => {};
  onToggleTouchMode: () => void = () => {};
  onToggleKeyboard: () => void = () => {};
  onToggleOrientation: () => void = () => {};
  onToggleControlCenter: () => void = () => {};
  onOpenGamepadPage: () => void = () => {};
  onOpenKbmPage: () => void = () => {};
  onResetZoom: () => void = () => {};
  onTouchCapsule: () => void = () => {};
  onPopoverTopPadChange: (padVp: number) => void = () => {};

  @State private layoutNx: number = 0.5;
  @State private layoutNy: number = 0.065;
  @State private capShape: CapsuleShape = 'horizontal';
  @State private posX: number = 80;
  @State private posY: number = 16;
  @State private capW: number = 228;
  @State private capH: number = 42;
  @State private dragging: boolean = false;
  @State private previewEdge: CapsuleEdge | null = null;
  @State private dimmed: boolean = false;
  @State private tabDimmed: boolean = false;
  @State private pressedSlot: string = '';

  private dragStartFingerX: number = 0;
  private dragStartFingerY: number = 0;
  private dragStartPosX: number = 0;
  private dragStartPosY: number = 0;
  private lastFingerX: number = 0;
  private lastFingerY: number = 0;
  private touchDownX: number = 0;
  private touchDownY: number = 0;
  private activeTouchId: number = -1;
  private longPressTimer: number = -1;
  private idleTimer: number = -1;
  private tabDimTimer: number = -1;
  private justDragged: boolean = false;
  private lastLandscape: boolean = false;
  private lastReportedTopPad: number = -1;
  private lastDockedEdge: CapsuleEdge = 'top';
  private prefsStore: preferences.Preferences | undefined = undefined;

  aboutToAppear(): void {
    this.lastLandscape = this.isLandscape();
    this.loadOrientationLayout(this.lastLandscape);
    this.recomputePositionFromLayout(false);
    this.scheduleIdleDim();
    this.reportPopoverTopPad();
  }

  aboutToDisappear(): void {
    this.clearLongPressTimer();
    this.clearIdleTimer();
    this.clearTabDimTimer();
  }

  private isLandscape(): boolean {
    return this.windowWidthVp > this.windowHeightVp;
  }

  private isVertical(): boolean {
    return this.capShape === 'vertical';
  }

  private screenW(): number {
    return Math.max(320, this.windowWidthVp);
  }

  private screenH(): number {
    return Math.max(320, this.windowHeightVp);
  }

  private leftSafe(): number {
    return Math.max(8, this.safeLeft + 6);
  }

  private rightSafe(): number {
    return Math.max(8, this.safeRight + 6);
  }

  private topSafe(): number {
    return Math.max(8, this.safeTop + 6);
  }

  private bottomSafe(): number {
    return Math.max(8, this.safeBottom + 6);
  }

  private maxCapX(w: number): number {
    return Math.max(this.leftSafe(), this.screenW() - w - this.rightSafe());
  }

  private maxCapY(h: number): number {
    return Math.max(this.topSafe(), this.screenH() - h - this.bottomSafe());
  }

  private storageKeyForOrientation(landscape: boolean): string {
    return landscape ? 'rcCapLayout_land_v1' : 'rcCapLayout_port_v1';
  }

  private defaultStateFor(landscape: boolean): CapsuleLayoutState {
    if (landscape) {
      return { nx: DEFAULT_LANDSCAPE_STATE.nx, ny: DEFAULT_LANDSCAPE_STATE.ny, shape: DEFAULT_LANDSCAPE_STATE.shape };
    }
    return { nx: DEFAULT_PORTRAIT_STATE.nx, ny: DEFAULT_PORTRAIT_STATE.ny, shape: DEFAULT_PORTRAIT_STATE.shape };
  }

  private parseStoredState(raw: string, landscape: boolean): CapsuleLayoutState {
    const parts = raw.split(',');
    if (parts.length < 3) {
      return this.defaultStateFor(landscape);
    }
    const nx = Number(parts[0]);
    const ny = Number(parts[1]);
    const shape: CapsuleShape = parts[2] === 'v' || parts[2] === 'vertical' ? 'vertical' : 'horizontal';
    return {
      nx: Number.isFinite(nx) ? clampNumber(nx, 0, 1) : 0.5,
      ny: Number.isFinite(ny) ? clampNumber(ny, 0, 1) : (landscape ? 0.08 : 0.065),
      shape: shape,
    };
  }

  private applyLayoutState(st: CapsuleLayoutState): void {
    this.layoutNx = clampNumber(st.nx, 0, 1);
    this.layoutNy = clampNumber(st.ny, 0, 1);
    this.capShape = st.shape;
  }

  private loadOrientationLayout(landscape: boolean): void {
    const key = this.storageKeyForOrientation(landscape);
    const cached: string | undefined = AppStorage.get<string>(key);
    if (cached && cached.length > 0) {
      this.applyLayoutState(this.parseStoredState(cached, landscape));
      return;
    }
    this.applyLayoutState(this.defaultStateFor(landscape));
    const ctx = getActiveAbilityContext();
    if (!ctx) {
      return;
    }
    preferences.getPreferences(ctx, CAPSULE_PREFS_NAME).then((store: preferences.Preferences) => {
      this.prefsStore = store;
      store.get(key, '').then((val: preferences.ValueType) => {
        if (typeof val === 'string' && val.length > 0 && this.isLandscape() === landscape) {
          AppStorage.setOrCreate<string>(key, val);
          this.applyLayoutState(this.parseStoredState(val, landscape));
          this.recomputePositionFromLayout(false);
          this.reportPopoverTopPad();
        }
      }).catch(() => {
        // Ignore preference read errors.
      });
    }).catch(() => {
      // Ignore preference open errors.
    });
  }

  private saveOrientationLayout(landscape: boolean, st: CapsuleLayoutState): void {
    const key = this.storageKeyForOrientation(landscape);
    const shapeKey = st.shape === 'vertical' ? 'v' : 'h';
    const encoded = `${clampNumber(st.nx, 0, 1).toFixed(4)},${clampNumber(st.ny, 0, 1).toFixed(4)},${shapeKey}`;
    AppStorage.setOrCreate<string>(key, encoded);
    const writeToStore = (store: preferences.Preferences): void => {
      store.put(key, encoded).then(() => {
        store.flush().catch(() => {
          // Ignore flush error.
        });
      }).catch(() => {
        // Ignore put error.
      });
    };
    if (this.prefsStore) {
      writeToStore(this.prefsStore);
      return;
    }
    const ctx = getActiveAbilityContext();
    if (!ctx) {
      return;
    }
    preferences.getPreferences(ctx, CAPSULE_PREFS_NAME).then((store: preferences.Preferences) => {
      this.prefsStore = store;
      writeToStore(store);
    }).catch(() => {
      // Ignore open error.
    });
  }

  private recomputePositionFromLayout(animated: boolean): void {
    const sw = this.screenW();
    const sh = this.screenH();
    const cw = Math.max(36, this.capW);
    const ch = Math.max(36, this.capH);
    const targetX = clampNumber(this.layoutNx * sw - cw * 0.5, this.leftSafe(), this.maxCapX(cw));
    const targetY = clampNumber(this.layoutNy * sh - ch * 0.5, this.topSafe(), this.maxCapY(ch));
    const apply = (): void => {
      this.posX = targetX;
      this.posY = targetY;
    };
    if (animated) {
      animateTo(MotionParams.capsuleSnap(), apply);
    } else {
      apply();
    }
  }

  private onViewportChanged(): void {
    const land = this.isLandscape();
    if (land !== this.lastLandscape) {
      this.lastLandscape = land;
      this.loadOrientationLayout(land);
    }
    if (!this.dragging) {
      this.recomputePositionFromLayout(false);
    }
    this.reportPopoverTopPad();
  }

  private onOverlayActiveChanged(): void {
    if (this.controlCenterOpen || this.keyboardOpen) {
      this.clearIdleTimer();
      this.clearTabDimTimer();
      this.dimmed = false;
      this.tabDimmed = false;
    } else {
      this.scheduleIdleDim();
    }
    this.reportPopoverTopPad();
  }

  private onEdgeAutoHideChanged(): void {
    this.updateTabDimTimer();
    this.reportPopoverTopPad();
  }

  private dockedEdge(): CapsuleEdge | null {
    if (this.isVertical()) {
      if (this.layoutNx <= 0.12) {
        return 'left';
      }
      if (this.layoutNx >= 0.88) {
        return 'right';
      }
    }
    if (this.layoutNy <= 0.12) {
      return 'top';
    }
    if (this.layoutNy >= 0.88) {
      return 'bottom';
    }
    return null;
  }

  private isCollapsedEdgePill(): boolean {
    const edge = this.dockedEdge();
    if (edge !== null) {
      this.lastDockedEdge = edge;
    }
    return this.edgeAutoHide &&
      edge !== null &&
      this.dimmed &&
      !this.dragging &&
      !this.controlCenterOpen &&
      !this.keyboardOpen;
  }

  private reportPopoverTopPad(): void {
    const defaultPad = Math.max(24, this.safeTop + 12);
    let pad = defaultPad;
    if (!this.isCollapsedEdgePill() && !this.keyboardOpen && this.capShape === 'horizontal') {
      if (this.posY < 120) {
        pad = clampNumber((this.posY + this.capH) + 8, 52, 132);
      }
    }
    if (Math.abs(pad - this.lastReportedTopPad) >= 0.5) {
      this.lastReportedTopPad = pad;
      this.onPopoverTopPadChange(pad);
    }
  }

  private clearLongPressTimer(): void {
    if (this.longPressTimer !== -1) {
      clearTimeout(this.longPressTimer);
      this.longPressTimer = -1;
    }
  }

  private clearIdleTimer(): void {
    if (this.idleTimer !== -1) {
      clearTimeout(this.idleTimer);
      this.idleTimer = -1;
    }
  }

  private clearTabDimTimer(): void {
    if (this.tabDimTimer !== -1) {
      clearTimeout(this.tabDimTimer);
      this.tabDimTimer = -1;
    }
  }

  private updateTabDimTimer(): void {
    if (this.isCollapsedEdgePill()) {
      if (this.tabDimTimer === -1 && !this.tabDimmed) {
        this.tabDimTimer = setTimeout(() => {
          this.tabDimTimer = -1;
          if (this.isCollapsedEdgePill()) {
            this.tabDimmed = true;
          }
        }, 1400);
      }
    } else {
      this.clearTabDimTimer();
      this.tabDimmed = false;
    }
  }

  private scheduleIdleDim(): void {
    this.clearIdleTimer();
    if (this.dragging || this.controlCenterOpen || this.keyboardOpen) {
      this.dimmed = false;
      this.updateTabDimTimer();
      return;
    }
    this.idleTimer = setTimeout(() => {
      this.idleTimer = -1;
      if (!this.dragging && !this.controlCenterOpen && !this.keyboardOpen) {
        this.dimmed = true;
        this.updateTabDimTimer();
        this.reportPopoverTopPad();
      }
    }, IDLE_DIM_MS);
  }

  private wakeCapsule(): void {
    this.dimmed = false;
    this.tabDimmed = false;
    this.clearTabDimTimer();
    this.onTouchCapsule();
    this.scheduleIdleDim();
    this.reportPopoverTopPad();
  }

  private detectSnapEdge(fingerX: number, fingerY: number, capX: number, capY: number): CapsuleEdge | null {
    const sw = this.screenW();
    const sh = this.screenH();
    const cw = this.capW;
    const ch = this.capH;
    const leftSafe = this.leftSafe();
    const rightSafe = this.rightSafe();
    const topSafe = this.topSafe();
    const bottomSafe = this.bottomSafe();

    if (fingerY <= topSafe + TOP_BOTTOM_FINGER_BAND_VP || capY <= topSafe + TOP_BOTTOM_CAP_PROXIMITY_VP) {
      return 'top';
    }
    if (
      fingerY >= sh - bottomSafe - TOP_BOTTOM_FINGER_BAND_VP ||
      (capY + ch) >= sh - bottomSafe - TOP_BOTTOM_CAP_PROXIMITY_VP
    ) {
      return 'bottom';
    }
    if (fingerY > topSafe + SIDE_VERTICAL_GUARD_VP && fingerY < sh - bottomSafe - SIDE_VERTICAL_GUARD_VP) {
      if (capX <= leftSafe + SIDE_CAP_PROXIMITY_VP || fingerX <= leftSafe + SIDE_FINGER_THRESHOLD_VP) {
        return 'left';
      }
      if ((capX + cw) >= sw - rightSafe - SIDE_CAP_PROXIMITY_VP || fingerX >= sw - rightSafe - SIDE_FINGER_THRESHOLD_VP) {
        return 'right';
      }
    }
    return null;
  }

  private beginLongPressDrag(): void {
    this.clearIdleTimer();
    this.clearTabDimTimer();
    this.dimmed = false;
    this.tabDimmed = false;
    this.pressedSlot = '';
    this.dragging = true;
    this.justDragged = true;
    this.dragStartFingerX = this.lastFingerX;
    this.dragStartFingerY = this.lastFingerY;
    this.dragStartPosX = clampNumber(this.posX, this.leftSafe(), this.maxCapX(this.capW));
    this.dragStartPosY = clampNumber(this.posY, this.topSafe(), this.maxCapY(this.capH));
    this.previewEdge = this.detectSnapEdge(this.lastFingerX, this.lastFingerY, this.dragStartPosX, this.dragStartPosY);
    haptics.tap();
    this.onTouchCapsule();
  }

  private updateDrag(fingerX: number, fingerY: number): void {
    this.lastFingerX = fingerX;
    this.lastFingerY = fingerY;
    const nextX = clampNumber(
      this.dragStartPosX + (fingerX - this.dragStartFingerX),
      this.leftSafe(),
      this.maxCapX(this.capW)
    );
    const nextY = clampNumber(
      this.dragStartPosY + (fingerY - this.dragStartFingerY),
      this.topSafe(),
      this.maxCapY(this.capH)
    );
    this.posX = nextX;
    this.posY = nextY;
    this.previewEdge = this.detectSnapEdge(fingerX, fingerY, nextX, nextY);
  }

  private endDrag(): void {
    if (!this.dragging) {
      return;
    }
    const sw = this.screenW();
    const sh = this.screenH();
    const cw = Math.max(36, this.capW);
    const ch = Math.max(36, this.capH);
    const finalX = clampNumber(this.posX, this.leftSafe(), this.maxCapX(cw));
    const finalY = clampNumber(this.posY, this.topSafe(), this.maxCapY(ch));
    const edge = this.detectSnapEdge(this.lastFingerX, this.lastFingerY, finalX, finalY);

    let nextState: CapsuleLayoutState;
    if (edge === 'left') {
      nextState = { nx: 0, ny: clampNumber((finalY + ch * 0.5) / sh, 0, 1), shape: 'vertical' };
    } else if (edge === 'right') {
      nextState = { nx: 1, ny: clampNumber((finalY + ch * 0.5) / sh, 0, 1), shape: 'vertical' };
    } else if (edge === 'top') {
      nextState = { nx: clampNumber((finalX + cw * 0.5) / sw, 0, 1), ny: 0, shape: 'horizontal' };
    } else if (edge === 'bottom') {
      nextState = { nx: clampNumber((finalX + cw * 0.5) / sw, 0, 1), ny: 1, shape: 'horizontal' };
    } else {
      // Free-floating placement: keep shape & normalized coordinates
      nextState = {
        nx: clampNumber((finalX + cw * 0.5) / sw, 0, 1),
        ny: clampNumber((finalY + ch * 0.5) / sh, 0, 1),
        shape: this.capShape,
      };
    }

    const shapeChanged = nextState.shape !== this.capShape;
    const estW = shapeChanged ? ch : cw;
    const estH = shapeChanged ? cw : ch;
    const targetX = clampNumber(nextState.nx * sw - estW * 0.5, this.leftSafe(), this.maxCapX(estW));
    const targetY = clampNumber(nextState.ny * sh - estH * 0.5, this.topSafe(), this.maxCapY(estH));

    this.dragging = false;
    this.previewEdge = null;
    this.applyLayoutState(nextState);
    this.saveOrientationLayout(this.isLandscape(), nextState);
    haptics.tap();

    animateTo(MotionParams.capsuleSnap(), () => {
      this.posX = targetX;
      this.posY = targetY;
    });

    setTimeout(() => {
      this.justDragged = false;
    }, 80);

    this.scheduleIdleDim();
    this.reportPopoverTopPad();
  }

  private handleCapsuleTouch(event: TouchEvent): void {
    // Ignore mouse input for 350ms long-press drag
    if (event.source === SourceType.Mouse) {
      return;
    }
    const touches = event.touches;
    if (!touches || touches.length === 0) {
      return;
    }
    const primary = touches[0];
    const wx = primary.windowX;
    const wy = primary.windowY;

    if (event.type === TouchType.Down) {
      this.clearLongPressTimer();
      this.justDragged = false;
      this.activeTouchId = primary.id;
      this.touchDownX = wx;
      this.touchDownY = wy;
      this.lastFingerX = wx;
      this.lastFingerY = wy;
      if (this.dimmed) {
        this.wakeCapsule();
      }
      this.longPressTimer = setTimeout(() => {
        this.longPressTimer = -1;
        if (this.activeTouchId !== -1 && !this.dragging) {
          this.beginLongPressDrag();
        }
      }, LONG_PRESS_DRAG_MS);
    } else if (event.type === TouchType.Move) {
      this.lastFingerX = wx;
      this.lastFingerY = wy;
      if (this.dragging) {
        this.updateDrag(wx, wy);
      } else if (this.longPressTimer !== -1) {
        const dist = Math.hypot(wx - this.touchDownX, wy - this.touchDownY);
        if (dist > DRAG_SLOP_VP) {
          this.clearLongPressTimer();
        }
      }
    } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      this.clearLongPressTimer();
      this.activeTouchId = -1;
      if (this.dragging) {
        this.endDrag();
      }
    }
  }

  private capsuleOpacity(): number {
    if (this.dragging || this.controlCenterOpen || this.keyboardOpen) {
      return 1.0;
    }
    return this.dimmed ? 0.62 : 1.0;
  }

  private guideX(): number {
    const guideLen = 128;
    return clampNumber(
      this.posX + this.capW * 0.5 - guideLen * 0.5,
      this.leftSafe(),
      Math.max(this.leftSafe(), this.screenW() - guideLen - this.rightSafe())
    );
  }

  private guideY(): number {
    const guideLen = 128;
    return clampNumber(
      this.posY + this.capH * 0.5 - guideLen * 0.5,
      this.topSafe(),
      Math.max(this.topSafe(), this.screenH() - guideLen - this.bottomSafe())
    );
  }

  private edgeTabX(edge: CapsuleEdge): number {
    const isVert = edge === 'left' || edge === 'right';
    const hitW = isVert ? 36 : 104;
    if (edge === 'left') {
      return 0;
    }
    if (edge === 'right') {
      return Math.max(0, this.screenW() - hitW);
    }
    return clampNumber(
      this.layoutNx * this.screenW() - hitW * 0.5,
      this.leftSafe(),
      Math.max(this.leftSafe(), this.screenW() - hitW - this.rightSafe())
    );
  }

  private edgeTabY(edge: CapsuleEdge): number {
    const isVert = edge === 'left' || edge === 'right';
    const hitH = isVert ? 104 : 36;
    if (edge === 'top') {
      return 0;
    }
    if (edge === 'bottom') {
      return Math.max(0, this.screenH() - hitH);
    }
    return clampNumber(
      this.layoutNy * this.screenH() - hitH * 0.5,
      this.topSafe(),
      Math.max(this.topSafe(), this.screenH() - hitH - this.bottomSafe())
    );
  }

  private edgeTabAlign(edge: CapsuleEdge): Alignment {
    if (edge === 'left') {
      return Alignment.Start;
    }
    if (edge === 'right') {
      return Alignment.End;
    }
    if (edge === 'top') {
      return Alignment.Top;
    }
    return Alignment.Bottom;
  }

  private edgeTabRadius(edge: CapsuleEdge): BorderRadiuses {
    if (edge === 'top') {
      return { topLeft: 0, topRight: 0, bottomLeft: 6, bottomRight: 6 };
    }
    if (edge === 'bottom') {
      return { topLeft: 6, topRight: 6, bottomLeft: 0, bottomRight: 0 };
    }
    if (edge === 'left') {
      return { topLeft: 0, topRight: 6, bottomLeft: 0, bottomRight: 6 };
    }
    return { topLeft: 6, topRight: 0, bottomLeft: 6, bottomRight: 0 };
  }

  private capsuleCollapseTransition(): TransitionEffect {
    const edge = this.lastDockedEdge;
    let tx = 0;
    let ty = 0;
    if (edge === 'top') {
      ty = -42;
    } else if (edge === 'bottom') {
      ty = 42;
    } else if (edge === 'left') {
      tx = -42;
    } else {
      tx = 42;
    }
    return TransitionEffect.asymmetric(
      TransitionEffect.OPACITY.animation({ duration: 180, curve: Curve.EaseOut })
        .combine(TransitionEffect.scale({ x: 0.72, y: 0.72 }).animation({ curve: curves.interpolatingSpring(0, 1, 420, 31) }))
        .combine(TransitionEffect.translate({ x: tx, y: ty }).animation({ curve: curves.interpolatingSpring(0, 1, 420, 31) })),
      TransitionEffect.OPACITY.animation({ duration: 180, curve: Curve.EaseIn })
        .combine(TransitionEffect.scale({ x: 0.72, y: 0.72 }).animation({ curve: curves.interpolatingSpring(0, 1, 460, 39) }))
        .combine(TransitionEffect.translate({ x: tx, y: ty }).animation({ curve: curves.interpolatingSpring(0, 1, 460, 39) }))
    );
  }

  private isMoreActive(): boolean {
    return this.controlCenterOpen &&
      this.activeSubPage !== 'gamepad' &&
      this.activeSubPage !== 'kbm';
  }

  private isSlotActive(id: string): boolean {
    if (id === 'keyboard') {
      return this.keyboardOpen;
    }
    if (id === 'more') {
      return this.isMoreActive();
    }
    if (id === 'gamepad') {
      return this.controlCenterOpen && this.activeSubPage === 'gamepad';
    }
    if (id === 'kbm') {
      return this.controlCenterOpen && this.activeSubPage === 'kbm';
    }
    return false;
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      // 1. Drag bezel dock preview hairline (128vp x 3.5vp gradient glass hairline at 3vp from safe edge)
      if (this.dragging && this.previewEdge !== null) {
        this.dragGuideHairline()
      }

      // 2. Flush Bezel Edge Grabber Tab when edgeAutoHide + docked + dimmed
      if (this.isCollapsedEdgePill() && !this.keyboardOpen) {
        this.buildFlushEdgeTab(this.lastDockedEdge)
      }

      // 3. Full Liquid Glass Floating Capsule (hides cleanly when collapsed to bezel tab or keyboard bar open)
      if (!this.isCollapsedEdgePill() && !this.keyboardOpen) {
        Column() {
          FloatingGlassBox({
            cornerRadius: RC_RADII.pill,
            darkOverlay: true,
            frosted: false,
            elevation: this.dragging ? 18 : 0,
            padH: 0,
            padV: 0,
          }) {
            if (this.isVertical()) {
              Column({ space: 0 }) {
                if (this.virtualGamepadOpen && !this.hostMac) {
                  this.gamepadQuickSlot()
                  this.capsuleDivider()
                } else if (this.virtualKbmOpen) {
                  this.kbmQuickSlot()
                  this.capsuleDivider()
                }
                this.capsuleButtons()
              }
              .width(this.isLandscape() ? 36 : 42)
              .padding({ top: this.isLandscape() ? 4 : 5, bottom: this.isLandscape() ? 4 : 5 })
              .alignItems(HorizontalAlign.Center)
            } else {
              Row({ space: 0 }) {
                this.capsuleButtons()
                if (this.virtualGamepadOpen && !this.hostMac) {
                  this.capsuleDivider()
                  this.gamepadQuickSlot()
                } else if (this.virtualKbmOpen) {
                  this.capsuleDivider()
                  this.kbmQuickSlot()
                }
              }
              .height(this.isLandscape() ? 36 : 42)
              .padding({ left: this.isLandscape() ? 4 : 5, right: this.isLandscape() ? 4 : 5 })
              .alignItems(VerticalAlign.Center)
            }
          }
        }
        .borderRadius(RC_RADII.pill)
        .border(
          this.dragging
            ? { width: 1.0, color: '#A6FFFFFF', radius: RC_RADII.pill }
            : { width: 0, color: '#00000000', radius: RC_RADII.pill }
        )
        .scale({
          x: this.dragging ? 1.05 : 1.0,
          y: this.dragging ? 1.05 : 1.0,
        })
        .opacity(this.capsuleOpacity())
        .animation(MotionParams.fade(220))
        .position({ x: this.posX, y: this.posY })
        .transition(this.capsuleCollapseTransition())
        .onAreaChange((_oldArea: Area, newArea: Area) => {
          const w = Number(newArea.width);
          const h = Number(newArea.height);
          if (w > 10 && h > 10 && (Math.abs(w - this.capW) > 1 || Math.abs(h - this.capH) > 1)) {
            this.capW = w;
            this.capH = h;
            if (!this.dragging) {
              this.recomputePositionFromLayout(false);
            }
            this.reportPopoverTopPad();
          }
        })
        .onTouch((event: TouchEvent) => {
          this.handleCapsuleTouch(event);
        })
      }
    }
    .width('100%')
    .height('100%')
    .hitTestBehavior(HitTestMode.Transparent)
  }

  @Builder
  private dragGuideHairline(): void {
    if (this.previewEdge === 'top' || this.previewEdge === 'bottom') {
      Stack() {
        Row()
          .width(128)
          .height(3.5)
          .borderRadius(RC_RADII.pill)
          .backgroundColor('#3D1C1C1E')
          .linearGradient({
            angle: 90,
            colors: [
              ['#28FFFFFF', 0.0],
              ['#70FFFFFF', 0.5],
              ['#28FFFFFF', 1.0],
            ],
          })
          .border({ width: 0.5, color: '#80FFFFFF', radius: RC_RADII.pill })
      }
      .position({
        x: this.guideX(),
        y: this.previewEdge === 'top'
          ? Math.max(3, this.safeTop + 3)
          : (this.screenH() - Math.max(3, this.safeBottom + 3) - 3.5),
      })
      .hitTestBehavior(HitTestMode.None)
    } else if (this.previewEdge === 'left' || this.previewEdge === 'right') {
      Stack() {
        Column()
          .width(3.5)
          .height(128)
          .borderRadius(RC_RADII.pill)
          .backgroundColor('#3D1C1C1E')
          .linearGradient({
            angle: 180,
            colors: [
              ['#28FFFFFF', 0.0],
              ['#70FFFFFF', 0.5],
              ['#28FFFFFF', 1.0],
            ],
          })
          .border({ width: 0.5, color: '#80FFFFFF', radius: RC_RADII.pill })
      }
      .position({
        x: this.previewEdge === 'left'
          ? Math.max(3, this.safeLeft + 3)
          : (this.screenW() - Math.max(3, this.safeRight + 3) - 3.5),
        y: this.guideY(),
      })
      .hitTestBehavior(HitTestMode.None)
    }
  }

  @Builder
  private buildFlushEdgeTab(edge: CapsuleEdge): void {
    Stack({ alignContent: this.edgeTabAlign(edge) }) {
      // Visual housing: 6vp x 64vp (vert) or 64vp x 6vp (horiz), 6vp inner corners only
      Stack({ alignContent: Alignment.Center }) {
        // Inner core hairline: 2.5vp x 44vp pill #CCF2F2F7
        Row()
          .width((edge === 'left' || edge === 'right') ? 2.5 : 44)
          .height((edge === 'left' || edge === 'right') ? 44 : 2.5)
          .borderRadius(RC_RADII.pill)
          .backgroundColor('#CCF2F2F7')
      }
      .width((edge === 'left' || edge === 'right') ? 6 : 64)
      .height((edge === 'left' || edge === 'right') ? 64 : 6)
      .borderRadius(this.edgeTabRadius(edge))
      .backgroundColor('#6E1C1C1E')
      .border({
        width: 0.5,
        color: '#52FFFFFF',
        radius: this.edgeTabRadius(edge),
      })
      .opacity(this.tabDimmed ? 0.65 : 0.92)
      .animation(MotionParams.fade(420))
    }
    .width((edge === 'left' || edge === 'right') ? 36 : 104)
    .height((edge === 'left' || edge === 'right') ? 104 : 36)
    .position({ x: this.edgeTabX(edge), y: this.edgeTabY(edge) })
    .accessibilityText(isEnglish() ? 'Expand toolbar' : '展开工具栏')
    .onClick(() => {
      haptics.tap();
      this.wakeCapsule();
    })
  }

  @Builder
  private capsuleDivider(): void {
    if (this.isVertical()) {
      Row()
        .width(16)
        .height(0.75)
        .backgroundColor('#2EFFFFFF')
        .margin({ top: 2, bottom: 2 })
    } else {
      Column()
        .width(0.75)
        .height(16)
        .backgroundColor('#2EFFFFFF')
        .margin({ left: 2, right: 2 })
    }
  }

  @Builder
  private capsuleButtons(): void {
    // 1. Back to Hub (tap-only return-to-hub, NO disconnect long-press)
    this.capsuleSlot(
      'back',
      false,
      t('common.back'),
      () => {
        this.wakeCapsule();
        haptics.tap();
        this.onReturnToHub();
      }
    )

    this.capsuleDivider()

    // 2. Trackpad / Direct Touch Mode Toggle (swaps Mouse vs TouchApp icon, NEVER active-filled)
    this.capsuleSlot(
      'touch',
      false,
      isEnglish() ? 'Switch touch mode' : '切换触控模式',
      () => {
        this.wakeCapsule();
        haptics.tap();
        this.onToggleTouchMode();
      }
    )

    // Optional inline Zoom Reset Pill when zoomed in
    if (this.zoomScale > 1.02) {
      Row() {
        Text(`${this.zoomScale.toFixed(1)}×`)
          .fontSize(this.isLandscape() ? 11.5 : 12)
          .fontWeight(FontWeight.Bold)
          .fontColor(RC_INK.onAccent)
          .fontFeature('"tnum" 1')
          .maxLines(1)
      }
      .height(this.isLandscape() ? 28 : 34)
      .padding({ left: this.isVertical() ? 6 : 9, right: this.isVertical() ? 6 : 9 })
      .margin({ left: 2, right: 2, top: this.isVertical() ? 2 : 0, bottom: this.isVertical() ? 2 : 0 })
      .borderRadius(RC_RADII.pill)
      .backgroundColor(RC_INK.accent)
      .justifyContent(FlexAlign.Center)
      .alignItems(VerticalAlign.Center)
      .accessibilityText(isEnglish() ? 'Reset zoom' : '恢复全屏')
      .onClick(() => {
        if (!this.dragging && !this.justDragged) {
          this.wakeCapsule();
          haptics.tap();
          this.onResetZoom();
        }
      })
    }

    this.capsuleDivider()

    // 3. Keyboard / IME Toggle (+ 5.5vp unsent draft indicator dot)
    this.capsuleSlot(
      'keyboard',
      false,
      t('capsule.keyboard'),
      () => {
        this.wakeCapsule();
        haptics.tap();
        this.onToggleKeyboard();
      }
    )

    // 4. STANDALONE Screen Rotation Button (HARD PRODUCT RULE: always directly on top-level capsule)
    this.capsuleSlot(
      'rotate',
      false,
      t('common.rotateScreen'),
      () => {
        this.wakeCapsule();
        haptics.tap();
        this.onToggleOrientation();
      }
    )

    // 5. Control Center Popover Toggle (3-dot MoreHoriz, neutralActive #29FFFFFF)
    this.capsuleSlot(
      'more',
      true,
      t('capsule.more'),
      () => {
        this.wakeCapsule();
        haptics.tap();
        this.onToggleControlCenter();
      }
    )
  }

  @Builder
  private gamepadQuickSlot(): void {
    this.capsuleSlot(
      'gamepad',
      false,
      isEnglish() ? 'Virtual Gamepad' : '虚拟手柄',
      () => {
        this.wakeCapsule();
        haptics.tap();
        this.onOpenGamepadPage();
      }
    )
  }

  @Builder
  private kbmQuickSlot(): void {
    this.capsuleSlot(
      'kbm',
      false,
      t('kbm.capsuleKbmDesc'),
      () => {
        this.wakeCapsule();
        haptics.tap();
        this.onOpenKbmPage();
      }
    )
  }

  @Builder
  private gamepadSlotIcon(): void {
    SymbolGlyph(RcSymbols.GAMEPAD)
      .fontSize(this.isLandscape() ? 16 : 18)
      .fontColor([
        (this.controlCenterOpen && this.activeSubPage === 'gamepad') ? RC_INK.onAccent : '#FFFFFFFF'
      ])
      .renderingStrategy(SymbolRenderingStrategy.SINGLE)
  }

  @Builder
  private kbmSlotIcon(): void {
    SymbolGlyph(RcSymbols.KEYBOARD)
      .fontSize(this.isLandscape() ? 16 : 18)
      .fontColor([
        (this.controlCenterOpen && this.activeSubPage === 'kbm') ? RC_INK.onAccent : '#FFFFFFFF'
      ])
      .renderingStrategy(SymbolRenderingStrategy.SINGLE)
  }

  @Builder
  private backSlotIcon(): void {
    SymbolGlyph(RcSymbols.BACK)
      .fontSize(this.isLandscape() ? 16 : 18)
      .fontColor(['#FFFFFFFF'])
      .renderingStrategy(SymbolRenderingStrategy.SINGLE)
  }

  @Builder
  private touchModeSlotIcon(): void {
    if (this.touchMode === 'trackpad') {
      // Crisp Mouse icon matching Android Icons.Rounded.Mouse (17.5/19.5vp)
      Shape() {
        Path()
          .commands('M12 2 C8.1 2 5 5.1 5 9 L5 15 C5 18.9 8.1 22 12 22 C15.9 22 19 18.9 19 15 L19 9 C19 5.1 15.9 2 12 2 Z')
          .fill('#00000000')
          .stroke('#FFFFFFFF')
          .strokeWidth(1.9)
        Path()
          .commands('M12 2 L12 10 M5 10 L19 10')
          .fill('#00000000')
          .stroke('#FFFFFFFF')
          .strokeWidth(1.7)
          .strokeLineCap(LineCapStyle.Round)
      }
      .width(this.isLandscape() ? 17.5 : 19.5)
      .height(this.isLandscape() ? 17.5 : 19.5)
      .viewPort({ x: 0, y: 0, width: 24, height: 24 })
    } else {
      SymbolGlyph(RcSymbols.TOUCHPAD)
        .fontSize(this.isLandscape() ? 17.5 : 19.5)
        .fontColor(['#FFFFFFFF'])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
    }
  }

  @Builder
  private keyboardSlotIcon(): void {
    Stack({ alignContent: Alignment.Center }) {
      SymbolGlyph(RcSymbols.KEYBOARD)
        .fontSize(this.isLandscape() ? 16 : 18)
        .fontColor([this.keyboardOpen ? RC_INK.onAccent : '#FFFFFFFF'])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)

      if (this.hasUnsentDraft && !this.keyboardOpen) {
        Circle({ width: 5.5, height: 5.5 })
          .fill('#FFF5F5F7')
          .stroke('#CC14151A')
          .strokeWidth(0.75)
          .position({ x: (this.isLandscape() ? 16 : 18) - 2, y: -2 })
      }
    }
    .width(this.isLandscape() ? 16 : 18)
    .height(this.isLandscape() ? 16 : 18)
  }

  @Builder
  private rotateSlotIcon(): void {
    SymbolGlyph(RcSymbols.ROTATE)
      .fontSize(this.isLandscape() ? 15 : 17)
      .fontColor(['#FFFFFFFF'])
      .renderingStrategy(SymbolRenderingStrategy.SINGLE)
  }

  @Builder
  private moreHorizSlotIcon(): void {
    // 3-dot MoreHoriz icon matching Android Icons.Rounded.MoreHoriz (16/18vp)
    Row({ space: 2.5 }) {
      Circle({ width: 3.2, height: 3.2 }).fill('#FFFFFFFF')
      Circle({ width: 3.2, height: 3.2 }).fill('#FFFFFFFF')
      Circle({ width: 3.2, height: 3.2 }).fill('#FFFFFFFF')
    }
    .width(this.isLandscape() ? 16 : 18)
    .height(this.isLandscape() ? 16 : 18)
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  private capsuleSlot(
    id: string,
    neutralActive: boolean,
    label: string,
    onTap: () => void
  ): void {
    Stack({ alignContent: Alignment.Center }) {
      if (id === 'back') {
        this.backSlotIcon()
      } else if (id === 'touch') {
        this.touchModeSlotIcon()
      } else if (id === 'keyboard') {
        this.keyboardSlotIcon()
      } else if (id === 'rotate') {
        this.rotateSlotIcon()
      } else if (id === 'more') {
        this.moreHorizSlotIcon()
      } else if (id === 'gamepad') {
        this.gamepadSlotIcon()
      } else if (id === 'kbm') {
        this.kbmSlotIcon()
      }
    }
    .width(this.isVertical() ? (this.isLandscape() ? 28 : 34) : (this.isLandscape() ? 36 : 42))
    .height(this.isVertical() ? (this.isLandscape() ? 36 : 42) : (this.isLandscape() ? 28 : 34))
    .borderRadius(RC_RADII.pill)
    .backgroundColor(
      this.isSlotActive(id)
        ? (neutralActive ? '#29FFFFFF' : RC_INK.accent)
        : '#00000000'
    )
    .scale({
      x: this.pressedSlot === id ? SCALE_PRESS_BUTTON : 1.0,
      y: this.pressedSlot === id ? SCALE_PRESS_BUTTON : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressedSlot === id))
    .accessibilityText(label)
    .onTouch((event: TouchEvent) => {
      if (event.type === TouchType.Down) {
        this.pressedSlot = id;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        if (this.pressedSlot === id) {
          this.pressedSlot = '';
        }
      }
    })
    .onClick(() => {
      if (!this.dragging && !this.justDragged) {
        onTap();
      }
    })
  }
}
