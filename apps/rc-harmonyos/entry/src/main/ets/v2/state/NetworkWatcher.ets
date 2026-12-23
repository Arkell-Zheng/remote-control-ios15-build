import { connection } from '@kit.NetworkKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import { RcNative } from '../nativebridge/RcNative';
import { isActiveLan } from './LanInterfaceFilter';

class NetworkSnapshot {
  key: string = 'none';
  dns: string = '';
  hasVpn: boolean = false;
  broadcasts: Set<string> = new Set<string>();
  subnets: Set<string> = new Set<string>();
}

async function readNetwork(): Promise<NetworkSnapshot> {
  const snapshot: NetworkSnapshot = new NetworkSnapshot();
  const net: connection.NetHandle = await connection.getDefaultNet();
  if (net.netId === 0) return snapshot;
  const props: connection.ConnectionProperties = await connection.getConnectionProperties(net);
  const caps: connection.NetCapabilities = await connection.getNetCapabilities(net);
  const bearers: connection.NetBearType[] = caps.bearerTypes;
  const hasVpn: boolean = bearers.includes(connection.NetBearType.BEARER_VPN);
  snapshot.hasVpn = hasVpn;
  const cellularOnly: boolean = bearers.includes(connection.NetBearType.BEARER_CELLULAR) &&
    !bearers.includes(connection.NetBearType.BEARER_WIFI) && !bearers.includes(connection.NetBearType.BEARER_ETHERNET);
  const addrs: string[] = props.linkAddresses.map((link: connection.LinkAddress): string =>
    `${link.address.address}/${link.prefixLength}`).sort();
  snapshot.key = `${net.netId}|${props.interfaceName}|${bearers.slice().sort().join(',')}|${addrs.join(',')}`;
  snapshot.dns = props.dnses.map((dns: connection.NetAddress): string => dns.address).join(',');
  if (!isActiveLan(props.interfaceName, hasVpn, cellularOnly)) {
    return snapshot;
  }
  for (const link of props.linkAddresses) {
    const addr: string = link.address.address;
    const prefix: number = link.prefixLength;
    if ((link.address.family ?? 1) !== 1 || addr.startsWith('127.') || addr.startsWith('169.254.')) continue;
    const octets: string[] = addr.split('.');
    if (octets.length !== 4) continue;
    snapshot.subnets.add(`${addr}/${prefix}`);
    if (prefix >= 1 && prefix <= 31) {
      const ip: number = (Number(octets[0]) << 24) | (Number(octets[1]) << 16) |
        (Number(octets[2]) << 8) | Number(octets[3]);
      const bcast: number = ip | ~(-1 << (32 - prefix));
      snapshot.broadcasts.add(`${bcast >>> 24}.${(bcast >>> 16) & 255}.${(bcast >>> 8) & 255}.${bcast & 255}`);
    }
  }
  return snapshot;
}

export class NetworkWatcher {
  private conn?: connection.NetConnection;
  private registered: Promise<void> = Promise.resolve();
  private timer: number = -1;
  private revision: number = 0;
  private last?: NetworkSnapshot;
  private onVpnChange?: (active: boolean) => void;

  constructor(onVpnChange?: (active: boolean) => void) {
    this.onVpnChange = onVpnChange;
  }

  // Prime the system DNS resolver and LAN cache before the store initializes the engine.
  prime(): Promise<void> {
    return this.refresh(false);
  }

