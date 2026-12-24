import type { ReactNode } from 'react'
import { fullHostname, hostnameError } from '../../lib/hostname'
import { defaultImage } from '../../lib/site'
import { useSite } from '../../lib/site-context'
import { type AppStage, stageExposed } from '../../lib/stage'
import { AppIcon, Segmented } from '../controls'
import { Slider, Toggle } from '../slider'
import { CAPTION } from '../tokens'
import { Section } from '../viz'
import { BuildSettings } from './build-settings'
import { RemovePanel } from './remove-panel'
import { Saved, SettingRow, TextRow } from './setting-row'
import type { AppRecord, LoaderData } from './shared'

type Edit = { app: AppRecord; readOnly: boolean }

/** An app's settings. Each change is saved at once and waits in the bar until it is applied. */
export function Settings({
  app,
  readOnly,
  takenHostnames,
  reservedLabels,
}: Edit & {
  takenHostnames: NonNullable<LoaderData>['takenHostnames']
  reservedLabels: NonNullable<LoaderData>['reservedLabels']
}) {
  const site = useSite()
  const edit: Edit = { app, readOnly }
  return (
    <div className="flex flex-col gap-11">
      <Section title="Name and picture">
        <div>
          <Saved app={app.name} value={app.description} patch={(v) => ({ description: v })}>
            {(_, save) => (
              <TextRow
                name="What it is"
                wide
                help="One line, under its name"
                value={app.description}
                disabled={readOnly}
                onSave={save}
              />
            )}
          </Saved>
          {/* The app publishes its own picture; a field here could only disagree with it. */}
          <SettingRow name="Picture" help="The one the app itself shows in a browser tab">
            <AppIcon name={app.name} hasIcon={app.hasIcon} size={40} />
          </SettingRow>
        </div>
      </Section>

      <Section title="Reach">
        <div>
          <Saved
            app={app.name}
            value={app.hostname ?? ''}
            patch={(v) => ({ hostname: fullHostname(site, v) || null })}
          >
            {(_, save) => (
              <TextRow
                name="Address"
                help={
                  app.hostname === null
                    ? `One name under ${site.baseDomain}`
                    : `Now ${app.effectiveHostname}. Empty goes back to ${app.name}.${site.baseDomain}`
                }
                value={app.hostname ?? ''}
                placeholder={`${app.name}.${site.baseDomain}`}
                disabled={readOnly}
                wrong={(v) =>
                  hostnameError(site, fullHostname(site, v), takenHostnames, reservedLabels)
                }
                onSave={save}
              />
            )}
          </Saved>
          <WhoOpens {...edit} />
        </div>
      </Section>

      <SignIn {...edit} />
      <Uses {...edit} />
      <Limits {...edit} />
      <Updates {...edit} />

      {/* An app that runs from its folder here is not built. */}
      {!readOnly && app.sourceMode !== 'local' && <BuildSettings app={app} />}
      {!readOnly && (
        <RemovePanel name={app.name} postgres={app.postgres} objectStorage={app.objectStorage} />
      )}
    </div>
  )
}

const OPENS: Record<AppStage, string> = {
  live: 'Anyone on the internet who has the address',
  lab: 'Only on your own network, or on a computer connected to it',
  off: 'It runs, but has no address',
}

function WhoOpens({ app, readOnly }: Edit) {
  // The sign-in in front of it is made with the address: without one there is nothing to stand before.
  const held = app.authMode === 'proxy'
  return (
    <Saved app={app.name} value={app.stage} patch={(v) => ({ stage: v })}>
      {(shown, save) => (
        <SettingRow
          name="Who can open it"
          help={
            held ? `${OPENS[shown]}. To close it, first change how people sign in` : OPENS[shown]
          }
        >
          <Segmented
            value={shown}
            label="Who can open it"
            disabled={readOnly}
            onChange={save}
            options={[
              { value: 'live', label: 'Anyone' },
              { value: 'lab', label: 'At home only' },
              {
                value: 'off',
                label: 'Nobody',
                disabled: held,
                reason: 'Pocket ID stands before its address.',
              },
            ]}
          />
        </SettingRow>
      )}
    </Saved>
  )
}

const SIGNS: Record<AppRecord['authMode'], string> = {
  none: 'Nothing asks who is there, but the app itself, if it does',
  proxy: 'Pocket ID asks before the app opens. The app does not know who it is',
  native: 'The app asks, Pocket ID answers. Each person has their own things in it',
}

