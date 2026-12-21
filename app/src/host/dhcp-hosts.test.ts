import { describe, expect, it } from 'vitest'
import { macsOf } from './dhcp-hosts'

describe('the household reservations', () => {
  it('reads the household file’s MACs, whatever case and shape the lines have', () => {
    const macs = macsOf(
      '# home\nAA:BB:CC:DD:EE:01,192.168.0.120,gaming-pc\n\naa:bb:cc:dd:ee:03,printer,infinite\nid:abc,192.168.0.9,thing\n',
    )
    expect([...macs].sort()).toEqual(['aa:bb:cc:dd:ee:01', 'aa:bb:cc:dd:ee:03'])
  })
})
