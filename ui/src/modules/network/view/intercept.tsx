import { Ago } from '../../../components/ago'
import { LogBoard } from '../../../components/logs'
import { Changelog, VersionAside } from '../../../components/release-notes'
import { compareOf, Open, ServiceHead, verdictOf } from '../../../components/service-head'
import {
  Board,
  BoardGrid,
  Chip,
  Columns,
  Facts,
  Measures,
  Pulse,
  type Tone,
} from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { bytes, DASH, ms, num } from '../../../lib/format'
import type { NetworkData } from '../data'
import { RequestTable } from './intercept-requests'
import { AXIS, CAPTION, EMPTY, FOOT, LIVE, MAIN, MONO, NOTE, ROW, ROWS, SIDE } from './shared'

// ── Intercept: the box's own man-in-the-middle ─────────────────────────────
//
// What the attached containers send out and what comes back. The proxy is the
// subject, so the header is its software; then the reading (traffic, who is
// attached, what answers instead of the upstream), the requests themselves,
// and the reference (the CA, the release notes, the logs) last.

type Intercept = Extract<NetworkData, { tab: 'intercept' }>
type D = Intercept

export function InterceptView({ data: d }: { data: Intercept }) {
  return (
    <>
      <ServiceHead
        logo="/icon-mitmproxy.png"
        name="mitmproxy"
        version={d.version}
        versionNote="pinned in stacks/intercept"
        verdict={d.reachable ? verdictOf(d.gap) : { label: 'not answering', tone: 'bad' as Tone }}
        compare={compareOf(d.gap, 'from the image tag')}
        lede={
          <>
            The containers attached here send their outbound HTTP and HTTPS through mitmproxy, which
            decrypts each request with a CA only they trust, records it, and passes it on. A rule
            can answer a request itself instead, which is how an upstream gets mocked.
          </>
        }
        actions={<Open name="mitmweb" host="mitm" />}
      />

      <BoardGrid>
        <TrafficBoard d={d} />
        <TenantsBoard d={d} />
      </BoardGrid>

      <div className="mt-4">
        <RequestTable recent={d.recent} multiTenant={d.tenants.length > 1} />
      </div>

      <div className="mt-4">
        <BoardGrid>
          <RulesBoard d={d} />
          <HostsBoard d={d} />
          <CaBoard d={d} />
          <Changelog
            gap={d.gap}
            span={12}
            title="mitmproxy"
            aside={<VersionAside version={d.version} behind={d.gap.behind.length} />}
            foot={
              <p className={FOOT}>
                The proxy, its web UI and the addon API share one image, pinned in{' '}
                <span className={MONO}>stacks/intercept</span>. A restart drops every request held
                in memory, here and in mitmweb, and the tenants lose their outbound HTTP for the
                seconds it takes.
              </p>
            }
          />
          <LogBoard
            source={{ container: 'intercept' }}
            title="intercept logs"
            foot={
              <p className={FOOT}>
                One JSON line per finished request (tenant, method, host, path, status, time), plus
                mitmproxy’s own warnings. The history the request table above cannot keep.
              </p>
            }
            neighbours={[
              {
                source: { unit: 'intercept-ca.service' },
                label: 'CA',
                role: 'mints the CA and the tenants’ trust bundle',
                note: 'Runs at every boot before the proxy: mints the CA once into machine state, then rebuilds the bundle the tenants read (the system roots plus that CA). A tenant failing TLS on every host after a rotation is waiting for its own restart.',
              },
            ]}
          />
        </BoardGrid>
      </div>
    </>
  )
}

function TrafficBoard({ d }: { d: D }) {
  const failedTone: Tone | undefined = (d.day.failed ?? 0) > 0 ? 'warn' : undefined
  return (
    <Board
      title="Traffic"
      icon="⇄"
      span={8}
      aside={
        <span className={LIVE}>
          <Pulse on={d.reachable} tone={d.reachable ? 'ok' : 'bad'} />
          {d.reachable ? (
            d.startedAt === null ? (
              'answering'
            ) : (
              <>
                up since <Ago at={d.startedAt * 1000} />
              </>
            )
          ) : (
            'proxy not answering'
          )}
        </span>
      }
    >
      <Measures
        items={[
          { k: 'requests, 24 h', v: d.day.flows === null ? DASH : num(d.day.flows) },
          {
            k: 'not passed cleanly',
            v: d.day.failed === null ? DASH : num(d.day.failed),
            tone: failedTone,
          },
          { k: 'rules', v: String(d.rules.length) },
          { k: 'tenants', v: String(d.tenants.length) },
        ]}
      />
      <Columns
        points={d.hourly.map((p) => ({
          label: new Date(p.t * 1000).toISOString().slice(11, 16),
          value: p.flows,
          failed: p.failed,
        }))}
        height={96}
        empty="no traffic recorded yet"
      />
      {d.hourly.length > 0 && (
        <p className={AXIS}>
          <span>{d.firstDay ?? ''}</span>
          <span>requests per hour, the ones that did not pass cleanly in red</span>
          <span>now</span>
        </p>
      )}
      <p className={FOOT}>
        Counted by the proxy’s addon and scraped by Prometheus, so the day survives a restart. “Not
        passed cleanly” is a request the proxy refused, one that failed on the way, or a TLS
        handshake a tenant refused. An upstream’s own 4xx or 5xx is its answer, passed through, and
        counts as clean.
      </p>
    </Board>
  )
}

