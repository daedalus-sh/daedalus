import { expect, it, vi } from 'vitest'
import { readPages } from './log-viewer'

const entry = { atNs: '1700000000000000001', line: '例', shortened: false }
const page = JSON.stringify({ entries: [entry], truncated: true }) + '\n'
const batch = (sequence: number) =>
  JSON.stringify({ events: [{ sequence, entry }], gap: false }) + '\n'
function stream(text: string) {
  return new ReadableStream<Uint8Array>({
    start(c) {
      const bytes = new TextEncoder().encode(text)
      for (const b of bytes) c.enqueue(new Uint8Array([b]))
      c.close()
    },
  })
}
it('preserves split UTF-8, timestamps, repetitions and gaps', async () => {
  const receive = vi.fn()
  await readPages(stream(page + batch(1) + batch(2)), receive)
  expect(receive.mock.calls).toEqual([
    [[entry], true],
    [[entry], false],
    [[entry], false],
  ])
})
it('refuses interrupted or skipped frames', async () => {
  for (const data of ['', page + '{', page + batch(2), page + batch(1) + batch(1)]) {
    await expect(readPages(stream(data), vi.fn())).rejects.toThrow()
  }
})
