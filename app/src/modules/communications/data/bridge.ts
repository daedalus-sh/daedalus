export type AccountState = 'connected' | 'locked' | 'signed-out'

export type SyncState = 'syncing' | 'idle'

export type FolderKind = 'system' | 'folder' | 'label'

export type BridgeFolder = {
  name: string
  kind: FolderKind
  messages: number
  unseen: number
}

/** One day of All Mail by arrival, the box's local day. `sent`: from one of the account's addresses. */
export type MailDay = {
  day: string
  received: number
  sent: number
}

export type MailSender = {
  address: string
  name: string
  count: number
}

export type MailMessage = {
  date: string
  fromName: string
  fromAddress: string
  subject: string
  unread: boolean
  flagged: boolean
  attachments: boolean
}

/** What the supervisor last read of an account over IMAP. */
export type Mailbox = {
  readAt: string
  /** The last read failed; everything else is from the last good one (empty if none). */
  error: string | null
  folders: BridgeFolder[]
  /** Thirty days, oldest first. */
  days: MailDay[]
  /** More than the supervisor counts in one read arrived in the window: the counts are partial. */
  windowCapped: boolean
  /** Received in the window, at most ten, by count. */
  topSenders: MailSender[]
  /** INBOX, newest first, at most fifteen. */
  recent: MailMessage[]
}

export type BridgeAccount = {
  id: string
  username: string
  state: AccountState
  /** Each address its own mailbox, rather than one combined. */
  splitMode: boolean
  addresses: string[]
  usedBytes: number
  totalBytes: number
  sync: {
    state: SyncState
    /** 0..1. */
    progress: number
    elapsedMs: number
    /** Bridge's own estimate. */
    remainingMs: number
    startedAt: string | null
    finishedAt: string | null
    /** The last completed sync this supervisor saw. */
    lastDurationMs: number | null
  }
  /** Null until the supervisor's first IMAP read of the account. */
  mailbox: Mailbox | null
}

/**
 * Bridge's own settings, each absent when Bridge did not answer for it: an
 * absent one is not drawn.
 */
export type BridgeSettings = {
  keychain?: string
  allMailVisible?: boolean
  alternativeRouting?: boolean
  telemetryDisabled?: boolean
  automaticUpdates?: boolean
  earlyAccess?: boolean
}

/**
 * One thing that happened, newest first. `kind` is kept as the supervisor
 * wrote it rather than refused when unknown: a kind added later is one event
 * row this page labels plainly, not a page that stops reading the file.
 */
export type BridgeEvent = {
  at: string
  kind: string
  detail: string
}

export type BridgeStatus = {
  schemaVersion: 2
  /** `starting` until Bridge's gRPC service answers and the accounts are read. */
  phase: 'starting' | 'running'
  startedAt: string
  updatedAt: string
  version: string
  /** Bridge's own verdict: its IMAP listener is open only while Proton's API answers. Null: not said yet. */
  online: boolean | null
  /** Port 0 until Bridge has reported its settings. `ssl` false is STARTTLS. */
  imap: {
    port: number
    ssl: boolean
  }
  smtp: {
    port: number
    ssl: boolean
  }
  settings: BridgeSettings
  /** The message store and the search index on disk. Null until first measured. */
  disk: {
    messageStoreBytes: number
    indexBytes: number
    measuredAt: string
  } | null
  users: BridgeAccount[]
  events: BridgeEvent[]
}

export type BridgeReport = {
  /** The last document Bridge wrote. Null when there is none to read. */
  status: BridgeStatus | null
  /**
   * Written within REPORTING_MS. False: the file is missing, unreadable or
   * old, which means the container (or its supervisor) is not running.
   */
  reporting: boolean
  /** Why the document could not be read: malformed, or another schema version. */
  error: string | null
}
