import { CheckIcon, CopyIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import { cn } from '../../lib/cn'
import type { McpScope, McpTokenRow } from '../../lib/mcp'
import { MCP_TOOLS } from '../../server/mcp-tools'
import { mintMcpTokenFn, revokeMcpTokenFn } from '../../server/settings'
import { Ago, DAY, LocalTime } from '../ago'
import { CELL_NAME, CELL_QUIET, TABLE, TABLE_HEAD, TABLE_ROW, TableMore } from '../table'
import { Button } from '../ui/button'
import { Picker } from '../ui/picker'
import { useAction } from '../use-action'
import { Section } from '../viz'
import { TextField } from './parts'
import { ERROR_NOTE, NOTE_SHOWN } from './shared'
import { AskDialog, DialogFoot } from './side-panel'

// The tokens an assistant shows to use this server's tools. One is shown once, when it is made: the
// server keeps only a digest and cannot give it again. How many tools each may use is counted from the
// same list the server offers them from.

const READS = MCP_TOOLS.filter((t) => t.scope === 'read').length
const ALL = MCP_TOOLS.length

const MAY: Record<McpScope, string> = {
  read: `Only read, ${String(READS)} tools`,
  write: `Change things, ${String(ALL)} tools`,
}

const GRID =
  'grid items-center gap-x-6 grid-cols-[minmax(0,1fr)_minmax(0,1fr)_5rem_7rem_6rem] @max-[38rem]/table:grid-cols-[minmax(0,1fr)_auto]'
const WIDE = '@max-[38rem]/table:hidden'

export function McpTokens({ tokens }: { tokens: McpTokenRow[] }) {
  const [making, setMaking] = useState(false)
  const [ending, setEnding] = useState<McpTokenRow | null>(null)
  const [old, setOld] = useState(false)
  const live = tokens.filter((t) => t.revokedAt === null)
  const revoked = tokens.filter((t) => t.revokedAt !== null)
  return (
    <Section
      title="Tokens for assistants"
      place="settings/developer#Tokens for assistants"
      aside={
        <Button variant="outline" size="sm" onClick={() => setMaking(true)}>
          <PlusIcon />
          New token
        </Button>
      }
    >
      <ul className={TABLE}>
        {tokens.length > 0 && (
          <li className={cn(GRID, TABLE_HEAD)}>
            <span>Name</span>
            <span className={WIDE}>May</span>
            <span className={cn(WIDE, 'text-right')}>Made</span>
            <span className={cn(WIDE, 'text-right')}>Last used</span>
            <span />
          </li>
        )}
        {live.map((t) => (
          <Row key={t.id} t={t} onRevoke={() => setEnding(t)} />
        ))}
        {old && revoked.map((t) => <Row key={t.id} t={t} />)}
        {revoked.length > 0 && (
          <TableMore
            open={old}
            onToggle={() => setOld(!old)}
            more={`And ${String(revoked.length)} revoked`}
            less="Only the ones that work"
          />
        )}
      </ul>
      <p className={cn(NOTE_SHOWN, 'mt-3')}>
        {live.length === 0
          ? 'No assistant can use this server now.'
          : 'They work at home only: this door is not open to the outside.'}
      </p>
      {making && <NewToken onClose={() => setMaking(false)} />}
      {ending !== null && <Revoke t={ending} onClose={() => setEnding(null)} />}
    </Section>
  )
}

function Row({ t, onRevoke }: { t: McpTokenRow; onRevoke?: () => void }) {
  const used = t.lastUsedAt === null ? 'Never' : <Ago at={t.lastUsedAt} />
  return (
    <li className={cn(GRID, TABLE_ROW)}>
      <span className="min-w-0">
        <span
          className={cn(
            CELL_NAME,
            'block whitespace-normal [overflow-wrap:anywhere]',
            t.revokedAt !== null && 'text-muted-foreground',
          )}
        >
          {t.label}
        </span>
        <span className="hidden text-note text-muted-foreground @max-[38rem]/table:block">
          {MAY[t.scope]}, made <LocalTime at={t.createdAt} opts={DAY} />, used{' '}
          {t.lastUsedAt === null ? 'never' : used}
        </span>
      </span>
      <span className={cn(CELL_QUIET, WIDE)}>{MAY[t.scope]}</span>
      <span className={cn(CELL_QUIET, WIDE, 'text-right')}>
        <LocalTime at={t.createdAt} opts={DAY} />
      </span>
      <span className={cn(CELL_QUIET, WIDE, 'text-right')}>{used}</span>
      <span className="text-right">
        {t.revokedAt === null ? (
          <Button variant="destructive" size="sm" onClick={onRevoke}>
            Revoke
          </Button>
        ) : (
          <span className={CELL_QUIET}>
            Ended <LocalTime at={t.revokedAt} opts={DAY} />
          </span>
        )}
      </span>
    </li>
  )
}

function NewToken({ onClose }: { onClose: () => void }) {
  const [label, setLabel] = useState('')
  const [scope, setScope] = useState<McpScope>('read')
  const [made, setMade] = useState<string | null>(null)
  const { run, busy, error } = useAction()
  const name = label.trim()
  if (made !== null)
    return (
      <AskDialog
        title={`The token of ${name}`}
        detail="It is shown this once. Give it to the assistant now; if it is lost, revoke it and make another."
        onClose={onClose}
      >
        <TokenOnce value={made} />
        <DialogFoot>
          <Button onClick={onClose}>I have it</Button>
        </DialogFoot>
      </AskDialog>
    )
  return (
    <AskDialog title="New token" onClose={onClose}>
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          if (name === '') return
          run(() => mintMcpTokenFn({ data: { label: name, scope } }), {
            onDone: (r) => setMade(r.value.token),
          })
        }}
      >
        <TextField
          label="Who has it"
          hint="What it changes is written down under this name"
          autoFocus
          maxLength={64}
          value={label}
          onValue={setLabel}
        />
        <div className="flex flex-col gap-1.5">
          <span className="text-ui font-semibold">May</span>
          <Picker
            value={scope}
            aria-label="May"
            className="w-full"
            options={[
              { value: 'read', label: MAY.read },
              { value: 'write', label: MAY.write },
            ]}
            onChange={(v) => setScope(v as McpScope)}
          />
          <span className="text-note text-muted-foreground">
            {scope === 'read'
              ? 'Apps, builds, updates, names, the site files and what an Apply would change'
              : 'Also builds, puts versions live, updates and applies: what the buttons here do, and no more'}
          </span>
        </div>
        {error !== null && <p className={ERROR_NOTE}>{error}</p>}
        <DialogFoot>
          <Button type="button" variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={busy || name === ''}>
            {busy ? 'Making it' : 'Make it'}
          </Button>
        </DialogFoot>
      </form>
    </AskDialog>
  )
}

