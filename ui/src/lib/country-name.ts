export function countryName(code: string): string {
  // Cloudflare's two pseudo-codes. `XX` is "the edge could not geolocate this
  // client", `T1` is a Tor exit node — neither is an ISO region and
  // Intl.DisplayNames would hand back the code unchanged with no explanation.
  if (code === 'XX') return 'Unknown'
  if (code === 'T1') return 'Tor exit node'
  try {
    return new Intl.DisplayNames(['en'], { type: 'region', fallback: 'code' }).of(code) ?? code
  } catch {
    return code
  }
}
