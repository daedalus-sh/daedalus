import { TWO } from '../../../components/figure'
import { PartPicture } from '../../../components/hardware/part-picture'
import { useParts } from '../../../components/hardware/use-parts'
import { LogBoard } from '../../../components/logs'
import { PageState } from '../../../components/parts'
import { MONO } from '../../../components/tokens'
import { Chip, Dot, Facts, Section } from '../../../components/viz'
import { bytes, DASH, num, pct } from '../../../lib/format'
import type { SystemData } from '../data'
import { DISK_MODEL, decodeSeagate, diskName, ModelDecode, shortStatus } from './disk-model'
import { SYSTEM_SNAPSHOT } from './shared'

// Server › Storage › Disks: each drive with its picture, what it does now, what would fail first, and its
// own tests.

type Disks = Extract<SystemData, { tab: 'disks' }>
type Disk = Disks['disks'][number]
type Io = Disks['io'][number]

export function DisksView({ d }: { d: Disks }) {
  const io = new Map(d.io.map((i) => [i.device, i]))
  const failing = d.disks.filter((x) => x.passed === false)
  const hottest = Math.max(0, ...d.disks.map((x) => x.temperature ?? 0))
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={failing.length > 0 ? 'bad' : d.disks.length === 0 ? 'off' : 'ok'} />
          {d.disks.length === 0
            ? 'The disks were not read yet'
            : failing.length > 0
              ? `${failing.map((x) => x.device).join(' and ')} ${failing.length === 1 ? 'is' : 'are'} failing`
              : `${num(d.disks.length)} disks, all healthy, the warmest ${num(hottest)}°`}
        </span>
      </PageState>
      <div className="flex flex-col gap-11">
        {d.disks.map((disk) => (
          <DiskPart key={disk.device} disk={disk} io={io.get(disk.device)} />
        ))}
        <Section title="How they are tested">
          <Facts
            list
            rows={[
              { k: 'Short test', v: 'Every Saturday at 02:00' },
              { k: 'Long test', v: 'The 1st of each month at 03:00' },
              ...(d.smartdActive === null
                ? []
                : [
                    {
                      k: 'What runs them',
                      v: d.smartdActive ? 'Running' : <Chip tone="bad">Not running</Chip>,
                    },
                  ]),
            ]}
          />
          <p className="explain">
            Every disk is found and tested by itself. One that says it will fail sends a mail. The
            results above come from the disks' own logs, so a test that never ran is missing there.
          </p>
        </Section>
      </div>
      <LogBoard
        source={{ unit: 'smartd.service' }}
        title="What tests the disks wrote"
        neighbours={[SYSTEM_SNAPSHOT]}
      />
    </>
  )
}

/** Hours in words: "3.5 years", "22 days", "5 hours". */
function spelled(h: number | null): string {
  if (h === null) return DASH
  const [n, unit] =
    h >= 8760
      ? [Math.round(h / 876) / 10, 'year']
      : h >= 48
        ? [Math.round(h / 24), 'day']
        : [h, 'hour']
  return `${n} ${unit}${n === 1 ? '' : 's'}`
}

/** The disk's own word for how a test ended, as the start of a line. */
const ended = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)

