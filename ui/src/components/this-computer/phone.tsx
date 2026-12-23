import { useCallback, useEffect, useState } from 'react'
import type { Phone, ThisPhone } from '../../lib/client/phone'
import { bytes, DASH, duration, pct } from '../../lib/format'
import { toneStyle } from '../../lib/tone'
import { PageHead } from '../page'
import { usePoll } from '../poll'
import { MONO } from '../tokens'
import { Button } from '../ui/button'
import { Board, BoardGrid, Chip, Facts, Stat, StatStrip } from '../viz'
import { Frame, OutOfReach, useWayBack } from './frame'
import { type Box, useBox } from './use-computer'
import { phoneWords } from './words'

const EDGES =
  'pt-[calc(1.5rem+env(safe-area-inset-top))] pb-[calc(2rem+env(safe-area-inset-bottom))] pl-[calc(1rem+env(safe-area-inset-left))] pr-[calc(1rem+env(safe-area-inset-right))]'

/** The iPhone or iPad the app runs on: what the app shows when the box does not answer. */
export function ThisPhonePage({ phone }: { phone: Phone }) {
  const [p, setP] = useState<ThisPhone | null>(null)
  const box = useBox(true)
  useWayBack(box, false)
  const read = useCallback(() => phone.read().then(setP, () => undefined), [phone])
  useEffect(() => {
    void read()
  }, [read])
  usePoll(read, 3000, true)
  return (
    <Frame scheme="system" className={EDGES}>
      {p === null ? (
        <p className="text-muted-foreground text-sm">Reading this device…</p>
      ) : (
        <Page p={p} box={box} />
      )}
    </Frame>
  )
}

function Page({ p, box }: { p: ThisPhone; box: Box }) {
  const words = phoneWords(p, box)
  const used = p.storage === null ? null : p.storage.total - p.storage.free
  return (
    <>
      <PageHead
        title={p.name}
        aside={
          <>
            <span className="flex items-center gap-2 text-[0.84rem]" style={toneStyle(words.tone)}>
              <span className="size-2 rounded-full bg-(--tone)" aria-hidden="true" />
              {words.title}
            </span>
            {box === 'here' && (
              <Button asChild size="sm" className="ml-auto">
                <a href="/">Open Daedalus</a>
              </Button>
            )}
          </>
        }
      >
        {words.sub}
      </PageHead>
      {box === 'away' && <OutOfReach />}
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
        <Board title="This device">
          <Facts
            list
            rows={[
              { k: 'Model', v: p.model },
              { k: 'System', v: p.os },
              { k: 'Memory', v: bytes(p.memory) },
              { k: 'App', v: p.app },
              ...(p.watch === null
                ? []
                : [{ k: 'Watch', v: `${p.watch.name} · ${pct(p.watch.battery)}` }]),
            ]}
          />
        </Board>
        <Board title="Connection">
          <Facts
            list
            rows={[
              { k: 'State', v: <Chip tone={words.tone}>{words.title}</Chip> },
              { k: 'Box', v: <span className={MONO}>{p.box}</span> },
              {
                k: 'Last heard from',
                v: p.handshake === null ? DASH : `${duration(p.handshake)} ago`,
              },
              ...(p.error === null ? [] : [{ k: 'Last error', v: p.error }]),
            ]}
          />
        </Board>
      </BoardGrid>
    </>
  )
}
