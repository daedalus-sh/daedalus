import { useCallback, useEffect, useState } from 'react'
import { client } from '../../lib/client'
import { type Link, useLink } from '../../lib/client/link'
import type { Phone, ThisPhone } from '../../lib/client/phone'
import type { NodeSystemData } from '../../lib/dashboard/node-system'
import type { DeviceTab } from '../../lib/devices'
import { DASH, duration, pct } from '../../lib/format'
import { appleModel } from '../../lib/hardware/apple'
import { later } from '../later'
import { usePoll } from '../poll'
import { REPORT_IS, SaveReport } from '../save-report'
import { tellPhone } from '../this-computer/own'
import { phoneWords, wayHome } from '../this-computer/words'
import { Button } from '../ui/button'
import { Section } from '../viz'
import { Access } from './access'
import { Group, type LineRow, Lines, Nothing, Setting, Wrong } from './kit'
import { BuiltOf, Columns, Levels, systemOf } from './light'
import { State } from './overview'

const NodeIosView = later(() => import('../../modules/system/view/node/ios'), 'NodeIosView')

// The phone or tablet the app runs on: its page, read from the phone itself.

/** The phone the app runs on, read each three seconds. */
export function useThisPhone(phone: Phone): { p: ThisPhone | null; link: Link } {
  const [p, setP] = useState<ThisPhone | null>(null)
  const link = useLink()
  const read = useCallback(
    () =>
      phone.read().then(
        (next) => {
          tellPhone(next)
          setP(next)
        },
        () => undefined,
      ),
    [phone],
  )
  useEffect(() => {
    void read()
  }, [read])
  usePoll(read, 3000, true, { own: true })
  return { p, link }
}

const since = (at: number | null): string =>
  at === null ? 'Not yet' : `${duration((Date.now() - at) / 1000)} ago`

/** The iPhone or iPad in the hand: its own word, and what only its app can do. */
export function OwnPhone({
  phone,
  p,
  link,
  tab,
  server,
}: {
  phone: Phone
  p: ThisPhone
  link: Link
  tab: DeviceTab
  /** What the server keeps of it, once it answers. */
  server: NodeSystemData | null
}) {
  const os = p.os.startsWith('iPad') ? 'ipados' : 'ios'
  const words = phoneWords(p, link)
  if (tab === 'software')
    return server === null ? (
      <Nothing>What Apple has made since shows when the server answers.</Nothing>
    ) : (
      <NodeIosView d={server} />
    )
  if (tab === 'settings')
    return (
      <div className="max-w-[46rem]">
        <Home phone={phone} p={p} link={link} />
        {server?.node.paired === true && <Access node={server.node.id} name={server.node.name} />}
        <Group title="When something is wrong" place="device/settings#When something is wrong">
          <Setting name="Report" what={REPORT_IS}>
            <SaveReport end />
          </Setting>
        </Group>
        <Group title="Leave" place="device/settings#Leave">
          <Setting name="Unpair" what="This app forgets your server. It asks you first.">
            <Button
              size="sm"
              variant="outline"
              className="text-danger-ink"
              onClick={() => void phone.unpair()}
            >
              Unpair…
            </Button>
          </Setting>
        </Group>
      </div>
    )
  return (
    <div className="flex flex-col gap-11">
      {words.tone === 'bad' && <Wrong>{words.sub}</Wrong>}
      <Columns>
        <Levels
          live
          battery={p.battery}
          storage={
            p.storage === null ? null : { totalBytes: p.storage.total, freeBytes: p.storage.free }
          }
        />
        <Section title="About it" place="device/overview#About it">
          <Lines
            rows={[
              { k: 'Model', v: appleModel(p.model) },
              { k: systemOf(os), v: p.os.replace(/^iPadOS |^iOS /, '') },
              { k: 'Daedalus', v: p.app },
              ...(p.battery?.lowPower === true ? [{ k: 'Low Power Mode', v: 'On' }] : []),
            ]}
          />
        </Section>
      </Columns>
      {server !== null && (
        <BuiltOf
          n={server.node}
          model={p.model}
          memory={p.memory}
          storage={p.storage?.total ?? null}
        />
      )}
      <Section title="With the app closed" place="device/overview#With the app closed">
        <Lines
          rows={[
            {
              k: 'It reports',
              v: p.background.allowed ? (
                'When iOS lets it'
              ) : (
                <State dot="warn">Off in iOS Settings</State>
              ),
            },
            { k: 'Last time', v: since(p.background.at) },
            ...(p.watch === null
              ? [{ k: 'Watch', v: 'None with the app' }]
              : [
                  {
                    k: p.watch.name,
                    v: `${pct(p.watch.battery)}, ${since(p.watch.at)}`,
                  },
                ]),
          ]}
        />
      </Section>
    </div>
  )
}

function Home({ phone, p, link }: { phone: Phone; p: ThisPhone; link: Link }) {
  const [busy, setBusy] = useState(false)
  const rows: LineRow[] = [
    ...wayHome(p, link),
    { k: 'Its id', ...(p.node === null ? { v: DASH } : { code: p.node }) },
  ]
  return (
    <Group title="Connection to home" place="device/settings#Connection to home">
      <Lines rows={rows} />
      <div className="mt-4 flex flex-wrap gap-2">
        <Button
          size="sm"
          variant="outline"
          aria-busy={busy}
          onClick={() => {
            if (busy) return
            setBusy(true)
            void phone.repair().finally(() => setBusy(false))
          }}
        >
          {busy ? 'Connecting…' : 'Connect again'}
        </Button>
        <Button size="sm" variant="outline" onClick={() => client.openWeb('/')}>
          Open in Safari
        </Button>
      </div>
    </Group>
  )
}
