import { asValidator, bool, is, obj, str, withMessage } from '../lib/contract/decode'
import { flagField, nonEmptyStringField } from '../lib/contract/fields'
import { controllerOwned } from '../lib/controller-owned'
import type { RosterPlayer } from '../lib/module-switch'
import { adminFn } from './fn'

// The server functions behind a game server's roster. Every write is a site
// edit and lands on the next Apply. The controller serves them since 6.5.6
// (agent/src/service/web/site.rs, the Mojang lookup through its feed
// reader): these keep their validators and their answers' shapes.

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/

const moduleField = withMessage(nonEmptyStringField, 'expected a module id')

const uuid = is((v): v is string => typeof v === 'string' && UUID.test(v), 'a uuid')

type Outcome = { ok: true; player?: RosterPlayer } | { ok: false; reason: string }

export const addPlayerFn = adminFn
  .validator(
    asValidator(
      withMessage(obj({ name: str, id: moduleField, op: flagField }), 'expected { id, name, op? }'),
    ),
  )
  .handler(async (): Promise<Outcome> => controllerOwned('players.add_player'))

export const removePlayerFn = adminFn
  .validator(asValidator(withMessage(obj({ uuid, id: moduleField }), 'expected { id, uuid }')))
  .handler(async (): Promise<Outcome> => controllerOwned('players.remove_player'))

export const setPlayerOpFn = adminFn
  .validator(
    asValidator(withMessage(obj({ uuid, op: bool, id: moduleField }), 'expected { id, uuid, op }')),
  )
  .handler(async (): Promise<Outcome> => controllerOwned('players.set_player_op'))
