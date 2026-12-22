import { KBM_MIN_GYRO_SENSITIVITY, KBM_MAX_GYRO_SENSITIVITY } from './VirtualKbmModels';
export interface GyroDeltaResult {
  dx: number;
  dy: number;
  newRemX: number;
  newRemY: number;
}
export enum GyroRotation {
  R0 = 0,
  R90 = 1,
  R180 = 2,
  R270 = 3
}
export class VirtualKbmGyroMath {
  static readonly DEFAULT_DEADZONE_RAD_PER_SEC: number = 0.015;
  static readonly MAX_DT_SEC: number = 0.05;
  static readonly BASE_COUNTS_PER_RAD: number = 420;
  static mapAngularVelocityToMouseDelta(gx: number, gy: number, gz: number, dtSec: number, displayRotation: number, sensitivity: number, deadzoneRadPerSec: number = VirtualKbmGyroMath.DEFAULT_DEADZONE_RAD_PER_SEC, remX: number = 0, remY: number = 0): GyroDeltaResult {
    const x: number = Number.isFinite(remX) ? remX : 0;
    const y: number = Number.isFinite(remY) ? remY : 0;
    const zone: number = Number.isFinite(deadzoneRadPerSec) ? Math.max(0, deadzoneRadPerSec) : VirtualKbmGyroMath.DEFAULT_DEADZONE_RAD_PER_SEC;
    if (!Number.isFinite(gx) || !Number.isFinite(gy) || !Number.isFinite(gz) || !Number.isFinite(dtSec) ||
      !Number.isFinite(sensitivity) || dtSec <= 0 || Math.hypot(gx, gy) < zone) {
      return { dx: 0, dy: 0, newRemX: x, newRemY: y };
    }
    let yaw: number = -gy;
    let pitch: number = -gx;
    switch (displayRotation) {
      case GyroRotation.R90:
        yaw = -gx;
        pitch = gy;
        break;
      case GyroRotation.R180:
        yaw = gy;
        pitch = gx;
        break;
      case GyroRotation.R270:
        yaw = gx;
        pitch = -gy;
        break;
    }
    const scale: number = Math.min(dtSec, VirtualKbmGyroMath.MAX_DT_SEC) * VirtualKbmGyroMath.BASE_COUNTS_PER_RAD *
      Math.min(KBM_MAX_GYRO_SENSITIVITY, Math.max(KBM_MIN_GYRO_SENSITIVITY, sensitivity));
    const totalX: number = x + yaw * scale;
    const totalY: number = y + pitch * scale;
    const dx: number = Math.trunc(totalX) || 0;
    const dy: number = Math.trunc(totalY) || 0;
    return { dx, dy, newRemX: totalX - dx, newRemY: totalY - dy };
  }
}
