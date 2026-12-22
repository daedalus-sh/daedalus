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

import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { matchesField, parseLog } from './log-viewer-format'
import { LogLine } from './log-viewer-row'

it('filters decoded JSON and quoted logfmt without searching the request payload', () => {
  const json = parseLog('{"level":"warn","status":503,"ctx":{"id":"z"}}')
  expect(json.level).toBe('warn')
  expect(matchesField(json.fields, 'status=503')).toBe(true)
  expect(matchesField(json.fields, 'status=50')).toBe(false)
  expect(matchesField(json.fields, 'ctx')).toBe(true)
  const log = parseLog('ts=0 level=error msg="a=b \\"test\\"" id=1 id=2')
  expect(log.level).toBe('error')
  expect(matchesField(log.fields, 'msg=a=b "test"')).toBe(true)
  expect(matchesField(log.fields, 'id=2')).toBe(true)
  expect(parseLog('info no errors', 'warn').level).toBe('warn')
  expect(parseLog('not an error').level).toBe('other')
  expect(parseLog('{"broken":').fields).toEqual([])
  expect(parseLog('x=1 '.repeat(300)).fields.length).toBe(64)
})
it('uses text for hostile markup and highlights literal matches in the original line', () => {
  const line = 'level=error msg="<script>.*</script>"'
  const row = { ...entry, line, id: 1, ...parseLog(line) }
  const html = renderToStaticMarkup(
    createElement(LogLine, { row, filter: '.*', onField: () => {} }),
  )
  expect(html).toContain('text-danger')
  expect(html).toContain('<details')
  expect(html).toContain('>.*</mark>')
  expect(html).not.toContain('<script>')
})
it('rejects an arbitrary label before publishing the page', async () => {
  const data = JSON.stringify({ entries: [{ ...entry, level: 'constructor' }], truncated: false })
  const receive = vi.fn()
  await expect(readPages(stream(data + '\n'), receive)).rejects.toThrow()
  expect(receive).not.toHaveBeenCalled()
})

it('delivers a live batch before the HTTP response closes', async () => {
  const pipe = new TransformStream<Uint8Array>()
  const writer = pipe.writable.getWriter()
  const receive = vi.fn()
  const done = readPages(pipe.readable, receive)
  const encoder = new TextEncoder()
  await writer.write(encoder.encode(page))
  await writer.write(encoder.encode(batch(1)))
  expect(receive).toHaveBeenCalledTimes(2)
  await writer.close()
  await done
})

import { groupLogs } from './log-viewer-format'

function lines(...values: string[]) {
  return values.map((line, id) => ({
    ...entry,
    atNs: String(BigInt(entry.atNs) + BigInt(id) * 14000n),
    line,
    id,
  }))
}
it('groups Node notices in order across batches and keeps the exact text', () => {
  const input = lines(
    'before',
    '{',
    "  severity: 'NOTICE',",
    '  message: \'relation "example" exists\',',
    "  code: '42P07'",
    '}',
    'after',
  )
  expect(groupLogs(input.slice(0, 5))).toHaveLength(5)
  const records = groupLogs(input)
  expect(records.map((r) => r.id)).toEqual([0, 1, 6])
  const row = records[1]
  if (!row) throw new Error('missing notice')
  expect(row.level).toBe('notice')
  expect(row.lineCount).toBe(5)
  expect(matchesField(row.fields, 'code=42P07')).toBe(true)
  expect(row.line).toBe(
    input
      .slice(1, 6)
      .map((e) => e.line)
      .join('\n'),
  )
  const html = renderToStaticMarkup(
    createElement(LogLine, { row, filter: '42P07', onField: () => {} }),
  )
  expect(html).toContain('match inside')
  // The potentially large structured view mounts only when opened.
  expect(html).not.toContain('<pre')
  expect(html).toContain('relation &quot;example&quot; exists')
})
it('keeps nested JSON and separate arrays distinct, even with quoted braces', () => {
  const input = lines(
    '{',
    '"meta": {',
    '"text": "}"',
    '},',
    '"level":"error"',
    '}',
    '[',
    '1,2',
    ']',
    '{"a":3}',
  )
  const rows = groupLogs(input)
  expect(rows.map((r) => r.id)).toEqual([0, 6, 9])
  expect(rows[0]?.level).toBe('error')
  expect(rows[1]?.fields).toEqual([
    ['0', '1'],
    ['1', '2'],
  ])
})
it('never swallows malformed, interleaved, truncated or far-apart fragments', () => {
  for (const input of [
    lines('{', 'get()', '}'),
    lines('{', '"a":1', 'unrelated', '}'),
    lines('{', '"a":1'),
    lines('{', '__proto__: process.exit()', '}'),
  ]) {
    expect(groupLogs(input).map((r) => r.line)).toEqual(input.map((r) => r.line))
  }
  const valid = lines('{', '"a":1', '}')
  expect(groupLogs(valid.map((r) => ({ ...r, shortened: r.id === 1 })))).toHaveLength(3)
  expect(
    groupLogs(valid.map((r) => ({ ...r, atNs: r.id === 2 ? '1700000001000000000' : r.atNs }))),
  ).toHaveLength(3)
})

import { formatRecord, RecordPanel } from './log-viewer-json'
import { LogTime } from './log-viewer-row'

it('indents structured entries without changing precision, escapes or duplicate keys', () => {
  const raw = String.raw`{ "big":9007199254740993, "big":1.2300, obj: [true, false, null, {}], msg: 'a, b: \'hi\'' }`
  const parts = formatRecord(raw)
  expect(parts?.map((p) => p.text).join('')).toBe(String.raw`{
  "big": 9007199254740993,
  "big": 1.2300,
  obj: [
    true,
    false,
    null,
    {}
  ],
  msg: 'a, b: \'hi\''
}`)
  expect(new Set(parts?.map((p) => p.tone)).size).toBe(6)
  expect(formatRecord('['.repeat(30) + ']'.repeat(30))).toBeNull()
  expect(formatRecord('[/* keep */1]')).toBeNull()
})
it('renders a safe, colored record and keeps the search match', () => {
  const raw = "{\n\n  severity: 'NOTICE',\n  message: '<script>',\n code: '42P07'\n}"
  const html = renderToStaticMarkup(createElement(RecordPanel, { raw, filter: '42P07' }))
  expect(html).toContain('>42P07</mark>')
  expect(html).toContain('text-info')
  expect(html).toContain('text-success')
  expect(html).toContain('&lt;script&gt;')
  expect(html).not.toContain('<script>')
  expect(html).not.toContain('\n\n')
})
it('retains the full UTC instant alongside local time with milliseconds', () => {
  const html = renderToStaticMarkup(createElement(LogTime, { atNs: '1700000000003123456' }))
  expect(html).toContain('2023-11-14T22:13:20.003123456Z')
  expect(html).toContain('>.003</span>')
})
