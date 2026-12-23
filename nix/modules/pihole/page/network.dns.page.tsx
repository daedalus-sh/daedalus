import { Segmented } from '@daedalus/ui/components/controls'
import { PageState } from '@daedalus/ui/components/parts'
import { Dot } from '@daedalus/ui/components/viz'
import { compact, num, until } from '@daedalus/ui/lib/format'
import type { NetworkData } from '@daedalus/ui/modules/network/data'
import { SWITCH_BAR, tone } from '@daedalus/ui/modules/network/view/shared'
import { useState } from 'react'
import { ResolverView } from './dns-resolver'
import { ZoneView } from './dns-zone'

// Server › Network › Names: how a name becomes an address, at home (Pi-hole) and for everybody else
// (the domain at Cloudflare).

type Dns = Extract<NetworkData, { tab: 'dns' }>

export default function DnsView({ data }: { data: Dns }) {
  const [side, setSide] = useState<'home' | 'domain'>('home')
  const { resolver, zone } = data
  const total = resolver.queries.total
  const paused = resolver.blocking.on === false
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={total === null ? 'off' : paused ? 'warn' : 'ok'} />
          {total === null
            ? 'The names could not be read now'
            : paused
              ? `Ads are not blocked${resolver.blocking.resumesIn === null ? '' : ` for another ${until(resolver.blocking.resumesIn)}`}`
              : `${compact(total)} names asked, ${num(resolver.answered.blocked)} blocked`}
        </span>
      </PageState>
      <div className={SWITCH_BAR}>
        <Segmented
          value={side}
          onChange={setSide}
          label="Where the names are"
          options={[
            { value: 'home', label: 'At home', dot: tone(total !== null) },
            // Whether it could be read, and no more: Cloudflare answers for it, not this server.
            { value: 'domain', label: zone.domain, dot: tone(zone.cf.records !== null) },
          ]}
        />
      </div>
      {side === 'domain' ? (
        <ZoneView d={zone} />
      ) : (
        <ResolverView d={resolver} lan={data.lan} admin={data.admin} />
      )}
    </>
  )
}
