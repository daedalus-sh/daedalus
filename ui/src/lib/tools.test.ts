import { describe, expect, it } from 'vitest'
import type { HomeTool, ToolComputer, ToolCopy, ToolState } from '../host/controller/generated'
import { copySays, later, newerOf, standOf } from './tools'

const tool = (computers: HomeTool['computers'] = {}): HomeTool => ({
  id: 'codex',
  name: 'Codex',
  command: 'codex',
  notes: 'https://example.org',
  systems: ['linux-x64', 'mac-arm64'],
  version: '2.0.0',
  before: null,
  computers,
})
const copy = (how: string, more: Partial<ToolCopy> = {}): ToolCopy => ({
  path: `/opt/${how}/codex`,
  version: '1.9.0',
  how,
  update: false,
  picked: false,
  ...more,
})
const on = (
  state: Partial<ToolState> = {},
  more: Partial<ToolComputer> = {},
  report = {},
): ToolComputer => ({
  id: 'aa',
  name: 'studio',
  os: 'macos',
  state: 'here',
  report: {
    system: 'mac-arm64',
    nix: false,
    updates: [],
    tools: [
      {
        id: 'codex',
        name: 'Codex',
        ours: null,
        copies: [],
        picked_gone: null,
        doing: null,
        problem: null,
        ...state,
      },
    ],
    ...report,
  },
  ...more,
})
const ours = { version: '2.0.0', before: null }

describe('how a tool stands on a computer', () => {
  it('kept, on its way, or stopped by something', () => {
    const t = tool({ aa: false })
    expect(standOf(t, on({ ours }))).toMatchObject({ dot: 'ok', version: '2.0.0' })
    expect(standOf(t, on({ ours: { version: '1.0.0', before: null } }))).toMatchObject({
      dot: 'warn',
      says: '2.0.0 is on its way.',
    })
    expect(standOf(t, on({ problem: 'its maker could not be reached' }))).toMatchObject({
      dot: 'bad',
      wrong: true,
      says: 'Its maker could not be reached. It tries again.',
    })
    expect(standOf(t, on({ doing: 'Downloading 2.0.0' })).says).toBe('Downloading 2.0.0')
  })

  it('one that sleeps follows when it is back', () => {
    const t = tool({ aa: false })
    expect(
      standOf(t, on({ ours: { version: '1.0.0', before: null } }, { state: 'away' })).says,
    ).toBe('It is away, and follows when it is back.')
    expect(standOf(t, on({}, { state: 'away', report: null })).says).toContain('not looked at yet')
  })

  it('a copy that was there is offered, never taken', () => {
    const found = on({ copies: [copy('homebrew', { update: true })] })
    // On the list or not, only a person hands it over.
    expect(standOf(tool(), found).acts).toEqual(['take-over'])
    expect(standOf(tool({ aa: false }), found).acts).toEqual(['take-over', 'remove'])
    expect(copySays(copy('homebrew', { update: true }))).toBe('Installed with Homebrew.')
    expect(copySays(copy('unknown'))).toBe(
      'Installed outside Daedalus, so it cannot be updated from here.',
    )
  })

  it('nothing there: put it there, unless its maker has none for that computer', () => {
    expect(standOf(tool(), on()).acts).toEqual(['install'])
    expect(standOf(tool(), on({ picked_gone: '/opt/x' })).says).toContain('/opt/x')
    const none = standOf(tool(), on({}, {}, { system: 'windows-arm64' }))
    expect(none).toMatchObject({ acts: [], says: 'Its maker has no build for this computer.' })
  })

  it('a computer that allows nothing, or is older than the list, has no button', () => {
    expect(standOf(tool(), on({}, { state: 'off' })).acts).toEqual([])
    expect(standOf(tool(), on({}, { state: 'old', report: null })).acts).toEqual([])
  })

  it('NixOS has it from its own system', () => {
    const home = (c: ToolCopy[]) =>
      on({ copies: c }, { id: 'home', state: 'here' }, { system: 'linux-x64', nix: true })
    const t = tool({ home: false })
    expect(standOf(t, home([copy('nix', { version: '2.0.0' })]))).toMatchObject({
      dot: 'ok',
      version: '2.0.0',
      copies: [],
    })
    expect(standOf(t, home([copy('nix')])).dot).toBe('warn')
    expect(standOf(tool(), home([])).acts).toEqual(['install'])
  })
})

it('versions compare as numbers', () => {
  expect(later('2.10.0', '2.9.9')).toBe(true)
  expect(later('2.0.0', '2.0.0')).toBe(false)
  expect(later('2.0.0-beta', '1.0.0')).toBe(false)
  expect(newerOf(tool(), { codex: '2.0.1' })).toBe('2.0.1')
  expect(newerOf(tool(), {})).toBeNull()
})
