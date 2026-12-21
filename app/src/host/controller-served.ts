// The server functions of operations the controller serves itself (wave
// 6.3.6: the machines, their providers, Claude on them and the game readers).
// Each one is still the operation's row: its gate (`adminFn` or `readFn`),
// its validator, the answer's type the page is written against, and the RPC
// id the page calls. The controller asks the app only whether the caller may
// (core/dispatch.ts answers 204 for a `rust` row and never runs the handler),
// and then answers from Rust. A handler that runs anyway is a dispatch row
// set back to `node` for an operation the app no longer has: it says so.

export function servedByController(op: string): never {
  throw new Error(`${op} is served by the controller; the app no longer has it`)
}
