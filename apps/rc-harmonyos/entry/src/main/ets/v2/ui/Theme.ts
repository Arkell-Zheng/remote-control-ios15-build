/**
 * Pure TypeScript color palette, typography, spacing, and radius tokens.
 * 1:1 parity with Android `com.rc.android.ui.Theme.kt` and `DesignSystem.kt`.
 */

export interface RcColorPalette {
  isDark: boolean;
  bg: string;
  bgGrouped: string;
  bgGroupedMuted: string;
  bgCard: string;
  bgField: string;
  separator: string;
  label: string;
  label2: string;
  label3: string;
  accent: string;
  onPrimary: string;
  primaryTop: string;
  primaryBottom: string;
  accentTint: string;
  green: string;
  greenText: string;
  greenTint: string;
  warn: string;
  warnText: string;
  warnTint: string;
  red: string;
  redText: string;
  redTint: string;
  rimHi: string;
  rimMid: string;
  rimLo: string;
  navBtnBg: string;
  navStuck: string;
  iconTileTop: string;
  iconTileBottom: string;
  iconTileOff: string;
  iconTileRim: string;
  iconTileRing: string;
  trustBg: string;
  trustFg: string;
  trustCut: string;
  askGradA: string;
  askGradB: string;
  askGradC: string;
  dockBg: string;
  dockBorder: string;
  dockSpecularTop: string;
  dockSep: string;
  dockDot: string;
  segTrack: string;
  segThumb: string;
  segThumbBorder: string;
  segThumbShadow: string;
  chipBorder: string;
  sheetBg: string;
  sheetBorder: string;
  sheetBackdrop: string;
  popBg: string;
  popBorder: string;
}

export type RcPalette = RcColorPalette;

export const DarkRcPalette: RcColorPalette = {
  isDark: true,
  bg: '#FF05060A',
  bgGrouped: '#14FFFFFF',
  bgGroupedMuted: '#0AFFFFFF',
  bgCard: '#FF15161B',
  bgField: '#1AFFFFFF',
  separator: '#16FFFFFF',
  label: '#FFF5F5F7',
  label2: '#99EBEBF5',
  label3: '#57EBEBF5',
  accent: '#FFF5F5F7',
  onPrimary: '#FF141519',
  primaryTop: '#FFFFFFFF',
  primaryBottom: '#FFE6E7EC',
  accentTint: '#1FFFFFFF',
  green: '#FF30D158',
  greenText: '#FF30D158',
  greenTint: '#2630D158',
  warn: '#FFFFD60A',
  warnText: '#FFFFD60A',
  warnTint: '#26FFD60A',
  red: '#FFFF453A',
  redText: '#FFFF6961',
  redTint: '#29FF453A',
  rimHi: '#3DFFFFFF',
  rimMid: '#0DFFFFFF',
  rimLo: '#17FFFFFF',
  navBtnBg: '#1AFFFFFF',
  navStuck: '#C20E1018',
  iconTileTop: '#26FFFFFF',
  iconTileBottom: '#14FFFFFF',
  iconTileOff: '#0DFFFFFF',
  iconTileRim: '#38FFFFFF',
  iconTileRing: '#10FFFFFF',
  trustBg: '#FFF5F5F7',
  trustFg: '#FF141519',
  trustCut: '#FF181A22',
  askGradA: '#3DFFBA40',
  askGradB: '#1CFFAA32',
  askGradC: '#08FFA028',
  dockBg: '#BA24252E',
  dockBorder: '#33FFFFFF',
  dockSpecularTop: '#42FFFFFF',
  dockSep: '#29FFFFFF',
  dockDot: '#E6FFFFFF',
  segTrack: '#17FFFFFF',
  segThumb: '#30FFFFFF',
  segThumbBorder: '#2EFFFFFF',
  segThumbShadow: '#47000000',
  chipBorder: '#26FFFFFF',
  sheetBg: '#E61C1D24',
  sheetBorder: '#2EFFFFFF',
  sheetBackdrop: '#8F000000',
  popBg: '#EB202129',
  popBorder: '#33FFFFFF',
};

