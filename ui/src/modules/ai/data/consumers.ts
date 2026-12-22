export type ConsumersData = {
  apps: {
    name: string
  }[]
  /** Callers that are a page of this module rather than an app: Hermes Agent today. */
  agents: {
    name: string
    tab: string
    credential: string
  }[]
}
