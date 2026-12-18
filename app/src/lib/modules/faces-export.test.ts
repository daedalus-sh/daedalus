import { describe, expect, it } from 'vitest'
import { facesTabs } from './faces'

// Node answers `modules.tabs` from the same export the controller reads, and
// the first render of a page runs here: the two answers must be the same
// bytes. The fixtures and expected strings are tabs.rs's own tests.

const exported = (modules: unknown) => ({
  daedalusExport: 1,
  domain: 'faces',
  schemaVersion: 1,
  source: 'nix',
  revision: null,
  data: { modules },
})
const page = (category: string, order: number) => ({ category, order })

describe('facesTabs', () => {
  it('orders, joins and switches as the controller does', () => {
    const tabs = facesTabs(
      exported({
        daedalus: {
          kind: 'core',
          enabled: true,
          pages: { host: page('system', 10), memory: page('system', 20) },
        },
        shows: {
          kind: 'app',
          enabled: true,
          pages: {
            wanted: { category: 'media', order: 40, probes: ['asks', 'series'] },
            player: { category: 'media', order: 10, probes: ['player'] },
            downloaders: { category: 'media', join: true },
          },
        },
        asks: {
          kind: 'app',
          enabled: false,
          pages: { wanted: { category: 'media', join: true } },
        },
        clips: { kind: 'app', enabled: false, pages: { downloaders: page('media', 60) } },
        'pdf-tools': {
          kind: 'app',
          enabled: false,
          pages: { tools: { category: 'home', order: 60, probes: ['pdf-tools'] } },
        },
      }),
    )
    expect(JSON.stringify(tabs)).toBe(
      [
        '{"categories":{"home":[{"id":"tools","state":"off","owners":["pdf-tools"],"probes":["pdf-tools"]}],',
        '"media":[{"id":"player","state":"on","owners":["shows"],"probes":["player"]},',
        '{"id":"wanted","state":"on","owners":["asks","shows"],"probes":["asks","series"]},',
        '{"id":"downloaders","state":"on","owners":["clips","shows"],"probes":[]}],',
        '"system":[{"id":"host","state":"on","owners":[],"probes":[]},',
        '{"id":"memory","state":"on","owners":[],"probes":[]}]}}',
      ].join(''),
    )
  })

  it('carries a generic page its view, name and mark, and no other page any', () => {
    const tabs = facesTabs(
      exported({
        vault: {
          kind: 'infrastructure',
          enabled: true,
          pages: {
            vault: {
              category: 'system',
              order: 110,
              view: 'generic',
              probes: ['store'],
              subject: { name: 'Vault', icon: 'icon-vault.png', runs: ['vault'] },
            },
          },
          actions: {},
        },
        a: { kind: 'app', enabled: true, pages: { a: page('system', 10) } },
      }),
    )
    expect(JSON.stringify(tabs)).toBe(
      '{"categories":{"system":[{"id":"a","state":"on","owners":["a"],"probes":[]},{"id":"vault","state":"on","owners":["vault"],"probes":["store"],"view":"generic","label":"Vault","logo":"icon-vault.png"}]}}',
    )
  })

  it('carries a page its module draws its label, mark and rule', () => {
    const tabs = facesTabs(
      exported({
        m: {
          kind: 'feature',
          enabled: false,
          pages: {
            t: { category: 'c', order: 40, label: 'Tea', logo: 'icon-m.png', divider: true },
          },
        },
      }),
    )
    expect(JSON.stringify(tabs)).toBe(
      '{"categories":{"c":[{"id":"t","state":"off","owners":["m"],"probes":[],"label":"Tea","logo":"icon-m.png","divider":true}]}}',
    )
  })

  it('refuses what it does not know, never a partial rail', () => {
    expect(() => facesTabs({ ...exported({}), schemaVersion: 2 })).toThrow(/version 1/)
    expect(() => facesTabs({ ...exported({}), domain: 'site' })).toThrow()
    expect(() =>
      facesTabs(
        exported({
          a: { kind: 'app', enabled: true, pages: { x: page('c', 1) } },
          b: { kind: 'app', enabled: true, pages: { x: page('c', 2) } },
        }),
      ),
    ).toThrow(/two owners/)
    expect(() =>
      facesTabs(exported({ a: { kind: 'app', enabled: true, pages: { x: { category: 'c' } } } })),
    ).toThrow(/no order/)
  })
})
