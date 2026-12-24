import type { Spec } from './catalog'

// What a person knows of a part, as they write it: "Size: 16 TB", one a line. A line that names no
// fact is the sentence on it.

export const factsText = (detail: string, specs: readonly Spec[]): string =>
  [...(detail === '' ? [] : [detail]), ...specs.map((s) => `${s.k}: ${s.v}`)].join('\n')

export function readFacts(text: string): { detail: string; specs: Spec[] } {
  const said: string[] = []
  const specs: Spec[] = []
  for (const line of text.split('\n').map((x) => x.replace(/\s+/g, ' ').trim())) {
    if (line === '') continue
    const at = line.indexOf(': ')
    const k = line.slice(0, Math.max(at, 0)).trim()
    const v = line.slice(at + 2).trim()
    // A name longer than this is a sentence with a colon in it.
    if (at > 0 && k !== '' && k.length <= 40 && v !== '') specs.push({ k, v })
    else said.push(line)
  }
  return { detail: said.join(' '), specs }
}

/** What is wrong with it, or null: the server keeps no more than this. */
export function factsError({ detail, specs }: { detail: string; specs: Spec[] }): string | null {
  if (specs.length > 24) return 'That is more than 24 facts.'
  const long = specs.find((s) => s.v.length > 120)
  if (long !== undefined) return `${long.k} is longer than 120 letters.`
  return detail.length > 300 ? 'What it is may take 300 letters.' : null
}
