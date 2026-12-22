import { ExternalLinkIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { client } from '../lib/client'
import { NOTE_SHOWN } from './settings/shared'
import { Button } from './ui/button'

/** Whether the page has a signed-in browser's session, which an app has not. */
export const HAS_SESSION = client.signOut !== null

/** In place of what only a signed-in browser may do. */
export function InBrowser({ path, children }: { path: string; children: ReactNode }) {
  return (
    <div className="flex flex-wrap items-center gap-3">
      <p className={NOTE_SHOWN}>{children}</p>
      <Button size="sm" variant="outline" onClick={() => client.openWeb(path)}>
        Open in the browser
        <ExternalLinkIcon />
      </Button>
    </div>
  )
}
