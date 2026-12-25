import { type ReactNode, useState } from 'react'
import type { RemovalPart, RemovalPreview } from '../../host/controller/generated'
import type { ThisComputer } from '../../lib/client/computer'
import { bytes } from '../../lib/format'
import { errorText } from '../../lib/redact'
import { type Asked, AskFirst } from '../settings/ask-first'
import type { Here } from '../this-computer/use-computer'
import { Button } from '../ui/button'
import { Code, Details, Lines, Setting } from './kit'

// What leaves this computer: Daedalus itself, or one of its apps. Each says first what goes, how big it
// is and what stays; what a person keeps there goes only after a second question of its own.

const BY_HAND: Record<ThisComputer['platform'], { where: string; line: string }> = {
  macos: { where: 'In Terminal', line: 'sudo daedalus-agent uninstall' },
  linux: { where: 'In a terminal', line: 'sudo daedalus-agent uninstall' },
  windows: { where: 'In PowerShell as an administrator', line: 'daedalus-agent uninstall' },
}

const BOX = 'mt-3 flex flex-col gap-4 rounded-xl bg-raised p-4 text-body'

const size = (p: RemovalPart) => `${p.more ? 'More than ' : ''}${bytes(p.bytes)}`

function Parts({ title, parts }: { title: string; parts: RemovalPart[] }) {
  if (parts.length === 0) return null
  return (
    <section>
      <h3 className="m-0 text-ui text-muted-foreground">{title}</h3>
      <Lines rows={parts.map((p) => ({ k: p.what, v: size(p), sub: p.at.join(', ') }))} />
    </section>
  )
}

const together = (parts: RemovalPart[]): string =>
  size({
    what: '',
    at: [],
    bytes: parts.reduce((n, p) => n + p.bytes, 0),
    more: parts.some((p) => p.more),
  })

export function RemoveDaedalus({ here }: { here: Here }) {
  const { c, ask, busy, removal } = here
  const [open, setOpen] = useState(false)
  const [found, setFound] = useState<RemovalPreview | string | null>(null)
  const [asking, setAsking] = useState<Asked | null>(null)
  if (!c.removable)
    return (
      <Setting
        name="Remove Daedalus"
        what="This computer’s own configuration installs Daedalus and its apps, so they are removed there. What the apps keep stays on the disk."
      />
    )
  const look = () => {
    setOpen(true)
    setFound(null)
    removal().then(setFound, (e: unknown) => setFound(errorText(e)))
  }
  const go = (choice: 'keep-data' | 'everything') => ask({ do: 'uninstall', choice })
  const prompt = 'Your computer asks for an administrator, and this window closes at the end.'
  const by = BY_HAND[c.platform]
  let below: ReactNode = null
  if (open && found === null) below = <p className="m-0">Looking at what is here…</p>
  else if (open && typeof found === 'string')
    below = (
      <>
        <p className="m-0">
          Daedalus does not say what is here: {found}. It can be removed without it. {by.where}:
        </p>
        <Code copy>{by.line}</Code>
      </>
    )
  else if (open && found !== null && typeof found !== 'string') {
    const { first, goes, data, stays, began } = found
    below = (
      <>
        {began !== null && (
          <p className="m-0">Removing it began and did not get to its end. Choose again.</p>
        )}
        {first.map((s) => (
          <p key={s} className="m-0">
            {s}
          </p>
        ))}
        <Parts title="This goes" parts={goes} />
        <Parts title="Your data" parts={data} />
        <section>
          <h3 className="m-0 text-ui text-muted-foreground">This stays</h3>
          <ul className="m-0 list-none p-0">
            {stays.map((s) => (
              <li key={s} className="mt-1">
                {s}
              </li>
            ))}
          </ul>
        </section>
        <div className="flex flex-wrap gap-2">
          {data.length > 0 && (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() =>
                setAsking({
                  title: 'Remove Daedalus and keep your data?',
                  detail: `Your data stays where it is, and installing Daedalus again finds it. ${prompt}`,
                  yes: 'Remove it, keep my data',
                  go: () => go('keep-data'),
                })
              }
            >
              Keep my data
            </Button>
          )}
          <Button
            size="sm"
            variant="outline"
            className="text-danger-ink"
            disabled={busy}
            onClick={() =>
              setAsking({
                title: 'Remove everything?',
                detail:
                  data.length === 0
                    ? `Daedalus keeps no data of yours here. ${prompt}`
                    : `${together(data)} of your data goes for good, with every app here. Nothing brings it back. ${prompt}`,
                yes: 'Remove everything',
                go: () => go('everything'),
              })
            }
          >
            Remove everything
          </Button>
          <Button size="sm" variant="outline" onClick={() => setOpen(false)}>
            Cancel
          </Button>
        </div>
      </>
    )
  }
  return (
    <Setting
      name="Remove Daedalus"
      what="Shows what goes, how big it is and what stays, before anything is removed."
      below={open && <div className={BOX}>{below}</div>}
    >
      <Button
        size="sm"
        variant="outline"
        className="text-danger-ink"
        disabled={busy}
        aria-expanded={open}
        onClick={open ? () => setOpen(false) : look}
      >
        {busy && open ? 'Removing it' : 'Remove…'}
      </Button>
      <AskFirst asked={asking} onClose={() => setAsking(null)} />
    </Setting>
  )
}

