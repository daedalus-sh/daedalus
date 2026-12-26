import { expect, it } from 'vitest'
import type { StatusDocument, Telemetry } from '../../host/controller/generated'
import type { NodeSystemData } from '../../lib/dashboard/node-system'
import { standing } from './view'

const disk = (name: string | null, free_bytes: number) => ({
  name,
  mount: '/data',
  free_bytes,
  total_bytes: 500e9,
})
const of = (disks: ReturnType<typeof disk>[]) =>
  standing({
    here: null,
    d: {
      node: { state: 'approved', connected: true },
      status: { hold_error: 'It cannot.', rolled_back: null } as StatusDocument,
      telemetry: { disks, services: [] } as unknown as Telemetry,
    } as NodeSystemData,
  })

it('says a full disk before all else, and what to do', () => {
  expect(of([disk('Photos', 400e9), disk(null, 20e6)])).toEqual({
    dot: 'bad',
    words: '/data is full',
    sub: 'Make room on it, and everything goes on by itself.',
  })
  expect(of([disk('Photos', 400e9)]).words).toBe('It cannot be kept awake')
})
