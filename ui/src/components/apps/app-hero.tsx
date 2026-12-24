import { Link } from '@tanstack/react-router'
import { ArrowUpRightIcon, FolderIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { client } from '../../lib/client'
import { appRepo } from '../../lib/site'
import { useSite } from '../../lib/site-context'
import type { AppStage } from '../../lib/stage'
import { AppIcon, type AppState } from '../controls'
import { useVerdict } from '../home/reads'
import { Hero } from '../service/hero'
import { Picture } from '../service/now-picture'
import type { At } from '../shell/open'
import { Button } from '../ui/button'
import type { DotState } from '../viz'
import { PLATFORM_ICONS } from './platform-icons'
import type { LoaderData } from './shared'

/** Who can open an app, in words. */
export const WHO: Record<AppStage, string> = {
  live: 'Anyone can open it',
  lab: 'At home only',
  off: 'Nobody can open it',
}

const DOT: Record<AppState, readonly [DotState, string]> = {
  running: ['ok', 'Running'],
  attention: ['bad', 'Not answering'],
  stopped: ['bad', 'Stopped'],
  unknown: ['off', 'Not known'],
}

/** An app's head: what it looks like, how it is, who can open it, and the way in. */
export function AppHero({
  at,
  frame,
  children,
}: {
  at: At
  frame: NonNullable<LoaderData>
  children: ReactNode
}) {
  const { app, status, deployShot } = frame
  const site = useSite()
  const said = useVerdict().value?.services.find(
    (s) => s.owner.kind === 'app' && s.owner.id === app.name,
  )
  const [dot, word] = DOT[status?.state ?? 'unknown']
  const how =
    app.awaitingImage || said === undefined || said.status === 'fine'
      ? { dot, says: word }
      : { dot: (said.status === 'down' ? 'bad' : 'warn') as DotState, says: said.says }
  const href = `https://${app.effectiveHostname}`
  const opens = !app.awaitingImage && app.stage !== 'off'
  return (
    <Hero
      at={at}
      face={<AppIcon name={app.name} hasIcon={app.hasIcon} size={60} />}
      name={app.name}
      line={app.description}
      state={
        app.awaitingImage
          ? { dot: 'run', says: 'Not running yet' }
          : {
              dot: how.dot,
              says: (
                <>
                  {how.says}
                  <span aria-hidden="true">·</span>
                  <Link
                    to="/apps/$name"
                    params={{ name: app.name }}
                    search={{ tab: 'settings' }}
                    className="relative text-inherit no-underline before:absolute before:-inset-x-1 before:-inset-y-2.5 hover:text-foreground"
                    title="Change who can open it"
                  >
                    {WHO[app.stage]}
                  </Link>
                </>
              ),
            }
      }
      actions={
        <>
          {opens && (
            <Button asChild>
              <a href={href} target="_blank" rel="noreferrer" title={app.effectiveHostname}>
                Open <ArrowUpRightIcon />
              </a>
            </Button>
          )}
          {app.sourceMode === 'local' ? (
            <span className="inline-flex items-center gap-1.5 text-muted-foreground text-ui">
              <FolderIcon className="size-4" aria-hidden="true" />
              stacks/{app.name}/app
            </span>
          ) : (
            <Button asChild variant="outline">
              <a
                href={`https://github.com/${appRepo(site, app.name)}`}
                target="_blank"
                rel="noreferrer"
                title={appRepo(site, app.name)}
              >
                {PLATFORM_ICONS['GitHub Pages']} Code
              </a>
            </Button>
          )}
        </>
      }
      {...(deployShot === null
        ? {}
        : {
            picture: (
              <Picture
                src={client.picture(`deploy-shot/${app.name}?v=${deployShot.v}`)}
                {...(opens ? { href } : {})}
              />
            ),
          })}
    >
      {children}
    </Hero>
  )
}
