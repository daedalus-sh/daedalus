import { useCallback, useEffect, useRef, useState } from 'react'
import { client } from '../../lib/client'
import type { Ask, Computer, LogLine, ThisComputer } from '../../lib/client/computer'
import type { Tone } from '../../lib/tone'
import { usePoll } from '../poll'

const KEPT_LINES = 2000
const SAID_MS = 10_000

export type Line = LogLine & { from: 'service' | 'app' }

/** What the page works with: the last read, and the one way to ask. */
export type Here = {
  c: ThisComputer
  log: Line[]
  /** The agent's own share of one core, in percent, service and app together. */
  cpu: number | null
  ask: (what: Ask) => void
  join: (text: string, tunnel: boolean) => Promise<boolean>
  busy: boolean
}

type Spent = { pid: number; secs: number; at: number }

/** This computer, read each second while the page shows. */
export function useComputer(computer: Computer): {
  here: Here | null
  said: { text: string; tone: Tone } | null
} {
  const [c, setC] = useState<ThisComputer | null>(null)
  const [log, setLog] = useState<Line[]>([])
  const [cpu, setCpu] = useState<number | null>(null)
  const [busy, setBusy] = useState(false)
  const [said, setSaid] = useState<{ text: string; tone: Tone } | null>(null)
  const seen = useRef({ pid: 0, service: 0, own: 0 })
  const spent = useRef<Spent | null>(null)

  const read = useCallback(async () => {
    const at = seen.current
    const next = await computer.read({ service: at.service, own: at.own })
    const service = next.dashboard?.service
    // A service that restarted counts its lines from 1 again.
    const again = service !== undefined && at.pid !== 0 && service.pid !== at.pid
    const lines = [
      ...(again ? [] : (next.dashboard?.log ?? [])).map((l) => ({
        ...l,
        from: 'service' as const,
      })),
      ...next.app.log.map((l) => ({ ...l, from: 'app' as const })),
    ]
    seen.current = {
      pid: service?.pid ?? at.pid,
      service: again ? 0 : (next.dashboard?.log.at(-1)?.seq ?? at.service),
      own: next.app.log.at(-1)?.seq ?? at.own,
    }
    if (lines.length > 0)
      setLog((old) =>
        [...old, ...lines].sort((a, b) => a.at.localeCompare(b.at)).slice(-KEPT_LINES),
      )
    if (service !== undefined) {
      const now = {
        pid: service.pid,
        secs: service.cpu_secs + next.app.usage.cpu_secs,
        at: performance.now(),
      }
      const was = spent.current
      if (was !== null && was.pid === now.pid && now.at > was.at)
        setCpu(Math.max(0, ((now.secs - was.secs) / (now.at - was.at)) * 100_000))
      spent.current = now
    }
    setC(next)
  }, [computer])

  useEffect(() => {
    read().catch((e: unknown) => setSaid({ text: String(e), tone: 'bad' }))
  }, [read])
  usePoll(() => read().catch(() => undefined), 1000, true, { own: true })
  useEffect(() => {
    if (said === null) return
    const t = setTimeout(() => setSaid(null), SAID_MS)
    return () => clearTimeout(t)
  }, [said])

  const doing = async (what: Promise<string | null>): Promise<boolean> => {
    setBusy(true)
    try {
      const words = await what
      setSaid(words === null ? null : { text: words, tone: 'info' })
      await read()
      return true
    } catch (e) {
      setSaid({ text: String(e), tone: 'bad' })
      return false
    } finally {
      setBusy(false)
    }
  }
  if (c === null) return { here: null, said }
  return {
    here: {
      c,
      log,
      cpu,
      busy,
      ask: (what) => void doing(computer.ask(what)),
      join: (text, tunnel) => doing(computer.join(text, tunnel)),
    },
    said,
  }
}

export type Box = 'asking' | 'here' | 'away' | 'removed'

/** Whether the box answers this app, asked every five seconds. */
export function useBox(letIn: boolean): Box {
  const [box, setBox] = useState<Box>('asking')
  const ask = useCallback(async () => {
    const status = await client.bootstrap(AbortSignal.timeout(15_000)).then(
      (a) => a.status,
      () => 0,
    )
    setBox(status === 200 ? 'here' : status === 401 ? 'removed' : 'away')
  }, [])
  useEffect(() => {
    setBox('asking')
    if (letIn) void ask()
  }, [letIn, ask])
  usePoll(ask, 5000, letIn, { own: true })
  return box
}
