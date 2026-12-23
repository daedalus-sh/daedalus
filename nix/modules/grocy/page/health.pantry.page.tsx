import { LogBoard } from '@daedalus/ui/components/logs'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { compareOf, Open, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { CAPTION, FOOT } from '@daedalus/ui/components/tokens'
import { Board, BoardGrid, Measures } from '@daedalus/ui/components/viz'
import { num } from '@daedalus/ui/lib/format'
import type { HealthData } from '@daedalus/ui/modules/health/data'
import { VersionAside } from '@daedalus/ui/modules/health/view/shared'

// Health › Pantry: Grocy — stock past its date, and the chores and tasks lists —
// and the MCP server that lets a model read and write the same stock.

type Pantry = Extract<HealthData, { tab: 'pantry' }>

export default function PantryView({ data: d }: { data: Pantry }) {
  const listsEmpty = d.chores.total === 0 && d.tasks.total === 0

  return (
    <>
      <ServiceHead
        logo="/icon-grocy.svg"
        name="Grocy"
        version={d.version}
        versionNote={d.releaseDate === null ? 'reported by the app' : `released ${d.releaseDate}`}
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'from /api/system/info')}
        lede={
          <>
            Household stock, chores and tasks: what food is in the house, and what is about to go
            off.
          </>
        }
        actions={<Open name="Grocy" host="grocy" />}
      />

      <BoardGrid>
        <Board title="In the house" span={12}>
          <Measures
            items={[
              { k: 'Products', v: num(d.inStock) },
              { k: 'Due in 3 days', v: num(d.due) },
              {
                k: 'Past best before',
                v: num(d.overdue),
                tone: (d.overdue ?? 0) > 0 ? 'warn' : undefined,
              },
              {
                k: 'Past use by',
                v: num(d.expired),
                tone: (d.expired ?? 0) > 0 ? 'warn' : undefined,
              },
              { k: 'To buy again', v: num(d.missing) },
            ]}
          />
          <p className={FOOT}>
            Past best before is still fine to eat; past use by is not. To buy again is what fell
            below the least you want to have.
          </p>
          <p className={FOOT}>
            A PHP-FPM image, so it is one of the containers that refuse to run as container root and
            keep the linuxserver default uid instead.
          </p>
        </Board>

        <Board title="Chores and tasks" span={12}>
          <Measures
            items={[
              { k: 'Chores', v: num(d.chores.total) },
              { k: 'Chores late', v: <Overdue n={d.chores.overdue} /> },
              { k: 'Open tasks', v: num(d.tasks.total) },
              { k: 'Tasks late', v: <Overdue n={d.tasks.overdue} /> },
            ]}
          />
          {listsEmpty && <p className={CAPTION}>Both lists are empty.</p>}
        </Board>

        <Changelog gap={d.gap} span={12} />
        <Changelog
          gap={d.mcp.gap}
          span={12}
          title="Grocy for Claude"
          aside={<VersionAside version={d.mcp.version} behind={d.mcp.gap.behind.length} />}
          foot={
            <p className={FOOT}>
              The same stock as a tool server on the LLM gateway, so a model can check what is in
              the house or add a purchase. What models called it is in the tool counts on AI ›
              Gateway.
            </p>
          }
        />

        <LogBoard
          source={{ container: 'grocy' }}
          title="Grocy logs"
          neighbours={[
            {
              source: { container: 'mcp-grocy' },
              label: 'Grocy MCP',
              role: 'the tool server in front of it',
              note: 'It reaches Grocy’s API with its own key, so a model’s failed stock call shows here first and only then, if at all, in Grocy’s own log.',
            },
          ]}
        />
      </BoardGrid>
    </>
  )
}

/** An overdue count: text ink at zero, the warning colour only when it is not. */
function Overdue({ n }: { n: number | null }): string | React.JSX.Element {
  return (n ?? 0) > 0 ? <span className="text-warning-ink">{num(n)}</span> : num(n)
}
