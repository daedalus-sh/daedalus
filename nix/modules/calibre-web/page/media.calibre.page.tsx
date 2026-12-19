import { LogBoard } from '@daedalus/ui/components/logs'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { compareOf, Open, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { Board, BoardGrid, Facts } from '@daedalus/ui/components/viz'
import { bytes, num } from '@daedalus/ui/lib/format'
import { FOOT } from '@daedalus/ui/modules/media/view/shared'
import type { Data } from './media.calibre.data'

/* ── Calibre ──────────────────────────────────────────────────────────── */

type Calibre = Data

/** The shelf, next to Jellyfin rather than paired with its downloader — see `CalibreData`. */
export function CalibreView({ d }: { d: Calibre }) {
  const calibre = d
  const { disk } = d

  return (
    <>
      <ServiceHead
        logo="/icon-calibre-web.svg"
        name="Calibre"
        version={calibre.version}
        versionNote="from the tag the flake pins"
        verdict={verdictOf(calibre.gap)}
        compare={compareOf(calibre.gap, 'the image tag, since the app serves no version')}
        lede={
          <>
            The shelf itself: Calibre-Web-Automated ingests whatever lands in its ingest directory
            and serves it to readers over OPDS and the web.
          </>
        }
        actions={<Open name="Calibre" host="calibre" />}
      />

      <BoardGrid>
        {/* One board: the disk figures were a board of their own holding two
            numbers, the short half of a pair. They are the shelf's size. */}
        <Board title="The shelf" icon="❏" span={12}>
          <Facts
            rows={[
              { k: 'Books', v: num(calibre.books) },
              { k: 'Authors', v: num(calibre.authors) },
              { k: 'Series', v: num(calibre.series) },
              { k: 'Categories', v: num(calibre.categories) },
              { k: 'On disk', v: bytes(disk.usedBytes) },
              { k: 'Free', v: bytes(disk.freeBytes) },
            ]}
          />
          <p className={FOOT}>
            Read through the OPDS catalogue with its own credentials, the same endpoint an e-reader
            uses. It is the one path on this app that skips the Pocket ID gate.
          </p>
        </Board>

        <Changelog gap={calibre.gap} span={12} />
        <LogBoard source={{ container: 'calibre-web' }} title="Calibre-Web logs" />
      </BoardGrid>
    </>
  )
}

export default function CalibrePage({ data }: { data: Data }) {
  return <CalibreView d={data} />
}
