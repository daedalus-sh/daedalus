import { client } from './index.ts'

/** What the person holds, in their words. An iPad's web view calls itself a Mac. */
export function thisDevice(): string {
  if (client.computer !== null) return 'This computer'
  if (client.phone === null) return 'This device'
  return navigator.userAgent.includes('iPhone') ? 'This iPhone' : 'This iPad'
}
