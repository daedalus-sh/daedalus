// What the box made, and how it made it: the two optional status keys the host
// build agent publishes once BuildKit has run. Pure and client-safe, like
// build-detect.ts, and decoded the same tolerant way — the agent ships with a
// NixOS rebuild and this container with a git push, so a key that arrives
// renamed must blank one row, never the page.
//
// The contract, as the agent writes it:
//
//   image  { tags, layers, layerSizes, configSize, mediaType }
//          Read back off the manifest zot serves, so `tags` is what was
//          actually pushed rather than what the publish mode predicts, and the
//          sizes are the COMPRESSED bytes the manifest lists — a pull, not a
//          disk footprint.
//   build  { runner, cacheImported, cacheExported, stepsCached, stepsTotal }
//          How the build itself went: which builder ran it, and what the cache
//          did.
//
// Held on the row as one `facts` jsonb rather than five columns: none of it is
// queried, compared or indexed — it is read back whole, for one page and one
// check run — and the agent grows keys faster than a migration per key would be
// worth. `digest` and `size_bytes` stay their own columns, because those two
// ARE matched against deploy rows and summed.

type ImageFacts = {
  /** The tags the push actually left on the registry. */
  tags: string[]
  layers: number | null
  /** Compressed layer sizes, in manifest order — what a pull moves. */
  layerSizes: number[]
  configSize: number | null
  mediaType: string | null
}

/** The wire calls this `build`; on the row it is `run`, so nothing reads `facts.build.build`. */
export type RunFacts = {
  runner: string | null
  cacheImported: boolean | null
  cacheExported: boolean | null
  stepsCached: number | null
  stepsTotal: number | null
}

export type BuildFacts = { image: ImageFacts | null; run: RunFacts | null }

/** Steps the cache answered for, as a share — null unless the agent counted both. */
export function cacheHitRatio(run: RunFacts | null): number | null {
  if (run === null || run.stepsTotal === null || run.stepsTotal <= 0 || run.stepsCached === null) {
    return null
  }
  return run.stepsCached / run.stepsTotal
}
