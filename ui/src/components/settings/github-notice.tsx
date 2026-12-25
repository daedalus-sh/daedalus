import type {
  GithubAppStatus,
  GithubCallbackCode,
  GithubCallbackNotice,
} from '../../core/settings/types'
import { Alert, AlertDescription, AlertTitle } from '../ui/alert'
import { Button } from '../ui/button'

// How the last visit to GitHub ended. The redirect carries only a code, so no text from an address
// ever reaches the page, and a code this table does not know reads as `unknown`.

const SENTENCES: Record<GithubCallbackCode, string> = {
  'state-expired': 'It took too long: GitHub has to send you back within an hour.',
  'state-mismatch':
    'What GitHub answered does not match an App started here, or it was already used.',
  'other-actor': 'Someone else started this one. Start it again yourself.',
  'conversion-failed': 'GitHub did not hand over the keys of the App.',
  'conversion-timeout':
    'GitHub took too long to hand over the keys, and the code it sent works only once.',
  'owner-mismatch': 'GitHub made the App under another account than the one built here.',
  'seal-failed': 'Its keys could not be sealed, so nothing was applied.',
  'apply-refused':
    'The Apply was refused. Its keys are kept here, sealed, until it goes through. Try again below.',
  'already-created':
    'This home already has a GitHub App, and this one was not meant to replace it.',
  unknown: 'Something went wrong on the home computer while finishing the App.',
}

const sentence = (code: string | null): string =>
  code !== null && Object.hasOwn(SENTENCES, code)
    ? SENTENCES[code as GithubCallbackCode]
    : SENTENCES.unknown

const viewOf = (notice: GithubCallbackNotice) => {
  switch (notice.github) {
    case 'created':
      return {
        variant: 'success' as const,
        title: 'The App is made',
        body: 'Its keys are sealed and it is being applied. Install it once that is done.',
      }
    case 'installed':
      return {
        variant: 'success' as const,
        title: 'Installed on GitHub',
        body: 'Your home is asking for access. This can take a minute.',
      }
    case 'pending':
      return {
        variant: 'warning' as const,
        title: 'The App is made, but not applied',
        body: SENTENCES['apply-refused'],
      }
    default:
      return {
        variant: 'destructive' as const,
        title: 'The App was not set up',
        body: sentence(notice.code),
      }
  }
}

export function CallbackNotice({
  notice,
  app,
  onDismiss,
}: {
  notice: GithubCallbackNotice
  app: GithubAppStatus | null
  onDismiss: () => void
}) {
  const view = viewOf(notice)
  return (
    <Alert variant={view.variant} className="mb-5">
      <AlertTitle>{view.title}</AlertTitle>
      <AlertDescription>
        <p className="m-0">{view.body}</p>
        {/* GitHub makes the App before it sends you back, so a failure can leave one that holds the
            name. The link comes from your home, never from the address. */}
        {notice.github === 'failed' && (
          <p className="m-0">
            If GitHub made it anyway, delete it before you start again, or its name stays taken:{' '}
            {app === null ? (
              'Developer settings › GitHub Apps on GitHub'
            ) : (
              <a href={app.appsUrl} target="_blank" rel="noreferrer">
                the GitHub Apps of {app.owner}
              </a>
            )}
            .
          </p>
        )}
        <Button type="button" variant="ghost" size="sm" className="-ml-2" onClick={onDismiss}>
          Close this
        </Button>
      </AlertDescription>
    </Alert>
  )
}
