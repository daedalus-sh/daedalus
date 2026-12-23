import { HeadStrip } from '../../../../components/machine-head'
import type { BoxHead as BoxHeadData } from '../../../../lib/dashboard/box-head'

/** What the server is, over its own page: its system, kernel and board. */
export function BoxHead({ h }: { h: BoxHeadData }) {
  const line = [h.os, h.kernel, h.arch, h.model].filter((x) => x !== null && x !== '').join(', ')
  return (
    <HeadStrip
      compact
      mark={{ src: '/icon-nixos.webp', invert: false }}
      name={h.hostname}
      title={line}
      line={line}
    />
  )
}
