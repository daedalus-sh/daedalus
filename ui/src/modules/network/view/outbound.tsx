import { Container, Globe } from 'lucide-react'
import { Figure, TWO } from '../../../components/figure'
import { Face } from '../../../components/home/rows'
import { LogBoard } from '../../../components/logs'
import { PageState } from '../../../components/parts'
import { useNow } from '../../../components/poll'
import { Changelog } from '../../../components/release-notes'
import { useAddress } from '../../../components/server/addresses'
import { LinkRow, ServiceHead } from '../../../components/service-head'
import { EMPTY } from '../../../components/tokens'
import { Days, Dot, Facts, Section } from '../../../components/viz'
import { called } from '../../../lib/called'
import { DASH, flagOf, num, pct } from '../../../lib/format'
import { dated, dayOf } from '../../../lib/home'
import type { NetworkData } from '../data'
import feeds from '../feeds.json'

// Server › Network › Going out: the VPNs that some services go out through, each with where it comes
// out, how it held, and who is without internet when it drops.

type Outbound = Extract<NetworkData, { tab: 'outbound' }>
type Tunnel = Outbound['tunnels'][number]

export function OutboundView({ data: d }: { data: Outbound }) {
  const down = d.tunnels.filter((t) => t.up === false)
  const unknown = d.tunnels.some((t) => t.up === null)
  const ending = d.tunnels.filter((t) => t.expiryDays < 30)
  const n = d.tunnels.length
  const behind = d.gluetun.behind.length
  if (n === 0)
    return (
      <p className="m-0 text-muted-foreground text-ui">
        {d.note ?? 'Nothing goes out through a VPN.'}
      </p>
    )
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot
            state={down.length > 0 ? 'bad' : ending.length > 0 ? 'warn' : unknown ? 'off' : 'ok'}
          />
          {down.length > 0
            ? `${down.map(nameOf).join(' and ')} ${down.length === 1 ? 'is' : 'are'} not connected`
            : ending.length > 0
              ? `The key of ${ending.map(nameOf).join(' and ')} ends soon`
              : unknown
                ? 'Not every VPN could be read now'
                : n === 1
                  ? 'The VPN is connected'
                  : `${n === 2 ? 'Both' : `All ${num(n)}`} VPNs are connected`}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-gluetun.svg"
        name="Gluetun"
        version={d.gluetun.running}
        versionNote={
          d.gluetun.builtOn === null
            ? 'what it wrote when it started'
            : `what it wrote when it started; built ${dated(d.gluetun.builtOn)}`
        }
        verdict={
          d.gluetun.running === null
            ? { label: 'Not known', tone: 'muted' }
            : behind === 0
              ? { label: 'Newest', tone: 'ok' }
              : { label: `${num(behind)} behind`, tone: 'warn' }
        }
        lede="Holds the VPNs"
      />
      <LinkRow
        links={[
          { label: 'Gluetun', href: `https://github.com/${feeds.gluetun.repo}` },
          { label: 'Proton VPN account', href: 'https://account.protonvpn.com/downloads' },
        ]}
      />
      <div className="flex flex-col gap-11">
        {d.tunnels.map((t) => (
          <Exit key={t.key} t={t} />
        ))}
      </div>
      <Changelog
        build={d.gluetun}
        foot={
          <p className="explain">
            Changes and not versions: this is built from the newest code, because the last version
            has a fault with the open port that would stop the downloads.
          </p>
        }
      />
      <Changelog
        gap={d.exporter}
        title={called('gluetun-exporter')}
        foot={
          <p className="explain">
            What was published. It does not say which version runs here: it is in none of its
            answers.
          </p>
        }
      />
      <LogBoard
        source={{ container: d.tunnels[0]?.container ?? 'gluetun' }}
        title={`The VPN of ${nameOf(d.tunnels[0])} wrote`}
        neighbours={d.tunnels.flatMap((t, i) => [
          ...(i === 0
            ? []
            : [
                {
                  source: { container: t.container },
                  label: called(t.container),
                  role: `The VPN of ${nameOf(t)}`,
                  note: 'When it cannot connect it starts again and again, and still counts as running: this is where that is seen.',
                },
              ]),
          {
            source: { container: t.exporter },
            label: called(t.exporter),
            role: `Measures the VPN of ${nameOf(t)}`,
            note: 'Asks the VPN every 30 seconds if it is connected. The days above and the alert come from it.',
          },
        ])}
      />
    </>
  )
}

/** Whose VPN it is. The first one, for the downloads, has no name of its own. */
const nameOf = (t: Tunnel | undefined): string =>
  t?.container.replace(/^gluetun-?/, '') || 'downloads'

