import { useRouter } from '@tanstack/react-router'
import { useCallback, useEffect, useState } from 'react'
import { type Recovery, recovery, session } from '../../lib/browser-sign-in'
import type { WhoPage } from '../../lib/dashboard/machines'
import { type Ask, KeyDialog } from '../access/key-form'
import { Ago } from '../ago'
import { HAS_SESSION } from '../in-browser'
import { usePoll } from '../poll'
import { Button } from '../ui/button'
import { Details, Lines } from './kit'

// Who belongs, as every computer knows it (agent/src/controller/who.rs): the recovery key once
// there is a second computer, who has not heard of a removal yet, and a home whose settings the
// recovery key gave to another computer. Nothing here shows when all is well.

const CARD = 'mb-11 flex flex-wrap items-center gap-5 rounded-2xl bg-raised p-5'

/** Above the rest: what waits for the owner. */
export function BelongsFirst({ who }: { who: WhoPage | null }) {
  const [known, setKnown] = useState<Recovery | null>(null)
  // Only an owner may ask for it: nobody else's browser does.
  const [owner, setOwner] = useState(false)
  const [ask, setAsk] = useState<Ask | null>(null)
  const router = useRouter()
  const load = useCallback(
    () =>
      recovery()
        .then((v) => setKnown('ok' in v ? null : v))
        .catch(() => undefined),
    [],
  )
  useEffect(() => {
    if (!HAS_SESSION) return
    session()
      .then((s) => setOwner(s.state === 'signed-in' && s.role === 'owner'))
      .catch(() => undefined)
  }, [])
  useEffect(() => {
    if (owner) void load()
  }, [owner, load])
  usePoll(load, 10_000, owner && ask === null)

  const home = known?.home ?? null
  const has = known !== null && known.keyMadeAt !== null
  const lost = who?.overruled === true
  const offer = !lost && home !== null && home.key === 'none' && home.computers > 0
  return (
    <>
      {lost && (
        <section className={CARD} data-place="computers#Your settings are elsewhere">
          <div className="min-w-48 flex-1">
            <h2 className="m-0 text-detail">Another computer keeps your settings now</h2>
            <p className="m-0 text-body text-muted-foreground">
              Your recovery key said so. What you change here reaches no computer.
              {!HAS_SESSION && ' To keep them here again, open this page in your browser.'}
            </p>
          </div>
          {HAS_SESSION && <Button onClick={() => setAsk('hold')}>Keep them here again</Button>}
        </section>
      )}
      {offer && (
        <section className={CARD} data-place="computers#Your recovery key">
          <div className="min-w-48 flex-1">
            <h2 className="m-0 text-detail">
              {has ? 'Your computers do not know your recovery key' : 'You need a recovery key'}
            </h2>
            <p className="m-0 text-body text-muted-foreground">
              You have more than one computer now. If you lose every phone and computer, this key
              lets you back in. If someone else gets hold of your home, your other computers believe
              this key and not them.
            </p>
          </div>
          <div className="flex flex-wrap gap-2">
            {has && (
              <Button variant="outline" onClick={() => setAsk('use')}>
                Use the one I have
              </Button>
            )}
            <Button onClick={() => setAsk(has ? 'replace' : 'make')}>
              {has ? 'Make a new one' : 'Make it'}
            </Button>
          </div>
        </section>
      )}
      {ask !== null && (
        // The page is read again once the key is off the screen, never under it.
        <KeyDialog
          ask={ask}
          onDone={() => void load()}
          onClose={() => {
            setAsk(null)
            void router.invalidate()
          }}
        />
      )}
    </>
  )
}

export const both = (names: readonly string[]) =>
  names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names.at(-1) ?? ''}`

/** Who has not heard, by name, until they have. */
export function NotHeard({ who }: { who: WhoPage | null }) {
  const router = useRouter()
  const removed = who?.removed.filter((r) => r.waiting.length > 0) ?? []
  const without = who?.without ?? []
  const some = removed.length + without.length > 0
  usePoll(() => router.invalidate(), 10_000, some)
  if (!some) return null
  return (
    <Details
      title="Not heard yet"
      place="computers#Not heard yet"
      note="Each hears as soon as it is back"
    >
      <Lines
        rows={[
          ...removed.map((r) => ({
            id: `removed ${r.name} ${String(r.at)}`,
            k: `${r.name} was removed`,
            v: <Ago at={r.at * 1000} />,
            sub: `${both(r.waiting)} ${r.waiting.length === 1 ? 'does' : 'do'} not know yet. Your home turns ${r.name} away already.`,
          })),
          ...without.map((w) => ({
            id: `without ${w.name}`,
            k: w.name,
            v: w.connected ? 'Needs the newest Daedalus' : 'Away',
            sub: 'It has no list of your computers yet, so it does not hear when one is removed.',
          })),
        ]}
      />
    </Details>
  )
}
