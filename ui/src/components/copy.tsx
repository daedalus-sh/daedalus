import { Check, Copy as CopyIcon, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { copyText } from '../lib/copy-text'
import { Button } from './ui/button'

const SAYS = { no: 'Could not copy. Select it instead.', yes: 'Copied' } as const

/** Copies the text it stands beside, and says for a moment how that went. */
export function Copy({ text }: { text: string }) {
  const [went, setWent] = useState<'yes' | 'no' | null>(null)
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  useEffect(() => () => clearTimeout(timer.current), [])
  const say = (how: 'yes' | 'no') => {
    setWent(how)
    clearTimeout(timer.current)
    timer.current = setTimeout(() => setWent(null), 2000)
  }
  return (
    <Button
      size="icon-sm"
      variant="ghost"
      aria-label={went === null ? `Copy ${text}` : SAYS[went]}
      title={went === null ? 'Copy' : SAYS[went]}
      onClick={() =>
        void copyText(text).then(
          () => say('yes'),
          () => say('no'),
        )
      }
    >
      {went === 'yes' ? <Check /> : went === 'no' ? <X /> : <CopyIcon />}
    </Button>
  )
}
