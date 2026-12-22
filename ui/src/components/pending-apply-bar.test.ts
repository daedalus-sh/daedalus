import { afterEach, beforeEach, expect, test, vi } from 'vitest'

// The bar asks once per page load and once per navigation. The router and
// React's hooks are stand-ins: the effect runs as it would at mount.

const asked = vi.hoisted(() => vi.fn(() => Promise.resolve({ changed: [], status: {} })))
const router = vi.hoisted(() => ({
  heard: [] as (() => void)[],
  subscribe(_: string, f: () => void) {
    this.heard.push(f)
    return () => undefined
  },
}))
vi.mock('../server/registry', () => ({ fetchPendingApply: asked }))
vi.mock('./apply-bar', () => ({ ApplyBar: () => null }))
vi.mock('@tanstack/react-router', () => ({
  useRouter: () => router,
  useRouterState: () => '/',
}))
vi.mock('react', async (original) => ({
  ...(await original<typeof import('react')>()),
  useState: (v: unknown) => [v, () => undefined],
  useEffect: (f: () => void) => {
    f()
  },
}))

import { PendingApplyBar } from './pending-apply-bar'

const resolved = () => {
  for (const f of router.heard) f()
}
beforeEach(() => {
  vi.useFakeTimers()
})
afterEach(() => {
  vi.useRealTimers()
})

test('a page load is asked about once, and each navigation after it', () => {
  PendingApplyBar()
  resolved()
  resolved()
  vi.advanceTimersByTime(1000)
  expect(asked).toHaveBeenCalledTimes(1)
  resolved()
  vi.advanceTimersByTime(1000)
  expect(asked).toHaveBeenCalledTimes(2)
})
