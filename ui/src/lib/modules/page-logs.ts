/**
 * The log streams a generic module page shows: every container it runs, then
 * every unit it declares beside them (renders, bootstraps, timers' services),
 * because a page hides nothing its module runs. The host lists the same units
 * for the viewer (`fleet.daedalus.viewer.units`, from the faces export), so a
 * stream here is never one the viewer refuses.
 */
export type PageLog = {
  source: { container: string } | { unit: string }
  label: string
  role: string
  note: string
}

export function pageLogs(subject: {
  runs: readonly string[]
  units: readonly string[]
}): PageLog[] {
  return [
    ...subject.runs.map((run) => ({
      source: { container: run },
      label: run,
      role: 'container',
      note: `The ${run} container's own output.`,
    })),
    ...subject.units.map((unit) => ({
      source: { unit: `${unit}.service` },
      label: unit,
      role: 'unit',
      note: `What systemd's ${unit} unit wrote when it last ran.`,
    })),
  ]
}
