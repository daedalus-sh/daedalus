import type { Part, PartKind } from './catalog'

/** One thing a machine is built of: what was reported of it, and the part it was recognised as. */
export type Piece = {
  id: string
  kind: PartKind
  /** What it is, where a person reads it: "Processor". */
  title: string
  part: Part | null
  /** How the machine names it: with this a part nobody knew is found again. */
  said: string | null
  /** What it is called, by the part or by the machine. */
  name: string
  /** Its name where it stands, when there is more to say: "2 × ", or how large. */
  shown?: string
  /** One line under the name. */
  what?: string
  /** How it is drawn without a picture. */
  turns?: boolean
  os?: string
  folds?: boolean
  /** Memory or storage that is a chip on the board: a phone's, a Mac's. */
  soldered?: boolean
  /** Of several to be told apart by a person: a case nothing reports, or the colour of a Mac. */
  choose?: {
    /** What the list is of: "Which case". */
    label: string
    of: readonly { id: string; name: string }[]
    now: string | null
    /** Whether one that is not in the list can be added to it. */
    adds: boolean
    set: (id: string | null) => Promise<unknown>
  }
}

/** Where what a person says of it is kept: under the part, or under a new one found by its name. */
export const canBeTold = (p: Piece): boolean => p.part !== null || (p.said ?? '').trim().length >= 3
