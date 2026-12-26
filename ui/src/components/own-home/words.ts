/** "285 MB", "1.5 GB", from MB. */
export const sizeOf = (mb: number): string =>
  mb < 1000 ? `${String(mb)} MB` : `${String(Math.round((mb / 1024) * 10) / 10)} GB`

/** Where an app opens for whoever looks at this page. A server's apps have a name on the computers
 * and phones of the home alone, so its page opens them only when it was reached by such a name. */
export function opensAt(
  address: string | null,
  server: boolean,
  page: { hostname: string; port: string },
): string | null {
  if (address === null || !server) return address
  if (!page.hostname.endsWith('.localhost')) return null
  return page.port === '' ? address : `${address}:${page.port}`
}
