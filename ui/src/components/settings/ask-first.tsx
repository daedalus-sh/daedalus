import type { ReactNode } from 'react'
import { Button } from '../ui/button'
import { AskDialog, DialogCancel, DialogFoot } from './side-panel'

/** What is asked before it is done, the word that does it, and the doing. */
export type Asked = { title: string; detail: ReactNode; yes: string; go: () => void }

/** A question in front of what cannot be taken back; nothing is asked while `asked` is null. */
export function AskFirst({ asked, onClose }: { asked: Asked | null; onClose: () => void }) {
  if (asked === null) return null
  return (
    <AskDialog title={asked.title} detail={asked.detail} onClose={onClose}>
      <DialogFoot>
        <DialogCancel />
        <Button
          variant="destructive"
          onClick={() => {
            onClose()
            // After the focus is back on what asked, so it is there again when the work is over.
            setTimeout(asked.go, 20)
          }}
        >
          {asked.yes}
        </Button>
      </DialogFoot>
    </AskDialog>
  )
}
