import { ChevronDownIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import type { BoxSettings } from '../../core/settings/types'
import type { SiteEdit } from '../../core/site'
import type { McpTokenRow } from '../../lib/mcp'
import { Facts, Section } from '../viz'
import { McpTokens } from './mcp-tokens'
import { SettingRow } from './parts'
import { Mono, NOTE_SHOWN, SECTIONS } from './shared'
import { SiteSwitch, SiteUnwritten } from './site-fields'

// Settings › Developer: which Daedalus this is, building from your own copy of it, the tokens that let
// an assistant drive the server, and where things are kept.

export function Developer({
  settings,
  edit,
  tokens,
}: {
  settings: BoxSettings
  edit: SiteEdit
  tokens: McpTokenRow[]
}) {
  const d = settings.developer
  const path = (v: string) => (v === '' ? 'Not known' : <Mono className="text-note">{v}</Mono>)
  return (
    <div className={SECTIONS}>
      <SiteUnwritten edit={edit} />

      <Section title="This Daedalus" place="settings/developer#This instance">
        <Facts
          list
          rows={[{ k: 'Version', v: d.version.replace(/^daedalus-agent /, '') || 'Not known' }]}
        />
      </Section>

      <Section title="Try your own copy" place="settings/developer#Test engine">
        <SettingRow
          name="Build from the copy on the server"
          note="Every Apply uses the code of Daedalus as it lies there, saved or not, until you turn this off"
        >
          <SiteSwitch
            edit={edit}
            field="developer.engineOverride"
            label="Build from the copy on the server"
          />
        </SettingRow>
        <More title="What this changes">
          <p className={NOTE_SHOWN}>
            It counts from the next Apply, which is already built from the copy. Where the copy is,
            the site files say; this switch cannot point anywhere else.
          </p>
          <p className={NOTE_SHOWN}>
            What is built this way is only tried (<Mono>nixos-rebuild test</Mono>): after a restart
            the server is back on the last real version, and the pinned version stays as it is.
          </p>
          <p className={NOTE_SHOWN}>
            Updates of images and of Daedalus wait while it is on. Turn it off and Apply to go back
            to the pinned version.
          </p>
        </More>
      </Section>

      <McpTokens tokens={tokens} />

      <div className="border-border border-t pt-2" data-place="settings/developer#Paths">
        <More title="Where things are on the server">
          <Facts
            list
            rows={[
              { k: 'What the server tells Daedalus', v: path(d.exportDir) },
              { k: 'How its work went', v: path(d.verbsDir) },
              { k: 'What the apps keep', v: path(d.stateRoot) },
            ]}
          />
        </More>
      </div>
    </div>
  )
}

/** More about it, for who wants it. */
function More({ title, children }: { title: string; children: ReactNode }) {
  return (
    <details className="group">
      <summary className="inline-flex min-h-11 cursor-pointer list-none items-center gap-1.5 text-ui font-medium text-muted-foreground hover:text-foreground [&::-webkit-details-marker]:hidden">
        {title}
        <ChevronDownIcon
          aria-hidden="true"
          className="size-4 transition-transform group-open:rotate-180"
        />
      </summary>
      <div className="flex flex-col gap-2.5 pt-1 pb-3">{children}</div>
    </details>
  )
}
