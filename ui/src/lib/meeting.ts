import { get } from './browser-sign-in'
import { isRecord } from './is-record'

// The code computers and phones join by, as the controller tells it to an owner
// (agent/src/service/web/access/meeting.rs): one for the whole home. `until` is Unix seconds.

const STAGES = ['open', 'met', 'waiting', 'joined', 'expected', 'ended'] as const
export type MeetingStage = (typeof STAGES)[number]

export type Newcomer = { name: string; system: string; phone: boolean; key: string }

export type MeetingNow = {
  id: string
  stage: MeetingStage
  /** To type, and to scan; null once used. */
  code: string | null
  link: string | null
  until: number
  /** Who came by it. */
  them: Newcomer | null
  why: string | null
}

/** `on`: the meeting server answers, so a code can be shown. */
export type Meeting = { on: boolean; now: MeetingNow | null }

const text = (v: unknown): string | null => (typeof v === 'string' ? v : null)

function nowOf(v: unknown): MeetingNow | null {
  if (!isRecord(v) || typeof v.id !== 'string' || typeof v.until !== 'number') return null
  const stage = STAGES.find((s) => s === v.stage)
  if (stage === undefined) return null
  const t = v.them
  return {
    id: v.id,
    stage,
    code: text(v.code),
    link: text(v.link),
    until: v.until,
    why: text(v.why),
    them:
      isRecord(t) &&
      typeof t.name === 'string' &&
      typeof t.system === 'string' &&
      typeof t.key === 'string'
        ? { name: t.name, system: t.system, phone: t.phone === true, key: t.key }
        : null,
  }
}

/** Null for anything that is no answer of it: a refusal, or a home before it. */
export const readMeeting = (v: unknown): Meeting | null =>
  isRecord(v) && typeof v.on === 'boolean' ? { on: v.on, now: nowOf(v.now) } : null

export const meeting = async (): Promise<Meeting | null> => readMeeting(await get('meeting'))
