import { type AsyncRouteComponent, lazyRouteComponent } from '@tanstack/react-router'
import { type ComponentProps, type ComponentType, type ReactNode, Suspense } from 'react'
import { Coming } from './together'

// Parts the first page does not need: their code is read once that page is up,
// so opening one later waits for nothing.

const waiting: (() => Promise<unknown>)[] = []

/** A component in a chunk of its own. One an update took away reloads the page. */
export function later<
  M extends Record<string, unknown>,
  K extends { [N in keyof M]: M[N] extends ComponentType<never> ? N : never }[keyof M] & string,
>(
  load: () => Promise<M>,
  name: K,
  fallback: ReactNode = null,
): (
  props: ComponentProps<M[K] extends ComponentType<infer P> ? ComponentType<P> : never>,
) => ReactNode {
  const Part = lazyRouteComponent(
    load as () => Promise<Record<string, never>>,
    name,
  ) as unknown as AsyncRouteComponent<object>
  waiting.push(() => Part.preload?.() ?? Promise.resolve())
  return (props) => (
    <Suspense
      fallback={
        <>
          <Coming />
          {fallback}
        </>
      }
    >
      <Part {...(props as object)} />
    </Suspense>
  )
}

/** Read them all, one after another, once the page has nothing better to do. */
export async function readTheRest(): Promise<void> {
  for (const load of waiting.splice(0)) {
    await new Promise((done) => setTimeout(done, 50))
    await load().catch(() => undefined)
  }
}
