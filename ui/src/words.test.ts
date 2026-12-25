import { readdirSync, readFileSync } from 'node:fs'
import { join, relative } from 'node:path'
import ts from 'typescript'
import { describe, expect, it } from 'vitest'

// The screens say Home, Computer, App, Address, Person, Model and Backup. This reads every text a
// page can show, in the interface and in the pages the apps bring, and finds the words those
// replaced.

const SRC = import.meta.dirname
const ROOTS = [SRC, join(SRC, '../../nix')]
const OLD =
  /\b(servers?|devices?|machines?|nodes?|the box|this box|controllers?|modules?|connectors?|infrastructure)\b/i

/** Names other people gave: a tool server is what its own makers call it. */
const NAMES =
  /\b((MCP|tool|model|news|name|mail|game|Paper|factory|Headless|Lemonade|Proton(&rsquo;|’|')s|its own|its|private|other) servers?|server name|Cross-device sync|machine-learning|Node\.js|node-exporter|Tor exit node|One Connector: cloudflared|(use|your) connectors|server-list ping|a Node version number|as in node and)\b/gi
/** Pages of a program that is itself a server: there the word is the program, never a place. */
const PROGRAMS = /gaming|factorio|t3code/
/** Code that reads as a sentence. */
const LINES =
  /^(modules\.|roles modules|src\/modules|width=device|curl -fsSL|Set-Execution|pair --pin|& … pair)|site\/vault\/modules/

const old = (file: string, text: string): boolean => {
  if (text === 'Node' || /^Node ?…/.test(text)) return false
  if (LINES.test(text)) return false
  const said = text.replace(NAMES, '')
  return OLD.test(PROGRAMS.test(file) ? said.replace(/\bservers?\b/gi, '') : said)
}

/** Texts nobody sees: what a name of the code is, not a sentence. */
const CODE = new Set([
  'className',
  'to',
  'href',
  'id',
  'key',
  'data-place',
  'place',
  'resetKey',
  'slot',
  'type',
  'kind',
  'page',
  'viewBox',
  'words',
  'section',
])

function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = join(dir, e.name)
    if (e.isDirectory())
      return /^(generated|module-pages|node_modules|server|target)$/.test(e.name) &&
        !/components/.test(p)
        ? []
        : files(p)
    return /\.tsx?$/.test(e.name) && !/\.(test|gen)\.tsx?$/.test(e.name) ? [p] : []
  })
}

/** A sentence, a title or a name, not an identifier. */
const spoken = (s: string): boolean =>
  /^[A-Z][a-z]/.test(s.trim()) || /[a-z,.] [a-z]/i.test(s.trim())

function texts(file: string): { line: number; text: string }[] {
  const source = ts.createSourceFile(file, readFileSync(file, 'utf8'), ts.ScriptTarget.Latest, true)
  const out: { line: number; text: string }[] = []
  const put = (n: ts.Node, text: string) =>
    out.push({
      line: source.getLineAndCharacterOfPosition(n.getStart()).line + 1,
      text: text.replace(/\s+/g, ' ').trim(),
    })
  const visit = (n: ts.Node): void => {
    if (ts.isImportDeclaration(n) || ts.isTypeNode(n) || ts.isExportDeclaration(n)) return
    if (ts.isJsxAttribute(n) && CODE.has(n.name.getText())) return
    if (ts.isPropertyAssignment(n) && CODE.has(n.name.getText())) return
    // What a search also answers to is never shown: the fourth argument of an item, and the word lists.
    if (ts.isCallExpression(n) && /^(item|s)$/.test(n.expression.getText())) {
      const words = n.expression.getText() === 's' ? 4 : 3
      for (const [i, a] of n.arguments.entries()) if (i !== words) visit(a)
      return
    }
    if (ts.isCallExpression(n) && n.expression.getText() === 'later') return
    if (ts.isVariableDeclaration(n) && /WORDS|wordsOf/.test(n.name.getText())) return
    if (ts.isJsxText(n)) put(n, n.text)
    else if (ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n)) {
      if (spoken(n.text)) put(n, n.text)
    } else if (ts.isTemplateExpression(n)) {
      const all = n.head.text + n.templateSpans.map((s) => `…${s.literal.text}`).join('')
      if (spoken(all.replace(/…/g, 'x'))) put(n, all)
    }
    ts.forEachChild(n, visit)
  }
  visit(source)
  return out
}

describe('the words on the screens', () => {
  it('are the few a person knows', () => {
    const found = ROOTS.flatMap(files).flatMap((f) =>
      texts(f)
        .filter((t) => old(f, t.text))
        .map((t) => `${relative(join(SRC, '../..'), f)}:${String(t.line)}: ${t.text}`),
    )
    expect(found).toEqual([])
  }, 30_000)
})