/** One app leaves this computer; `runs` is false for one that is gone and whose data is still here. */
export function RemoveApp({
  here: { c, ask, busy, tell },
  app,
  runs,
}: {
  here: Here
  app: { id: string; name: string }
  runs: boolean
}) {
  const [open, setOpen] = useState(false)
  const [found, setFound] = useState<string | null>(null)
  /** What its data is was not said: then nothing here takes it. */
  const [unknown, setUnknown] = useState(false)
  const [asking, setAsking] = useState<Asked | null>(null)
  const look = () => {
    setOpen(true)
    setFound(null)
    setUnknown(false)
    tell({ do: 'app_remove', app: app.id, data: null }).then(
      (said) => setFound(said ?? ''),
      (e: unknown) => {
        setUnknown(true)
        setFound(errorText(e))
      },
    )
  }
  const go = (data: boolean) => {
    setOpen(false)
    ask({ do: 'app_remove', app: app.id, data })
  }
  return (
    <Setting
      name={runs ? 'Remove it' : app.name}
      what={runs ? 'Asks first what becomes of its data.' : 'The app is gone, its data is not.'}
      below={
        open && (
          <div className={BOX}>
            <p className="m-0">{found ?? 'Looking at its data…'}</p>
            {found !== null && (
              <div className="flex flex-wrap gap-2">
                {runs && (
                  <Button size="sm" variant="outline" disabled={busy} onClick={() => go(false)}>
                    Remove it, keep its data
                  </Button>
                )}
                {!unknown && (
                  <Button
                    size="sm"
                    variant="outline"
                    className="text-danger-ink"
                    disabled={busy}
                    onClick={() =>
                      setAsking({
                        title: runs
                          ? `Remove ${app.name} and its data?`
                          : `Remove the data of ${app.name}?`,
                        detail: `${found} Nothing brings it back.`,
                        yes: runs ? 'Remove both' : 'Remove its data',
                        go: () => go(true),
                      })
                    }
                  >
                    {runs ? 'Remove it and its data' : 'Remove its data'}
                  </Button>
                )}
                <Button size="sm" variant="outline" onClick={() => setOpen(false)}>
                  Cancel
                </Button>
              </div>
            )}
          </div>
        )
      }
    >
      <Button
        size="sm"
        variant="outline"
        className="text-danger-ink"
        disabled={busy || !c.mayChange}
        aria-expanded={open}
        onClick={open ? () => setOpen(false) : look}
      >
        Remove…
      </Button>
      <AskFirst asked={asking} onClose={() => setAsking(null)} />
    </Setting>
  )
}

/** The data of apps that are gone, which stays until a person says otherwise. */
export function KeptData({ here, kept }: { here: Here; kept: string[] }) {
  if (kept.length === 0) return null
  return (
    <Details
      title="Data of removed apps"
      place="device/work#Kept"
      note="Install the app again and it finds it."
    >
      {kept.map((id) => (
        <RemoveApp key={id} here={here} app={{ id, name: id }} runs={false} />
      ))}
    </Details>
  )
}
