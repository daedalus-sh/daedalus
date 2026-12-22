// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  Catalog,
  SetupSteps,
} from '../lib/operation-types'

export const fetchCatalog = operation<
  undefined,
  Catalog | null
>('catalog.list', 'R')

export const fetchSetupSteps = operation<
  { module: string },
  SetupSteps | null
>('setup.steps', 'R')
