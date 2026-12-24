import { ArrowUpRightIcon } from 'lucide-react'
import { useState } from 'react'
import type { InstallationStatus } from '../../core/settings/types'
import { useShown } from '../../lib/shown'
import { trustAccountFn, trustInstallationFn, untrustAccountFn } from '../../server/settings'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { Switch } from '../ui/switch'
import { useAction } from '../use-action'
import { Dot } from '../viz'
import { Letter, Out } from './parts'
import { ERROR_NOTE, NOTE_SHOWN } from './shared'

// The accounts this home's GitHub App may read: the owner's, which is built, and every other one
// switched on (site.json github.trustedAccounts). Trust comes first: switch an account on, Apply,
// then install the App on it from its row. One that installed the App without being switched on is
// listed too, and gets nothing until it is.

type Action = ReturnType<typeof useAction>

export function Installations({
  list,
  settingsUrl,
  installUrl,
}: {
  list: InstallationStatus[]
  settingsUrl: string | null
  installUrl: string | null
}) {
  const action = useAction()
  return (
    <>
      <ul className="m-0 list-none p-0">
        {list.map((i) => (
          <AccountRow
            key={i.accountId ?? i.account}
            i={i}
            installUrl={installUrl}
            action={action}
          />
        ))}
      </ul>
      <AddAccount action={action} />
      <div aria-live="polite" className="mt-2">
        {action.error !== null && (
          <p role="alert" className={ERROR_NOTE}>
            {action.error}
          </p>
        )}
        {action.notice !== null && <p className={NOTE_SHOWN}>{action.notice}</p>}
      </div>
      {list.some((i) => i.missing.length > 0) && (
        <p className={`${NOTE_SHOWN} mt-4`}>
          To allow what is missing: open the{' '}
          {settingsUrl === null ? (
            'permissions of the App'
          ) : (
            <Out href={`${settingsUrl}/permissions`}>permissions of the App</Out>
          )}
          , set it to Read-only under Repository permissions and save. Then accept it on each
          account. The server sees it within half an hour.
        </p>
      )}
    </>
  )
}

function AccountRow({
  i,
  installUrl,
  action,
}: {
  i: InstallationStatus
  installUrl: string | null
  action: Action
}) {
  const trusted = i.owner || (i.pending !== null ? i.pending === 'trust' : i.state !== 'untrusted')
  const [shown, show] = useShown(trusted, action.busy, action.error !== null)
  const toggle = (on: boolean) => {
    const { installationId, accountId, account } = i
    if (accountId === null) return
    show(on)
    action.run(
      () =>
        on
          ? installationId !== null
            ? trustInstallationFn({ data: { installationId } })
            : trustAccountFn({ data: { login: account } })
          : untrustAccountFn({ data: { id: accountId } }),
      { notice: `${account} is ${on ? 'read' : 'not read any more'} after Apply.` },
    )
  }
  const how = tone(i)
  const [broken, setBroken] = useState(false)
  return (
    <li className="flex min-h-14 items-center gap-3 border-border border-t py-2 first:border-t-0">
      {i.accountId === null || broken ? (
        <Letter name={i.account} size={28} />
      ) : (
        <img
          src={`https://avatars.githubusercontent.com/u/${String(i.accountId)}?s=56`}
          alt=""
          onError={() => setBroken(true)}
          width={28}
          height={28}
          className="flex-none rounded-lg"
        />
      )}
      <span className="min-w-0 flex-1">
        <a
          href={`https://github.com/${i.account}`}
          target="_blank"
          rel="noreferrer"
          className="block truncate text-ui font-semibold text-foreground"
        >
          {i.account}
        </a>
        <span className="block text-note text-muted-foreground [overflow-wrap:anywhere]">
          {how !== null && <Dot state={how} />} {[label(i), ...detail(i)].join(', ')}
        </span>
      </span>
      {i.state === 'not-installed' && trusted && installUrl !== null && i.accountId !== null && (
        <Button asChild variant="outline" size="sm">
          <a
            href={`${installUrl}/permissions?target_id=${String(i.accountId)}`}
            target="_blank"
            rel="noreferrer"
          >
            Install
            <ArrowUpRightIcon />
          </a>
        </Button>
      )}
      {!i.owner && (
        <Switch
          checked={shown}
          disabled={action.busy || i.accountId === null}
          aria-label={`Read ${i.account}`}
          onCheckedChange={toggle}
        />
      )}
    </li>
  )
}

/** An account to read before it has the App, by its name on GitHub. */
function AddAccount({ action }: { action: Action }) {
  const [adding, setAdding] = useState(false)
  const [login, setLogin] = useState('')
  const value = login.trim()
  return (
    <form
      className="mt-2 flex items-center gap-2"
      onSubmit={(e) => {
        e.preventDefault()
        if (action.busy || value === '') return
        setAdding(true)
        action.run(() => trustAccountFn({ data: { login: value } }), {
          onDone: () => setLogin(''),
          notice: `${value} is read after Apply. Then install the App on it from its row.`,
        })
      }}
    >
      <Input
        value={login}
        onChange={(e) => setLogin(e.target.value)}
        placeholder="Another account on GitHub"
        aria-label="Another account on GitHub"
        spellCheck={false}
        className="min-w-0 flex-1"
      />
      <Button type="submit" variant="outline" disabled={action.busy || value === ''}>
        {action.busy && adding ? 'Looking…' : 'Read it too'}
      </Button>
    </form>
  )
}

function label(i: InstallationStatus): string {
  if (i.state === 'error') return 'No token'
  if (i.owner) return i.state === 'ok' ? 'Builds' : 'No token'
  return { untrusted: 'Off', 'not-installed': 'Not installed there', ok: 'Only reads' }[i.state]
}

/** The usual answer (it builds, it reads) has no dot. */
function tone(i: InstallationStatus): 'warn' | 'bad' | 'off' | null {
  if (i.state === 'error') return 'bad'
  if (i.state === 'untrusted') return 'warn'
  if (i.state === 'not-installed') return 'off'
  return i.missing.length > 0 ? 'warn' : null
}

function detail(i: InstallationStatus): string[] {
  return [
    ...(i.selection === null
      ? []
      : [i.selection === 'all' ? 'every repository' : 'the repositories picked there']),
    ...(i.missing.length > 0 ? [`not allowed: ${i.missing.join(', ')}`] : []),
    ...(i.state === 'error' && i.reason !== null ? [i.reason] : []),
    ...(i.pending === 'trust' ? ['on after Apply'] : []),
    ...(i.pending === 'untrust' ? ['off after Apply'] : []),
  ]
}
