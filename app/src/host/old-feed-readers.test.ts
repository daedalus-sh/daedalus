// Phase 6.2 moved the tabs' release, commit and vendor reads to the
// controller's feed reader (agent/edge/src/feed/live, the feed ids
// `rust-inputs.json` names), and 6.2.4 removed the app's own copies: the
// tabs leave a pending gap (lib/dashboard/feed-gap.ts) for the controller to
// fill, and Updates' changelog and NixOS release are answered by the
// controller alone. The module pages leave every gap pending as well:
// pageMeta lost `gap` and `commits` once every page's input was the
// controller's (6.1.6, 6.2.4). This keeps them removed.
//
// The files below are the only ones left calling a GitHub reader or
// importing a vendor reader, each for a consumer another wave moves. A new
// caller fails here: read it in the feed reader instead and fill the field
// through the bridge. Moving one of these is the other way to change the
// list: delete its line.

import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, join, normalize } from 'node:path'
import { describe, expect, it } from 'vitest'

const SRC = 'src'

const GITHUB_CALLERS = [
  // The readers themselves.
  'src/lib/dashboard/github.ts',
  // The machine reports' browser versions (`machine.report`, the phone).
  'src/lib/dashboard/browser-releases.ts',
  // Lemonade's notes and installer, and the runner's installer: the provider
  // and runner pins (6.3).
  'src/host/providers/lemonade-release.ts',
  'src/host/runners/release.ts',
]

/** The vendor readers beside GitHub, and the files that may still import one. */
const VENDOR_READERS = [
  'src/lib/dashboard/board-releases.ts',
  'src/lib/dashboard/browser-releases.ts',
  'src/lib/dashboard/ios-releases.ts',
  'src/lib/dashboard/macos-releases.ts',
  'src/host/providers/lemonade-release.ts',
  'src/host/runners/release.ts',
]

const VENDOR_IMPORTERS = [
  // ios-releases shares macos-releases' parsers.
  'src/lib/dashboard/ios-releases.ts',
  // The machine report (`machine.report`, the phone's machine views).
  'src/lib/dashboard/node-system.ts',
  // `providers.provider_notes`, Lemonade's update and install (the provider
  // status and lifecycle), and the runner pins the node flows refresh.
  'src/server/providers.ts',
  'src/host/providers/status.ts',
  'src/host/providers/lifecycle.ts',
  'src/core/nodes.ts',
  'src/core/runners/dispatch.ts',
  'src/host/machine-steps.ts',
]

/** The removed readers, by name: none may be defined again. */
const REMOVED = [
  'feedGap',
  'feedCommits',
  'ownedGap',
  'ownedImage',
  'monitoringGap',
  'loadUpdateNotes',
  'notesFrom',
  'nixosRelease',
  'postgresGap',
  'localNotes',
  'loadMinecraftUpdate',
  'latestRelease',
  'paperBuilds',
  'profileOf',
  'resolvePublic',
  'rdap',
  'claudeGap',
  'mcpServer',
  'consoleImage',
  'feedSource',
]

const GONE = [
  'src/core/settings/nixos.ts',
  'src/lib/dashboard/postgres.ts',
  'src/lib/dashboard/local-pins.ts',
]

const GITHUB_READ = /\b(?:versionGap|commitsSince|releases|githubHeaders)\s*\(/

/**
 * The module pages: the engine's, and a host's own when CI names its tree
 * (`PRIVATE_MODULES`). A page asks pageMeta, never a reader.
 */
const PAGE_ROOTS = ['../nix/modules', process.env.PRIVATE_MODULES ?? ''].filter(
  (d) => d !== '' && existsSync(d),
)

/** A call of pageMeta's old Node readers, which 6.2.4 removed. */
const PAGE_READ = /\bmeta\.(?:gap|commits)\s*\(/g

function pageFiles(): string[] {
  return PAGE_ROOTS.flatMap((root) =>
    readdirSync(root).flatMap((mod) => {
      const dir = join(root, mod, 'page')
      if (!existsSync(dir) || !statSync(dir).isDirectory()) return []
      return readdirSync(dir)
        .filter((n) => /\.data\.tsx?$/.test(n))
        .map((n) => join(dir, n))
    }),
  )
}

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) return files(path)
    return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : []
  })
}

/** The code without its comments: a comment may name a reader. */
const code = (text: string) =>
  text.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|\s)\/\/.*$/gm, '$1')

const sources = files(SRC).map((f) => ({ f, text: code(readFileSync(f, 'utf8')) }))

/** The files a source imports for a value (not `import type`), as src paths. */
function valueImports(f: string, text: string): string[] {
  const out: string[] = []
  for (const m of text.matchAll(/\bimport\s+(type\s+)?[^'"]*?\bfrom\s+'([^']+)'/g)) {
    if (m[1] === undefined && m[2] !== undefined) out.push(m[2])
  }
  for (const m of text.matchAll(/\bimport\(\s*'([^']+)'\s*\)/g)) {
    if (m[1] !== undefined) out.push(m[1])
  }
  return out
    .filter((p) => p.startsWith('.'))
    .map((p) => normalize(join(dirname(f), p)).replace(/(\.tsx?)?$/, '.ts'))
}

describe('the feed readers 6.2 moved to the controller', () => {
  it('are called only where another wave still needs them', () => {
    const calling = sources
      .filter(({ text }) => GITHUB_READ.test(text))
      .map(({ f }) => f)
      .sort()
    expect(calling).toEqual([...GITHUB_CALLERS].sort())
  })

  it('leave the vendor readers to the consumers that remain', () => {
    const importing = sources
      .filter(({ f, text }) => valueImports(f, text).some((p) => VENDOR_READERS.includes(p)))
      .map(({ f }) => f)
      .sort()
    expect(importing).toEqual([...VENDOR_IMPORTERS].sort())
  })

  it('are not defined again', () => {
    const defining = sources.flatMap(({ f, text }) =>
      REMOVED.filter((name) =>
        new RegExp(`\\b(?:function\\s+${name}\\b|(?:const|let)\\s+${name}\\s*=)`).test(text),
      ).map((name) => `${f}: ${name}`),
    )
    expect(defining).toEqual([])
    expect(GONE.filter((f) => existsSync(f))).toEqual([])
  })
})

describe("the module pages' gaps", () => {
  it('are left for the controller: no page asks pageMeta for one', () => {
    const pages = pageFiles()
    expect(pages.length).toBeGreaterThan(0)
    const asking = pages.flatMap((f) =>
      [...code(readFileSync(f, 'utf8')).matchAll(PAGE_READ)].map((m) => `${f}: ${m[0]}`),
    )
    expect(asking).toEqual([])
  })
})
