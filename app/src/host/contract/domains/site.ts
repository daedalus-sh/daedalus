// /export/site.json — the box's identity, as nix built it. The four facts both
// sides of the app spell hostnames from come from env instead (host/site.ts
// says why); this reader is for the server-only facts a page renders: mail,
// the operator, the release and the rest of what the box calls itself
// (Settings › General).

/**
 * Who the box's mail is from and to, the relay it leaves through
 * (`fleet.mail`), and how msmtp speaks to it (platform/mail's settings, as
 * nix configured them). '' and null: an export that does not carry the fact.
 */
export type MailIdentity = {
  sender: string
  alertTo: string
  smtpHost: string
  smtpPort: number | null
  /** TLS on the connection. */
  tls: boolean | null
  /** TLS by STARTTLS after a plain greeting, rather than from the first byte. */
  starttls: boolean | null
  /** The CA bundle msmtp checks the relay's certificate against. */
  trustFile: string | null
  /** Whether msmtp logs in, and as whom. */
  auth: boolean | null
  user: string | null
  /** The system mailers that hand msmtp their mail, each true while the box runs it. */
  notifiers: { smartd: boolean | null; zed: boolean | null }
}

/** A git author the box can commit as. */
export type GitIdentity = { name: string; email: string }

/**
 * The identities site.json's `commits.author` chooses between, as nix
 * configured them (`site.git`).
 */
export type GitIdentities = { box: GitIdentity; operator: GitIdentity }

/** The release, as platform/export.nix states it (`site.nixos`). */
export type NixosFacts = {
  /** `25.11.20260630.b6018f8` */
  version: string
  /** `25.11`; the channel is `nixos-<release>`. */
  release: string
  codeName: string
  /** The nixpkgs commit the flake locked. Null when nixpkgs was not a git input. */
  revision: string | null
  /** This generation's kernel, which a switch without a reboot can leave ahead of the running one. */
  kernel: string
  stateVersion: string
}
