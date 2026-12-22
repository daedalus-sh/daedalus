// The gateway sync: every offered provider's downloaded models, as LiteLLM
// routes, through LiteLLM's own model table. The controller runs it (wave
// 6.3.4: agent/src/controller/decisions/exec/gateway.rs, after every policy
// save and every five minutes), so LiteLLM's model list has one writer; since
// 6.3.6 the app's own reconcile is gone, and this process only asks.

export type SyncSummary = {
  at: number
  created: string[]
  updated: string[]
  deleted: string[]
  kept: string[]
  skipped: { alias: string; why: string }[]
  /**
   * No gateway, the providers or the gateway could not be read, or a write failed. The
   * run stopped there: writes before the failure stand, and the lists are empty.
   */
  error: string | null
}
