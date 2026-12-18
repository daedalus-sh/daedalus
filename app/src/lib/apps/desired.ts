import { createHash } from 'node:crypto'
import { validateBuildSettings } from '../build-settings'
import { isSecret } from '../env-groups'
import { isRecord } from '../is-record'
import { renderRegistryFile } from '../registry-file'
import type { AppRecord } from '../repo/apps'
import { toRegistryExport } from './manifest-map'

// Apply and registration keep using the same legacy exporter through the
// handoff. An explicit migration selects the managed envelope. A writer must
// never silently convert a site, downgrade the document or read a vault.
const HEADER = '{"managedBy":"daedalus","version":1,\n'

export type PublicClientSettings = Record<string, Record<string, string>>

// The policy comes from the host's read-only snapshot. It cannot be
// provided by either the app editor or the registry being approved.
function permits(policy: PublicClientSettings, app: string, key: string, value: string) {
  const pins = Object.hasOwn(policy, app) ? policy[app] : undefined
  if (!pins || !Object.hasOwn(pins, key)) return !isSecret(key)
  return value !== '' && createHash('sha256').update(value, 'utf8').digest('hex') === pins[key]
}

export function buildOf(row: AppRecord, policy: PublicClientSettings = {}) {
  const build = {
    buildOnBox: row.buildOnBox,
    buildStrategy: row.buildStrategy,
    buildPublish: row.buildPublish,
    railpackEnv: row.railpackEnv,
  }
  if (!row.managedInNix) {
    if (
      row.sourceMode !== 'registry' ||
      row.envVars.some((e) => !permits(policy, row.name, e.key, e.value))
    )
      throw new Error('apps.sourceMode or apps.env is unsafe to export')
    try {
      validateBuildSettings({ app: row.name, ...build })
    } catch {
      throw new Error('Invalid apps.build settings')
    }
  }
  return build
}

// Sorting before JSON.stringify alone would reorder integer-like map keys.
// Keep authored array order and sort every map in UTF-8 byte order.
function canonical(value: unknown, depth: number): string {
  if (value === null || typeof value !== 'object') return JSON.stringify(value)
  const list = Array.isArray(value)
  const [start, end] = list ? ['[', ']'] : ['{', '}']
  const keys = Object.keys(value)
  if (keys.length === 0) return start + end
  if (!list) keys.sort((a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b)))
  const indent = '  '.repeat(depth)
  return (
    start +
    keys
      .map((key) => {
        const label = list ? '' : `${JSON.stringify(key)}: `
        return `\n${indent}  ${label}${canonical((value as Record<string, unknown>)[key], depth + 1)}`
      })
      .join(',') +
    `\n${indent}${end}`
  )
}

function managedText(apps: Record<string, unknown>): string {
  return `${HEADER}${canonical({ apps, schemaVersion: 2 }, 0).slice(2)}\n`
}

export function managedRegistry(text: string, policy: PublicClientSettings = {}): boolean {
  let doc: unknown
  try {
    doc = JSON.parse(text)
  } catch {
    throw new Error('Malformed apps.json')
  }
  if (!isRecord(doc) || !isRecord(doc.apps)) throw new Error('Invalid apps.json')
  if (doc.managedBy === undefined && doc.version === undefined) {
    if (
      doc.schemaVersion !== 2 ||
      Object.values(doc.apps).some(
        (entry) => !isRecord(entry) || 'variables' in entry || 'build' in entry,
      )
    )
      throw new Error('Invalid legacy apps.json')
    return false
  }
  if (
    doc.managedBy !== 'daedalus' ||
    doc.version !== 1 ||
    doc.schemaVersion !== 2 ||
    managedText(doc.apps) !== text
  )
    throw new Error('Invalid managed apps.json')
  for (const [name, entry] of Object.entries(doc.apps)) {
    if (
      !isRecord(entry) ||
      entry.sourceMode !== 'registry' ||
      !Array.isArray(entry.env) ||
      entry.env.some(
        (v: unknown) =>
          !isRecord(v) ||
          typeof v.key !== 'string' ||
          typeof v.value !== 'string' ||
          !permits(policy, name, v.key, v.value),
      ) ||
      !isRecord(entry.variables) ||
      entry.variables.optionalBundle !== `vault/apps/${name}-env.sops` ||
      !isRecord(entry.build) ||
      Object.keys(entry.build).sort().join(',') !==
        'buildOnBox,buildPublish,buildStrategy,railpackEnv'
    )
      throw new Error('Invalid apps.json source, vault reference or build')
    try {
      validateBuildSettings({ app: name, ...entry.build })
    } catch {
      throw new Error('Invalid apps.build settings')
    }
  }
  return true
}

export function exportRegistry(
  rows: AppRecord[],
  managed: boolean,
  policy: PublicClientSettings = {},
) {
  const legacy = toRegistryExport(rows)
  if (!managed) return legacy
  const entries = rows
    .filter((r) => !r.managedInNix)
    .map((row) => {
      const declaration = legacy.apps[row.name]
      if (!declaration) throw new Error('Missing apps entry')
      return [
        row.name,
        {
          ...declaration,
          sourceMode: row.sourceMode,
          build: buildOf(row, policy),
          variables: { optionalBundle: `vault/apps/${row.name}-env.sops` },
        },
      ] as const
    })
  const apps = Object.fromEntries(entries)
  if (Object.keys(apps).length !== entries.length) throw new Error('Duplicate apps ID')
  return { schemaVersion: legacy.schemaVersion, apps }
}

export function renderExport(exported: Parameters<typeof renderRegistryFile>[0], managed: boolean) {
  return managed ? managedText(exported.apps) : renderRegistryFile(exported)
}