function Revoke({ t, onClose }: { t: McpTokenRow; onClose: () => void }) {
  const { run, busy, error } = useAction()
  return (
    <AskDialog
      title={`Revoke ${t.label}?`}
      detail="Whatever uses it stops at once. It cannot be brought back; make a new one instead."
      onClose={onClose}
    >
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      <DialogFoot>
        <Button variant="ghost" onClick={onClose}>
          Cancel
        </Button>
        <Button
          variant="destructive"
          disabled={busy}
          onClick={() => run(() => revokeMcpTokenFn({ data: { id: t.id } }), { onDone: onClose })}
        >
          Revoke
        </Button>
      </DialogFoot>
    </AskDialog>
  )
}

function TokenOnce({ value }: { value: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <div className="flex items-center gap-3 rounded-[14px] bg-raised py-3 pr-3 pl-4">
      <code className="min-w-0 flex-1 select-all font-mono text-ui leading-6 [overflow-wrap:anywhere]">
        {value}
      </code>
      <Button
        variant="outline"
        size="sm"
        aria-label="Copy the token"
        onClick={() =>
          navigator.clipboard
            .writeText(value)
            .then(() => setCopied(true))
            .catch(() => setCopied(false))
        }
      >
        {copied ? <CheckIcon aria-hidden="true" /> : <CopyIcon aria-hidden="true" />}
        {copied ? 'Copied' : 'Copy'}
      </Button>
    </div>
  )
}
