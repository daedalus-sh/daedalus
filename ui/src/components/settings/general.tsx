import { type ReactNode, useEffect, useState } from 'react'
import type { BoxSettings, ZoneList } from '../../core/settings/types'
import type { SiteEdit } from '../../core/site'
import { client } from '../../lib/client'
import type { ReservedLabels } from '../../lib/hostname'
import { controlPlaneLabelError } from '../../lib/site-fields'
import { groupZones, zoneName } from '../../lib/timezones'
import { saveSiteEditFn } from '../../server/site'
import { REPORT_IS, SaveReport } from '../save-report'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { SettingRow } from './parts'
import { SourceNote } from './shared'
import { type SelectGroupSpec, SiteSelect, SiteText, SiteUnwritten } from './site-fields'

// Settings › General: what the server calls itself.
//
// Two rows choose from a list somebody else owns: the domain is one of the Cloudflare zones the token
// can see, saved together with that zone's id, and the time zone is one of tzdata's names. The server
// refuses a value outside either list. `zones` is null while Cloudflare is being asked.

export function General({
  settings,
  edit,
  timezones,
  zones,
}: {
  settings: BoxSettings
  edit: SiteEdit
  /** tzdata's zone names; empty when neither zone.tab could be read. */
  timezones: string[]
  zones: ZoneList | null
}) {
  const g = settings.general
  const tzGroups: SelectGroupSpec[] = groupZones(timezones).map((grp) => ({
    label: grp.region,
    options: grp.zones
      .map((z) => ({ value: z, label: zoneName(z) }))
      .sort((a, b) => a.label.localeCompare(b.label)),
  }))
  return (
    <div className="flex flex-col gap-11">
      <SiteUnwritten edit={edit} />
      <div data-place="settings/general#Identity">
        {/* A phone lists the other pages above this one. */}
        <h2 className="m-0 mb-1 hidden text-section max-rail:block">General</h2>
        <div>
          <SettingRow
            name="Name of your home"
            note="What your phones and computers call it. Set when it was installed."
          >
            <span className="text-body">{g.hostname}</span>
          </SettingRow>
          <SettingRow
            wide
            name="Address"
            note={
              <>
                Every app is one name under it. Another address moves all of them: their pages,
                their certificate and every sign-in.
                {zones !== null && !zones.ok && <Said>{zones.reason}</Said>}
              </>
            }
          >
            <DomainPicker edit={edit} zones={zones} />
          </SettingRow>
          <SettingRow
            wide
            name="Daedalus"
            note={
              <>
                Where this page is. After a move the old address keeps working until you confirm
                from the new one.
                <Moved edit={edit} />
              </>
            }
          >
            <SiteText
              edit={edit}
              field="identity.controlPlane"
              label="Address of Daedalus"
              validate={(v) => controlPlaneLabelError(v, g.reservedLabels as ReservedLabels)}
              suffix={`.${edit.desired.identity.baseDomain}`}
            />
          </SettingRow>
          <SettingRow wide name="Time zone" note="A new one starts every app again.">
            <SiteSelect
              edit={edit}
              field="identity.timezone"
              label="Time zone"
              groups={tzGroups}
              disabled={timezones.length === 0}
            />
          </SettingRow>
          <SettingRow wide name="Report a problem" note={REPORT_IS}>
            <SaveReport end />
          </SettingRow>
        </div>
      </div>
      <SourceNote
        meta={settings.sources.site}
        file="/export/site.json"
        producer="daedalus-export-publish"
      />
    </div>
  )
}

function Said({ children }: { children: ReactNode }) {
  return <span className="mt-1 block text-foreground">{children}</span>
}

/** The domain, from the zones the token can see; the zone's id rides along. */
function DomainPicker({ edit, zones }: { edit: SiteEdit; zones: ZoneList | null }) {
  const list = zones?.ok === true ? zones.value : []
  return (
    <SiteSelect
      edit={edit}
      field="identity.baseDomain"
      label="Address"
      groups={
        list.length === 0
          ? []
          : [
              {
                label: 'On Cloudflare',
                options: list.map((z) => ({ value: z.name, label: z.name })),
              },
            ]
      }
      disabled={zones?.ok !== true}
      patchFor={(name) => ({
        'identity.baseDomain': name,
        'cloudflare.zoneId': list.find((z) => z.name === name)?.id,
      })}
    />
  )
}

/**
 * While two addresses answer: the way to the new one, or, once there, the button that ends the old.
 * Reaching this page at the new address is the proof that it works.
 */
function Moved({ edit }: { edit: SiteEdit }) {
  const was = edit.committed?.identity ?? null
  // Where the page was reached, which only the browser knows.
  const [here, setHere] = useState<string | null>(null)
  useEffect(() => {
    setHere(client.host())
  }, [])
  const { run, busy, error } = useAction()
  if (was === null || was.controlPlanePrevious === null) return null
  const current = `${was.controlPlane}.${was.baseDomain}`
  const old = `${was.controlPlanePrevious}.${was.baseDomain}`
  if (here !== current)
    return (
      <Said>
        It moved to{' '}
        <a href={`https://${current}`} target="_blank" rel="noreferrer">
          {current}
        </a>
        . Confirm it from there. {old} works until you do.
      </Said>
    )
  return (
    <Said>
      <span className="flex flex-wrap items-center gap-3 pt-1">
        {old} still answers too.
        <Button
          size="sm"
          disabled={busy}
          onClick={() =>
            run(() => saveSiteEditFn({ data: { 'identity.controlPlanePrevious': null } }))
          }
        >
          {busy ? 'Confirming' : 'Confirm this address'}
        </Button>
      </span>
      {error !== null && (
        <span role="alert" className="block text-danger-ink">
          {error}
        </span>
      )}
    </Said>
  )
}
