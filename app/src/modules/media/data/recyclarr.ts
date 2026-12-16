// Recent images emit JSON with a timestamp and level before message.
// Only the instance inside the message identifies a sync.
export function syncRows(entries: { line: string }[]) {
  const byInstance = new Map<string, { updated: number | null; skipped: number | null }>()
  for (const { line } of entries) {
    let message = line.trim()
    if (message.startsWith('{')) {
      try {
        const row: unknown = JSON.parse(message)
        if (
          typeof row !== 'object' ||
          row === null ||
          !('message' in row) ||
          typeof row.message !== 'string'
        )
          continue
        message = row.message
      } catch {
        continue
      }
    }
    const match = /(?:^|\s)([A-Za-z0-9_.-]{1,128}): (Updated|Skipped) (\d+)\b/.exec(message)
    if (!match?.[1] || !match[2] || !match[3]) continue
    const count = Number(match[3])
    if (!Number.isSafeInteger(count)) continue
    const instance = match[1]
    const row = byInstance.get(instance) ?? { updated: null, skipped: null }
    if (match[2] === 'Updated') row.updated ??= count
    else row.skipped ??= count
    byInstance.set(instance, row)
  }
  return [...byInstance].map(([instance, n]) => ({
    instance,
    updated: n.updated ?? 0,
    skipped: n.skipped ?? 0,
  }))
}
