/** The body of an operation's declaration (server/fn.ts): the controller answers it, never this code. */
export function controllerOwned(id: string): never {
  throw new Error(`${id} is served by the controller.`)
}
