import { useLink } from './link.ts'

/** The connection notice's sentence, which says why a control waits. */
export const WAITS_ID = 'connection-waits'

/**
 * What a control adds while the server cannot take a change. A control that is
 * ever disabled is one that asks something, so it waits too; the rest (a link, a
 * fold, a menu) work on what is on screen. None of them is pressed for later.
 */
export function useWaits(disabled: boolean | undefined) {
  const { at, ready } = useLink()
  if (disabled === undefined || !ready || (at !== 'away' && at !== 'opening')) return null
  return {
    disabled: true,
    title: 'Changes wait until the server answers.',
    'aria-describedby': WAITS_ID,
  }
}
