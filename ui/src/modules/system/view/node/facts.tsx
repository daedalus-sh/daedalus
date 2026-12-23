import type { ComponentProps } from 'react'
import * as viz from '../../../../components/viz'
import { DASH } from '../../../../lib/format'

// A computer reports what its system tells. What it does not is left out, not drawn as a dash.

const told = (v: unknown): boolean => v !== DASH && v !== null && v !== ''

export function Facts({ rows, ...rest }: ComponentProps<typeof viz.Facts>) {
  const said = rows.filter((r) => told(r.v))
  return said.length === 0 ? null : <viz.Facts rows={said} {...rest} />
}

export function Measures({ items }: ComponentProps<typeof viz.Measures>) {
  const said = items.filter((m) => told(m.v))
  return said.length === 0 ? null : <viz.Measures items={said} />
}
