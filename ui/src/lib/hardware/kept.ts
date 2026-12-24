import type { PartKind, Spec } from './catalog'

// What the server keeps of the parts (agent/store/src/parts.rs): the ones a person named, the
// pictures they added, and what the server itself is built of.

/** The kinds nothing in a machine reports, so a person chooses them. */
export const CHOSEN_KINDS = ['case', 'cooler', 'psu'] as const
export type ChosenKind = (typeof CHOSEN_KINDS)[number]

export type KeptPart = {
  /** One of the catalog's, which this one then replaces, or an id of its own. */
  id: string
  kind: PartKind
  name: string
  detail: string
  specs: Spec[]
  /** How a machine names it: any of these inside what it reports. */
  match: string[]
}

/** With no id it is a new one. */
export type PartToSave = Omit<KeptPart, 'id'> & { id: string | null }

export type KeptPicture = { v: string; width: number; height: number }

export type KeptParts = {
  parts: KeptPart[]
  /** By part, of the catalog or added. */
  pictures: Record<string, KeptPicture>
  server: Partial<Record<ChosenKind, string>>
}
