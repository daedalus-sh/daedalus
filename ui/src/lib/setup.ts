import type { Part, Reach, Thing, Whose } from '../host/controller/generated'

// What a computer has set up, in words: its open ports, DNS, SSH, sharing and what starts by itself.

const REACH: Record<Reach, string> = {
  here: 'Only this computer',
  home: 'Your home network',
  anyone: 'Anyone who can reach this computer',
  unknown: 'Not known who can reach it',
}

export const reachWords = (r: Reach | null): string | undefined =>
  r === null ? undefined : REACH[r]

/** Whether Daedalus made it, and who did if not; a thing called as its program does not say it twice. */
export function whoseWords({ by, name: of }: Whose, what?: string): string {
  const name = of === what ? null : of
  switch (by) {
    case 'daedalus':
      return name === null ? 'Made by Daedalus' : `Made by Daedalus, for ${name}`
    case 'system':
      return name === null ? 'Part of the system' : `${name}, part of the system`
    case 'other':
      return name === null ? 'Not made by Daedalus' : `${name}, not made by Daedalus`
    default:
      return 'Not known who made it'
  }
}

/** What stands under a thing: whose it is, and what else is known, a sentence each. */
export const underWords = ({ what, whose, notes }: Thing): string =>
  [whoseWords(whose, what), ...notes.map((s) => s.charAt(0).toUpperCase() + s.slice(1))].join('. ')

/** Under the name of a kind of thing: how many of them are Daedalus's. */
export function countWords({ things, more }: Part): string | undefined {
  const made = things.filter((t) => t.whose.by === 'daedalus').length
  // Of a single one its own line says it.
  if (things.length + more < 2) return undefined
  // Of a list that was cut only a part was counted.
  if (more > 0) return `${String(things.length + more)} in all`
  return `${made === 0 ? 'None' : String(made)} of ${String(things.length)} made by Daedalus`
}

const EMPTY: Record<string, string> = {
  ports: 'No port is open.',
  dns: 'No DNS is set.',
  ssh: 'SSH is not set up.',
  sharing: 'Nothing is shared.',
  starts: 'Nothing starts by itself.',
}

/** What stands in place of an empty list; nothing where it could not be read, which is said. */
export const emptyWords = ({ id, things, untold }: Part): string | null =>
  things.length > 0 || untold.length > 0 ? null : (EMPTY[id] ?? 'Nothing.')

/** The few worth a look, and those that fold away under one line. */
export function sorted({ id, things }: Part): { first: Thing[]; rest: Thing[]; title: string } {
  const quiet = (t: Thing) =>
    t.wrong === null &&
    (id === 'ports'
      ? t.reach === 'here'
      : id === 'starts' && (t.whose.by === 'system' || t.whose.by === 'daedalus'))
  const rest = things.filter(quiet)
  if (rest.length <= 3) return { first: things, rest: [], title: '' }
  const n = String(rest.length)
  return {
    first: things.filter((t) => !quiet(t)),
    rest,
    title:
      id === 'ports'
        ? `${n} that only this computer can reach`
        : `${n} from Daedalus and the system`,
  }
}
