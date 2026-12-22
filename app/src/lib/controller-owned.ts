// The operations the controller alone serves (agent/src/service/web). Their
// server functions stay only as the request's and the reply's types: the
// browser build takes its signatures from them (controller-web/build.mjs), and
// their bodies are never run. They go with the app at 6.10.2.

/** Refuse, naming the operation: this app does not run it. */
export function controllerOwned(id: string): never {
  throw new Error(`${id} is served by the controller.`)
}