function DiskPart({ disk, io }: { disk: Disk; io: Io | undefined }) {
  const solid = disk.percentageUsed !== null
  const parts = useParts()
  const part = parts.matching('disk', disk.model)
  const decoded = decodeSeagate(disk.model)
  const rate = (n: number | null | undefined) => (n == null ? DASH : `${bytes(n)}/s`)
  const worn = solid ? (disk.percentageUsed ?? 0) >= 80 : (disk.reallocated ?? 0) > 0
  const warn = (on: boolean, v: string) =>
    on ? (
      <span className="inline-flex items-center gap-2">
        <Dot state="warn" />
        {v}
      </span>
    ) : (
      v
    )
  return (
    <Section
      title={
        // What the person called it, before what its maker does.
        (part !== null && parts.own(part.id).said ? part.name : null) ??
        disk.family ??
        (solid ? (disk.model?.split(' with ')[0] ?? 'Solid state disk') : 'Hard disk')
      }
      aside={
        disk.passed === false ? (
          <Chip tone="bad">Failing</Chip>
        ) : disk.passed === null ? (
          'It does not report its health'
        ) : undefined
      }
    >
      <div className="mb-5 flex items-center gap-5">
        <PartPicture
          p={{
            id: disk.device,
            kind: 'disk',
            title: 'Disk',
            part,
            said: disk.model,
            name: part?.name ?? diskName(disk.model),
            turns: !solid,
          }}
          className="flex h-[104px] w-[150px] flex-none items-center justify-center rounded-xl bg-raised p-3 max-rail:w-28"
        />
        <div className="flex min-w-0 flex-col items-start gap-1 text-muted-foreground text-ui">
          {decoded === null ? (
            <strong className={DISK_MODEL}>{disk.model ?? 'Not known'}</strong>
          ) : (
            <ModelDecode model={disk.model ?? ''} segments={decoded} />
          )}
          <span className="tabular-nums">
            {[
              disk.sizeBytes === null ? null : bytes(disk.sizeBytes),
              (disk.rotationRate ?? 0) > 0 ? `${num(disk.rotationRate)} turns a minute` : null,
            ]
              .filter((x) => x !== null)
              .join(', ')}
          </span>
          <span className={MONO}>
            {disk.device}
            {disk.serial !== null && `, ${disk.serial}`}
          </span>
        </div>
      </div>
      <div className={TWO}>
        <Facts
          list
          rows={[
            { k: 'Warmth', v: disk.temperature === null ? DASH : `${num(disk.temperature)}°` },
            { k: 'On for', v: spelled(disk.powerOnHours) },
            { k: 'Started', v: `${num(disk.powerCycles)} times` },
            { k: 'Reads now', v: rate(io?.readBytes) },
            { k: 'Writes now', v: rate(io?.writtenBytes) },
            { k: 'Busy', v: pct(io?.utilPct ?? null, 1) },
            { k: 'Its own software', v: disk.firmware ?? DASH },
          ]}
        />
        <Facts
          list
          rows={[
            ...(solid
              ? [
                  { k: 'Worn', v: warn(worn, pct(disk.percentageUsed)) },
                  { k: 'Spare blocks', v: pct(disk.spareAvailable) },
                  { k: 'Read errors', v: num(disk.mediaErrors) },
                  { k: 'Lost power while on', v: `${num(disk.unsafeShutdowns)} times` },
                  {
                    k: 'Its own warning',
                    v:
                      disk.criticalWarning === null
                        ? DASH
                        : disk.criticalWarning === 0
                          ? 'None'
                          : warn(true, `Code ${num(disk.criticalWarning)}`),
                  },
                ]
              : [
                  { k: 'Bad spots replaced', v: warn(worn, num(disk.reallocated)) },
                  { k: 'Bad spots waiting', v: warn((disk.pending ?? 0) > 0, num(disk.pending)) },
                  {
                    k: 'Bad spots lost',
                    v: warn((disk.uncorrectable ?? 0) > 0, num(disk.uncorrectable)),
                  },
                  { k: 'Errors of its cable, ever', v: num(disk.crcErrors) },
                ]),
            ...disk.selfTests.slice(0, 5).map((t, i) => ({
              k: `${t.type?.startsWith('Short') ? 'Short test' : /Ext|Long/.test(t.type ?? '') ? 'Long test' : 'Test'}, ${
                t.hours === null || disk.powerOnHours === null
                  ? String(i + 1)
                  : `${spelled(disk.powerOnHours - t.hours)} ago`
              }`,
              v: t.passed ? 'Passed' : warn(true, ended(shortStatus(t.status))),
            })),
            ...(disk.selfTests.length === 0 ? [{ k: 'Tests', v: 'None yet' }] : []),
          ]}
        />
      </div>
      <p className="explain">
        {solid
          ? 'A solid state disk wears with what is written: at 100% it did what its maker promised. '
          : 'A hard disk replaces a spot it cannot read any more, and the count never goes down. An error of the cable is the cable and not the disk: one that stays the same is nothing, one that grows means to plug it in again. '}
        A test that was cut short by a restart did not find anything, good or bad.
      </p>
    </Section>
  )
}
