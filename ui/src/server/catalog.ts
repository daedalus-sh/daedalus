import { asValidator, obj, str, withMessage } from '../lib/contract/decode'
import { controllerOwned } from '../lib/controller-owned'
import { readFn } from './fn'

// The catalog (wave 6.6.6): every app, connector and package this box can
// run, on or off, what each needs, the setup the operator does by hand and
// what removing it keeps. It comes from the modules' manifests, which only
// the controller reads (agent/src/service/web/infrastructure/catalog.rs).
// Node answers null, and /catalog says so, until `catalog.list` and
// `setup.steps` run on the controller. Installing and removing are not here:
// they are the module switch that already exists (modules.set_module_enabled),
// into the draft, landed by Apply.

/** One need, and whether this box meets it now (null: a machine's capability). */
export type CatalogNeed = {
  need: string
  kind: 'role' | 'module' | 'capability'
  target: string
  /** The module that meets it now, if one. */
  by: string | null
  /** `block`: it cannot run without it. `degrade`: it runs and loses what `reason` says. */
  missing: string
  reason: string
  met: boolean | null
}

/** One setup step, in order. */
export type SetupStep = {
  id: string
  text: string
  /** Its own https link, or the module's page while it runs; null otherwise. */
  url: string | null
  /** Plain values to enter, never a secret. */
  values: Record<string, string>
  /** The vault file it returns, under the module's own folder. */
  slot: string | null
  /** How to tell it is done, where the box cannot see. */
  verify: string | null
  /** `provided`/`missing`: the vault file is there or not. `manual`: see `verify`. */
  state: 'provided' | 'missing' | 'manual'
}

export type CatalogEntry = {
  name: string
  icon: string
  kind: string
  /** `app`, `connector` or `package`. */
  form: string
  enabled: boolean
  needs: CatalogNeed[]
  setup: SetupStep[]
  /** A package's members, switched with it. */
  parts: string[]
  /** What stops with it, predicted from its manifest's provenance. */
  impact: { runs: string[]; units: string[] }
  /** What removing it keeps: state directories, databases, vault files. */
  retained: { state: string[]; databases: string[]; slots: string[] }
}

export type Catalog = { entries: Record<string, CatalogEntry> }

export type SetupSteps = {
  module: string
  name: string
  enabled: boolean
  setup: SetupStep[]
  needs: CatalogNeed[]
  retained: CatalogEntry['retained']
}

export const fetchCatalog = readFn.handler(
  async (): Promise<Catalog | null> => controllerOwned('catalog.list'),
)

export const fetchSetupSteps = readFn
  .validator(asValidator(withMessage(obj({ module: str }), 'expected { module }')))
  .handler(async (): Promise<SetupSteps | null> => controllerOwned('setup.steps'))
