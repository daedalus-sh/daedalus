// Generated from agent/src (src/ts.rs). Do not edit: change the Rust type,
// then run agent/gate.sh gen.

/** The agent release this engine builds (Cargo.toml); the box's controller runs it, with the build's `+<id>`, once the engine is applied. */
export const AGENT_VERSION = '0.48.0'

/** The port a lemonade answers on unless its policy names another (providers/lemonade.rs). */
export const LEMONADE_DEFAULT_PORT = 13305

/** The release people see (agent/names/names.json); `AGENT_VERSION` is the build updates compare. */
export const RELEASE = '0.5.1'

/** The engine's repository, `owner/name` on GitHub. */
export const REPO = 'daedalus-sh/daedalus'

/** Where the engine's site is. */
export const SITE = 'daedalus.toscanini.me'