/** `🇨🇭 Zurich, Switzerland`. */
const comesOut = (where: string, country: string | null): string => {
  const said = [where, country].filter((x) => x !== null && x !== DASH).join(', ')
  return said === '' ? DASH : [flagOf(country), said].filter((x) => x !== null).join(' ')
}

function Exit({ t }: { t: Tunnel }) {
  const now = useNow(true)
  const who = useAddress()
  const day = (s: string | undefined) =>
    s === undefined || now === null ? s : dayOf(Date.parse(`${s}T12:00`) / 1000, now)
  const where = place(t.exit.city, t.exit.region)
  const riders = t.tenants.filter((c) => c.name !== t.exporter)
  return (
    <Section
      title={`For ${nameOf(t)}`}
      aside={
        where === DASH
          ? undefined
          : [flagOf(t.exit.country), where].filter((x) => x !== null).join(' ')
      }
    >
      <div className={TWO}>
        <div className="flex min-w-0 flex-col gap-6">
          <Figure
            title="Connected"
            value={t.uptime7d === null ? undefined : `${pct(t.uptime7d * 100, 2)} in 7 days`}
            from={day(t.daily[0]?.date)}
            to={day(t.daily.at(-1)?.date)}
          >
            {t.daily.length === 0 ? (
              <p className={EMPTY}>Nothing was measured yet</p>
            ) : (
              <Days
                days={t.daily.map((d) => ({
                  label: day(d.date) ?? d.date,
                  // A minute at night, when the router starts again, is a good day.
                  state: d.uptime > 0.99 ? 'ok' : d.uptime > 0.95 ? 'warn' : 'bad',
                  note: `${pct(d.uptime * 100, 2)} connected`,
                }))}
              />
            )}
          </Figure>
          <div>
            <p className="m-0 mb-3 font-semibold text-ui">Goes out through it</p>
            <ul className="m-0 flex list-none flex-wrap gap-x-5 gap-y-3 p-0">
              {riders.map((c) => {
                const { name, owner } = who(c.name)
                return (
                  <li key={c.name} className="inline-flex items-center gap-2 text-ui">
                    <Face owner={owner} icon={Container} size={24} />
                    {owner?.kind === 'app' ? name : called(name)}
                    {c.up !== true && (
                      <span className="inline-flex items-center gap-1.5 text-muted-foreground">
                        <Dot state={c.up === null ? 'off' : 'bad'} />
                        {c.up === null ? 'Not known' : 'Stopped'}
                      </span>
                    )}
                  </li>
                )
              })}
            </ul>
          </div>
        </div>
        <Facts
          list
          rows={[
            {
              k: 'Now',
              v: (
                <span className="inline-flex items-center gap-2">
                  <Dot state={t.up === null ? 'off' : t.up ? 'ok' : 'bad'} />
                  {t.up === null ? 'Not known' : t.up ? 'Connected' : 'Not connected'}
                </span>
              ),
            },
            {
              k: 'Comes out in',
              v: comesOut(where, t.exit.country),
            },
            { k: 'Seen from outside as', v: t.exit.ip ?? 'Not known' },
            { k: 'Company', v: t.exit.org ?? 'Not known' },
            {
              k: 'Time zone',
              v: t.exit.timezone?.split('/').pop()?.replace(/_/g, ' ') ?? 'Not known',
            },
            {
              k: 'VPN from',
              v: (
                <span className="inline-flex items-center gap-2 align-top">
                  {t.provider === 'ProtonVPN' ? (
                    <img src="/icon-protonvpn.svg" alt="" width={16} height={16} />
                  ) : (
                    <Globe size={16} aria-hidden="true" />
                  )}
                  {t.provider}
                </span>
              ),
            },
            ...(t.portForwarding
              ? [{ k: 'Open port', v: t.port === null ? 'None yet' : String(t.port) }]
              : []),
            {
              k: 'Its key ends',
              v: (
                <span className="inline-flex items-center gap-2">
                  {t.expiryDays < 30 && <Dot state={t.expiryDays < 0 ? 'bad' : 'warn'} />}
                  {`${dated(t.keyExpiry)}, ${t.expiryDays < 0 ? `${num(-t.expiryDays)} days ago` : `in ${num(t.expiryDays)} days`}`}
                </span>
              ),
            },
          ]}
        />
      </div>
      <p className="explain">
        {`When this VPN drops, what goes out through it has no internet: nothing leaves another way. A mail reminds you 30 and 7 days before its key ends. How to renew it is written at the top of ${t.runbook}.`}
      </p>
    </Section>
  )
}

/** "Miami, Florida", but not "Zürich, Zurich": a city that is its own region is said once. */
function place(city: string | null, region: string | null): string {
  const fold = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
  if (city === null || city === '') return region ?? DASH
  if (region === null || region === '' || fold(region) === fold(city)) return city
  return `${city}, ${region}`
}
