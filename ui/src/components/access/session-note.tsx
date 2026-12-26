import type { Session } from '../../lib/browser-sign-in'
import { useNow } from '../poll'

const days = (seconds: number) => {
  const n = Math.max(1, Math.round(seconds / 86_400))
  return n === 1 ? '1 day' : `${n} days`
}

/** Who this browser is, and until when. */
export function SessionNote({ me }: { me: Extract<Session, { state: 'signed-in' }> }) {
  const now = useNow(false) ?? Date.now()
  return `Signed in as ${me.username} for ${days(me.expiresAt - now / 1000)} more. It ends sooner after ${days(me.limits.idleSeconds)} without use.`
}
