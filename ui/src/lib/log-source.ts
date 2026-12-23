/**
 * Which stream of the log store to read, by the label it carries: a container, a `stack` of several,
 * a systemd unit, a family of them (`units`, a pattern), or a file a stack ships beside its journal
 * (`job`).
 */
export type LogSource =
  | { container: string }
  | { stack: string }
  | { unit: string }
  | { units: string }
  | { job: string }
