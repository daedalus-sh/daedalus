// The computer that keeps the home (its settings, sign-in, database, door and builds), by its own
// name. The frame's loader says it, before anything is drawn.

let name = 'Home computer'

export const homeComputer = (): string => name

/** An answer kept from before it was said has none. */
export function nameHomeComputer(said: string | undefined): void {
  if (said) name = said
}
