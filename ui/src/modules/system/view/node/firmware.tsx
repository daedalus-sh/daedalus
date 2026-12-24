import { Ago, LocalTime } from '../../../../components/ago'
import { Nothing, Wrong } from '../../../../components/device/kit'
import { State } from '../../../../components/device/overview'
import { OutIcon } from '../../../../components/out-icon'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, num, shortVendor } from '../../../../lib/format'
import { boardFacts } from './board'
import { Facts, Folded, Subject, Subjects } from './facts'

/** A computer's firmware, and what the board's maker has published since. */
export const NodeFirmwareView = ({ d }: { d: NodeSystemData }) => (
  <Subjects>
    <Firmware d={d} />
  </Subjects>
)

function Firmware({ d }: { d: NodeSystemData }) {
  const t = d.telemetry
  if (t === null) return null
  if (d.releases === null)
    return (
      <Subject title="Firmware">
        <Nothing>The maker’s list was not read. Open this page again.</Nothing>
      </Subject>
    )
  const { r, newest, matched, shown, revision, info } = boardFacts({
    info: {
      vendor: t.machine.board_manufacturer ?? t.machine.manufacturer,
      model: t.machine.board_product ?? t.machine.model,
      revision: null,
      form: t.machine.form,
      bios: {
        vendor: t.machine.bios_vendor,
        version: t.machine.bios_version,
        date: t.machine.bios_date,
      },
      releases: d.releases,
    },
  })
  const listed = r.releases.length > 0
  return (
    <Subject
      title="Firmware"
      note={
        listed && r.checkedAt !== null ? (
          <>
            {shortVendor(info.vendor)}’s list, read <Ago at={r.checkedAt} />
          </>
        ) : undefined
      }
      aside={
        r.behind === null ? undefined : r.behind === 0 ? (
          <State dot="ok">The newest</State>
        ) : (
          <State dot={r.behind >= 4 ? 'bad' : 'warn'}>{num(r.behind)} newer</State>
        )
      }
    >
      {r.make !== null && r.error !== null && <Wrong>{r.error}</Wrong>}
      <Facts
        rows={[
          { k: 'Runs', v: info.bios.version, sub: built(info.bios.date) },
          { k: 'Newest', v: newest?.version ?? null, sub: built(newest?.date ?? null) },
          { k: 'Firmware by', v: shortVendor(info.bios.vendor) },
          {
            k: 'Board revision',
            v: revision?.rev ?? null,
            ...(revision?.inferred === true ? { sub: 'Told by which firmware it takes.' } : {}),
          },
        ]}
      />
      {r.make === null && (
        <Nothing>The board’s maker is not known, so there is nothing to compare with.</Nothing>
      )}
      {listed && r.behind === null && (
        <Nothing>What it runs is not on the maker’s list, so nothing is counted.</Nothing>
      )}
      {listed && r.behind !== 0 && (
        <div>
          <h3 className="m-0 text-body font-semibold">
            {matched ? 'Since the one it runs' : 'All of them'}
          </h3>
          <Folded
            first={5}
            rows={shown
              .filter((x) => x.version !== r.running)
              .map((x) => ({
                k: x.version,
                v: (
                  <>
                    <Day date={x.date} />
                    {x.url !== null && (
                      <>
                        {', '}
                        <a href={x.url} target="_blank" rel="noreferrer">
                          {bytes(x.sizeBytes)} <OutIcon />
                        </a>
                      </>
                    )}
                  </>
                ),
                sub: x.notes.length === 0 ? 'No word on what changed.' : x.notes.join(' '),
              }))}
          />
        </div>
      )}
    </Subject>
  )
}

/** A day with no hour: read at noon, it is the same day everywhere. */
function Day({ date }: { date: string | null }) {
  if (date === null || !/^\d{4}-\d\d-\d\d$/.test(date)) return date
  return (
    <LocalTime
      at={`${date}T12:00:00Z`}
      opts={{ day: 'numeric', month: 'short', year: 'numeric' }}
    />
  )
}

const built = (date: string | null) =>
  date === null ? undefined : (
    <>
      From <Day date={date} />
    </>
  )
