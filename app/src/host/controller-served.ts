// The server functions of the machines, their providers, Claude on them and
// the game readers, which the controller alone serves (wave 6.3.6): the
// request's and the reply's types the browser build binds
// (controller-web/build.mjs). Their bodies are never run.

export function servedByController(op: string): never {
  throw new Error(`${op} is served by the controller; the app no longer has it`)
}
