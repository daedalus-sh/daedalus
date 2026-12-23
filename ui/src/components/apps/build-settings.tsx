import { useEffect, useId, useState } from 'react'
import {
  boxBuildRefusal,
  ENV_ENTRIES_MAX,
  envEntryError,
  envMapError,
} from '../../lib/build-settings'
import { type BuildPublish, type BuildStrategy, RAILPACK_KNOB_NAMES } from '../../lib/builds'

import { appRepo } from '../../lib/site'
import { useSite } from '../../lib/site-context'
import { setBuildSettingsFn } from '../../server/builds'
import { Segmented } from '../controls'
import { OutIcon } from '../out-icon'
import { Toggle } from '../slider'
import { CAPTION, INPUT_MONO } from '../tokens'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { useAction } from '../use-action'
import { Section } from '../viz'
import { SettingRow } from './setting-row'
import type { AppRecord } from './shared'

// Saved on their own: they count at once and wait for no Apply.

export function BuildSettings({ app }: { app: AppRecord }) {
  const repo = appRepo(useSite(), app.name)
  const { run, busy: saving, error } = useAction()
  // Only blocks turning it on: an app already building can still turn it off.
  const nameRefusal = app.buildOnBox ? null : boxBuildRefusal(app.name)

  const save = (patch: Record<string, unknown>) => {
    run(() => setBuildSettingsFn({ data: { app: app.name, ...patch } }))
  }

  return (
    <Section title="How it is built">
      <div>
        <Toggle
          checked={app.buildOnBox}
          disabled={saving || nameRefusal !== null}
          onChange={(v) => save({ buildOnBox: v })}
          label="Built here"
          hint={nameRefusal ?? 'Every push to its main branch is built on this server'}
        />
        <SettingRow
          name="With"
          help="By itself: a railpack.json, else its Dockerfile, else Railpack finds out"
        >
          <Segmented<BuildStrategy>
            value={app.buildStrategy as BuildStrategy}
            disabled={saving}
            label="Built with"
            onChange={(v) => save({ buildStrategy: v })}
            options={[
              { value: 'auto', label: 'By itself' },
              { value: 'railpack', label: 'Railpack' },
              { value: 'dockerfile', label: 'Dockerfile' },
            ]}
          />
        </SettingRow>
        <SettingRow
          name="Then"
          help={
            app.buildPublish === 'candidate'
              ? 'Published as candidate-<sha>, never put live'
              : 'Published as sha-<sha> and latest, and put live'
          }
        >
          <Segmented<BuildPublish>
            value={app.buildPublish as BuildPublish}
            disabled={saving}
            label="Then"
            onChange={(v) => save({ buildPublish: v })}
            options={[
              { value: 'live', label: 'Goes live' },
              { value: 'candidate', label: 'Try-out only' },
            ]}
          />
        </SettingRow>
        <SettingRow
          name="Code"
          {...(app.githubRepoId === null
            ? { help: 'Linked at the next push or build, to the repository of the same name' }
            : {})}
        >
          {app.githubRepoId === null ? (
            <span className="text-muted-foreground">Not linked yet</span>
          ) : (
            <a
              href={`https://github.com/${repo}`}
              target="_blank"
              rel="noreferrer"
              title={`GitHub's number for it: ${app.githubRepoId}`}
            >
              {repo} <OutIcon />
            </a>
          )}
        </SettingRow>
      </div>
      {error !== null && (
        <p role="alert" className="m-0 text-danger-ink text-ui">
          {error}
        </p>
      )}
      <EnvMapEditor
        title="Railpack switches"
        value={app.railpackEnv}
        keyPlaceholder="RAILPACK_PRUNE_DEPS"
        help={`One of ${RAILPACK_KNOB_NAMES.join(', ')}. Commands belong in the railpack.json of the code. Not used with a Dockerfile.`}
        busy={saving}
        onSave={(v) => save({ railpackEnv: v })}
      />
      <p className={CAPTION}>These count from the next build. There is nothing to apply.</p>
    </Section>
  )
}

type Row = { id: number; key: string; value: string }

const toRows = (m: Record<string, string>): Row[] =>
  Object.entries(m).map(([key, value], id) => ({ id, key, value }))

const INPUT = INPUT_MONO

/** Name–value pairs, edited as a draft and saved together. */
function EnvMapEditor({
  title,
  value,
  keyPlaceholder,
  help,
  busy,
  onSave,
}: {
  title: string
  value: Record<string, string>
  keyPlaceholder: string
  help: string
  busy: boolean
  onSave: (v: Record<string, string>) => void
}) {
  const headId = useId()
  const [rows, setRows] = useState<Row[]>(() => toRows(value))
  const [next, setNext] = useState(() => Object.keys(value).length)
  const saved = JSON.stringify(value)
  useEffect(() => {
    setRows(toRows(JSON.parse(saved) as Record<string, string>))
  }, [saved])

  // A row just added and still blank is not an entry yet: it neither dirties
  // the draft nor draws "needs a name" before anything is typed.
  const entries = rows
    .filter((r) => r.key.trim() !== '' || r.value !== '')
    .map((r): [string, string] => [r.key.trim(), r.value])
  const draft = Object.fromEntries(entries)
  const dirty = JSON.stringify(draft) !== saved || entries.length !== Object.keys(value).length
  const problem = envMapError(entries)

  const set = (id: number, patch: Partial<Row>) => {
    setRows((rs) => rs.map((r) => (r.id === id ? { ...r, ...patch } : r)))
  }

  return (
    <section aria-labelledby={headId} className="flex flex-col gap-2">
      <h3 id={headId} className="m-0 text-body font-semibold">
        {title}
      </h3>
      <p className={CAPTION}>{help}</p>
      {rows.length > 0 && (
        <ul className="m-0 flex list-none flex-col gap-1.5 p-0">
          {rows.map((r) => {
            const rowError =
              r.key === '' && r.value === '' ? null : envEntryError(r.key.trim(), r.value)
            return (
              <li
                key={r.id}
                className="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto] items-center gap-1.5"
              >
                <Input
                  aria-label={`${title}: name`}
                  className={INPUT}
                  value={r.key}
                  placeholder={keyPlaceholder}
                  spellCheck={false}
                  autoComplete="off"
                  aria-invalid={rowError !== null}
                  onChange={(e) => {
                    set(r.id, { key: e.target.value })
                  }}
                />
                <Input
                  aria-label={`${title}: value`}
                  className={INPUT}
                  value={r.value}
                  spellCheck={false}
                  autoComplete="off"
                  onChange={(e) => {
                    set(r.id, { value: e.target.value })
                  }}
                />
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  aria-label={`Remove ${r.key || 'this entry'}`}
                  onClick={() => {
                    setRows((rs) => rs.filter((x) => x.id !== r.id))
                  }}
                >
                  ✕
                </Button>
              </li>
            )
          })}
        </ul>
      )}
      {problem !== null && dirty && (
        <p role="alert" className="m-0 text-note text-danger-ink">
          {problem}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={rows.length >= ENV_ENTRIES_MAX}
          onClick={() => {
            setRows((rs) => [...rs, { id: next, key: '', value: '' }])
            setNext((n) => n + 1)
          }}
        >
          Add
        </Button>
        {dirty && (
          <>
            <Button
              type="button"
              size="sm"
              disabled={busy || problem !== null}
              onClick={() => {
                onSave(Object.fromEntries(entries))
              }}
            >
              {busy ? 'Saving…' : 'Save'}
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => {
                setRows(toRows(value))
              }}
            >
              Discard
            </Button>
          </>
        )}
      </div>
    </section>
  )
}
