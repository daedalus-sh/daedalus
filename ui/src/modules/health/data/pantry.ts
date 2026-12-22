import type { VersionGap } from '../../../lib/dashboard/github'

export type PantryData = {
  version: string | null
  releaseDate: string | null
  gap: VersionGap
  missing: number | null
  due: number | null
  overdue: number | null
  expired: number | null
  /** Distinct products with stock on hand. */
  inStock: number | null
  chores: {
    total: number | null
    overdue: number | null
  }
  tasks: {
    total: number | null
    overdue: number | null
  }
  mcp: {
    version: string | null
    gap: VersionGap
  }
}
