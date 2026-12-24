import { createFileRoute } from '@tanstack/react-router'
import { GuardedAwait } from '../components/error'
import { later } from '../components/later'
import { Measure } from '../components/page'
import { PlaceHead } from '../components/place-head'
import { Together } from '../components/together'
import { Button } from '../components/ui/button'
import { client } from '../lib/client'
import { known } from '../lib/known'
import { fetchOperator, fetchProfile } from '../server/profile'

const ProfilePage = later(() => import('../components/profile'), 'ProfilePage')

// Settings › You. The account on the server is a file read and is awaited; the profile asks Pocket
// ID, so it comes in behind the page.

export const Route = createFileRoute('/profile')({
  loader: async () => ({
    operator: await known('operator', fetchOperator),
    profile: fetchProfile(),
  }),
  component: Page,
})

function Page() {
  const { operator, profile } = Route.useLoaderData()
  return (
    <>
      <PlaceHead
        page="/profile"
        aside={
          client.signOut === null ? undefined : (
            // A full page load: this is the server's own address, not a page.
            <Button asChild variant="outline">
              <a href={client.signOut}>Sign out</a>
            </Button>
          )
        }
      />
      <Together>
        <Measure>
          <GuardedAwait
            resetKey="profile"
            promise={profile}
            fallback={<ProfilePage operator={operator} profile={null} />}
          >
            {(p) => <ProfilePage operator={operator} profile={p} />}
          </GuardedAwait>
        </Measure>
      </Together>
    </>
  )
}
