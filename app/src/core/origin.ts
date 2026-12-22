// The scheme and host the browser used. Behind traefik a request arrives over
// plain http on the container's own name, so both are rebuilt from the
// forwarded headers. Those are traefik's: the request gate has already refused
// anything without its proof (core/request-gate.ts). core/dispatch.ts compares
// a write's Origin with it.

const firstOf = (header: string | null): string | undefined =>
  header?.split(',')[0]?.trim() || undefined

/** The scheme and host the browser used. */
export function originOf(request: Request): string {
  const url = new URL(request.url)
  const proto = firstOf(request.headers.get('x-forwarded-proto')) ?? url.protocol.replace(':', '')
  const host =
    firstOf(request.headers.get('x-forwarded-host')) ?? request.headers.get('host') ?? url.host
  return `${proto}://${host}`
}
