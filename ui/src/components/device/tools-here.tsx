import { Link } from '@tanstack/react-router'
import { useState } from 'react'
import type { ToolState } from '../../host/controller/generated'
import { copySays } from '../../lib/tools'
import type { Here } from '../this-computer/use-computer'
import { Button } from '../ui/button'
import { Details, Field, Fold, type LineRow, Lines } from './kit'
import type { View } from './view'

// The tools of the home's list, as this one computer has them. Which file a tool is can be said only
// at the computer itself; everything else is on Computers › Tools.

export function ToolsHere({ v: { d, here } }: { v: View }) {
  const report = d.status?.tools ?? null
  if (report === null) return null
  return (
    <Details title="Tools" place="device/work#Tools">
      <Lines rows={report.tools.map(row)} />
      {here === null ? (
        <p className="m-0 text-ui text-muted-foreground">
          Their versions are on <Link to="/computers/tools">Tools</Link>.
        </p>
      ) : (
        <Fold title="A tool is there and not found">
          <div className="mt-2 flex flex-col gap-3">
            {report.tools.map((t) => (
              <Pick key={t.id} t={t} here={here} />
            ))}
          </div>
        </Fold>
      )}
    </Details>
  )
}

function row(t: ToolState): LineRow {
  const first = t.copies[0]
  const v = t.ours?.version ?? (first === undefined ? 'Not found' : (first.version ?? 'There'))
  const sub =
    t.doing ??
    (t.picked_gone !== null
      ? `The file picked is gone: ${t.picked_gone}`
      : t.ours !== null
        ? 'Kept by Daedalus.'
        : first === undefined
          ? undefined
          : copySays(first))
  return { id: t.id, k: t.name, v, ...(sub === undefined ? {} : { sub }) }
}

/** The full path of a tool's file, kept on this computer. */
function Pick({ t, here }: { t: ToolState; here: Here }) {
  const kept = t.picked_gone ?? t.copies.find((c) => c.picked)?.path ?? ''
  const [path, setPath] = useState(kept)
  const now = path.trim()
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2">
      <span className="text-body">{t.name}</span>
      <span className="flex flex-wrap items-center gap-2">
        <Field
          label={`The file of ${t.name}`}
          placeholder="Its full path"
          value={path}
          saved={kept}
          disabled={here.busy}
          onChange={setPath}
          onDone={() => undefined}
        />
        <Button
          size="sm"
          variant="outline"
          disabled={here.busy || now === kept}
          onClick={() =>
            here.ask(
              now === ''
                ? { do: 'pick_tool', tool: t.id }
                : { do: 'pick_tool', tool: t.id, file: now },
            )
          }
        >
          {now === '' && kept !== '' ? 'Forget it' : 'Use this file'}
        </Button>
      </span>
    </div>
  )
}
