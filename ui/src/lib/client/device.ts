import { client } from './index.ts'

/** An app runs on a device and has its page; a browser has none. */
export const hasOwnPage = client.computer !== null || client.phone !== null

/** What the person holds, in their words. An iPad's web view calls itself a Mac. */
export function thisDevice(): string {
  if (client.computer !== null) return 'This computer'
  if (client.phone === null) return 'This phone or computer'
  return navigator.userAgent.includes('iPhone') ? 'This iPhone' : 'This iPad'
}
