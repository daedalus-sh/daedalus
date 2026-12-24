import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'
import { BoardsSkeleton } from './skeleton'

// The parts of a page come together. Each reads for itself, so without this each would land when its
// own answer does and push down what is already being read.

/** Who comes later than this comes alone. */
const LONGEST_MS = 1_800

type Begin = () => () => void
const Waiting = createContext<Begin | null>(null)

/** While `busy`, a part has nothing to show yet: the page around it holds back for it. */
export function useWait(busy: boolean): void {
  const begin = useContext(Waiting)
  useLayoutEffect(() => (busy ? begin?.() : undefined), [busy, begin])
}

/** The same, for as long as it is drawn: beside a skeleton. */
export function Coming(): null {
  useWait(true)
  return null
}

/** `fallback` until every part has its first answer, and then never again: key it by the page. */
export function Together({
  fallback = <BoardsSkeleton />,
  children,
}: {
  fallback?: ReactNode
  children: ReactNode
}) {
  const [shown, show] = useState(false)
  const count = useRef(0)
  const frame = useRef(0)
  const begin = useCallback<Begin>(() => {
    count.current++
    return () => {
      count.current--
      if (count.current > 0) return
      // What just came may hold parts that read for themselves: they say so in this frame.
      cancelAnimationFrame(frame.current)
      frame.current = requestAnimationFrame(() => {
        frame.current = requestAnimationFrame(() => {
          if (count.current === 0) show(true)
        })
      })
    }
  }, [])
  // Everything was known: the page is there at once.
  useLayoutEffect(() => {
    if (count.current === 0) show(true)
  }, [])
  useEffect(() => {
    const t = setTimeout(() => show(true), LONGEST_MS)
    return () => {
      clearTimeout(t)
      cancelAnimationFrame(frame.current)
    }
  }, [])
  return (
    <>
      {!shown && fallback}
      <Waiting.Provider value={begin}>
        <div className={shown ? 'contents' : 'invisible h-0 overflow-clip'} inert={!shown}>
          {children}
        </div>
      </Waiting.Provider>
    </>
  )
}
