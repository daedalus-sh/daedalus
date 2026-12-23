import { useCallback, useEffect, useState } from 'react'
import { client } from '../../lib/client'
import { type Link, useLink } from '../../lib/client/link'
import type { Phone, ThisPhone } from '../../lib/client/phone'
import { bytes, DASH, duration, pct } from '../../lib/format'
import { toneStyle } from '../../lib/tone'
import { PageHead } from '../page'
import { usePoll } from '../poll'
import { MONO } from '../tokens'
import { Button } from '../ui/button'
import { Board, BoardGrid, Chip, Facts, Stat, StatStrip } from '../viz'
import { Frame } from './frame'
import { phoneWords, wayHome } from './words'

const EDGES =
  'pt-[calc(1.5rem+env(safe-area-inset-top))] pb-[calc(2rem+env(safe-area-inset-bottom))] pl-[calc(1rem+env(safe-area-inset-left))] pr-[calc(1rem+env(safe-area-inset-right))]'

/**
 * The iPhone or iPad the app runs on, and its way home. Everything only the app
 * can do is here, so it works without the server.
 */
export function ThisPhonePage({ phone }: { phone: Phone }) {
  const [p, setP] = useState<ThisPhone | null>(null)
  const link = useLink()
  const read = useCallback(() => phone.read().then(setP, () => undefined), [phone])
  useEffect(() => {
    void read()
  }, [read])
  usePoll(read, 3000, true, { own: true })
  return (
    <Frame scheme="system" className={EDGES}>
      {p === null ? (
        <p className="text-muted-foreground text-sm">Reading this device…</p>
      ) : (
        <Page phone={phone} p={p} link={link} />
      )}
    </Frame>
  )
}

function ago(at: number | null): string {
  return at === null ? 'Not yet' : `${duration((Date.now() - at) / 1000)} ago`
}

function Page({ phone, p, link }: { phone: Phone; p: ThisPhone; link: Link }) {
  const words = phoneWords(p, link)
  const removed = link.trouble === 'removed'
  const used = p.storage === null ? null : p.storage.total - p.storage.free
  return (
    <>
      <PageHead
        title={p.name}
        aside={
          <>
            <span className="flex items-center gap-2 text-ui" style={toneStyle(words.tone)}>
              <span className="size-2 rounded-full bg-(--tone)" aria-hidden="true" />
              {words.title}
            </span>
            {!removed && (
              <Button asChild size="sm" className="ml-auto">
                <a href="/">Open Daedalus</a>
              </Button>
            )}
          </>
        }
      >
        {words.sub}
      </PageHead>
      <StatStrip>
        <Stat
          label="Battery"
          value={pct(p.battery?.percent)}
          sub={
            p.battery?.charging === true
              ? 'Charging'
              : p.battery?.lowPower === true
                ? 'Low Power Mode'
                : undefined
          }
        />
        <Stat label="Storage free" value={bytes(p.storage?.free)} sub={`${bytes(used)} used`} />
      </StatStrip>
      <BoardGrid>
        <Board title="Way home">
          <Facts list rows={wayHome(p, link)} />
          <WayHome phone={phone} removed={removed} />
        </Board>
        <Board title="This device">
          <Facts
            list
            rows={[
              { k: 'Model', v: p.model },
              { k: 'System', v: p.os },
              { k: 'Memory', v: bytes(p.memory) },
              { k: 'App', v: p.app },
              { k: 'Its id', v: p.node === null ? DASH : <Value>{p.node}</Value> },
            ]}
          />
        </Board>
        <Board title="With the app closed">
          <Facts
            list
            rows={[
              {
                k: 'Reports',
                v: p.background.allowed ? (
                  'When iOS allows'
                ) : (
                  <Chip tone="warn">Off in iOS Settings</Chip>
                ),
              },
              { k: 'Last one', v: ago(p.background.at) },
              {
                k: 'Watch',
                v:
                  p.watch === null
                    ? 'None with the app'
                    : `${p.watch.name}, ${pct(p.watch.battery)}`,
              },
              ...(p.watch === null ? [] : [{ k: 'Watch reported', v: ago(p.watch.at) }]),
            ]}
          />
        </Board>
      </BoardGrid>
    </>
  )
}

/** A value a person may want to copy. */
function Value({ children }: { children: string }) {
  return <span className={`${MONO} [overflow-wrap:anywhere]`}>{children}</span>
}

function WayHome({ phone, removed }: { phone: Phone; removed: boolean }) {
  const [busy, setBusy] = useState(false)
  if (removed)
    return (
      <div className="mt-4">
        <Button onClick={() => void phone.unpair()}>Pair again</Button>
      </div>
    )
  const repair = () => {
    if (busy) return
    setBusy(true)
    void phone.repair().finally(() => setBusy(false))
  }
  return (
    <div className="mt-4 flex flex-wrap gap-2">
      <Button size="sm" variant="outline" aria-busy={busy} onClick={repair}>
        {busy ? 'Connecting…' : 'Connect again'}
      </Button>
      <Button size="sm" variant="outline" onClick={() => client.openWeb('/')}>
        Open in Safari
      </Button>
      <Button size="sm" variant="destructive" onClick={() => void phone.unpair()}>
        Unpair
      </Button>
    </div>
  )
}