export const LightRcPalette: RcColorPalette = {
  isDark: false,
  bg: '#FFEEF1F6',
  bgGrouped: '#C7FFFFFF',
  bgGroupedMuted: '#7AFFFFFF',
  bgCard: '#CCFFFFFF',
  bgField: '#1C767680',
  separator: '#1C3C3C43',
  label: '#FF1D1D1F',
  label2: '#9E3C3C43',
  label3: '#613C3C43',
  accent: '#FF1D1D1F',
  onPrimary: '#FFFFFFFF',
  primaryTop: '#FF2D2E34',
  primaryBottom: '#FF18191D',
  accentTint: '#12000000',
  green: '#FF34C759',
  greenText: '#FF248A3D',
  greenTint: '#1F34C759',
  warn: '#FFFF9F0A',
  warnText: '#FFB86800',
  warnTint: '#24FF9F0A',
  red: '#FFFF3B30',
  redText: '#FFD70015',
  redTint: '#1CFF3B30',
  rimHi: '#FAFFFFFF',
  rimMid: '#52FFFFFF',
  rimLo: '#B8FFFFFF',
  navBtnBg: '#B8FFFFFF',
  navStuck: '#C7F6F8FC',
  iconTileTop: '#F2ECEFF5',
  iconTileBottom: '#E6E2E6EE',
  iconTileOff: '#14767680',
  iconTileRim: '#F2FFFFFF',
  iconTileRing: '#0E000000',
  trustBg: '#FF1D1D1F',
  trustFg: '#FFFFFFFF',
  trustCut: '#FFF6F7FA',
  askGradA: '#3DFFB020',
  askGradB: '#1AFFB028',
  askGradC: '#08FFB028',
  dockBg: '#DBFFFFFF',
  dockBorder: '#20000000',
  dockSpecularTop: '#FFFFFFFF',
  dockSep: '#1A000000',
  dockDot: '#B8000000',
  segTrack: '#1C767680',
  segThumb: '#FFFFFFFF',
  segThumbBorder: '#59FFFFFF',
  segThumbShadow: '#28000000',
  chipBorder: '#1A000000',
  sheetBg: '#EBFAFBFE',
  sheetBorder: '#A6FFFFFF',
  sheetBackdrop: '#42121622',
  popBg: '#F2FFFFFF',
  popBorder: '#B8FFFFFF',
};

export function getRcPalette(isDark: boolean): RcPalette {
  return isDark ? DarkRcPalette : LightRcPalette;
}

/** Text colors used on dark floating surfaces (popovers, capsule, key bar). */
export interface RcInkTokens {
  primary: string;
  secondary: string;
  tertiary: string;
  hairline: string;
  fill: string;
  thumb: string;
  accent: string;
  onAccent: string;
  accentTint: string;
}

export const RcInk: RcInkTokens = {
  primary: '#FFF5F5F7',
  secondary: '#9EEBEBF5',
  tertiary: '#5CEBEBF5',
  hairline: '#29FFFFFF',
  fill: '#1EFFFFFF',
  thumb: '#38FFFFFF',
  accent: '#FFF5F5F7',
  onAccent: '#FF141519',
  accentTint: '#2EFFFFFF',
};

export interface RcTextStyleToken {
  fontSize: number;
  fontWeight: number;
  letterSpacing: number;
  fontFamily: string;
}

export interface RcTypographyTokens {
  headlineMedium: RcTextStyleToken;
  titleMedium: RcTextStyleToken;
  subtitleMedium: RcTextStyleToken;
  bodyMedium: RcTextStyleToken;
  captionSmall: RcTextStyleToken;
  labelSmall: RcTextStyleToken;
}

/** Typography scale matching Android `RcTypography` (`Theme.kt:299-319`). */
export const RcTypography: RcTypographyTokens = {
  headlineMedium: {
    fontSize: 22,
    fontWeight: 600,
    letterSpacing: -0.4,
    fontFamily: '',
  },
  titleMedium: {
    fontSize: 17,
    fontWeight: 600,
    letterSpacing: -0.25,
    fontFamily: '',
  },
  subtitleMedium: {
    fontSize: 15,
    fontWeight: 500,
    letterSpacing: 0,
    fontFamily: '',
  },
  bodyMedium: {
    fontSize: 14,
    fontWeight: 400,
    letterSpacing: 0,
    fontFamily: '',
  },
  captionSmall: {
    fontSize: 12,
    fontWeight: 400,
    letterSpacing: 0,
    fontFamily: '',
  },
  labelSmall: {
    fontSize: 11,
    fontWeight: 400,
    letterSpacing: 0,
    fontFamily: 'monospace',
  },
};

export interface RcSpacingTokens {
  xs: number;
  sm: number;
  md: number;
  lg: number;
  xl: number;
  xxl: number;
  pageHorizontal: number;
  sheetPadding: number;
  groupGap: number;
}

export const RcSpacing: RcSpacingTokens = {
  xs: 4,
  sm: 8,
  md: 12,
  lg: 16,
  xl: 20,
  xxl: 24,
  pageHorizontal: 16,
  sheetPadding: 18,
  groupGap: 12,
};

export interface RcRadiusTokens {
  card: number;
  floatingGlass: number;
  sheet: number;
  button: number;
  tile: number;
  chip: number;
  pill: number;
}

export const RcRadii: RcRadiusTokens = {
  card: 22,
  floatingGlass: 20,
  sheet: 30,
  button: 15,
  tile: 11,
  chip: 10,
  pill: 999,
};

/** FloatingGlass fill gradients matching Android `DesignSystem.kt:104-108`. */
export const FROSTED_DARK_GLASS_FILL: Array<[string, number]> = [
  ['#9E383A46', 0.0],
  ['#8F1A1B22', 1.0],
];

export const FROSTED_LIGHT_GLASS_FILL: Array<[string, number]> = [
  ['#D6FFFFFF', 0.0],
  ['#A3FFFFFF', 1.0],
];

export const OVERLAY_DARK_GLASS_FILL: Array<[string, number]> = [
  ['#B82E303A', 0.0],
  ['#AD16171E', 1.0],
];

