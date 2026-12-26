import { createFileRoute, redirect } from '@tanstack/react-router'
import { OwnHomePage } from '../components/own-home/page'
import { hasStart } from '../lib/operation'
import { fetchOwnHomeFn } from '../server/home'

// Where a home without a domain begins: its first apps, a phone, and where all of it lives. Of a home
// that a computer keeps by itself it is the only page; a server has it beside all the others.

export const Route = createFileRoute('/start')({
  beforeLoad: () => {
    if (!hasStart()) throw redirect({ to: '/', replace: true })
  },
  loader: () => fetchOwnHomeFn(),
  component: () => <OwnHomePage first={Route.useLoaderData()} />,
})
