// NixOS release facts the Server › Updates card draws: the shapes the
// controller answers `updates.nixos_release` with (agent edge feed/live/nixos.rs
// reads endoflife.date, GitHub and the release notes), and the date a version
// string carries. Pure and client-safe.

export type NixosCycle = {
  /** `26.05` */
  cycle: string
  codename: string
  /** `YYYY-MM-DD`; empty when the source does not say. */
  releaseDate: string
  /** `YYYY-MM-DD`, the last day of support; empty when the source does not say. */
  eol: string
}

export type Support = {
  state: 'supported' | 'ending' | 'ended'
  eol: string
  /** Whole days from today to `eol`; negative once it has passed. */
  days: number
}

/** `25.11.20260630.b6018f8` → `2026-06-30`, the date of the locked nixpkgs commit. */
export function builtOn(version: string): string | null {
  const m = /^\d+\.\d+\.(\d{4})(\d{2})(\d{2})\./.exec(version)
  return m === null ? null : `${m[1] ?? ''}-${m[2] ?? ''}-${m[3] ?? ''}`
}

/** Same shape as components/release-notes.tsx's `Release`. */
export type NixosNotes = {
  version: string
  date: string
  url: string
  sections: { name: string; items: string[] }[]
  truncated: boolean
}
