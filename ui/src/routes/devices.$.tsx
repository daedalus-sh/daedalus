import { createFileRoute, redirect } from '@tanstack/react-router'

// Agents and apps up to 0.47 open these addresses (`/devices/<id>?santree=on`, `/devices/manage?app=`):
// the same page under Computers, asked the same.

export const Route = createFileRoute('/devices/$')({
  beforeLoad: ({ params, location }) => {
    throw redirect({
      href: `/computers/${params._splat ?? ''}${location.searchStr}`,
      replace: true,
    })
  },
})
