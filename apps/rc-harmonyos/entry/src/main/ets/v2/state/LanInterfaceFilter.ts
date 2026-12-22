const NON_LAN_IFACE_PREFIXES: string[] = [
  'rmnet', 'r_rmnet', 'ccmni', 'pdp', 'wwan', 'seth_lte', 'clat', 'v4-',
  'tun', 'tap', 'ppp', 'wg', 'tailscale', 'dummy', 'epdg', 'ims',
];

export function isLanInterfaceName(name: string): boolean {
  const low: string = name.toLowerCase();
  return low.length !== 0 && low !== 'lo' &&
    !NON_LAN_IFACE_PREFIXES.some((prefix: string): boolean => low.startsWith(prefix));
}

export function isActiveLan(name: string | null, vpn: boolean, cellularOnly: boolean): boolean {
  return !vpn && !cellularOnly && name !== null && isLanInterfaceName(name);
}
