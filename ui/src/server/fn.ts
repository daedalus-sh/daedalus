// The builders every operation in this directory is declared with.
//
// Nothing here runs: a declaration is the types of one operation the
// controller serves (agent/src/service/web/operations.rs), and the browser
// build replaces each with a call to it (controller-web/build.mjs). The
// validator is what the request may hold; the handler's return type is the
// answer.
//
// Who may call an operation is the first thing a reviewer asks of it, so it
// is the first word of the definition: `readFn`, `adminFn` or `publicFn`. The
// build refuses a word that is not the catalog's
// (agent/controller-core/catalog/browser.json), and the controller enforces
// the catalog's.

type Options<I> = { signal?: AbortSignal } & ([I] extends [undefined]
  ? { data?: undefined }
  : { data: I })

/** One operation, as a page calls it. */
type Operation<I, O> = (
  ...args: [I] extends [undefined] ? [options?: Options<I>] : [options: Options<I>]
) => Promise<O>

type Builder<I> = {
  validator: <N>(check: (value: N) => unknown) => Builder<N>
  handler: <O>(answer: () => Promise<O>) => Operation<I, O>
}

const builder: Builder<undefined> = {
  validator: <N>() => builder as unknown as Builder<N>,
  handler: (answer) => () => answer(),
}

/** A read, open to every signed-in person. */
export const readFn = builder

/** A mutation, for admins alone. */
export const adminFn = builder

/** Open to a caller who is not signed in; none is left since 6.4.5. */
export const publicFn = builder
