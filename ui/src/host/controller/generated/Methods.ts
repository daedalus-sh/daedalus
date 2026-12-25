// Generated from agent/src (src/ts.rs). Do not edit: change the Rust type,
// then run agent/gate.sh gen.

import type { ActionOutcome } from './ActionOutcome'
import type { ActionQueryParams } from './ActionQueryParams'
import type { ApplyPreviewed } from './ApplyPreviewed'
import type { ApplyRan } from './ApplyRan'
import type { ApplyRunParams } from './ApplyRunParams'
import type { ClaudeRosterGet } from './ClaudeRosterGet'
import type { ClaudeSessionParams } from './ClaudeSessionParams'
import type { ClaudeSessionSent } from './ClaudeSessionSent'
import type { ClaudeStatus } from './ClaudeStatus'
import type { CommandOk } from './CommandOk'
import type { ControllerInfo } from './ControllerInfo'
import type { ControllerRotateParams } from './ControllerRotateParams'
import type { HomeTools } from './HomeTools'
import type { Inventory } from './Inventory'
import type { MachineRows } from './MachineRows'
import type { MachinesRowsAsk } from './MachinesRowsAsk'
import type { MachinesUnknownRuns } from './MachinesUnknownRuns'
import type { NodeClaudeOk } from './NodeClaudeOk'
import type { NodeClaudeRosterOk } from './NodeClaudeRosterOk'
import type { NodeClaudeSessionParams } from './NodeClaudeSessionParams'
import type { NodeCommandParams } from './NodeCommandParams'
import type { NodeDetail } from './NodeDetail'
import type { NodeGetParams } from './NodeGetParams'
import type { NodeIdParams } from './NodeIdParams'
import type { NodeProviderInstallParams } from './NodeProviderInstallParams'
import type { NodeProviderModelParams } from './NodeProviderModelParams'
import type { NodeProviderPowerParams } from './NodeProviderPowerParams'
import type { NodeProvidersOk } from './NodeProvidersOk'
import type { NodeRunnerStartParams } from './NodeRunnerStartParams'
import type { NodeRunnerStopParams } from './NodeRunnerStopParams'
import type { NodeRunnersOk } from './NodeRunnersOk'
import type { NodesFileWritten } from './NodesFileWritten'
import type { NodesList } from './NodesList'
import type { NodesWriteFileParams } from './NodesWriteFileParams'
import type { ProviderInstallSent } from './ProviderInstallSent'
import type { ProviderModelSent } from './ProviderModelSent'
import type { ProviderPowerSent } from './ProviderPowerSent'
import type { Queued } from './Queued'
import type { RootFollowOk } from './RootFollowOk'
import type { RootFollowParams } from './RootFollowParams'
import type { RootRunOk } from './RootRunOk'
import type { RootRunParams } from './RootRunParams'
import type { RunnerSent } from './RunnerSent'
import type { SantreeStatus } from './SantreeStatus'
import type { SessionQueued } from './SessionQueued'
import type { SetDesired } from './SetDesired'
import type { SetDesiredOk } from './SetDesiredOk'
import type { SystemInfo } from './SystemInfo'
import type { ToolCopyAsked } from './ToolCopyAsked'
import type { ToolCopyUpdate } from './ToolCopyUpdate'
import type { UpdatesListWriteParams } from './UpdatesListWriteParams'
import type { UpdatesListWritten } from './UpdatesListWritten'
import type { UpdatesQueue } from './UpdatesQueue'
import type { UpdatesQueueRunParams } from './UpdatesQueueRunParams'
import type { UpdatesQueueWriteParams } from './UpdatesQueueWriteParams'
import type { UpdatesQueueWritten } from './UpdatesQueueWritten'
import type { UpdatesRunList } from './UpdatesRunList'

/** Each method of the controller's API: its parameters (null: it takes none) and its answer. */
export type Methods = {
  'system.info': [null, SystemInfo]
  'claude.status': [null, ClaudeStatus]
  'claude.restart': [null, Queued]
  'claude.roster': [null, ClaudeRosterGet]
  'claude.session': [ClaudeSessionParams, SessionQueued]
  'actions.get': [ActionQueryParams, ActionOutcome | null]
  'nodes.list': [null, NodesList]
  'phones.list': [null, MachineRows]
  'nodes.get': [NodeGetParams, NodeDetail]
  'nodes.providers': [NodeIdParams, NodeProvidersOk]
  'nodes.claude': [NodeIdParams, NodeClaudeOk]
  'nodes.claude_roster': [NodeIdParams, NodeClaudeRosterOk]
  'nodes.claude_session': [NodeClaudeSessionParams, ClaudeSessionSent]
  'nodes.provider_model': [NodeProviderModelParams, ProviderModelSent]
  'nodes.provider_install': [NodeProviderInstallParams, ProviderInstallSent]
  'nodes.provider_power': [NodeProviderPowerParams, ProviderPowerSent]
  'nodes.runners': [NodeIdParams, NodeRunnersOk]
  'nodes.inventory': [NodeIdParams, Inventory]
  'nodes.runner_start': [NodeRunnerStartParams, RunnerSent]
  'nodes.runner_stop': [NodeRunnerStopParams, RunnerSent]
  'nodes.set_desired': [SetDesired, SetDesiredOk]
  'nodes.command': [NodeCommandParams, CommandOk]
  'controller.rotate': [ControllerRotateParams, ControllerInfo]
  'nodes.write_file': [NodesWriteFileParams, NodesFileWritten]
  'machines.unknown': [null, MachinesUnknownRuns]
  'machines.rows': [MachinesRowsAsk, MachineRows]
  'apply.preview': [null, ApplyPreviewed]
  'apply.run': [ApplyRunParams, ApplyRan]
  'updates.queue.read': [null, UpdatesQueue]
  'updates.queue.write': [UpdatesQueueWriteParams, UpdatesQueueWritten]
  'updates.queue.run': [UpdatesQueueRunParams, RootRunOk]
  'updates.runs': [null, UpdatesRunList]
  'updates.list.write': [UpdatesListWriteParams, UpdatesListWritten]
  'root.run': [RootRunParams, RootRunOk]
  'root.follow': [RootFollowParams, RootFollowOk]
  'santree.status': [null, SantreeStatus]
  'tools.list': [null, HomeTools]
  'tools.update_copy': [ToolCopyUpdate, ToolCopyAsked]
}
