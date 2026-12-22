/** One resource dimension: what is being used, what it is allowed, history. */
type ResourceGauge = {
  used: number | null
  /** The LIVE cgroup limit, not the declared one. null = uncapped. */
  limit: number | null
  spark: number[]
}

export type AppResources = {
  cpu: ResourceGauge
  memory: ResourceGauge
  pids: ResourceGauge
  /** Cumulative OOM kills. Non-zero means the memory cap is actually biting. */
  oomKills: number | null
}
