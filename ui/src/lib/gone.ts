import type { NavigateOptions } from '@tanstack/react-router'

// The pages of what was removed here. The history still has them, and the back button would open a
// page of nothing: it opens the list they were left for. A link to one means it is there again.

const gone = new Map<string, NavigateOptions>()
let back = false

type Moves = {
  subscribe: (f: (e: { location: { pathname: string }; action: { type: string } }) => void) => void
}

/** Called once by getRouter(), before the router listens: how the next page was asked for. */
export function followMoves(history: Moves): void {
  history.subscribe(({ location, action }) => {
    back = action.type !== 'PUSH' && action.type !== 'REPLACE'
    if (action.type === 'PUSH') gone.delete(location.pathname)
  })
}

export function leaveBehind(pathname: string, to: NavigateOptions): void {
  gone.set(pathname, to)
}

/** Where to go instead, when the back button asks for the page of a removed thing. */
export const insteadOf = (pathname: string): NavigateOptions | undefined =>
  back ? gone.get(pathname) : undefined
