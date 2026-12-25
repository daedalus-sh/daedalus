import type { BoxSettings } from '../../core/settings/types'
import type { SiteEdit } from '../../core/site'
import { called } from '../../lib/agent/updates'
import type { McpTokenRow } from '../../lib/mcp'
import { Facts, Section } from '../viz'
import { McpTokens } from './mcp-tokens'
import { More, SettingRow } from './parts'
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
  const build = d.version.replace(/^daedalus-agent /, '')
  const path = (v: string) => (v === '' ? 'Not known' : <Mono className="text-note">{v}</Mono>)
  return (
    <div className={SECTIONS}>
      <SiteUnwritten edit={edit} />

      <Section title="This Daedalus" place="settings/developer#This instance">
        <SettingRow name="Version">{d.version === '' ? 'Not known' : called(build)}</SettingRow>
        {d.version !== '' && <SettingRow name="Build">{build}</SettingRow>}
      </Section>

      <Section title="Try your own copy" place="settings/developer#Test engine">
        <div>
          <SettingRow
            name="Build from the copy on the home computer"
            note="Every Apply uses the code of Daedalus as it lies there, saved or not."
          >
            <SiteSwitch
              edit={edit}
              field="developer.engineOverride"
              label="Build from the copy on the home computer"
            />
          </SettingRow>
          <More title="What this changes">
            <p className={NOTE_SHOWN}>
              It counts from the next Apply, which is already built from the copy. Where the copy
              is, the site files say; this switch cannot point anywhere else.
            </p>
            <p className={NOTE_SHOWN}>
              What is built this way is only tried (<Mono>nixos-rebuild test</Mono>): after a
              restart your home is back on the last real version, and the pinned version stays as it
              is.
            </p>
            <p className={NOTE_SHOWN}>
              Updates of images and of Daedalus wait while it is on. Turn it off and Apply to go
              back to the pinned version.
            </p>
          </More>
        </div>
      </Section>

      <McpTokens tokens={tokens} />

      <div data-place="settings/developer#Paths">
        <More title="Where things are on the home computer">
          <Facts
            list
            rows={[
              { k: 'What your home tells Daedalus', v: path(d.exportDir) },
              { k: 'How its work went', v: path(d.verbsDir) },
              { k: 'What the apps keep', v: path(d.stateRoot) },
            ]}
          />
        </More>
      </div>
    </div>
  )
}