export const PLAIN_DARK_GLASS_FILL: Array<[string, number]> = [
  ['#C42E303A', 0.0],
  ['#B5181921', 1.0],
];

export const PLAIN_LIGHT_GLASS_FILL: Array<[string, number]> = [
  ['#DBFFFFFF', 0.0],
  ['#C2F4F6FA', 1.0],
];

/** 4-stop diagonal specular rim stops matching Android `DesignSystem.kt:109-120`. */
export const DARK_GLASS_RIM_STOPS: Array<[number, string]> = [
  [0.0, '#6BFFFFFF'],
  [0.32, '#1AFFFFFF'],
  [0.60, '#08FFFFFF'],
  [1.0, '#2EFFFFFF'],
];

export const LIGHT_GLASS_RIM_STOPS: Array<[number, string]> = [
  [0.0, '#FAFFFFFF'],
  [0.35, '#59FFFFFF'],
  [0.65, '#26FFFFFF'],
  [1.0, '#D1FFFFFF'],
];

/** Ambient wallpaper vertical gradient stops matching Android `Theme.kt:212-258`. */
export function getAmbientWallpaperStops(isDark: boolean): Array<[string, number]> {
  if (isDark) {
    return [
      ['#FF040711', 0.0],
      ['#FF060A16', 0.5],
      ['#FF05060C', 1.0],
    ];
  }
  return [
    ['#FFE7EDF5', 0.0],
    ['#FFF0F2F6', 0.52],
    ['#FFF3EEE9', 1.0],
  ];
}

/** Radial glow blob descriptor matching Android `Theme.kt:220-295`. */
export interface AmbientBlobSpec {
  centerX: number;
  centerY: number;
  radiusFactor: number;
  stops: Array<[number, string]>;
}

const DARK_AMBIENT_BLOBS: Array<AmbientBlobSpec> = [
  {
    centerX: 0.20,
    centerY: 0.24,
    radiusFactor: 0.65,
    stops: [
      [0.0, '#3018C996'],
      [0.55, '#120B7BB5'],
      [1.0, '#00000000'],
    ],
  },
  {
    centerX: 0.84,
    centerY: 0.20,
    radiusFactor: 0.62,
    stops: [
      [0.0, '#28009CE6'],
      [0.60, '#1055359E'],
      [1.0, '#00000000'],
    ],
  },
  {
    centerX: 0.55,
    centerY: 0.92,
    radiusFactor: 0.60,
    stops: [
      [0.0, '#2932155A'],
      [0.70, '#00000000'],
      [1.0, '#00000000'],
    ],
  },
];

const LIGHT_AMBIENT_BLOBS: Array<AmbientBlobSpec> = [
  {
    centerX: 0.82,
    centerY: 0.16,
    radiusFactor: 0.68,
    stops: [
      [0.0, '#5CA9C6E8'],
      [0.65, '#1CA9C6E8'],
      [1.0, '#00000000'],
    ],
  },
  {
    centerX: 0.16,
    centerY: 0.22,
    radiusFactor: 0.54,
    stops: [
      [0.0, '#47CDDBEA'],
      [0.65, '#00000000'],
      [1.0, '#00000000'],
    ],
  },
  {
    centerX: 0.22,
    centerY: 0.86,
    radiusFactor: 0.66,
    stops: [
      [0.0, '#4AF1C9A3'],
      [0.68, '#00000000'],
      [1.0, '#00000000'],
    ],
  },
  {
    centerX: 0.84,
    centerY: 0.88,
    radiusFactor: 0.52,
    stops: [
      [0.0, '#3CF4DCC2'],
      [0.70, '#00000000'],
      [1.0, '#00000000'],
    ],
  },
];

export function getAmbientWallpaperBlobs(isDark: boolean): Array<AmbientBlobSpec> {
  return isDark ? DARK_AMBIENT_BLOBS : LIGHT_AMBIENT_BLOBS;
}

/**
 * Convert an ArkUI `#AARRGGBB` (or `#RRGGBB`) hex string to a CSS `rgba(r,g,b,a)` string
 * for `CanvasRenderingContext2D`, optionally multiplying alpha by `alphaScale`.
 */
export function argbToCssRgba(hex: string, alphaScale: number = 1.0): string {
  const clean: string = hex.startsWith('#') ? hex.substring(1) : hex;
  let a: number = 255;
  let r: number = 0;
  let g: number = 0;
  let b: number = 0;
  if (clean.length === 8) {
    a = parseInt(clean.substring(0, 2), 16);
    r = parseInt(clean.substring(2, 4), 16);
    g = parseInt(clean.substring(4, 6), 16);
    b = parseInt(clean.substring(6, 8), 16);
  } else if (clean.length === 6) {
    r = parseInt(clean.substring(0, 2), 16);
    g = parseInt(clean.substring(2, 4), 16);
    b = parseInt(clean.substring(4, 6), 16);
  }
  const finalAlpha: number = Math.max(0, Math.min(1, (a / 255) * alphaScale));
  return `rgba(${r}, ${g}, ${b}, ${finalAlpha.toFixed(4)})`;
}
