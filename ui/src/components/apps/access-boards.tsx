import { countryName } from '../../lib/country-name'
import { OutIcon } from '../out-icon'
// The Access tab's boards: where requests came from, who sent them, what
// they asked for, and what was refused.

import type { AccessWindow } from '../../lib/access-window'
import { cn } from '../../lib/cn'
import { type Tone, toneStyle } from '../../lib/tone'
import { FOOT } from '../tokens'
import { Button } from '../ui/button'
import { Board } from '../viz'
import type { AccessData } from './access'
import { Bars } from './access-bars'

export function CountriesBoard({
  access,
  lit,
  onPoint,
}: {
  access: AccessData
  lit: string | null
  onPoint: (code: string | null) => void
}) {
  return (
    <Board title="Countries" span={6}>
      <Bars
        lit={lit}
        onPoint={onPoint}
        rows={access.byCountry.map((c) => ({
          key: c.code,
          label: (
            <>
              {c.flag && (
                <span className="text-body leading-none" aria-hidden="true">
                  {c.flag}
                </span>
              )}
              {c.name === c.code ? countryName(c.code) : c.name}
            </>
          ),
          count: c.count,
        }))}
        total={access.total}
        tone="muted"
      />
    </Board>
  )
}

export function ClientsBoard({ access }: { access: AccessData }) {
  return (
    <Board title="Addresses" span={6}>
      <Bars
        rows={access.byClient.map((c) => ({
          key: c.ip,
          label: (
            <>
              {c.flag && (
                <span className="text-body leading-none" aria-hidden="true">
                  {c.flag}
                </span>
              )}
              <code>{c.ip}</code>
            </>
          ),
          count: c.count,
        }))}
        total={access.total}
        tone="muted"
      />
    </Board>
  )
}

export function PathsBoard({ access }: { access: AccessData }) {
  return (
    <Board title="What they asked for" span={6}>
      <Bars
        rows={access.byPath.map((p) => ({
          key: `${p.path}-${p.status}`,
          label: (
            <>
              <StatusCode code={p.status} />
              <code title={p.path}>{p.path}</code>
            </>
          ),
          count: p.count,
        }))}
        total={access.total}
        tone="muted"
      />
    </Board>
  )
}

export function AgentsBoard({ access }: { access: AccessData }) {
  return (
    <Board title="Browsers and bots" span={6}>
      <Bars
        rows={access.byAgent.map((a) => ({
          key: a.key,
          label: <span title={a.key}>{shortAgent(a.key)}</span>,
          count: a.count,
        }))}
        total={access.total}
        tone="muted"
      />
    </Board>
  )
}

export function RejectsBoard({
  access,
  grafanaUrl,
  range,
}: {
  access: AccessData
  grafanaUrl: string
  range: AccessWindow
}) {
  return (
    access.recentRejects.length > 0 && (
      <Board
        title="Refused lately"
        span={12}
        aside={
          <Button asChild variant="outline" size="sm">
            <a
              href={`${grafanaUrl}/d/s2-security/security?from=now-${range}&to=now`}
              target="_blank"
              rel="noreferrer"
              className="hover:no-underline"
            >
              Grafana <OutIcon />
            </a>
          </Button>
        }
      >
        <div className="flex max-h-[26rem] flex-col gap-0.5 overflow-y-auto text-ui">
          {access.recentRejects.map((r, i) => (
            // Phones: the four-column row has nowhere to go, so the
            // timestamp drops out and path + client share the width.
            <div
              key={`${r.ts}-${String(i)}`}
              className="grid grid-cols-[8.5rem_3rem_minmax(0,1fr)_auto] items-center gap-3 py-1 max-[34rem]:grid-cols-[3rem_minmax(0,1fr)] max-[34rem]:gap-y-0"
            >
              {/* Already formatted by the server — see RejectRow. */}
              <time
                className="font-mono text-note text-muted-foreground max-[34rem]:hidden"
                dateTime={r.ts}
              >
                {r.at}
              </time>
              <StatusCode code={r.status} />
              <span
                className="min-w-0 overflow-hidden font-mono text-note text-ellipsis whitespace-nowrap max-[34rem]:whitespace-normal max-[34rem]:[overflow-wrap:anywhere]"
                title={`${r.method} ${r.path}`}
              >
                <span className="text-muted-foreground">{r.method}</span> {r.path}
              </span>
              <span
                className="flex items-center gap-1.5 whitespace-nowrap text-subdued max-[34rem]:col-start-2"
                title={r.agent}
              >
                {r.flag && <span aria-hidden="true">{r.flag}</span>}
                <code>{r.ip}</code>
              </span>
            </div>
          ))}
        </div>
        <p className={FOOT}>
          4xx and 5xx from the tunnel. Most of this is background noise: the internet scans every
          public hostname for WordPress paths within hours of the DNS record appearing, and a 404 is
          the correct answer. The line worth reading is a <em>succeeding</em> request to somewhere
          unexpected.
        </p>
      </Board>
    )
  )
}

/** Status code, coloured by class. Keyed on the first digit so a code the
    dashboard has never seen still lands in the right bucket. */
const STATUS_TONE: Record<string, Tone> = { '4': 'warn', '5': 'bad' }

function StatusCode({ code }: { code: string }) {
  const tone = STATUS_TONE[code.slice(0, 1)]
  return (
    <span
      className={cn(
        'w-fit rounded-sm px-1.5 py-px font-mono text-note',
        tone === undefined
          ? 'bg-lifted text-subdued'
          : 'bg-[color-mix(in_oklch,var(--tone)_14%,transparent)] text-(--tone-ink)',
      )}
      style={tone === undefined ? undefined : toneStyle(tone)}
    >
      {code}
    </span>
  )
}

const BROWSER_NAME: Record<string, string> = { Edg: 'Edge', OPR: 'Opera' }
const OS_NAME: Record<string, string> = {
  'Windows NT': 'Windows',
  Macintosh: 'macOS',
  CrOS: 'ChromeOS',
}

/** Browser/bot out of a user-agent string. The full text is in the title. */
function shortAgent(ua: string): string {
  if (ua === '' || ua === '-') return 'No name'

  // Crawlers name themselves — Googlebot, GPTBot, bingbot, SemrushBot. Capture
  // the whole token, not the substring "bot", so three different crawlers do
  // not collapse into three identical rows.
  const bot = /([A-Za-z][A-Za-z0-9_.-]*(?:bot|crawler|spider))/i.exec(ua)
  if (bot) return bot[1] ?? 'bot'
  const tool = /^(curl|Wget|python-requests|Go-http-client|okhttp)/i.exec(ua)
  if (tool) return tool[1] ?? ''

  // Edge and Opera both carry a Chrome token as well, and it comes first — so
  // they have to be matched before it or every Edge visit reads as Chrome.
  const branded = /(Firefox|Edg|OPR)\/([0-9]+)/.exec(ua) ?? /(Chrome)\/([0-9]+)/.exec(ua)
  // Safari/604 is the WebKit build, not the browser version; Safari puts its
  // own in Version/.
  const safari = /Version\/([0-9]+)[^)]*Safari\//.exec(ua)

  let label: string
  if (branded) label = `${BROWSER_NAME[branded[1] ?? ''] ?? branded[1] ?? ''} ${branded[2] ?? ''}`
  else if (safari) label = `Safari ${safari[1] ?? ''}`
  else return ua.slice(0, 48)

  const os = /(Windows NT|Macintosh|iPhone|iPad|Android|Linux|CrOS)/.exec(ua)?.[1]
  return os === undefined ? label : `${label}, ${OS_NAME[os] ?? os}`
}
