import { describe, expect, it } from 'vitest'
import type { AllowSwitch, Check } from '../../host/controller/generated'
import { checksOf, needs, stops } from './checks'

const check = (id: string, wrong: string | null): Check => ({
  id,
  name: id,
  found: wrong === null ? 'enough' : 'too little',
  needs: 'enough',
  wrong,
})
const row = (checks: Check[]): AllowSwitch => ({
  entry: 'apps',
  label: 'Run apps',
  what: '',
  on: false,
  checks,
})

describe('what a computer needs', () => {
  it('stops nothing when all is there', () => {
    expect(stops(row([check('chip', null), check('disk', null)]))).toBeNull()
  })
  it('says each thing that is wrong, one this page never heard of too', () => {
    const x = row([check('chip', 'No chip.'), check('disk', null), check('sleep', 'It sleeps.')])
    expect(stops(x)).toBe('No chip. It sleeps.')
  })
  it('takes an older agent, which looks at nothing', () => {
    const { checks: _, ...old } = row([])
    expect(checksOf(old as AllowSwitch)).toEqual([])
    expect(stops(old as AllowSwitch)).toBeNull()
    expect(needs([old as AllowSwitch])).toEqual([])
  })
  it('lists once what two need alike', () => {
    const chip = [check('chip', null)]
    const two = [row(chip), { ...row(chip), label: 'Run models' }, row([check('disk', null)])]
    expect(needs(two).map((x) => x.label)).toEqual(['Run apps, Run models', 'Run apps'])
  })
})
