import { type ReactNode, useCallback, useEffect, useState } from 'react'
import { type OneKey, post, type Recovery, recovery } from '../../lib/browser-sign-in'
import { DAY, LocalTime, Until } from '../ago'
import { SettingRow } from '../settings/parts'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { type Ask, KeyDialog } from './key-form'

// An owner's way back in: whether they hold a recovery key, a new one (which ends the old), the key
// revoked, and a code still out on the server's screen cancelled. The same key tells the computers
// which of them keeps the settings.

/** What the computers know of it, once there is another than the home. */
function told(home: OneKey | null): ReactNode {
  if (home === null || home.computers === 0) return null
  if (home.key === 'mine') return ' Your computers know it.'
  if (home.key === 'other')
    return ` The one your computers know is ${home.of ?? 'another owner'}’s.`
  return ' Your computers do not know it yet.'
}

export function RecoveryRows() {
  const [state, setState] = useState<Recovery | string>()
  const [ask, setAsk] = useState<Ask | null>(null)
  const { run, busy, error } = useAction()

  const load = useCallback(
    () =>
      recovery()
        .then((v) => setState('ok' in v ? v.reason : v))
        .catch(() => setState('Your home did not answer.')),
    [],
  )
  useEffect(() => void load(), [load])

  const known = typeof state === 'object' ? state : null
  const has = known !== null && known.keyMadeAt !== null
  const home = known?.home ?? null
  const unknown = has && home !== null && home.computers > 0 && home.key === 'none'
  return (
    <>
      <SettingRow
        name="Recovery key"
        wide
        place="settings#Recovery key"
        note={
          known === null ? (
            typeof state === 'string' ? (
              <span className="text-danger-ink">{state}</span>
            ) : (
              'One moment'
            )
          ) : known.keyMadeAt === null ? (
            'You have none. If you lose every phone and computer, only a code on the home computer itself lets you back in.'
          ) : (
            <>
              Made on <LocalTime at={known.keyMadeAt * 1000} opts={DAY} />. It lets you back in
              once, after you lose every phone and computer.{told(home)}
            </>
          )
        }
      >
        {has && (
          <Button variant="destructive" onClick={() => setAsk('revoke')}>
            Revoke
          </Button>
        )}
        {unknown && (
          <Button variant="outline" onClick={() => setAsk('use')}>
            Tell them
          </Button>
        )}
        <Button
          variant="outline"
          disabled={known === null}
          onClick={() => setAsk(has ? 'replace' : 'make')}
        >
          {has ? 'Make a new one' : 'Make one'}
        </Button>
      </SettingRow>
      {known !== null && known.consoleUntil !== null && (
        <SettingRow
          name="A code is out"
          note={
            <>
              Somebody asked your home for a way back in. It works for{' '}
              <Until at={known.consoleUntil * 1000} />.
              {error !== null && <span className="block text-danger-ink">{error}</span>}
            </>
          }
        >
          <Button
            variant="destructive"
            disabled={busy}
            onClick={() =>
              run(() => post('recovery/console-cancel'), { invalidate: false, onDone: load })
            }
          >
            {busy ? 'Cancelling it' : 'Cancel it'}
          </Button>
        </SettingRow>
      )}
      {ask !== null && <KeyDialog ask={ask} onDone={load} onClose={() => setAsk(null)} />}
    </>
  )
}
