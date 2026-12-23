// What went wrong in these pages since they opened, kept for a report.

const KEPT = 50
const kept: string[] = []

/** The whole of an error, for a person who will look for its cause. */
export function wholeError(e: unknown): string {
  if (!(e instanceof Error)) return String(e)
  const stack = e.stack ?? ''
  const text = stack.includes(e.message) ? stack : `${e.name}: ${e.message}\n${stack}`
  return e.cause === undefined ? text : `${text}\nCaused by: ${wholeError(e.cause)}`
}

export function noteProblem(e: unknown) {
  kept.push(`${new Date().toISOString()} ${wholeError(e)}`)
  if (kept.length > KEPT) kept.shift()
}

export const problems = (): readonly string[] => kept

export function watchProblems() {
  window.addEventListener('error', (e) => noteProblem(e.error ?? e.message))
  window.addEventListener('unhandledrejection', (e) => noteProblem(e.reason))
}
