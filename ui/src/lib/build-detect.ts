// What Railpack decided an app is, and what about that decision is likely
// wrong. Pure and client-safe; the build page and the overview render it.
//
// Inputs are the two files `railpack prepare` writes (Railpack v0.39.0):
//
//   railpack-info.json   core.BuildResult with `plan` dropped (cli/prepare.go
//                        writeInfoFile): railpackVersion, resolvedPackages
//                        { <name>: { name, requestedVersion, resolvedVersion,
//                        source } }, metadata (map[string]string — booleans are
//                        the string "true", and absent when false),
//                        detectedProviders[], logs[], success.
//                        logger.Msg has no json tags, so a log entry is
//                        { Level, Msg, DocsPath }.
//   railpack-plan.json   plan.BuildPlan: deploy.startCommand; `secrets` is a
//                        list of the build secret NAMES the plan wants. Runtime
//                        apt packages are not a deploy field but a step named
//                        `packages:apt:runtime` whose command is
//                        `sh -c 'apt-get update && apt-get install -y …'`,
//                        customName `install apt packages: …`.
//
// Decoded by hand and tolerantly: Railpack is 0.x with breaking minors, and a
// renamed field should blank one line of the build page, not the whole card.

type VersionPin = {
  /** What was installed: resolvedVersion, else requestedVersion. */
  version: string
  /** What the source asked for — "24", ">=18", "11.5.x", "24.18.1". */
  requested: string | null
  /** Railpack's words: ".tool-versions", "custom config", "railpack default"… */
  source: string
}

/** One line of `resolvedPackages`: a tool mise installed, and who chose its version. */
type ResolvedPackage = VersionPin & { name: string }

export type DetectionLog = {
  level: string
  message: string
  /** Railpack's own documentation anchor for the line, when it named one. */
  docsPath: string | null
}

export type Detection = {
  /** detectedProviders[0]: the provider Railpack built with. */
  provider: string | null
  /** Every entry of detectedProviders, in order: `provider` is the first. */
  providers: string[]
  /** metadata.nodeRuntime: tanstack-start, next, vite, node, static… */
  framework: string | null
  node: VersionPin | null
  pnpm: VersionPin | null
  /** Every resolved tool, node and pnpm first — the two the rest of the page names. */
  packages: ResolvedPackage[]
  startCommand: string | null
  aptPackages: string[]
  /** The NAMES of the build secrets the plan asks for. Never a value. */
  secrets: string[]
  spa: boolean
  railpackVersion: string | null
  success: boolean
  logs: DetectionLog[]
}

// ── warnings ────────────────────────────────────────────────────────────────

type DetectionWarningCode =
  | 'start-bypasses-migrations'
  | 'puppeteer-core-without-chromium'
  | 'puppeteer-build-not-allowed'
  | 'playwright-without-install'
  | 'version-not-from-tool-versions'
  | 'pnpm-mismatch'
  | 'spa-registered-as-server'
  | 'railpack'

export type DetectionWarning = { code: DetectionWarningCode; message: string }

/** Railpack log levels that are advice to the app, not narration. */
const RAILPACK_ADVICE = ['warn', 'suggestion', 'deprecation']

/**
 * The same levels plus `error`, for the views that show Railpack's own lines
 * rather than judge them. An error is not a warning — it is why the build
 * stopped, and it already has the failure alert — but a reader looking at what
 * Railpack said wants it in the same list. Info is narration; it is left out.
 */
const RAILPACK_SPOKEN = [...RAILPACK_ADVICE, 'error']

/**
 * Railpack's own lines worth reading, verbatim and unfiltered — including the
 * standing config-format notice that `detectionWarnings` drops. This list is
 * the transcript; the warnings are the judgement, and the two disagreeing on
 * one line is the point.
 */
export const railpackSpoke = (detected: Detection): DetectionLog[] =>
  detected.logs.filter((l) => RAILPACK_SPOKEN.includes(l.level.toLowerCase()))

// ── the two halves of RepoFacts ─────────────────────────────────────────────
//
// Half of what the warnings need was read out of the clone and only the host
// build agent ever saw it; the other half is registration the agent cannot
// know. They meet here, and `statusWarnings` is the one call the scheduler
// makes.