function SignIn({ app, readOnly }: Edit) {
  const closed = !stageExposed(app.stage)
  const why = closed
    ? 'It needs an address first: choose who can open it.'
    : !app.authHealthPath
      ? 'It needs a page to check first, below.'
      : undefined
  return (
    <Section title="Who can enter">
      <div>
        <Saved app={app.name} value={app.authMode} patch={(v) => ({ authMode: v })}>
          {(shown, save) => (
            <SettingRow name="Signs in with Pocket ID" help={SIGNS[shown]}>
              <Segmented
                value={shown}
                disabled={readOnly}
                label="Signs in with Pocket ID"
                onChange={save}
                options={[
                  { value: 'none', label: 'No' },
                  {
                    value: 'proxy',
                    label: 'Before it opens',
                    disabled: why !== undefined,
                    reason: why,
                  },
                  { value: 'native', label: 'In the app' },
                ]}
              />
              {why !== undefined && shown !== 'proxy' && (
                <p className="mt-1.5 mb-0 text-muted-foreground text-ui">
                  Before it opens: {why.charAt(0).toLowerCase() + why.slice(1)}
                </p>
              )}
            </SettingRow>
          )}
        </Saved>
        <Saved
          app={app.name}
          value={app.authHealthPath ?? ''}
          patch={(v) => ({ authHealthPath: v.trim() === '' ? null : v.trim() })}
        >
          {(_, save) => (
            <TextRow
              name="Page to check"
              help="A page that opens without signing in. It is asked every minute to see that the app answers"
              value={app.authHealthPath ?? ''}
              placeholder="/api/healthz"
              disabled={readOnly}
              onSave={save}
            />
          )}
        </Saved>
        {app.authMode === 'native' && (
          <SettingRow
            name="Known to Pocket ID as"
            help="Made by itself, with its secret. The app comes back to this address after a sign-in"
          >
            <span className="flex flex-col items-end text-muted-foreground text-ui @max-[34rem]/board:items-start">
              <code>{app.name}</code>
              <code title={`https://${app.effectiveHostname}/api/auth/callback/pocket-id`}>
                /api/auth/callback/pocket-id
              </code>
            </span>
          </SettingRow>
        )}
      </div>
    </Section>
  )
}

function Uses({ app, readOnly }: Edit) {
  const row = (
    key: 'postgres' | 'objectStorage' | 'litellm' | 'prometheus' | 'mail',
    label: string,
    hint: string,
  ): ReactNode => (
    <Saved app={app.name} value={app[key]} patch={(v) => ({ [key]: v })}>
      {(shown, save) => (
        <Toggle checked={shown} disabled={readOnly} onChange={save} label={label} hint={hint} />
      )}
    </Saved>
  )
  return (
    <Section title="What it can use">
      <div>
        {row('postgres', 'Database', 'A database of its own. Off keeps what is in it')}
        {row('objectStorage', 'Files', 'Room for uploads, as S3_*. Off keeps the files')}
        {row(
          'litellm',
          'AI',
          'The models of your home, at LITELLM_BASE_URL. The key is a secret you add',
        )}
        {row('mail', 'Mail', 'Sends mail to you, with SMTP_* and MAIL_TO')}
        {row(
          'prometheus',
          'Its own numbers',
          'Reads /metrics from it. Only when the app has that page',
        )}
        <SettingRow
          name="Secrets"
          help="Passwords and keys, on their own page. What is not secret is a variable"
        >
          <span className="text-muted-foreground">
            {app.operatorSecrets ? <code>{app.name}-env.sops</code> : 'None'}
          </span>
        </SettingRow>
        <SettingRow
          name="Goes out through"
          help="An app goes out through a VPN when it is written into the setup"
        >
          <span className="text-muted-foreground">
            {app.egressContainer === null ? 'Your own connection' : app.egressContainer}
          </span>
        </SettingRow>
      </div>
    </Section>
  )
}

function Limits({ app, readOnly }: Edit) {
  const small = (v: ReactNode, unit: string) => (
    <>
      {v} <small>{unit}</small>
    </>
  )
  return (
    <Section title="How much it may use">
      <div>
        <Saved app={app.name} value={app.limitCpus} patch={(v) => ({ limitCpus: v })}>
          {(shown, save) => (
            <Slider
              label="Processor"
              hint="Slower past it, never stopped"
              value={shown}
              min={0.25}
              max={8}
              step={0.25}
              disabled={readOnly}
              format={(v) => small(v, v === 1 ? 'core' : 'cores')}
              onChange={save}
            />
          )}
        </Saved>
        <Saved app={app.name} value={app.limitMemoryMb} patch={(v) => ({ limitMemoryMb: v })}>
          {(shown, save) => (
            <Slider
              label="Memory"
              hint="Slower past it, stopped at twice it"
              value={shown}
              min={128}
              max={4096}
              step={128}
              disabled={readOnly}
              format={(v) => small(v, 'MB')}
              onChange={save}
            />
          )}
        </Saved>
        <Saved app={app.name} value={app.limitPids} patch={(v) => ({ limitPids: v })}>
          {(shown, save) => (
            <Slider
              label="Processes"
              hint="Programs and threads at once"
              value={shown}
              min={64}
              max={2048}
              step={64}
              disabled={readOnly}
              format={(v) => v}
              onChange={save}
            />
          )}
        </Saved>
      </div>
      <p className={CAPTION}>A new limit restarts the app when you apply it.</p>
    </Section>
  )
}

function Updates({ app, readOnly }: Edit) {
  const site = useSite()
  const local = app.sourceMode === 'local'
  return (
    <Section title="New builds">
      <div>
        <Saved app={app.name} value={app.deployEnable} patch={(v) => ({ deployEnable: v })}>
          {(shown, save) => (
            <Toggle
              checked={shown}
              disabled={readOnly || local}
              onChange={save}
              label="Go live by themselves"
              hint="Off keeps the build that is live now. Name its image below too, or a restart takes the newest"
            />
          )}
        </Saved>
        <Saved
          app={app.name}
          value={app.image ?? ''}
          patch={(v) => ({ image: v.trim() === '' ? null : v.trim() })}
        >
          {(_, save) => (
            <TextRow
              name="Image"
              help="Empty is the newest build. A name with its sha256 holds one build"
              value={app.image ?? ''}
              placeholder={defaultImage(site, app.name)}
              disabled={readOnly || local}
              onSave={save}
            />
          )}
        </Saved>
      </div>
    </Section>
  )
}
