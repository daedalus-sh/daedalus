import { Check, Copy } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { Segmented } from './controls'
import { Button } from './ui/button'

// Preserve the spelling of values, including large integers, duplicate keys
// and escapes. Only run on records already parsed successfully as JSON5.
export function formatRecord(raw: string) {
  const token = /\s+|"(?:[^"\\]|\\[\s\S])*"|'(?:[^'\\]|\\[\s\S])*'|[{}[\],:]|[^\s{}[\],:"'/]+/gy
  const parts: { text: string; tone: string; offset: number }[] = []
  let depth = 0
  let previous = ''
  let at = 0
  while (at < raw.length) {
    const match = token.exec(raw)
    if (!match || parts.length >= 1024) return null
    at = token.lastIndex
    const text = match[0]
    if (!text.trim()) continue
    const closing = text === '}' || text === ']'
    const opening = text === '{' || text === '['
    const opened = previous === '{' || previous === '['
    if (closing) depth--
    if (depth < 0 || depth > 24) return null
    const newline = closing ? !opened : opened || previous === ','
    const space = newline ? '\n' + '  '.repeat(depth) : previous === ':' ? ' ' : ''
    let tone = 'text-muted-foreground'
    if (!closing && !opening && text !== ',' && text !== ':') {
      if (previous === '{' || (previous === ',' && /^\s*:/.test(raw.slice(at))))
        tone = 'text-foreground font-medium'
      else if (/^["']/.test(text)) tone = 'text-foreground'
      else if (text === 'null') tone = 'text-subdued italic'
      else if (text === 'true' || text === 'false') tone = 'text-subdued font-medium'
      else tone = 'text-foreground tabular-nums'
    }
    parts.push({ text: space + text, tone, offset: match.index })
    if (opening) depth++
    previous = text
  }
  return depth === 0 ? parts : null
}

type View = 'Formatted' | 'Fields' | 'Raw'
export function RecordPanel({
  raw,
  filter,
  children,
}: {
  raw: string
  filter: string
  children?: ReactNode
}) {
  const [parts] = useState(() => formatRecord(raw))
  const [view, setView] = useState<View>(() =>
    parts && (!filter || parts.some((p) => p.text.includes(filter))) ? 'Formatted' : 'Raw',
  )
  const [copy, setCopy] = useState('Copy raw')
  async function copyRaw() {
    try {
      await navigator.clipboard.writeText(raw)
      setCopy('Copied')
    } catch {
      setView('Raw')
      setCopy('Select text to copy')
    }
  }
  const options: View[] = parts ? ['Formatted', 'Fields', 'Raw'] : ['Raw', 'Fields']
  let remaining = 64
  return (
    <div className="my-1 min-w-0 overflow-hidden rounded-md border border-subtle bg-raised whitespace-normal">
      <div className="flex flex-wrap items-center justify-between gap-1 border-b border-subtle px-2 py-1">
        <Segmented<View>
          label="Log record view"
          value={view}
          onChange={setView}
          options={options.map((value) => ({ value, label: value }))}
        />
        <Button
          type="button"
          size="sm"
          variant="ghost"
          onClick={copyRaw}
          onBlur={() => setCopy('Copy raw')}
        >
          {copy === 'Copied' ? <Check /> : <Copy />}
          {copy}
        </Button>
      </div>
      {view === 'Fields' ? (
        children
      ) : (
        <pre
          dir="ltr"
          className="m-0 max-h-72 overflow-auto whitespace-pre-wrap break-words px-3 py-2 font-mono text-xs leading-5 [overflow-wrap:anywhere]"
        >
          {view === 'Raw'
            ? highlight(raw, filter)
            : parts?.map((part) => {
                const content = remaining > 0 ? highlight(part.text, filter, remaining) : part.text
                if (Array.isArray(content)) remaining -= Math.floor(content.length / 2)
                return (
                  <span className={part.tone} key={part.offset}>
                    {content}
                  </span>
                )
              })}
        </pre>
      )}
    </div>
  )
}
// Limit markup even when a one-character filter matches an entire line.
export function highlight(text: string, filter: string, limit = 64) {
  if (!filter) return text
  const spans: ReactNode[] = []
  let from = 0
  for (let i = 0; i < limit; i++) {
    const at = text.indexOf(filter, from)
    if (at < 0) break
    spans.push(
      text.slice(from, at),
      <mark className="bg-warning/30 text-foreground" key={at}>
        {filter}
      </mark>,
    )
    from = at + filter.length
  }
  return [...spans, text.slice(from)]
}
