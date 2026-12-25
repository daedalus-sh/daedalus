import type { Job } from '../../../host/controller/generated/Job'

/**
 * The box's controller as it answers over its socket — the agent the app
 * will reach every machine through (PLAN, feature 13). Claude is the
 * controller's own report, not the box's Claude, which is still the Claude
 * tab's (the snapshot and its unit): the controller advertises remote
 * control, and on this box it is switched off.
 */
export type ControllerData =
  | {
      reachable: true
      version: string
      /** The jobs this computer does for the home. */
      holds: Job[]
      api: number
      uptimeSecs: number
      telemetry: string
      capabilities: string[]
      /** Null when the controller does not offer `claude.remote_control`, or its answer failed. */
      claude: { wanted: boolean; reporting: boolean; state: string | null } | null
    }
  | { reachable: false; error: string }
