// What an app's own side answers its page with, and how long the page waits.
import type { Answer, KeptAnswers, Question, Trouble } from './types.ts'

/** `body` is null when what came was not JSON; `host` is the server's name. */
export type Said = {
  status: number
  body: string | null
  host: string | null
  trouble?: Trouble | null
  asOf?: number | null
}

export function read({ status, body, trouble, asOf }: Said): Answer {
  const answer: Answer = { status, body: undefined }
  if (trouble) answer.trouble = trouble
  if (asOf) answer.asOf = asOf
  if (body === null) return answer
  try {
    return { ...answer, body: JSON.parse(body) }
  } catch {
    return answer
  }
}

/** The app's kept answers, by the two ways its own side is asked. */
export const keptBy = (
  bootstrap: () => Promise<Said | null>,
  ask: (question: Question) => Promise<Said | null>,
): KeptAnswers => ({
  bootstrap: async () => held(await bootstrap()),
  ask: async (question) => held(await ask(question)),
})
const held = (said: Said | null): Answer | null => (said === null ? null : read(said))

/** `p`, given up when `signal` fires. The app's own side has its deadline too. */
export function until<T>(p: Promise<T>, signal: AbortSignal): Promise<T> {
  return new Promise((done, failed) => {
    const stop = () => failed(signal.reason)
    if (signal.aborted) stop()
    signal.addEventListener('abort', stop, { once: true })
    p.then(done, failed).finally(() => signal.removeEventListener('abort', stop))
  })
}
