import { Link } from '@tanstack/react-router'
import {
  ExternalLinkIcon,
  KeyRoundIcon,
  LaptopIcon,
  LogOutIcon,
  MonitorIcon,
  MoonIcon,
  SettingsIcon,
  SmartphoneIcon,
  SunIcon,
  UserIcon,
} from 'lucide-react'
import { type ReactNode, useState } from 'react'

import type { Account } from '../core/settings/types'
import { client } from '../lib/client'
import { hasOwnPage, thisDevice } from '../lib/client/device'
import { cn } from '../lib/cn'
import { useSettled } from '../lib/settled'
import { useShown } from '../lib/shown'
import { isScheme, type Scheme, type ThemeChoice } from '../lib/theme'
import { saveTheme } from '../server/settings'
import { Letter } from './settings/parts'
import { ERROR_NOTE } from './settings/shared'
import { Bar, Disc } from './skeleton'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from './ui/dropdown-menu'
import { useAction } from './use-action'

// The person at the foot of the bar: what is about them rather than about the server. The account is
// asked of Pocket ID, so it arrives after the page; until then, or when nobody answers, the button
// opens the same menu without its head.

const SCHEMES: { value: Scheme; label: string; icon: ReactNode }[] = [
  { value: 'light', label: 'Light', icon: <SunIcon /> },
  { value: 'dark', label: 'Dark', icon: <MoonIcon /> },
  { value: 'system', label: 'System', icon: <MonitorIcon /> },
]

type Props = {
  account: Promise<Account | null>
  theme: ThemeChoice
  triggerClassName: string
  labelClassName: string
  /** At the end of the row. */
  trailing?: ReactNode
  /** A round button at the top of the page, on a phone: the picture fills it. */
  below?: boolean
}

export function AccountMenu({ account, ...rest }: Props) {
  const a = useSettled('account', account)
  return <Menu account={a ?? null} loading={a === undefined} {...rest} />
}

function Avatar({ account, size }: { account: Account | null; size: number }) {
  const [broken, setBroken] = useState<number>()
  if (account === null) return <UserIcon />
  if (broken === account.pictureVersion) return <Letter name={account.name} size={size} />
  return (
    <img
      onError={() => setBroken(account.pictureVersion)}
      src={client.picture(`profile-picture?v=${String(account.pictureVersion)}`)}
      alt=""
      width={size}
      height={size}
      style={{ width: size, height: size }}
      className="flex-none rounded-full object-cover"
    />
  )
}

function Menu({
  account,
  loading,
  theme,
  triggerClassName,
  labelClassName,
  trailing,
  below = false,
}: Omit<Props, 'account'> & { account: Account | null; loading: boolean }) {
  const { run, busy, error } = useAction()
  const [chosen, show] = useShown(theme.scheme, busy, error !== null)
  const pick = (scheme: Scheme) => {
    if (busy) return
    show(scheme)
    run(() => saveTheme({ data: { presetId: theme.presetId, scheme } }))
  }
  const label = account?.name ?? 'Account'

  return (
    // Non-modal: a rail menu has no business locking the page's scroll,
    // switching the body's pointer events off, or hiding the page from a
    // screen reader while it is open. Outside clicks still close it.
    <DropdownMenu modal={false}>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          aria-label="Account menu"
          data-tip={label}
          className={triggerClassName}
        >
          {/* A skeleton while the account is on its way, never a stand-in
              name: the button still opens the menu. */}
          {loading ? (
            <Disc size={below ? 40 : 22} />
          ) : (
            <Avatar account={account} size={below ? 40 : 22} />
          )}
          <span className={labelClassName}>{loading ? <Bar w="60%" h={11} /> : label}</span>
          {trailing}
        </button>
      </DropdownMenuTrigger>

      <DropdownMenuContent
        side={below ? 'bottom' : 'top'}
        align={below ? 'end' : 'start'}
        className="w-[15.5rem]"
      >
        {loading && (
          <>
            <DropdownMenuLabel className="flex items-center gap-2.5 py-2">
              <Disc size={34} />
              <span className="flex min-w-0 flex-1 flex-col gap-1.5">
                <Bar w="55%" h={11} />
                <Bar w="80%" h={9} />
              </span>
            </DropdownMenuLabel>
            <DropdownMenuSeparator />
          </>
        )}
        {account !== null && (
          <>
            <DropdownMenuLabel className="flex items-center gap-2.5 py-2">
              <Avatar account={account} size={34} />
              <span className="min-w-0">
                <span className="block truncate text-ui text-foreground font-semibold">
                  {account.name}
                </span>
                <span className="block truncate text-note text-muted-foreground">
                  {account.email || account.username}
                </span>
              </span>
            </DropdownMenuLabel>
            <DropdownMenuSeparator />
          </>
        )}

        <DropdownMenuGroup>
          <DropdownMenuItem asChild>
            <Link to="/profile">
              <UserIcon />
              You
            </Link>
          </DropdownMenuItem>
          <DropdownMenuItem asChild>
            <Link to="/settings" search={{}}>
              <SettingsIcon />
              Settings
            </Link>
          </DropdownMenuItem>
          {hasOwnPage && (
            <DropdownMenuItem asChild>
              <Link to="/this-computer">
                {client.phone === null ? <LaptopIcon /> : <SmartphoneIcon />}
                {thisDevice()}
              </Link>
            </DropdownMenuItem>
          )}
        </DropdownMenuGroup>

        <DropdownMenuSeparator />
        <DropdownMenuLabel className="pt-1.5 pb-0.5 text-note text-muted-foreground font-medium">
          Theme
        </DropdownMenuLabel>
        <DropdownMenuRadioGroup
          value={chosen}
          aria-busy={busy}
          onValueChange={(v) => {
            if (isScheme(v)) pick(v)
          }}
        >
          {SCHEMES.map((s) => (
            <DropdownMenuRadioItem
              key={s.value}
              value={s.value}
              // Stays open, so the change can be seen before choosing again.
              onSelect={(e) => {
                e.preventDefault()
              }}
            >
              {s.icon}
              {s.label}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        {error !== null && (
          <p role="alert" className={cn(ERROR_NOTE, 'px-2.5 pt-1 pb-1.5')}>
            {error}
          </p>
        )}

        <DropdownMenuSeparator />
        {account !== null && account.accountUrl !== '' && (
          <DropdownMenuItem asChild>
            <a href={account.accountUrl} target="_blank" rel="noreferrer">
              <KeyRoundIcon />
              Passkeys
              <ExternalLinkIcon className="ml-auto" />
            </a>
          </DropdownMenuItem>
        )}
        {/* A full page load, not a router link: this is a server route, which
            clears the session and lands on the login page. */}
        {client.signOut !== null && (
          <DropdownMenuItem asChild>
            <a href={client.signOut}>
              <LogOutIcon />
              Sign out
            </a>
          </DropdownMenuItem>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
