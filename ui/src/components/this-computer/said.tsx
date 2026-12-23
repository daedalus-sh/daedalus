import { type Tone, toneStyle } from '../../lib/tone'

/** What came of the last thing asked of this computer. */
export function Said({ said }: { said: { text: string; tone: Tone } | null }) {
  if (said === null) return null
  return (
    <p
      role="status"
      style={toneStyle(said.tone)}
      className="fixed right-6 bottom-6 z-50 m-0 max-w-[32rem] whitespace-pre-wrap rounded-2xl bg-popover px-4 py-3 text-(--tone-ink) text-ui shadow-float [overflow-wrap:anywhere]"
    >
      {said.text}
    </p>
  )
}
