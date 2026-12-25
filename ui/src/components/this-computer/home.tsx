import { ArrowUpRightIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { useEffect, useRef, useState } from 'react'
import type { HomeReport } from '../../host/controller/generated'
import type { Computer } from '../../lib/client/computer'
import { ERROR_NOTE } from '../settings/shared'
import { Button } from '../ui/button'
import { OwnTheme } from './frame'
import { JoinForm } from './join'
import { Said } from './said'
import { type Here, useComputer } from './use-computer'

// A computer that belongs to no home yet: it keeps one itself, or joins the one there is. The home's
// own pages open in the browser, which is where a passkey works.

const LINE = 'm-0 mt-2 text-pretty text-body text-muted-foreground'

const homeOf = (here: Here): HomeReport | null => here.c.dashboard?.home ?? null

/** What this window calls the computer it is on. */
const thisOne = (here: Here) => (here.c.platform === 'macos' ? 'this Mac' : 'this computer')

export function First({ computer }: { computer: Computer }) {
  const { here, said } = useComputer(computer)
  return (
    <main
      className="grid min-h-dvh place-items-center bg-background px-6 py-10 text-foreground"
      data-place="device/first"
    >
      <OwnTheme scheme={here?.c.prefs.theme ?? 'system'} />
      {here !== null && (
        <div className="grid w-full max-w-[30rem] gap-6">
          <img src="/icon.svg" alt="" className="size-14" />
          <Step here={here} />
        </div>
      )}
      <Said said={said} />
    </main>
  )
}

function Step({ here }: { here: Here }) {
  const home = homeOf(here)
  const [joins, setJoins] = useState(false)
  const pressed = useRef(false)
  const talking = here.c.joining !== null || (here.c.meet !== null && here.c.meet.stage !== 'ended')

  // Pressed here, its first page opens by itself, once.
  const address = home?.on === true && !home.owned ? home.address : null
  useEffect(() => {
    if (address === null || !pressed.current) return
    pressed.current = false
    here.ask({ do: 'open_home' })
  }, [address, here])

  if (home?.on === true)
    return (
      <Words
        title={home.address === null ? 'Starting your home' : 'Go on in your browser'}
        line={
          home.address === null
            ? 'This takes a few seconds.'
            : 'You give your name there, and your home is yours.'
        }
      >
        {home.problem !== null && <p className={ERROR_NOTE}>{home.problem}</p>}
        {home.address !== null && <OpenHome here={here}>Open it again</OpenHome>}
      </Words>
    )
  if (home?.can !== true || joins || talking)
    return (
      <>
        {!talking && (
          <Words
            title="Join your home"
            line="Where your home is open, go to Computers › Add and manage, and enter here the code it shows."
          />
        )}
        <JoinForm here={here} />
        {home?.can === true && !talking && (
          <div>
            <Button variant="ghost" onClick={() => setJoins(false)}>
              Back
            </Button>
          </div>
        )}
      </>
    )
  return (
    <Words
      title="Welcome"
      line={`Your apps run on ${thisOne(here)}, and open on your phone too. No account with anybody.`}
    >
      <div className="flex flex-wrap gap-2">
        <Button
          size="lg"
          disabled={here.busy}
          onClick={() => {
            pressed.current = true
            here.ask({ do: 'start_home' })
          }}
        >
          {here.busy ? 'Starting' : 'Start here'}
        </Button>
        <Button size="lg" variant="outline" onClick={() => setJoins(true)}>
          Join your home
        </Button>
      </div>
    </Words>
  )
}

function Words({ title, line, children }: { title: string; line: string; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-start gap-6">
      <div>
        <h1 className="m-0 text-sub">{title}</h1>
        <p className={LINE}>{line}</p>
      </div>
      {children}
    </div>
  )
}

/** On the page of a computer that keeps a home: the way into it. */
export const OwnHomeHere = ({ here }: { here: Here }) => (
  <section className="mb-10 max-w-[34rem] rounded-2xl bg-raised p-5" data-place="device/own home">
    <h2 className="m-0 mb-1 text-detail">Your home</h2>
    <p className="m-0 mb-4 text-ui text-muted-foreground">
      It lives only on {thisOne(here)}. If it breaks, what you keep here is gone.
    </p>
    <OpenHome here={here}>Open it</OpenHome>
  </section>
)

const OpenHome = ({ here, children }: { here: Here; children: string }) => (
  <Button disabled={here.busy} onClick={() => here.ask({ do: 'open_home' })}>
    {children} <ArrowUpRightIcon />
  </Button>
)
