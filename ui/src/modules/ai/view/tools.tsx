import { useCut } from '../../../components/cut'
import { Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { ms, num } from '../../../lib/format'
import type { LitellmData } from '../data/litellm'
import {
  CELL_NAME,
  CELL_QUIET,
  PHONE_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
  toolsOf,
} from './shared'

// The tools a model used through LiteLLM while it answered.

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[10rem_minmax(0,1fr)_6rem_5rem]',
  '@max-[38rem]/table:grid-cols-[minmax(0,1fr)_4rem]',
)
const MID = '@max-[38rem]/table:hidden'

export function Tools({ data }: { data: LitellmData }) {
  const { shown, more } = useCut(data.mcp, 8)
  const timed = data.mcp.some((t) => t.latencyMs !== null && Number.isFinite(t.latencyMs))
  return (
    <Section
      title="Tools"
      note={
        data.mcpServers.map((s) => `${toolsOf(s.name)} ${num(s.calls)}`).join(', ') || undefined
      }
      className="mt-11"
    >
      <ul className={TABLE} aria-label="Tools">
        {data.mcp.length > 0 && (
          <li aria-hidden="true" className={cn(GRID, TABLE_HEAD)}>
            <span>Of</span>
            <span className={MID}>Tool</span>
            <span className={cn(MID, 'text-right')}>{timed && 'Usually takes'}</span>
            <span className="text-right">Used</span>
          </li>
        )}
        {data.mcp.length === 0 ? (
          <li className={TABLE_EMPTY}>No tool was used in these days</li>
        ) : (
          shown.map((t) => (
            <li key={`${t.server}/${t.tool}`} className={cn(GRID, TABLE_ROW)}>
              <div className="min-w-0">
                <p className={cn(CELL_NAME, 'm-0')}>{toolsOf(t.server)}</p>
                <p className={PHONE_SUB}>{t.tool.replace(/[._-]/g, ' ')}</p>
              </div>
              <span className={cn(CELL_QUIET, 'truncate', MID)} title={t.tool}>
                {t.tool.replace(/[._-]/g, ' ')}
              </span>
              <span className={cn(CELL_QUIET, MID, 'text-right')}>
                {timed && t.latencyMs !== null && ms(t.latencyMs)}
              </span>
              <span className="text-right text-foreground text-ui tabular-nums">
                {num(t.calls)}
              </span>
            </li>
          ))
        )}
      </ul>
      {more}
      <p className="explain">
        Tools a model asked for in the middle of an answer. One that nobody used is not listed.
      </p>
    </Section>
  )
}
