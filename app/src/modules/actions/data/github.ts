export type Access =
  /** Read as the App. */
  | 'app'
  /** The App could not; the repository is public and anyone can. */
  | 'public'
  /** The App could not and the repository is private: it needs `actions: read`. */
  | 'needs-actions'
  /** Public, but the address's anonymous budget for the hour is spent. */
  | 'budget'
  /** GitHub answered something else (a 5xx, a shape that moved). */
  | 'denied'
  /** GitHub did not answer. */
  | 'unreachable'

export type AnonBudget = {
  remaining: number | null
  resetAt: number
  spent: boolean
}

export type RepoKind = 'app' | 'project' | 'engine'
