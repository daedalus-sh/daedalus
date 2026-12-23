import { useRouterState } from '@tanstack/react-router'

/** A line at the top of the window while a page is asked for. It has no share to show, so it sweeps. */
export function RouteProgress() {
  const pending = useRouterState({ select: (s) => s.status === 'pending' })
  return pending ? (
    <div
      className="fixed top-[env(safe-area-inset-top)] left-0 z-100 h-0.5 w-full origin-left animate-[route-progress_8s_cubic-bezier(0.1,0.8,0.2,1)_forwards] bg-primary motion-reduce:scale-x-[0.35] motion-reduce:animate-none"
      role="progressbar"
      aria-label="Loading"
    />
  ) : null
}
