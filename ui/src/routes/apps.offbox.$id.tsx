import { createFileRoute, notFound } from '@tanstack/react-router'
import { ArrowUpRightIcon } from 'lucide-react'
import { Ago, Until, When } from '../components/ago'
import { VercelDeploys } from '../components/apps/offbox-deploys'
import { PLATFORM_ICONS } from '../components/apps/platform-icons'
import { AppIcon } from '../components/controls'
import { GuardedAwait } from '../components/error'
import { OutIcon } from '../components/out-icon'
import { PlaceHead } from '../components/place-head'
import { DETAIL_ROW, Detail, DetailRow, Details } from '../components/service/detail'
import { BoardsSkeleton } from '../components/skeleton'
import { Button } from '../components/ui/button'
import { Dot, type DotState } from '../components/viz'
import type { ExternalApp, PagesDetail, SiteState, VercelDetail } from '../lib/external-apps'
import { compact, DASH } from '../lib/format'
import { known } from '../lib/known'
import { fetchOffboxDetail, fetchOffboxSite } from '../server/registry'

// One site kept elsewhere, as its platform reports it. What it is comes from the list, so the head
// draws at once; the rest is asked afresh. Nothing here writes.

export const Route = createFileRoute('/apps/offbox/$id')({
  loader: async ({ params }) => {
    const site = await known(`offbox/${params.id}`, () =>
      fetchOffboxSite({ data: { id: params.id } }),
    )
    if (site === null) throw notFound()
    return { site, detail: fetchOffboxDetail({ data: { id: params.id } }) }
  },
  component: OffboxSite,
  notFoundComponent: () => (
    <PlaceHead page="apps:apps" sub="Not found">
      Neither GitHub Pages nor Vercel has a site by that name now.
    </PlaceHead>
  ),
})

const HOW: Record<SiteState, readonly [DotState, string]> = {
  live: ['ok', 'Live'],
  building: ['run', 'Building'],
  failed: ['bad', 'The last publish failed'],
  unknown: ['off', 'Not known'],
}

function OffboxSite() {
  const { site, detail } = Route.useLoaderData()
  const [dot, says] = HOW[site.state]
  return (
    <>
      <PlaceHead
        page="apps:apps"
        sub={site.name}
        aside={
          <Button asChild>
            <a href={`https://${site.host}`} target="_blank" rel="noreferrer">
              Open <ArrowUpRightIcon />
            </a>
          </Button>
        }
      >
        <span className="inline-flex items-center gap-2">
          <Dot state={dot} /> {says}
        </span>
        {site.description !== null && site.description !== '' && (
          <span className="basis-full">{site.description}</span>
        )}
      </PlaceHead>

      <Details>
        <Detail title="Site">
          {site.warnings.map((w) => (
            <div key={w} className={DETAIL_ROW}>
              <span className="inline-flex items-center gap-2">
                <Dot state="warn" /> {w}
              </span>
            </div>
          ))}
          <DetailRow k="Address">
            <a href={`https://${site.host}`} target="_blank" rel="noreferrer">
              {site.host}
            </a>
          </DetailRow>
          <DetailRow k="Kept by">
            <a
              href={site.dashboardUrl}
              target="_blank"
              rel="noreferrer"
              className="inline-flex items-center gap-1.5"
            >
              {PLATFORM_ICONS[site.platform]} {site.platform} <OutIcon />
            </a>
          </DetailRow>
          <DetailRow k="Code">
            {site.repo === null ? (
              DASH
            ) : (
              <a href={`https://github.com/${site.repo}`} target="_blank" rel="noreferrer">
                {site.repo} <OutIcon />
              </a>
            )}
          </DetailRow>
          <DetailRow k="Last published">
            {site.deployed === null ? DASH : <When at={site.deployed.at} />}
          </DetailRow>
          <DetailRow k="Picture">
            <AppIcon
              name={site.id}
              hasIcon={(site as { hasIcon?: boolean }).hasIcon ?? true}
              size={28}
            />
          </DetailRow>
        </Detail>
        <GuardedAwait
          resetKey={site.id}
          promise={detail}
          fallback={<BoardsSkeleton spans={[12]} />}
        >
          {(d) =>
            d === null ? (
              <p className="text-muted-foreground">{site.platform} did not answer.</p>
            ) : d.kind === 'pages' ? (
              <Pages site={site} d={d.detail} />
            ) : (
              <Vercel d={d.detail} />
            )
          }
        </GuardedAwait>
      </Details>
    </>
  )
}

