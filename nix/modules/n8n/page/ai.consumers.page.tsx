import type { PageOption } from '@daedalus/ui/lib/modules/pages'
import type { Data } from './ai.consumers.data'
import { N8nView } from './n8n'

export const options: PageOption<Data>[] = [{ value: 'n8n', label: 'n8n' }]

export default function N8nSection({ data }: { data: Data }) {
  return <N8nView data={data.n8n} />
}