function TenantsBoard({ d }: { d: D }) {
  return (
    <Board
      title="Attached"
      icon="panels"
      span={4}
      aside={<span className={NOTE}>{d.tenants.length} containers</span>}
    >
      {d.tenants.length === 0 ? (
        <p className={EMPTY}>nothing attached</p>
      ) : (
        <ul className={ROWS}>
          {d.tenants.map((t) => (
            <li key={t.name} className={cn(ROW, 'flex-wrap')}>
              <span className={cn(MAIN, MONO)} title={t.note}>
                {t.name}
              </span>
              {!t.declared && <Chip tone="warn">not declared</Chip>}
              {t.up === false && <Chip tone="bad">down</Chip>}
              <span className={SIDE}>
                {num(t.flows)} req{t.errors > 0 ? ` · ${num(t.errors)} failed` : ''}
              </span>
              {t.note !== '' && (
                <span className="w-full text-[0.72rem] text-muted-foreground">{t.note}</span>
              )}
              <span className="w-full text-[0.72rem] text-muted-foreground tabular-nums">
                {t.lastSeen === null ? (
                  'no request since the proxy started'
                ) : (
                  <>
                    last <Ago at={t.lastSeen * 1000} />
                  </>
                )}
                {t.avgMs !== null && ` · avg ${ms(t.avgMs)}`}
                {t.received > 0 && ` · ${bytes(t.received)} in`}
              </span>
            </li>
          ))}
        </ul>
      )}
      <p className={FOOT}>
        Attached in nix, one line in the container’s own module:{' '}
        <code>fleet.intercept.tenants.&lt;name&gt;.note</code>. That gives it the proxy’s bridge,
        the proxy variables and trust in the CA; removing the line puts it back on its own path.
        Counts are since the proxy started. A <b>not declared</b> row is a container that found the
        proxy by itself.
      </p>
    </Board>
  )
}

function RulesBoard({ d }: { d: D }) {
  return (
    <Board
      title="Rules"
      icon="⑂"
      span={4}
      aside={
        <span className={NOTE}>
          {d.rules.length === 0 ? 'passthrough' : `${String(d.rules.length)} active`}
        </span>
      }
    >
      {d.rules.length === 0 ? (
        <p className={EMPTY}>No rules: every request goes upstream unchanged.</p>
      ) : (
        <ul className={ROWS}>
          {d.rules.map((r) => (
            <li key={r.id} className={cn(ROW, 'flex-wrap')}>
              <span className={cn(MAIN, MONO)} title={r.match}>
                {r.id}
              </span>
              {r.hits !== undefined && (
                <span className={SIDE}>
                  {num(r.hits)} {r.hits === 1 ? 'hit' : 'hits'}
                </span>
              )}
              {r.action !== '' && (
                <span className="w-full text-[0.72rem] text-muted-foreground">{r.action}</span>
              )}
            </li>
          ))}
        </ul>
      )}
      <p className={FOOT}>
        A rule is a mitmproxy script that answers a request in place of the upstream, or changes
        what the upstream said: a canned response, a delay, an error. One file each, in{' '}
        <code>stacks/intercept/assets/addons/rules</code>, described by its docstring; each one is a
        commit and a rebuild like any other change to the box. Hits are since the proxy started.
      </p>
    </Board>
  )
}

function HostsBoard({ d }: { d: D }) {
  return (
    <Board
      title="Where they go"
      icon="◍"
      span={4}
      aside={<span className={NOTE}>{d.hosts.length} hosts</span>}
    >
      {d.hosts.length === 0 ? (
        <p className={EMPTY}>no requests since the proxy started</p>
      ) : (
        <ul className={ROWS}>
          {d.hosts.slice(0, 12).map((h) => (
            <li key={h.host} className={ROW}>
              <span className={cn(MAIN, MONO)}>{h.host}</span>
              <span className={SIDE}>{num(h.flows)}</span>
            </li>
          ))}
        </ul>
      )}
      <p className={FOOT}>Hosts by requests since the proxy started, every tenant together.</p>
    </Board>
  )
}

function CaBoard({ d }: { d: D }) {
  return (
    <Board title="Certificate authority" icon="⛨" span={4}>
      <Facts
        rows={[
          { k: 'Subject', v: d.ca?.subject ?? DASH },
          { k: 'Expires', v: d.caExpires ?? DASH },
          {
            k: 'SHA-256',
            v: <span className={cn(MONO, 'text-[0.7rem]')}>{d.ca?.fingerprint ?? DASH}</span>,
          },
        ]}
      />
      <p className={FOOT}>
        mitmproxy signs a certificate for each host a tenant asks for with this CA, minted on the
        box by <code>intercept-ca</code> and kept in machine state. Only the attached containers
        trust it; the host and every other device do not. Whoever holds its key can impersonate any
        host to them, so rotating it is deleting the directory and restarting the CA unit, the proxy
        and each tenant.
      </p>
      <p className={CAPTION}>
        Tenants read it from <code>/etc/intercept</code>: <code>ca.crt</code> alone, and{' '}
        <code>ca-bundle.crt</code> with the system roots.
      </p>
    </Board>
  )
}