function Pages({ site, d }: { site: ExternalApp; d: PagesDetail }) {
  const c = d.certificate
  return (
    <>
      <Detail title="How it is published">
        <DetailRow k="Built by">
          {d.buildType === 'workflow'
            ? 'A GitHub workflow'
            : d.buildType === 'legacy'
              ? 'GitHub, from a branch'
              : DASH}
        </DetailRow>
        <DetailRow k="From">
          {d.source === null ? DASH : <code>{`${d.source.branch} ${d.source.path}`}</code>}
        </DetailRow>
        <DetailRow k="Always over HTTPS">{d.httpsEnforced ? 'Yes' : 'No'}</DetailRow>
        <DetailRow k="Certificate">
          {c === null ? (
            DASH
          ) : (
            <>
              {c.state.charAt(0).toUpperCase() + c.state.slice(1)}
              {c.expiresAt !== null && (
                <>
                  , ends {c.expiresAt.slice(0, 10)}, in <Until at={c.expiresAt} />
                </>
              )}
            </>
          )}
        </DetailRow>
      </Detail>
      <Detail title="What changed">
        {d.deploys.length === 0 && (
          <p className="m-0 py-2.5 text-muted-foreground">GitHub has none.</p>
        )}
        {d.deploys.map((x) => (
          <div key={`${x.at}${x.sha ?? ''}`} className={DETAIL_ROW}>
            <span className="min-w-0">
              {/* Published is what is expected; anything else is the news. */}
              {x.state === 'deployed' ? 'Published' : x.state}
              {x.sha !== null && (
                <code className="ml-3 text-muted-foreground text-ui">{x.sha.slice(0, 7)}</code>
              )}
            </span>
            <span className="flex-none text-muted-foreground tabular-nums">
              <Ago at={x.at} />
            </span>
          </div>
        ))}
        {site.repo !== null && (
          <a
            href={`https://github.com/${site.repo}/deployments/github-pages`}
            target="_blank"
            rel="noreferrer"
            className="mt-2 inline-block text-muted-foreground text-ui"
          >
            All on GitHub <OutIcon />
          </a>
        )}
      </Detail>
    </>
  )
}

function Vercel({ d }: { d: VercelDetail }) {
  const f = d.firewall
  return (
    <>
      <Detail title="Visitors">
        {d.analytics === null ? (
          <p className="m-0 py-2.5 text-muted-foreground">
            Counting is off for this site at Vercel (Web Analytics).
          </p>
        ) : (
          d.analytics.map((a) => (
            <DetailRow key={a.days} k={`Last ${String(a.days)} days`}>
              {compact(a.visitors)} visitors, {compact(a.pageviews)} pages
            </DetailRow>
          ))
        )}
      </Detail>
      <Detail title="Firewall, last 24 hours">
        {f === null ? (
          <p className="m-0 py-2.5 text-muted-foreground">Vercel would not say.</p>
        ) : (
          <>
            <DetailRow k="Acted">{compact(f.total)}</DetailRow>
            <DetailRow k="Addresses stopped">{compact(f.blockingIps)}</DetailRow>
            <DetailRow k="Addresses asked to prove themselves">
              {compact(f.challengingIps)}
            </DetailRow>
            {Object.entries(f.byAction).map(([k, v]) => (
              <DetailRow key={k} k={k}>
                {compact(v)}
              </DetailRow>
            ))}
          </>
        )}
      </Detail>
      <Detail title="Addresses">
        {d.domains.map((x) => (
          <DetailRow key={x.name} k={x.name}>
            {x.redirect !== null
              ? `Goes to ${x.redirect}`
              : !x.verified
                ? 'Not verified'
                : x.misconfigured === true
                  ? 'Set up wrong'
                  : 'Works'}
          </DetailRow>
        ))}
        {d.framework !== null && <DetailRow k="Built with">{d.framework}</DetailRow>}
      </Detail>
      <VercelDeploys d={d} />
    </>
  )
}
