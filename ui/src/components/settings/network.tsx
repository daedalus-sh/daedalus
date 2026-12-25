import type { BoxSettings } from '../../core/settings/types'
import type { SiteEdit } from '../../core/site'
import { duration } from '../../lib/format'
import {
  dailyResetError,
  hostnameShapeError,
  interfaceError,
  ipv4Error,
  leaseTimeError,
  upstreamsError,
} from '../../lib/site-fields'
import { PageState } from '../parts'
import { Dot } from '../viz'
import { NOTE, NOTE_SHOWN, SECTIONS, Section, SourceNote, Unset, Value } from './shared'
import { SiteList, SiteSwitch, SiteText, SiteUnwritten } from './site-fields'

/** Optional address: empty is null in the document, anything else is a quad. */
const gatewayError = (v: string) => (v.trim() === '' ? null : ipv4Error(v))

/** `300s` in words; what is not seconds stays as it is written. */
const every = (v: string) => (/^\d+s?$/.test(v) ? duration(Number.parseInt(v, 10)) : v)

export function Network({ settings, edit }: { settings: BoxSettings; edit: SiteEdit }) {
  const n = settings.network
  return (
    <div className={SECTIONS}>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state="ok" />
          {`${n.lanIp} at home`}
        </span>
      </PageState>
      <SiteUnwritten edit={edit} />

      <Section
        title="Your home"
        description="Where it is at home, and the one name that reaches it from anywhere."
        rows={[
          {
            k: 'Address at home',
            wide: true,
            v: (
              <SiteText
                edit={edit}
                field="network.lanIp"
                label="Address at home"
                validate={ipv4Error}
              />
            ),
          },
          {
            k: 'Network card',
            wide: true,
            v: (
              <SiteText
                edit={edit}
                field="network.interface"
                label="Network card"
                validate={interfaceError}
                nullable
              />
            ),
          },
          {
            k: 'Router',
            wide: true,
            v: (
              <SiteText
                edit={edit}
                field="network.gateway"
                label="Router"
                validate={gatewayError}
                nullable
              />
            ),
          },
          {
            k: 'Name from outside',
            wide: true,
            v: (
              <SiteText
                edit={edit}
                field="network.wanHost"
                label="Name from outside"
                validate={hostnameShapeError}
              />
            ),
          },
        ]}
      >
        <p className={NOTE_SHOWN}>
          A wrong address at home cuts your home off after Apply: names, this page and SSH all move
          with it, and the way back in is SSH by the new address. Leave the network card or the
          router empty and your home chooses.
        </p>
        <p className={NOTE}>
          At home, Pi-hole answers the name from outside with the address at home; everywhere else
          it leads to the address of the house. At Cloudflare it stays without their proxy: with it,
          the games people join from outside would stop.
        </p>
      </Section>

      <Section
        title="The address of the house"
        icon="/icon-cloudflare.svg"
        description="The provider changes it now and then. ddclient keeps the name pointed at it."
        rows={[
          { k: 'Name kept', v: n.ddns.host || <Unset /> },
          {
            k: 'Looks every',
            v: n.ddns.interval === '' ? <Unset /> : every(n.ddns.interval),
          },
        ]}
      />

      <Section
        title="Addresses at home"
        icon="/icon-pihole.svg"
        description="Pi-hole gives every phone and computer at home its address. The ones kept for a phone or computer are on Network › At home."
        rows={[
          {
            k: 'Gives addresses',
            v: <SiteSwitch edit={edit} field="network.dhcp.active" label="Gives addresses" />,
          },
          {
            k: 'From and to',
            wide: true,
            v: (
              <span className="grid w-80 max-w-full grid-cols-[1fr_auto_1fr] items-start gap-2 max-rail:w-full">
                <SiteText
                  edit={edit}
                  field="network.dhcp.start"
                  label="From"
                  validate={ipv4Error}
                  className="w-full"
                />
                <span className="text-muted-foreground leading-9 max-rail:leading-11">–</span>
                <SiteText
                  edit={edit}
                  field="network.dhcp.end"
                  label="To"
                  validate={ipv4Error}
                  className="w-full"
                />
              </span>
            ),
          },
          {
            k: 'Kept for',
            wide: true,
            v: (
              <SiteText
                edit={edit}
                field="network.dhcp.leaseTime"
                label="Kept for"
                validate={leaseTimeError}
              />
            ),
          },
          {
            k: 'Router they use',
            wide: true,
            v: (
              <SiteText
                edit={edit}
                field="network.dhcp.router"
                label="Router they use"
                validate={ipv4Error}
              />
            ),
          },
        ]}
      >
        <p className={NOTE_SHOWN}>
          Turned off, every phone and computer keeps its address until its time is over, and then
          has none unless something else gives them. The time is a number and s, m, h, d or w, or
          the word <code>infinite</code>.
        </p>
      </Section>

      <Section
        title="Names"
        icon="/icon-pihole.svg"
        description="Every computer and phone at home asks Pi-hole for names. These are what Pi-hole asks."
        rows={[
          {
            k: 'Nightly restart',
            wide: true,
            v: (
              <SiteText
                edit={edit}
                field="network.dailyResetAt"
                label="Nightly restart"
                placeholder="04:00"
                validate={dailyResetError}
              />
            ),
          },
          {
            k: 'It asks',
            wide: true,
            v: (
              <SiteList
                edit={edit}
                field="network.dnsUpstreams"
                label="It asks"
                validate={upstreamsError}
              />
            ),
          },
          { k: 'Names of your own', v: <Value v={String(n.dns.lanHosts)} unit="names" /> },
        ]}
      >
        <p className={NOTE_SHOWN}>
          One on each line: an address, and <code>#port</code> if it needs one. Your home’s own apps
          ask Pi-hole too, so one that does not answer stops the whole house.
        </p>
      </Section>

      <SourceNote
        meta={settings.sources.network}
        file="/export/network.json"
        producer="daedalus-export-publish at activation"
      />
    </div>
  )
}
