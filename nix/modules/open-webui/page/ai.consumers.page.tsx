import type { Data } from './ai.consumers.data'
import { OpenWebUiView } from './open-webui'

// Open WebUI's section of AI › Consumers, under the category's table of the
// apps that hold a key. The break between sections is air and a hairline:
// the page opens with its own ServiceHead, which already names it.
export default function OpenWebUiSection({ data }: { data: Data }) {
  return (
    <section className="mt-8 border-hairline border-t pt-8">
      <OpenWebUiView data={data.openWebui} />
    </section>
  )
}
