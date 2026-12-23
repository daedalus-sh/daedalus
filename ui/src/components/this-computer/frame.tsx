import { useLayoutEffect } from 'react'
import { useResolvedScheme } from '../../lib/scheme'
import { DEFAULT_THEME, presetById, type Scheme, themeCss } from '../../lib/theme'

/** The page of the device an app runs on. */
export const THIS_COMPUTER = '/this-computer'

/** Daedalus's own colours, for a page drawn before anyone said which theme is theirs. */
export function OwnTheme({ scheme }: { scheme: Scheme }) {
  const resolved = useResolvedScheme(scheme)
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = resolved
  }, [resolved])
  return <style>{themeCss(presetById(DEFAULT_THEME.presetId))}</style>
}
