import { Link } from '@tanstack/react-router'
import { cn } from '../lib/cn'
import { UNDER_TOP } from './held'
import { Alert, AlertDescription } from './ui/alert'

// The one notice that belongs on every page.
//
// While site.json's `developer.engineOverride` is on, the running system is
// whatever the engine clone on disk says it is — not the pinned engine, and
// not the generation the next boot comes up on. Every Apply in that state is
// tested, not switched. That is a fact about the whole box, not about one
// tab, so it is drawn above every page rather than remembered on the one
// where it was set; it disappears the moment the Apply that clears it lands.

export function EngineOverrideBanner({ on }: { on: boolean }) {
  if (!on) return null
  return (
    <Alert variant="warning" className={cn('mb-8', UNDER_TOP)}>
      <AlertDescription className="[&_strong]:text-foreground [&_strong]:font-semibold">
        <p className="m-0">
          <strong>Runs from your own copy of Daedalus.</strong> Changes are tried, not kept: the
          next restart brings back the last version that was. Updates wait until this is turned off
          in{' '}
          <Link to="/settings" search={{ tab: 'developer' }}>
            Settings › Developer
          </Link>
          .
        </p>
      </AlertDescription>
    </Alert>
  )
}
