import { servedByController } from '../host/controller-served'
import { asValidator, obj, withMessage } from '../lib/contract/decode'
import { accessoryIdField, flagField, nodeIdField } from '../lib/contract/fields'
import { readFn } from './fn'

// The machine picker's list and a node's System page. Read-only, and served
// by the controller since wave 6.3.6 (./controller-served.ts).

/** Every approved node: what the pickers on System and Claude offer beside this box. */
export const fetchMachineNodesFn = readFn.handler(
  async (): Promise<import('../lib/repo/nodes').NodeRow[]> =>
    servedByController('machines.machine_nodes'),
)

export const fetchNodeSystemFn = readFn
  .validator(
    asValidator(
      withMessage(
        obj({
          id: nodeIdField,
          board: flagField,
          browsers: flagField,
          macos: flagField,
          ios: flagField,
        }),
        'expected a node id',
      ),
    ),
  )
  .handler(
    async (): Promise<
      Awaited<ReturnType<typeof import('../lib/dashboard/node-system').loadNodeSystem>>
    > => servedByController('machine.report'),
  )

/** A phone's watch as the System page draws it. */
export const fetchAccessorySystemFn = readFn
  .validator(
    asValidator(
      withMessage(obj({ id: accessoryIdField, releases: flagField }), 'expected a watch id'),
    ),
  )
  .handler(
    async (): Promise<
      Awaited<ReturnType<typeof import('../lib/dashboard/accessory-system').loadAccessorySystem>>
    > => servedByController('machines.accessory_system'),
  )

/** The strip above the box's own System tabs: its release, kernel and board. */
export const fetchBoxHeadFn = readFn.handler(
  async (): Promise<Awaited<ReturnType<typeof import('../lib/dashboard/box-head').loadBoxHead>>> =>
    servedByController('machines.box_head'),
)
