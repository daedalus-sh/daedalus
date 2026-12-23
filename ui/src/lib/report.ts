import { readPages } from '../components/log/read'
import { AGENT_VERSION } from '../host/controller/generated/constants'
import { client } from './client'
import { askBody, canReadLogs, LOG_REQUEST } from './log-counts'
import { problems, wholeError } from './problems'
import { redactSecrets } from './redact'
import { type TextFile, zip } from './zip'

// The file a person sends when something went wrong: what these pages know, and the logs of what
// they stand on. Nothing is sent from here; it is saved, and the person decides.

const where = () =>
  client.computer !== null
    ? 'the app on a computer'
    : client.phone !== null
      ? 'the phone app'
      : 'a browser'

async function serverLog(): Promise<TextFile | null> {
  if (!canReadLogs()) return null
  const res = await fetch('/api/log-viewer', {
    ...LOG_REQUEST,
    signal: AbortSignal.timeout(15_000),
    body: askBody(
      { source: { unit: 'daedalus-controller.service' }, window: '24h', filter: '' },
      { live: false },
    ),
  })
  if (!res.ok || res.body === null) throw new Error(`The log reader said ${res.status}`)
  const lines: string[] = []
  await readPages(res.body, (entries) => {
    for (const e of entries)
      lines.push(
        `${new Date(Number(BigInt(e.atNs) / 1_000_000n)).toISOString()} ${e.level ?? ''} ${e.line}`,
      )
  })
  return { name: 'server.log', text: lines.sort().join('\n') }
}

/** A part that cannot be read says so in its place: the rest is still worth sending. */
async function part(name: string, read: () => Promise<TextFile[]>): Promise<TextFile[]> {
  try {
    return await read()
  } catch (e) {
    return [{ name: `${name} (not read).txt`, text: wholeError(e) }]
  }
}

export async function reportFiles(error: unknown, now: Date): Promise<TextFile[]> {
  const { computer } = client
  const more = await Promise.all([
    part('computer', async () => (computer === null ? [] : await computer.report())),
    part('server', async () => [await serverLog()].filter((f) => f !== null)),
  ])
  const about = [
    `Daedalus ${AGENT_VERSION}, in ${where()}`,
    `Saved ${now.toISOString()}`,
    `Page ${window.location.pathname}${window.location.search}`,
    `Server ${client.host() || 'none'}`,
    `Window ${window.innerWidth} by ${window.innerHeight}`,
    navigator.userAgent,
  ]
  return [
    { name: 'about.txt', text: about.join('\n') },
    ...(error === undefined ? [] : [{ name: 'error.txt', text: wholeError(error) }]),
    ...(problems().length === 0 ? [] : [{ name: 'problems.txt', text: problems().join('\n\n') }]),
    ...more.flat(),
  ].map((f) => ({ ...f, text: redactSecrets(f.text) }))
}

function base64(bytes: Uint8Array): string {
  let s = ''
  for (let i = 0; i < bytes.length; i += 0x8000)
    s += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  return btoa(s)
}

/** Saves it, and says where. Null when the person changed their mind. */
export async function saveReport(error?: unknown): Promise<string | null> {
  const now = new Date()
  const bytes = zip(await reportFiles(error, now), now)
  if (client.computer !== null)
    return client.computer.ask({ do: 'save_report', data: base64(bytes) })
  const name = `Daedalus report ${now.toISOString().slice(0, 16).replace(/[T:]/g, '-')}.zip`
  const file = new File([bytes], name, { type: 'application/zip' })
  if (client.phone !== null) {
    try {
      await navigator.share({ files: [file] })
    } catch (e) {
      if (e instanceof Error && e.name === 'AbortError') return null
      throw e
    }
    return 'Shared.'
  }
  const url = URL.createObjectURL(file)
  const a = document.createElement('a')
  a.href = url
  a.download = name
  a.click()
  setTimeout(() => URL.revokeObjectURL(url), 60_000)
  return 'Saved in your downloads.'
}
