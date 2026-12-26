import { expect, it } from 'vitest'
import { opensAt, sizeOf } from './words'

it('says a size the way a shop does', () => {
  expect([61, 699, 1024, 1536].map(sizeOf)).toEqual(['61 MB', '699 MB', '1 GB', '1.5 GB'])
})

it('opens a server’s app only where its name is known', () => {
  const app = 'http://metube.localhost'
  const at = (hostname: string, port = '') => opensAt(app, true, { hostname, port })
  expect(at('daedalus.localhost')).toBe(app)
  expect(at('daedalus.localhost', '8480')).toBe('http://metube.localhost:8480')
  expect(at('daedalus-app.home.arpa')).toBeNull()
  expect(opensAt(`${app}:8480`, false, { hostname: 'x', port: '' })).toBe(`${app}:8480`)
  expect(opensAt(null, true, { hostname: 'daedalus.localhost', port: '' })).toBeNull()
})
