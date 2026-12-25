import { useCallback, useEffect, useRef, useState } from 'react'
import type { LogLine } from '../../host/controller/generated'
import type { Ask, Computer, ThisComputer } from '../../lib/client/computer'
import { errorText } from '../../lib/redact'
import type { Tone } from '../../lib/tone'
import { usePoll } from '../poll'
import { tellComputer } from './own'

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
  /** Asked for its answer alone, which is not said anywhere else. */
  tell: Computer['ask']
  removal: Computer['removal']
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
  const [failed, setFailed] = useState<Error | null>(null)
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
    tellComputer(next)
    setC(next)
  }, [computer])

  useEffect(() => {
    read().catch((e: unknown) => setFailed(e instanceof Error ? e : new Error(String(e))))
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
      setSaid({ text: errorText(e), tone: 'bad' })
      return false
    } finally {
      setBusy(false)
    }
  }
  // Let in from here: the pages start again, with the server behind them.
  const was = useRef<boolean | null>(null)
  useEffect(() => {
    if (c === null) return
    if (was.current === false && c.device !== null) window.location.replace('/')
    was.current = c.device !== null
  }, [c])
  // Nothing to show yet and the first read broke: the page says so, and offers a report.
  if (c === null && failed !== null) throw failed
  if (c === null) return { here: null, said }
  return {
    here: {
      c,
      log,
      cpu,
      busy,
      ask: (what) => void doing(computer.ask(what)),
      tell: (what) => computer.ask(what),
      removal: () => computer.removal(),
      join: (text, tunnel) => doing(computer.join(text, tunnel)),
    },
    said,
  }
}
