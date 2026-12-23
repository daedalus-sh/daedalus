import type { PageOption } from '@daedalus/ui/lib/modules/pages'
import type { Data } from './ai.consumers.data'
import { OpenWebUiView } from './open-webui'

export const options: PageOption<Data>[] = [{ value: 'open-webui', label: 'Open WebUI' }]

export default function OpenWebUiSection({ data }: { data: Data }) {
  return <OpenWebUiView data={data.openWebui} />
}
