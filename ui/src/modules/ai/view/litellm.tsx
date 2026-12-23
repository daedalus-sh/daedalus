import { ArrowUpRightIcon } from 'lucide-react'
import { TWO } from '../../../components/figure'
import { LogBoard } from '../../../components/logs'
import { Changelog } from '../../../components/release-notes'
import { freshnessRow, LinkRow, ServiceHead, verdictOf } from '../../../components/service-head'
import { Button } from '../../../components/ui/button'
import { cn } from '../../../lib/cn'
import type { LitellmData } from '../data/litellm'
import { WhoAsks } from './callers'
import { NeighbourPair, RequestDays, RightNow, TokenDays } from './litellm-boards'
import { comparePinned, MONO } from './shared'
import { Tools } from './tools'

/** Every request to a model: how many, for what, from whom, with which tools. */
export function LitellmView({ data }: { data: LitellmData }) {
  if (!data.configured)
    return (
      <p className="m-0 text-muted-foreground text-ui">
        No LiteLLM is set up here: <span className={MONO}>LITELLM_BASE_URL</span> and{' '}
        <span className={MONO}>LITELLM_API_KEY</span> are both empty. With them, this page shows who
        asks for what.
      </p>
    )
  const { gap } = data
  return (
    <>
      <ServiceHead
        logo="/icon-litellm.png"
        name="LiteLLM"
        version={data.version}
        versionNote="which model answers"
        verdict={verdictOf(gap, data.freshness)}
        compare={[
          ...comparePinned(gap, 'by its digest, the moving tag is main-stable'),
          ...freshnessRow(data.freshness),
        ]}
        lede="Sends each request to the model that can answer it"
        actions={
          <Button asChild size="sm" variant="outline">
            <a href={`${data.url}/ui`} target="_blank" rel="noreferrer">
              Open LiteLLM <ArrowUpRightIcon />
            </a>
          </Button>
        }
      />
      <LinkRow
        links={[
          { label: 'Docs', href: 'https://docs.litellm.ai/docs/simple_proxy' },
          { label: 'Model hub', href: `${data.url}/ui/model_hub_table` },
          { label: 'GitHub', href: 'https://github.com/BerriAI/litellm' },
        ]}
      />
      <div className={TWO}>
        <RequestDays data={data} />
        <TokenDays data={data} />
      </div>
      <div className={cn(TWO, 'mt-11')}>
        <RightNow data={data} />
      </div>
      <WhoAsks data={data} most={12} />
      <Tools data={data} />
      <Changelog gap={gap} span={12} />
      <LogBoard source={{ container: 'litellm' }} title="What LiteLLM wrote" />
      {data.neighbours.map((n) => (
        <NeighbourPair key={n.container} n={n} />
      ))}
    </>
  )
}
