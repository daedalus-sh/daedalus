import { Board, Facts, Pulse } from '../../../../components/viz'
import { flag } from '../../../../lib/format'
import type { MediaData } from '../../data'
import { FOOT, MONO } from '../shared'

export type Downloaders = Extract<MediaData, { tab: 'downloaders' }>

/** The tunnel, as three facts rather than a panel — see `DownloadsData.vpn`. */
export function TunnelBoard({ vpn, span }: { vpn: Downloaders['vpn']; span: 4 | 6 }) {
  return (
    <Board title="The tunnel" span={span}>
      <div className="flex items-center gap-2 text-body">
        <Pulse on={vpn.up === true} tone={vpn.up === true ? 'ok' : 'bad'} />
        <strong>{vpn.up === null ? 'Not known' : vpn.up ? 'Connected' : 'Down'}</strong>
      </div>
      <Facts
        list
        rows={[
          { k: 'Comes out in', v: flag(vpn.country) },
          {
            k: 'Open port',
            v:
              vpn.port === null ? (
                <span className="text-danger-ink">None</span>
              ) : (
                <span className={MONO}>{vpn.port}</span>
              ),
          },
        ]}
      />
      <p className={FOOT}>
        Every downloader on this tab shares gluetun&rsquo;s network namespace, so every byte crossed
        this tunnel. Server › Network shows all of it.
      </p>
    </Board>
  )
}
