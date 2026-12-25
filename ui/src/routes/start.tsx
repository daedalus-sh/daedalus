import { createFileRoute, redirect } from '@tanstack/react-router'
import { OwnHomePage } from '../components/own-home/page'
import { isOwnHome } from '../lib/operation'
import { fetchOwnHomeFn } from '../server/home'

// The one page of a home that a computer keeps by itself, without NixOS: its apps, a phone, and
// where all of it lives. A server's home has the whole interface instead.

export const Route = createFileRoute('/start')({
  beforeLoad: () => {
    if (!isOwnHome()) throw redirect({ to: '/', replace: true })
  },
  loader: () => fetchOwnHomeFn(),
  component: () => <OwnHomePage first={Route.useLoaderData()} />,
})
