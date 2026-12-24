// The build page's boards about how it was built: what was detected, the
// tools, the image it published, and what Railpack said.

import { Fragment, type ReactNode } from 'react'
import { railpackSpoke } from '../../lib/build-detect'
import { type BuildView, frameworkName, isOpenBuild } from '../../lib/build-display'
import { cacheHitRatio } from '../../lib/build-facts'
import { cn } from '../../lib/cn'
import { bytes, DASH, pct } from '../../lib/format'
import { OutIcon } from '../out-icon'
import { DetailRow } from '../service/detail'
import { CAPTION, EMPTY } from '../tokens'
import { Alert, AlertDescription, AlertTitle } from '../ui/alert'
import { BarList, Chip } from '../viz'
import { docsUrl, LOG_TONE } from './boards'

const capital = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1)
const unticked = (s: string): string => s.replace(/`/g, '')

/** What the builder made of the repo: what it is, the tools it took, and its own remarks. */
export function Found({ build }: { build: BuildView }) {
  return (
    <>
      <Detection build={build} />
      <Tools build={build} />
      <RailpackSaid build={build} />
    </>
  )
}

function Detection({ build }: { build: BuildView }) {
  const d = build.detection
  if (d === null) {
    return (
      <p className={EMPTY}>
        {build.resolvedStrategy === 'dockerfile'
          ? 'Built from the repo’s Dockerfile, so Railpack did not look at it.'
          : isOpenBuild(build.state) || build.state === 'queued'
            ? 'Railpack has not looked at the repo yet.'
            : 'Nothing was kept of what it found.'}
      </p>
    )
  }
  const pin = (p: typeof d.node) =>
    p === null ? (
      DASH
    ) : (
      <span>
        <code>{p.version}</code> <span className="text-muted-foreground">from {p.source}</span>
      </span>
    )
  const warnings = build.warnings
  return (
    <>
      {d.framework !== null && <DetailRow k="Framework">{frameworkName(d.framework)}</DetailRow>}
      {/* Every kind it saw, not only the one that won. */}
      <DetailRow k="Kind">
        {d.providers.length === 0 ? '' : `${capital(d.providers.join(', '))}, `}
        {d.spa ? 'served as plain files' : 'served by its own server'}
      </DetailRow>
      <DetailRow k="Node">{pin(d.node)}</DetailRow>
      <DetailRow k="Packages">{pin(d.pnpm)}</DetailRow>
      <DetailRow k="Starts with">
        {d.startCommand === null ? DASH : <code>{d.startCommand}</code>}
      </DetailRow>
      <DetailRow k="System packages">
        {d.aptPackages.length === 0 ? 'None' : <code>{d.aptPackages.join(' ')}</code>}
      </DetailRow>
      {/* Names only. A value never leaves the host. */}
      <DetailRow k="Secrets while building">
        {d.secrets.length === 0 ? 'None' : <code>{d.secrets.join(' ')}</code>}
      </DetailRow>
      <DetailRow k="Railpack">{d.railpackVersion ?? DASH}</DetailRow>
      {/* Only when it failed: a successful prepare is what every other row on
          this card already says, and a green "succeeded" row would be noise. */}
      {!d.success && (
        <Alert variant="destructive" className="my-3">
          <AlertTitle>Railpack’s detection did not succeed</AlertTitle>
          <AlertDescription>
            <p className="m-0">
              `railpack prepare` reported failure. Its own lines are under “Railpack said”.
            </p>
          </AlertDescription>
        </Alert>
      )}
      {warnings === null ? (
        // Never "no warnings": this build was judged by nobody. Every row from
        // before the engine learned to compute them reads this way, and so
        // does one whose detection is not Railpack's at all.
        <p className={cn(CAPTION, 'my-2.5')}>Nobody checked this build for warnings.</p>
      ) : warnings.length > 0 ? (
        <Alert variant="warning" className="my-3">
          <AlertTitle>
            {warnings.length === 1 ? 'One warning' : `${String(warnings.length)} warnings`}
          </AlertTitle>
          <AlertDescription>
            <ul className="m-0 flex list-disc flex-col gap-1 pl-4">
              {warnings.map((w) => (
                <li key={`${w.code}:${w.message}`}>{unticked(w.message)}</li>
              ))}
            </ul>
          </AlertDescription>
        </Alert>
      ) : (
        <p className={cn(CAPTION, 'my-2.5')}>Checked, no warnings.</p>
      )}
    </>
  )
}

/** Every other tool the build took, and who chose its version. Node and pnpm have their row above. */
function Tools({ build }: { build: BuildView }) {
  const d = build.detection
  const above = [d?.node?.version, d?.pnpm?.version]
  const packages = (d?.packages ?? []).filter(
    (p) =>
      !(p.name === 'node' || p.name === 'pnpm') ||
      !above.includes(p.version) ||
      (p.requested !== null && p.requested !== p.version),
  )
  return packages.map((p) => (
    <DetailRow key={p.name} k={capital(p.name)}>
      <code>{p.version}</code> from {p.source}
      {p.requested !== null && p.requested !== p.version && `, asked for ${p.requested}`}
    </DetailRow>
  ))
}

/**
 * What the push produced, as the agent read it back off the manifest: how many
 * layers, how big each one is compressed, and what the cache did. A layer list
 * is the fastest way to see a build that started shipping node_modules.
 */
export function ImageBoard({ build }: { build: BuildView }) {
  const image = build.facts?.image ?? null
  const run = build.facts?.run ?? null
  if (image === null && run === null) {
    return (
      <p className={EMPTY}>
        {build.digest === null ? 'No image was published.' : 'Nothing more was kept of this image.'}
      </p>
    )
  }
  const ratio = cacheHitRatio(run)
  const rows: { k: string; v: ReactNode }[] = []
  if (run !== null) {
    if (run.runner !== null) rows.push({ k: 'Built by', v: run.runner })
    if (run.stepsTotal !== null) {
      rows.push({
        k: 'Steps not done again',
        v: `${String(run.stepsCached ?? 0)} of ${String(run.stepsTotal)}${
          ratio === null ? '' : ` (${pct(ratio * 100)})`
        }`,
      })
    }
    if (run.cacheImported !== null || run.cacheExported !== null) {
      rows.push({
        k: 'Work of the build before',
        v: [
          run.cacheImported === null ? null : run.cacheImported ? 'used' : 'none to use',
          run.cacheExported === null
            ? null
            : run.cacheExported
              ? 'kept for the next'
              : 'not kept for the next',
        ]
          .filter((s): s is string => s !== null)
          .map((s, i) => (i === 0 ? capital(s) : s))
          .join(', '),
      })
    }
  }
  if (image !== null) {
    if (image.mediaType !== null) {
      // It breaks after a dot or a slash, never inside a word.
      const parts = image.mediaType.split(/(?<=[./])/)
      rows.push({
        k: 'Format',
        v: (
          <code>
            {parts.map((s) => (
              <Fragment key={s}>
                {s}
                <wbr />
              </Fragment>
            ))}
          </code>
        ),
      })
    }
    if (image.configSize !== null) rows.push({ k: 'Its settings', v: bytes(image.configSize) })
    if (image.layers !== null) rows.push({ k: 'Layers', v: String(image.layers) })
  }
  const layers = image?.layerSizes ?? []
  return (
    <>
      {rows.map((r) => (
        <DetailRow key={r.k} k={r.k}>
          {r.v}
        </DetailRow>
      ))}
      {layers.length > 0 && (
        <div
          className="border-border border-t pt-3 pb-1"
          title="Compressed. With its settings they are the size above."
        >
          <BarList
            items={layers.map((size, i) => ({
              label: `Layer ${String(i + 1)}`,
              value: size,
              display: bytes(size),
            }))}
            tone="muted"
          />
        </div>
      )}
    </>
  )
}

/** Railpack's own lines, but for those that are a warning above. */
function RailpackSaid({ build }: { build: BuildView }) {
  const d = build.detection
  const warned = new Set(build.warnings?.map((w) => w.message))
  const spoken = d === null ? [] : railpackSpoke(d).filter((l) => !warned.has(l.message))
  if (spoken.length === 0) {
    return null
  }
  return (
    <ul className="m-0 list-none border-border border-t p-0" aria-label="What it said">
      {spoken.map((l) => (
        <li
          key={`${l.level}:${l.message}`}
          className="flex flex-wrap items-baseline gap-x-2.5 gap-y-0.5 border-hairline border-t py-2 text-ui first:border-t-0 first:pt-0"
        >
          <Chip tone={LOG_TONE[l.level.toLowerCase()] ?? 'muted'}>
            {capital(l.level.toLowerCase())}
          </Chip>
          <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{unticked(l.message)}</span>
          {l.docsPath !== null && (
            <a href={docsUrl(l.docsPath)} target="_blank" rel="noreferrer" className="text-note">
              Read more <OutIcon />
            </a>
          )}
        </li>
      ))}
    </ul>
  )
}
