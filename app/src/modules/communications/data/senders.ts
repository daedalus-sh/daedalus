export type HealthchecksMail = {
  sent: number
  failed: number
}

export type GrafanaFailure = {
  at: number
  error: string
}

export type GrafanaMail = {
  /** Email receivers across Grafana's contact points. Null: Grafana did not answer. */
  contactPoints: number | null
  /** Failed email deliveries in the window. Null: Loki did not answer. */
  failed: number | null
  /** The newest failure: when, and Grafana's error. */
  lastFailure: GrafanaFailure | null
}

export type OwnMailers = {
  healthchecks: HealthchecksMail | null
  grafana: GrafanaMail | null
  /** Apps with the relay switched on, by name. */
  apps: string[]
}
