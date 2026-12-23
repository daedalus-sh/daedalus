import { expect, it } from 'vitest'
import { shared } from './live'

const wait = () => new Promise((done) => setTimeout(done, 0))

it('a read that hung while the server was away is followed by another when it is back', async () => {
  const ends: ((ok: boolean) => void)[] = []
  const read = shared(
    () =>
      new Promise<string>((ok, no) => {
        ends.push((good) => (good ? ok(`answer ${String(ends.length)}`) : no(new Error('gone'))))
      }),
    60_000,
  )
  void read.ask(false)
  // The server is back before that read has ended, and two parts notice.
  void read.ask(true)
  void read.ask(false)
  expect(ends).toHaveLength(1)
  ends[0]?.(false)
  await wait()
  expect(read.now()).toEqual({ value: null, failed: true })
  expect(ends).toHaveLength(2)
  ends[1]?.(true)
  await wait()
  expect(read.now()).toEqual({ value: 'answer 2', failed: false })
  // And that was all: nobody asked for more.
  expect(ends).toHaveLength(2)
})