  async getDoctorNetInfoJson(): Promise<string> {
    try {
      const net: connection.NetHandle = await connection.getDefaultNet();
      if (net.netId === 0) {
        return JSON.stringify({
          transport: 'none',
          has_vpn: false,
          has_internet: false,
          local_v4: [],
          local_v6: [],
          dns_servers: [],
        });
      }
      const caps: connection.NetCapabilities = await connection.getNetCapabilities(net);
      const props: connection.ConnectionProperties = await connection.getConnectionProperties(net);
      const bearers: connection.NetBearType[] = caps.bearerTypes;
      let transport: string = 'other';
      if (bearers.includes(connection.NetBearType.BEARER_WIFI)) {
        transport = 'wifi';
      } else if (bearers.includes(connection.NetBearType.BEARER_ETHERNET)) {
        transport = 'ethernet';
      } else if (bearers.includes(connection.NetBearType.BEARER_CELLULAR)) {
        transport = 'cellular';
      }
      const hasVpn: boolean = bearers.includes(connection.NetBearType.BEARER_VPN);
      const hasInternet: boolean = caps.networkCap !== undefined &&
        caps.networkCap.includes(connection.NetCap.NET_CAPABILITY_INTERNET);
      const localV4: string[] = [];
      const localV6: string[] = [];
      for (const link of props.linkAddresses) {
        const addr: string = link.address.address;
        const family: number = link.address.family ?? 1;
        if (family === 1) {
          if (!addr.startsWith('127.') && !addr.startsWith('169.254.')) {
            localV4.push(addr);
          }
        } else if (family === 2) {
          const lower: string = addr.toLowerCase();
          if (lower !== '::1' && !lower.startsWith('fe80:')) {
            localV6.push(addr);
          }
        }
      }
      const dnsServers: string[] = props.dnses.map((dns: connection.NetAddress): string => dns.address);
      return JSON.stringify({
        transport,
        has_vpn: hasVpn,
        has_internet: hasInternet,
        local_v4: localV4,
        local_v6: localV6,
        dns_servers: dnsServers,
      });
    } catch (err) {
      hilog.warn(0, 'NetworkWatcher', 'Could not read doctor net info: %{public}s', (err as Error).message);
      return JSON.stringify({
        transport: 'none',
        has_vpn: false,
        has_internet: false,
        local_v4: [],
        local_v6: [],
        dns_servers: [],
      });
    }
  }

  start(): Promise<void> {
    if (this.conn) return this.registered;
    const conn: connection.NetConnection = connection.createNetConnection();
    this.conn = conn;
    this.registered = new Promise<void>((resolve, reject) => {
      conn.register((err): void => {
        if (err) reject(err);
        else resolve();
      });
    }).then((): void => {
      if (this.conn !== conn) return;
      const changed = (): void => {
        if (this.conn !== conn) return;
        if (this.timer !== -1) clearTimeout(this.timer);
        this.timer = setTimeout((): void => {
          this.timer = -1;
          this.refresh(true);
        }, 1000);
      };
      conn.on('netAvailable', changed);
      conn.on('netLost', changed);
      conn.on('netCapabilitiesChange', changed);
      conn.on('netConnectionPropertiesChange', changed);
      changed();
    }, (err: Error): void => {
      if (this.conn === conn) this.conn = undefined;
      throw err;
    });
    return this.registered;
  }

  async stop(): Promise<void> {
    const conn: connection.NetConnection | undefined = this.conn;
    this.conn = undefined;
    this.revision++;
    if (this.timer !== -1) {
      clearTimeout(this.timer);
      this.timer = -1;
    }
    if (!conn) return;
    await this.registered;
    await new Promise<void>((resolve, reject) => {
      conn.unregister((err): void => {
        if (err) reject(err);
        else resolve();
      });
    });
  }

  private async refresh(notify: boolean): Promise<void> {
    const revision: number = ++this.revision;
    let net: NetworkSnapshot;
    try {
      net = await readNetwork();
    } catch (err) {
      hilog.warn(0, 'NetworkWatcher', 'Could not read default network: %{public}s', (err as Error).message);
      return;
    }
    if (revision !== this.revision) return;
    const last: NetworkSnapshot | undefined = this.last;
    if (!last || last.hasVpn !== net.hasVpn) {
      this.onVpnChange?.(net.hasVpn);
    }
    if (last && last.key === net.key && last.dns === net.dns) return;
    RcNative.setBroadcasts(Array.from(net.broadcasts).join(','));
    RcNative.setLocalSubnets(Array.from(net.subnets).join(','));
    // A DNS change already calls networkChanged inside the locked native bridge.
    RcNative.setDnsServers(net.dns);
    if (notify && (last?.dns ?? '') === net.dns) {
      RcNative.networkChanged();
    }
    this.last = net;
  }
}
