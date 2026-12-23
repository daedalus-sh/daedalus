const DAY = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short' })
const CLOCK = new Intl.DateTimeFormat('en-GB', {
  hourCycle: 'h23',
  hour: '2-digit',
  minute: '2-digit',
})
const SECONDS = new Intl.DateTimeFormat('en-GB', {
  hourCycle: 'h23',
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
})

const today = (at: number) => new Date(at * 1000).toDateString() === new Date().toDateString()
export const dayAt = (at: number): string => DAY.format(at * 1000)
/** "14:26", with its day when that is not today. */
export const clockAt = (at: number): string =>
  `${today(at) ? '' : `${dayAt(at)} `}${CLOCK.format(at * 1000)}`
export const secondAt = (at: number): string =>
  `${today(at) ? '' : `${dayAt(at)} `}${SECONDS.format(at * 1000)}`
/** The whole of it: "22 Dec at 14:26:01.042". */
export const momentAt = (at: number): string =>
  `${dayAt(at)} at ${SECONDS.format(at * 1000)}.${String(Math.floor((at * 1000) % 1000)).padStart(3, '0')}`
/** The instant to the last digit, for the title of a time. */
export const instantOf = (atNs: string): string =>
  `${new Date(Number(BigInt(atNs) / 1_000_000n)).toISOString().slice(0, 19)}.${atNs.padStart(9, '0').slice(-9)}Z`
