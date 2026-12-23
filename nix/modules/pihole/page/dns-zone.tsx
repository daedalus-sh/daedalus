import { TWO } from '@daedalus/ui/components/figure'
import { LinkRow, ServiceHead } from '@daedalus/ui/components/service-head'
import { Dot, Facts, Section } from '@daedalus/ui/components/viz'
import { num, since } from '@daedalus/ui/lib/format'
import { dated } from '@daedalus/ui/lib/home'
import type { NetworkData } from '@daedalus/ui/modules/network/data'
import { Records } from './dns-zone-table'

// The domain, as everybody else sees it: whose it is and until when, its mail, and every record.

export type Zone = Extract<NetworkData, { tab: 'dns' }>['zone']

/** Under this it needs somebody: a domain that ends takes every address with it. */
const SOON = 45

export function ZoneView({ d }: { d: Zone }) {
  const { registration: reg } = d
  const days = reg.expiresIn === null ? null : Math.floor(reg.expiresIn / 86400)
  return (
    <>
      <ServiceHead
        logo="/icon-cloudflare.svg"
        name={d.domain}
        version={reg.registrar}
        versionNote="who it is bought from, asked of the registry"
        verdict={
          days === null
            ? { label: 'Not known', tone: 'muted' }
            : days < 0
              ? { label: 'Ended', tone: 'bad' }
              : { label: `${num(days)} days left`, tone: days < SOON ? 'warn' : 'ok' }
        }
        lede="Every address is a name under it"
      />
      <LinkRow
        links={[
          {
            label: 'Cloudflare, its records',
            href: `https://dash.cloudflare.com/?to=/:account/${d.domain}/dns`,
          },
          ...(reg.registrarUrl === null
            ? []
            : [{ label: reg.registrar ?? 'Where it is bought', href: reg.registrarUrl }]),
          {
            label: 'Namecheap, this domain',
            href: `https://ap.www.namecheap.com/Domains/DomainControlPanel/${d.domain}/advancedns`,
          },
          {
            label: 'The registry',
            href: `https://rdap.identitydigital.services/rdap/domain/${d.domain}`,
          },
        ]}
      />
      {d.note !== null && <p className="m-0 mb-9 text-muted-foreground text-ui">{d.note}</p>}
      <div className="flex flex-col gap-11">
        <Astray d={d} />
        <div className={TWO}>
          <Owned d={d} days={days} />
          <AtCloudflare d={d} />
        </div>
        <Mail d={d} />
        <Records d={d} />
      </div>
    </>
  )
}

/** Where the three lists of names do not say the same. Nothing when they do. */
function Astray({ d }: { d: Zone }) {
  const rows = [
    {
      k: 'Public, but unknown at home',
      v: d.drift.publishedWithoutLan,
      why: 'At home it opens only over the internet.',
    },
    {
      k: 'Known at home, but nothing answers',
      v: d.drift.lanWithoutRoute,
      why: 'The web door has no page for it. That is right for a name used by games or the VPN.',
    },
    {
      k: 'Public, but no app owns it',
      v: d.drift.tunnelWithoutApp,
      why: 'It was made by hand, so it is not taken away by itself.',
    },
  ].filter((r) => r.v.length > 0)
  if (rows.length === 0) return null
  return (
    <Section title="Worth a look">
      <Facts list rows={rows.map((r) => ({ k: r.k, v: r.v.join(', ') }))} />
      <div className="explain">
        {rows.map((r) => (
          <p key={r.k} className="m-0">{`${r.k}: ${r.why}`}</p>
        ))}
      </div>
    </Section>
  )
}

function Owned({ d, days }: { d: Zone; days: number | null }) {
  const { registration: reg } = d
  const locked = reg.status.some((s) => s.includes('transfer prohibited'))
  return (
    <Section title="Yours until">
      <Facts
        list
        rows={[
          {
            k: 'Ends',
            v: (
              <span className="inline-flex items-center gap-2">
                {days !== null && days < SOON && <Dot state={days < 0 ? 'bad' : 'warn'} />}
                {reg.expiresOn === null
                  ? 'Not known'
                  : `${dated(reg.expiresOn)}${days === null ? '' : `, in ${num(days)} days`}`}
              </span>
            ),
          },
          { k: 'Bought from', v: reg.registrar ?? 'Not known' },
          {
            k: 'First bought',
            v: reg.registeredAgo === null ? 'Not known' : since(reg.registeredAgo),
          },
          { k: 'Last changed', v: reg.changedAgo === null ? 'Not known' : since(reg.changedAgo) },
          {
            k: 'Safe from being moved away',
            v:
              reg.status.length === 0 ? (
                'Not known'
              ) : locked ? (
                'Yes'
              ) : (
                <span className="inline-flex items-center gap-2">
                  <Dot state="warn" />
                  No
                </span>
              ),
          },
        ]}
      />
      {reg.note !== null && <p className="m-0 mt-3 text-muted-foreground text-ui">{reg.note}</p>}
    </Section>
  )
}

function AtCloudflare({ d }: { d: Zone }) {
  const { registration: reg, cf } = d
  return (
    <Section title="At Cloudflare">
      <Facts
        list
        rows={[
          { k: 'State', v: cf.status === 'active' ? 'In use' : (cf.status ?? 'Not known') },
          { k: 'Plan', v: cf.plan ?? 'Not known' },
          { k: 'Records', v: cf.records === null ? 'Could not be read now' : num(cf.records) },
          {
            k: 'Answers are signed (DNSSEC)',
            v: reg.signed === null ? 'Not known' : reg.signed ? 'Yes' : 'No',
          },
          { k: 'Name servers', v: reg.nameservers.join(', ') || 'Not known' },
        ]}
      />
    </Section>
  )
}

function Mail({ d }: { d: Zone }) {
  if (d.mail.length === 0)
    return (
      <Section title="Mail">
        <p className="m-0 text-muted-foreground text-ui">This domain receives no mail.</p>
      </Section>
    )
  return (
    <Section title="Mail">
      <div className={TWO}>
        {d.mail.map((m) => (
          <div key={m.domain} className="min-w-0">
            <p className="m-0 mb-3 font-semibold text-ui">{m.domain}</p>
            <Facts
              list
              rows={[
                { k: 'Arrives at', v: m.mx.join(', ') || 'Nowhere' },
                {
                  k: 'Who may send (SPF)',
                  v: m.spf === null ? <Missing /> : (m.spf.include[0] ?? 'Set'),
                },
                {
                  k: 'Signed (DKIM)',
                  v:
                    m.dkim === 0 ? (
                      <Missing />
                    ) : (
                      `With ${num(m.dkim)} ${m.dkim === 1 ? 'key' : 'keys'}`
                    ),
                },
                {
                  k: 'A forged mail (DMARC)',
                  v:
                    m.dmarc === null ? (
                      <Missing />
                    ) : m.dmarc.policy === 'reject' ? (
                      'Is refused'
                    ) : m.dmarc.policy === 'quarantine' ? (
                      'Goes to spam'
                    ) : (
                      (m.dmarc.policy ?? 'Set')
                    ),
                },
                {
                  k: 'Sent from elsewhere',
                  v:
                    m.spf === null
                      ? 'Not checked'
                      : m.spf.qualifier === '-'
                        ? 'Is refused'
                        : 'Is marked',
                },
              ]}
            />
          </div>
        ))}
      </div>
    </Section>
  )
}

const Missing = () => (
  <span className="inline-flex items-center gap-2">
    <Dot state="bad" />
    Missing
  </span>
)
