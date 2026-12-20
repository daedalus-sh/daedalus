// The operations whose app handler is gone (6.8.6, the deploy platform): the
// controller alone serves them (`rust` in site/dispatch.json, the only value
// nix/stacks/daedalus/dispatch.nix accepts for them, from
// agent/controller-core/catalog/rust-browser.json). Their server functions
// stay only as the request's shape and its gate: the controller asks the app
// to authorize each call (core/dispatch.ts, `x-controller-authorize-only`) and
// the browser build takes its signature from them (controller-web/build.mjs).
// The body is never run on a host that routes them; one that does not is told
// so. Both go with the app at 6.10.

/** Refuse, naming the operation: this app no longer runs it. */
export function controllerOwned(id: string): never {
  throw new Error(
    `${id} is served by the controller since 6.8.6; this host does not route it there.`,
  )
}
