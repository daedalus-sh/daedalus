import { createFileRoute } from '@tanstack/react-router'
import { dispatch } from '../core/dispatch'

export const Route = createFileRoute('/api/controller/$')({
  server: {
    handlers: {
      GET: ({ request }) => dispatch(request),
      POST: ({ request }) => dispatch(request),
    },
  },
})
