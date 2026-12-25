import { createFileRoute } from '@tanstack/react-router'
import { Overview } from '../components/server/overview'

export const Route = createFileRoute('/computers/home/')({ component: Overview })
