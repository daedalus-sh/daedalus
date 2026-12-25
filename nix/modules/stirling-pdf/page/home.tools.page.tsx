import { LogBoard } from '@daedalus/ui/components/logs'
import { QuietState } from '@daedalus/ui/components/modules/parts'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { compareOf, Open, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { FOOT, NOTE } from '@daedalus/ui/components/tokens'
import { BoardGrid, Chip } from '@daedalus/ui/components/viz'
import type { HomeData } from '@daedalus/ui/modules/home/data'

// Home › Tools: Stirling-PDF — stateless, so a status, a version and a log.
//
// The status is one word, so it sits in the header beside the link rather
// than in a board of its own: a two-fact board beside a five-release changelog
// was a short panel standing next to a tall one.

type Tools = Extract<HomeData, { tab: 'tools' }>

export default function ToolsView({ data: d }: { data: Tools }) {
  const behind = d.gap.behind.length
  return (
    <>
      <ServiceHead
        logo="/icon-stirling-pdf.svg"
        name="Stirling-PDF"
        version={d.version}
        versionNote="reported by the app"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'from /api/v1/info/status')}
        lede={
          <>
            Split, merge, rotate, OCR, sign. A toolbox rather than an app that keeps things: nothing
            is stored, so there is nothing here to back up.
          </>
        }
        state={
          d.status !== null &&
          d.status !== 'UP' && <Chip tone="warn">It says {d.status.toLowerCase()}</Chip>
        }
        actions={<Open name="Stirling-PDF" host="stirling-pdf" />}
      />

      <BoardGrid>
        <Changelog
          gap={d.gap}
          span={12}
          aside={
            d.gap.latest === null ? (
              <span className={NOTE}>GitHub</span>
            ) : behind === 0 ? (
              <QuietState>Up to date</QuietState>
            ) : (
              <Chip tone="warn">{d.gap.latest} available</Chip>
            )
          }
          foot={
            <>
              <p className={FOOT}>
                {behind === 0
                  ? 'What the running version shipped. Parsed from the project’s own GitHub releases and shortened; open one for the detail.'
                  : 'Everything between the running version and the newest release, oldest at the top. Parsed from the project’s own GitHub releases and shortened; open one for the detail, and the link inside goes to the full text.'}
              </p>
              <p className={FOOT}>
                Stateless: documents are processed in memory and dropped, which is why this tab is a
                version and a log and stops there. It is also why this is the one application here
                that could be deleted and rebuilt from nothing with no loss.
              </p>
            </>
          }
        />

        <LogBoard source={{ container: 'stirling-pdf' }} title="Stirling-PDF logs" />
      </BoardGrid>
    </>
  )
}
