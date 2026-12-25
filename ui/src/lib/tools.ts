import type { HomeTool, ToolComputer, ToolCopy, ToolState } from '../host/controller/generated'

// How a tool of the home's list stands on one computer, in the words the page says it with.

export type ToolAct =
  /** Put it there. */
  | 'install'
  /** Daedalus's own in place of the copy that is there, which is kept. */
  | 'take-over'
  /** Not looked after there any more. */
  | 'remove'

export type Stand = {
  dot: 'ok' | 'warn' | 'bad' | 'off' | 'run'
  version: string | null
  /** How it is, or came to be, there. */
  says: string
  wrong: boolean
  acts: ToolAct[]
  /** The copies Daedalus did not put there. */
  copies: ToolCopy[]
}

/** Which installer brought a copy, by the name the computer gives it. */
const FROM: Record<string, string> = {
  homebrew: 'Homebrew',
  npm: 'npm',
  winget: 'WinGet',
  maker: 'its own installer',
  nix: 'Nix',
}
export const installerOf = (how: string): string => FROM[how] ?? 'its installer'

/** How a copy came there, and whether it can be updated from here. */
export function copySays(c: ToolCopy): string {
  if (c.how === 'app') return 'Comes with an app, which updates it.'
  const from = FROM[c.how]
  if (from === undefined) return 'Installed outside Daedalus, so it cannot be updated from here.'
  return c.update || c.how === 'nix'
    ? `Installed with ${from}.`
    : `Installed with ${from}, which cannot be asked from here.`
}

const said = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1)

export function standOf(t: HomeTool, c: ToolComputer): Stand {
  const s: ToolState | undefined = c.report?.tools.find((x) => x.id === t.id)
  const listed = Object.hasOwn(t.computers, c.id)
  const copies = s?.copies ?? []
  const stand = (
    dot: Stand['dot'],
    says: string,
    acts: ToolAct[] = [],
    version = s?.ours?.version ?? null,
  ): Stand => ({ dot, version, says, wrong: dot === 'bad', acts, copies })
  const quit: ToolAct[] = listed ? ['remove'] : []

  if (c.state === 'old') return stand('off', 'Its Daedalus is older than this list.')
  if (c.state === 'off')
    return stand('off', 'Not allowed there. It is switched on at that computer.', quit)
  if (c.report === null || s === undefined)
    return c.state === 'nobody'
      ? stand('off', 'Nobody is signed in there now.', quit)
      : stand('off', 'Away, and not looked at yet.', quit)

  const later = c.state === 'here' ? '' : ' It is away, and follows when it is back.'
  if (s.doing !== null) return stand('run', s.doing)

  // NixOS: its own system carries the tool.
  if (c.report.nix) {
    const there = copies.find((x) => x.how === 'nix' && x.version === t.version)
    if (listed)
      return {
        ...(there === undefined
          ? stand('warn', `${t.version ?? ''} comes with the next update of this computer.`, quit)
          : stand('ok', 'Kept by Daedalus.', quit, there.version)),
        copies: copies.filter((x) => x.how !== 'nix'),
      }
    if (c.id !== 'home')
      return stand('off', copies.length > 0 ? '' : 'Not found. Its own setup installs programs.')
  } else if (listed) {
    if (s.problem !== null) return stand('bad', `${said(s.problem)}. It tries again.`, quit)
    if (s.ours !== null)
      return s.ours.version === t.version
        ? stand('ok', `Kept by Daedalus.${later}`, quit)
        : stand('warn', later === '' ? `${t.version ?? ''} is on its way.` : later.trim(), quit)
    // A copy that was there is left alone until a person hands it over.
    if (copies.length === 0 || t.computers[c.id] === true)
      return stand('warn', later === '' ? `${t.version ?? ''} is on its way.` : later.trim(), quit)
  }

  const system = c.report.system
  if (system === null || !t.systems.includes(system))
    return stand('off', copies.length > 0 ? '' : 'Its maker has no build for this computer.', quit)
  if (copies.length > 0) return stand('off', '', ['take-over', ...quit], null)
  if (s.picked_gone !== null)
    return stand('warn', `The file picked there is gone: ${s.picked_gone}`, ['install'])
  return stand('off', 'Not found. Its file can be picked at that computer.', ['install'])
}

/** `a` is a later version than `b`; what cannot be read is not. */
export function later(a: string, b: string): boolean {
  const parts = (v: string) => (/^\d+(\.\d+)*$/.test(v) ? v.split('.').map(Number) : null)
  const [x, y] = [parts(a), parts(b)]
  if (x === null || y === null) return false
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const d = (x[i] ?? 0) - (y[i] ?? 0)
    if (d !== 0) return d > 0
  }
  return false
}

/** The newest version, where the list has an older one. */
export const newerOf = (t: HomeTool, newest: Record<string, string>): string | null => {
  const n = newest[t.id]
  return n !== undefined && t.version !== null && later(n, t.version) ? n : null
}
