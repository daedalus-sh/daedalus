import { CAPTION } from '@daedalus/ui/components/tokens'
import { cn } from '@daedalus/ui/lib/cn'
import type { Data } from './ai.consumers.data'
import { N8nView } from './n8n'

// n8n's section of AI › Consumers, after Open WebUI's.
export default function N8nSection({ data }: { data: Data }) {
  return (
    <section className="mt-8 border-hairline border-t pt-8">
      <p className={cn(CAPTION, '-mt-3 mb-5')}>
        n8n — workflows that call a model through the gateway, on the key its own page shows.
      </p>
      <N8nView data={data.n8n} />
    </section>
  )
}
