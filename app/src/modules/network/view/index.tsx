import { defineViews } from '../../../lib/modules/tabs'
import type { Tabs } from '../data'
import { manifest } from '../manifest'
import { GeneralView } from './general'
import { InterceptView } from './intercept'
import { OutboundView } from './outbound'

// The Network module's views, one per tab. Why the tabs are cut the way they
// are is written on each tab in ../manifest.ts.

// Four tabs are drawn by their modules' own pages (D19): WireGuard by
// nix/modules/wg-easy/page/, the proxy by traefik's, DNS and DHCP by pihole's.
export const views = defineViews<typeof manifest, Tabs, 'wireguard' | 'proxy' | 'dns' | 'dhcp'>(
  manifest,
  {
    general: GeneralView,
    outbound: OutboundView,
    intercept: InterceptView,
  },
  ['wireguard', 'proxy', 'dns', 'dhcp'],
)
