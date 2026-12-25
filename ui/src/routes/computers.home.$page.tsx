import { createFileRoute, notFound } from '@tanstack/react-router'
import type { ReactNode } from 'react'
import { later } from '../components/later'

// Server's pages that belong to no one module: they read what several of them know.

const PAGES: Record<string, (props: object) => ReactNode> = {
  health: later(() => import('../components/server/health'), 'HealthNow'),
  history: later(() => import('../components/server/health'), 'HealthHistory'),
  versions: later(() => import('../components/server/versions'), 'Versions'),
  updated: later(() => import('../components/server/updated'), 'Updated'),
  running: later(() => import('../components/server/running'), 'Running'),
  setup: later(() => import('../components/server/setup'), 'ServerSetUp'),
  nixos: later(() => import('../components/server/nixos'), 'Nixos'),
  builds: later(() => import('../components/server/builds'), 'Builds'),
  images: later(() => import('../components/server/builds'), 'Images'),
  packages: later(() => import('../components/server/builds'), 'Packages'),
}

export const Route = createFileRoute('/computers/home/$page')({
  beforeLoad: ({ params }) => {
    if (PAGES[params.page] === undefined) throw notFound()
  },
  component: ServerSubPage,
})

function ServerSubPage() {
  const { page } = Route.useParams()
  const Page = PAGES[page]
  return Page === undefined ? null : <Page key={page} />
}
