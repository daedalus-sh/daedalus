// Media › Downloaders, the tv module's slice: qBittorrent and NZBGet, fed by
// the same *arrs into the same folder, read through the module's declared
// calls (../calls.nix). The reader logs in to qBittorrent itself, once per
// read. MeTube, Shelfmark and the tunnel come from their own slices.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

const QBT = 'media.downloaders.qbittorrent'
const NZB = 'media.downloaders.nzbget'

/** Each call's controller input: the two halves are filled separately. */
export const input = {
  'qbittorrent-version': QBT,
  'qbittorrent-torrents': QBT,
  'qbittorrent-transfer': QBT,
  'qbittorrent-maindata': QBT,
  'nzbget-version': NZB,
  'nzbget-status': NZB,
  'nzbget-groups': NZB,
}

type Torrent = {
  name: string
  progress: number
  state: string
  dlspeed: number
  upspeed: number
  eta: number
  size: number
  ratio: number
}

type NzbStatus = {
  DownloadRate?: number
  RemainingSizeMB?: number
  DownloadedSizeMB?: number
  MonthSizeMB?: number
  DaySizeMB?: number
  DownloadPaused?: boolean
  ServerStandBy?: boolean
  UpTimeSec?: number
  DownloadTimeSec?: number
  FreeDiskSpaceMB?: number
  NewsServers?: { ID?: number; Active?: boolean }[]
}

/** NZBGet reports every size in whole megabytes. */
function mb(v: number | undefined): number | null {
  return v === undefined ? null : v * 1024 * 1024
}

async function qbittorrent(call: ModuleCall) {
  const [version, list, transfer, sync] = (await Promise.all([
    call('qbittorrent-version'),
    call('qbittorrent-torrents'),
    call('qbittorrent-transfer'),
    // Free space is on the sync snapshot: what qBittorrent reports for the
    // download path, which decides whether the next grab fits.
    call('qbittorrent-maindata'),
  ])) as [
    string | null,
    Torrent[] | null,
    {
      dl_info_speed?: number
      up_info_speed?: number
      dl_info_data?: number
      up_info_data?: number
      connection_status?: string
    } | null,
    { server_state?: { free_space_on_disk?: number } } | null,
  ]

  // A refused login answers every call with nothing.
  const reachable = version !== null || list !== null || transfer !== null || sync !== null
  if (!reachable) {
    return {
      version: null,
      reachable: false,
      down: null,
      up: null,
      sessionDown: null,
      sessionUp: null,
      connection: null,
      freeBytes: null,
      transfers: [],
      counts: { leeching: 0, seeding: 0, stalled: 0, errored: 0 },
    }
  }

  const torrents = list ?? []
  const inState = (re: RegExp) => torrents.filter((t) => re.test(t.state)).length

  return {
    // `v5.2.3`: the leading v is the API's, not the version's.
    version: version === null ? null : version.trim().replace(/^v/, ''),
    reachable: true,
    down: transfer?.dl_info_speed ?? null,
    up: transfer?.up_info_speed ?? null,
    sessionDown: transfer?.dl_info_data ?? null,
    sessionUp: transfer?.up_info_data ?? null,
    connection: transfer?.connection_status ?? null,
    freeBytes: sync?.server_state?.free_space_on_disk ?? null,
    transfers: torrents
      .map((t) => ({
        name: t.name,
        pct: t.progress * 100,
        state: t.state,
        down: t.dlspeed,
        up: t.upspeed,
        // 8640000 (100 days) is qBittorrent's "no estimate".
        etaSeconds: t.eta >= 8640000 ? null : t.eta,
        size: t.size,
        active: t.dlspeed > 0 || t.upspeed > 0,
        ratio: t.ratio,
      }))
      // Moving first, then closest to done.
      .sort((a, b) => Number(b.active) - Number(a.active) || b.pct - a.pct)
      .slice(0, 12),
    counts: {
      leeching: inState(/^(downloading|metaDL|forcedDL)$/i),
      seeding: inState(/^(uploading|forcedUP)$/i),
      stalled: inState(/^stalled/i),
      errored: inState(/^(error|missingFiles)$/i),
    },
  }
}

export async function load(call: ModuleCall, meta: PageMeta) {
  const [qbt, nzbVersion, nzbStatus, nzbGroups] = await Promise.all([
    qbittorrent(call),
    call('nzbget-version') as Promise<{ result?: string } | null>,
    call('nzbget-status') as Promise<{ result?: NzbStatus } | null>,
    call('nzbget-groups') as Promise<{
      result?: { NZBName?: string; FileSizeMB?: number; RemainingSizeMB?: number }[]
    } | null>,
  ])

  const nzbVer = nzbVersion?.result ?? null
  const r = nzbStatus?.result

  // The controller's fills read each beside its version.
  const [qbtGap, nzbGap] = await Promise.all([
    meta.owns(QBT)
      ? meta.emptyGap
      : meta.gap('qbittorrent/qBittorrent', qbt.version, { tag: '^release-(\\d+\\.\\d+\\.\\d+)$' }),
    meta.owns(NZB)
      ? meta.emptyGap
      : meta.gap('nzbgetcom/nzbget', nzbVer, { tag: '^v?(\\d+\\.\\d+(?:\\.\\d+)?)$' }),
  ])

  return {
    available: { qbt: true, nzb: true },
    qbt: { ...qbt, gap: qbtGap },
    nzb: {
      version: nzbVer,
      gap: nzbGap,
      rate: r?.DownloadRate ?? null,
      remainingBytes: mb(r?.RemainingSizeMB),
      downloadedBytes: mb(r?.DownloadedSizeMB),
      monthBytes: mb(r?.MonthSizeMB),
      dayBytes: mb(r?.DaySizeMB),
      paused: r?.DownloadPaused === true,
      standby: r?.ServerStandBy === true,
      uptimeSeconds: r?.UpTimeSec ?? null,
      downloadSeconds: r?.DownloadTimeSec ?? null,
      freeBytes: mb(r?.FreeDiskSpaceMB),
      // A provider whose subscription lapsed goes inactive, and everything
      // then looks like "the release is not on usenet".
      servers: (r?.NewsServers ?? []).map((s) => ({ id: s.ID ?? 0, active: s.Active === true })),
      groups: (nzbGroups?.result ?? []).map((g) => {
        const total = g.FileSizeMB ?? 0
        const left = g.RemainingSizeMB ?? 0
        return {
          name: g.NZBName ?? '?',
          pct: total > 0 ? ((total - left) / total) * 100 : 0,
          remainingBytes: left * 1024 * 1024,
        }
      }),
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
