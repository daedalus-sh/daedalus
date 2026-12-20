import { describe, expect, it } from 'vitest'
import {
  bindingsOfNodesFile,
  carryBindings,
  NODE_NAME_RE,
  parseNodesFile,
  renderNodesFile,
  renderNodesFileV1,
  slugOf,
} from './nodes-file'

describe('a node’s name', () => {
  it('is the hostname as a DNS label', () => {
    expect(slugOf("Santiago's MacBook Pro (2)")).toBe('santiagos-macbook-pro-2')
    expect(slugOf('SANTI-PC')).toBe('santi-pc')
    expect(slugOf('--x--')).toBe('x')
    expect(slugOf('a'.repeat(40))).toHaveLength(32)
    expect(slugOf('')).toBe('')
  })
  it('accepts labels and refuses the rest', () => {
    for (const ok of ['gaming-pc', 'a', 'mac2', 'x'.repeat(32)])
      expect(NODE_NAME_RE.test(ok), ok).toBe(true)
    for (const bad of ['', '-pc', 'pc-', 'Gaming', 'a.b', 'x'.repeat(33)]) {
      expect(NODE_NAME_RE.test(bad), bad).toBe(false)
    }
  })
})

describe('nodes.json', () => {
  const nodes = [
    {
      id: 'a2272f1b0bdac468',
      name: 'gaming-pc',
      os: 'windows',
      providers: { lemonade: { port: 13305, offer: true } },
    },
    {
      id: '07122fc9eb01b748',
      name: 'macbook-pro',
      os: 'macos',
      providers: { lemonade: { port: 13305, offer: false } },
    },
  ]
  it('renders sorted by id, offered providers only, and reads back', () => {
    const text = renderNodesFile(nodes)
    expect(text.endsWith('\n')).toBe(true)
    const doc = parseNodesFile(JSON.parse(text))
    expect(doc.nodes.map((n) => n.id)).toEqual(['07122fc9eb01b748', 'a2272f1b0bdac468'])
    expect(doc.nodes[0]?.providers).toEqual({})
    expect(doc.nodes[1]?.providers).toEqual({ lemonade: { port: 13305 } })
    // Byte-identical to its own JSON: the writer emits nothing the reader drops.
    expect(text).toBe(`${JSON.stringify(doc, null, 2)}\n`)
  })
  const chat = {
    machine: 'a2272f1b0bdac468',
    kind: 'lemonade',
    model: 'Qwen3-8B-GGUF',
    revision: 3,
  }
  it('is schema 2, with the bindings carried sorted and in file order', () => {
    const stt = { machine: 'box', kind: 'subgen', model: 'large-v3', revision: 1 }
    const text = renderNodesFile(nodes, {
      stt: { revision: 1, model: 'large-v3', kind: 'subgen', machine: 'box' },
      chat,
    })
    const doc = parseNodesFile(JSON.parse(text))
    expect(doc.schemaVersion).toBe(2)
    expect(Object.keys(doc.bindings)).toEqual(['chat', 'stt'])
    expect(doc.bindings).toEqual({ chat, stt })
    expect(text).toContain(
      '"chat": {\n      "machine": "a2272f1b0bdac468",\n      "kind": "lemonade",\n      "model": "Qwen3-8B-GGUF",\n      "revision": 3\n    }',
    )
    expect(text).toBe(`${JSON.stringify(doc, null, 2)}\n`)
    expect(bindingsOfNodesFile(text)).toEqual({ chat, stt })
    expect(bindingsOfNodesFile(null)).toEqual({})
    expect(bindingsOfNodesFile('{')).toEqual({})
  })
  it('unassigns a binding whose machine left, its revision moved on', () => {
    expect(carryBindings({ chat }, [{ id: '07122fc9eb01b748' }])).toEqual({
      chat: { ...chat, machine: null, revision: 4 },
    })
    expect(carryBindings({ chat }, nodes)).toEqual({ chat })
    const box = { ...chat, machine: 'box' }
    expect(carryBindings({ chat: box }, [])).toEqual({ chat: box })
    const withdrawn = { ...chat, machine: null }
    expect(carryBindings({ chat: withdrawn }, [])).toEqual({ chat: withdrawn })
  })
  it('reads schema 1 with no bindings', () => {
    const v1 = renderNodesFileV1(nodes)
    const doc = parseNodesFile(JSON.parse(v1))
    expect(doc.schemaVersion).toBe(1)
    expect(doc.bindings).toEqual({})
    expect(doc.nodes).toEqual(parseNodesFile(JSON.parse(renderNodesFile(nodes))).nodes)
    expect(v1).not.toContain('bindings')
  })
  it('refuses another schema, a bad label and a repeated name', () => {
    expect(() => parseNodesFile({ schemaVersion: 3, nodes: [], bindings: {} })).toThrow(
      /schemaVersion 3/,
    )
    expect(() => parseNodesFile({ schemaVersion: 2, nodes: [] })).toThrow(/bindings/)
    expect(() => parseNodesFile({ schemaVersion: 1, nodes: [], bindings: {} })).toThrow(/bindings/)
    for (const bad of [
      { Chat: chat },
      { chat: { ...chat, revision: 0 } },
      { chat: { ...chat, machine: '0000000000000000' } },
    ]) {
      expect(() => parseNodesFile({ schemaVersion: 2, nodes: [], bindings: bad })).toThrow(
        /binding/,
      )
    }
    expect(() =>
      parseNodesFile({ schemaVersion: 1, nodes: [{ id: 'a', name: 'Bad Name', os: 'linux' }] }),
    ).toThrow(/DNS label/)
    expect(() =>
      parseNodesFile({
        schemaVersion: 1,
        nodes: [
          { id: 'a', name: 'pc', os: 'linux' },
          { id: 'b', name: 'pc', os: 'linux' },
        ],
      }),
    ).toThrow(/two nodes/)
  })
})
