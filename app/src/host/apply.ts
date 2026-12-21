import type { Ctx } from '../core/ctx'
import { type Decoder, literal, nullable, obj, optional, str } from '../lib/contract/decode'
import { REBOOT_REQUIRED } from '../lib/reboot-required'
import { defineRootVerb } from './root-verb'

// What this app still reads of Apply: the status of the root helper's `apply`
// verb (host/root-verb.ts has the mechanics). The controller plans, approves
// and starts every Apply (controller/api/apply.rs, wave 6.5.4), and
// `daedalus-apply@<run>` does the privileged part (`daedalus-agent apply-run`
// over nix/stacks/daedalus/host/apply-run.sh, 6.5.6).

export type ApplyState = 'idle' | 'running' | 'done' | 'failed'

export type ApplyStatus = {
  id: string | null
  state: ApplyState
  phase: string
  error: string
  /** When the host agent took the request — null while idle. */
  startedAt: string | null
  finishedAt: string | null
  commit: string | null
  /** A `reboot-required` Apply the box has not booted since (readApplyStatus). Never in the file. */
  rebootPending?: boolean
}

/** The status file the host agent writes; decoding `{}` is the idle status. */
const APPLY_STATUS: Decoder<ApplyStatus> = obj({
  id: optional(nullable(str), null),
  state: optional(literal('idle', 'running', 'done', 'failed'), 'idle'),
  phase: optional(str, ''),
  error: optional(str, ''),
  startedAt: optional(nullable(str), null),
  finishedAt: optional(nullable(str), null),
  commit: optional(nullable(str), null),
})

const verb = defineRootVerb<ApplyStatus>({
  verb: 'apply',
  status: APPLY_STATUS,
  ended: (s) =>
    `The host agent ended during "${s.phase}" without reporting a result. ` +
    "The rebuild may or may not have completed — check `journalctl -u 'daedalus-apply@*'` " +
    'and `git log` in the configuration checkout before applying again.',
})

/**
 * The status, with a run that ended without its last word reported as dead
 * (host/root-verb.ts): a box that went down mid-Apply runs no reaper and
 * leaves the file `running`, and the gate refuses every Apply while it says
 * so. A `reboot-required` Apply says whether the box has booted since.
 */
export async function readApplyStatus(ctx: Pick<Ctx, 'controller'>): Promise<ApplyStatus> {
  const s = await verb.readStatus(ctx)
  if (s.state === 'done' && s.phase === REBOOT_REQUIRED) {
    return { ...s, rebootPending: await notBootedSince(s.finishedAt) }
  }
  return s
}

/**
 * Whether the box has not booted since `iso`: what keeps a `reboot-required`
 * Apply on the bar until the reboot it asked for. The container shares the
 * host's kernel, so /proc/uptime is the box's. Unreadable reads as pending —
 * a note too many beats a reboot nobody was told about.
 */
async function notBootedSince(iso: string | null): Promise<boolean> {
  const finished = Date.parse(iso ?? '')
  if (!Number.isFinite(finished)) return true
  try {
    const { readFile } = await import('node:fs/promises')
    const up = Number.parseFloat((await readFile('/proc/uptime', 'utf8')).split(' ')[0] ?? '')
    return !Number.isFinite(up) || Date.now() - up * 1000 < finished
  } catch {
    return true
  }
}
