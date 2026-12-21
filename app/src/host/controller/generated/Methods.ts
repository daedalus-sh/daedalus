// Generated from agent/src (src/ts.rs). Do not edit: change the Rust type,
// then run agent/gate.sh gen.

import type { ActionOutcome } from './ActionOutcome'
import type { ActionQueryParams } from './ActionQueryParams'
import type { ApplyCompare } from './ApplyCompare'
import type { ApplyComparison } from './ApplyComparison'
import type { ApplyDiscarded } from './ApplyDiscarded'
import type { ApplyPreviewed } from './ApplyPreviewed'
import type { ApplyRan } from './ApplyRan'
import type { ApplyRunParams } from './ApplyRunParams'
import type { ApplySiteDocument } from './ApplySiteDocument'
import type { ClaudeRosterGet } from './ClaudeRosterGet'
import type { ClaudeSessionParams } from './ClaudeSessionParams'
import type { ClaudeSessionSent } from './ClaudeSessionSent'
import type { ClaudeStatus } from './ClaudeStatus'
import type { CommandOk } from './CommandOk'
import type { ControllerInfo } from './ControllerInfo'
import type { ControllerRotateParams } from './ControllerRotateParams'
import type { DeviceDecision } from './DeviceDecision'
import type { EnrollmentDeviceParams } from './EnrollmentDeviceParams'
import type { EnrollmentPhoneParams } from './EnrollmentPhoneParams'
import type { GatewaySyncAsk } from './GatewaySyncAsk'
import type { GatewaySynced } from './GatewaySynced'
import type { HelloOk } from './HelloOk'
import type { HelloParams } from './HelloParams'
import type { MachineRows } from './MachineRows'
import type { MachinesRowsAsk } from './MachinesRowsAsk'
import type { MachinesUnknownRuns } from './MachinesUnknownRuns'
import type { MachinesWriteParams } from './MachinesWriteParams'
import type { MachinesWritten } from './MachinesWritten'
import type { ModuleCalled } from './ModuleCalled'
import type { ModulesCallParams } from './ModulesCallParams'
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
import type { PhoneDecision } from './PhoneDecision'
import type { ProviderInstallSent } from './ProviderInstallSent'
import type { ProviderModelSent } from './ProviderModelSent'
import type { ProviderPowerSent } from './ProviderPowerSent'
import type { Queued } from './Queued'
import type { RootFollowOk } from './RootFollowOk'
import type { RootFollowParams } from './RootFollowParams'
import type { RootRunOk } from './RootRunOk'
import type { RootRunParams } from './RootRunParams'
import type { RootRunsOk } from './RootRunsOk'
import type { RootRunsParams } from './RootRunsParams'
import type { RunnerSent } from './RunnerSent'
import type { SantreeStatus } from './SantreeStatus'
import type { SessionQueued } from './SessionQueued'
import type { SetDesired } from './SetDesired'
import type { SetDesiredOk } from './SetDesiredOk'
import type { SiteDraft } from './SiteDraft'
import type { SiteDraftHandedOff } from './SiteDraftHandedOff'
import type { SiteDraftHandoffParams } from './SiteDraftHandoffParams'
import type { SiteDraftWriteParams } from './SiteDraftWriteParams'
import type { SiteDraftWritten } from './SiteDraftWritten'
import type { Subscribed } from './Subscribed'
import type { SystemInfo } from './SystemInfo'
import type { TelemetryGet } from './TelemetryGet'
import type { ThemePreference } from './ThemePreference'
import type { UpdatesHandedOff } from './UpdatesHandedOff'
import type { UpdatesHandoffParams } from './UpdatesHandoffParams'
import type { UpdatesList } from './UpdatesList'
import type { UpdatesListParams } from './UpdatesListParams'
import type { UpdatesListWriteParams } from './UpdatesListWriteParams'
import type { UpdatesListWritten } from './UpdatesListWritten'
import type { UpdatesQueue } from './UpdatesQueue'
import type { UpdatesQueueRunParams } from './UpdatesQueueRunParams'
import type { UpdatesQueueWriteParams } from './UpdatesQueueWriteParams'
import type { UpdatesQueueWritten } from './UpdatesQueueWritten'
import type { UpdatesRunList } from './UpdatesRunList'
import type { UpdatesRunsParams } from './UpdatesRunsParams'

/** Each method of the controller's API: its parameters (null: it takes none) and its answer. */
export type Methods = {
  'hello': [HelloParams, HelloOk]
  'events.subscribe': [null, Subscribed]
  'system.info': [null, SystemInfo]
  'claude.status': [null, ClaudeStatus]
  'claude.restart': [null, Queued]
  'claude.roster': [null, ClaudeRosterGet]
  'claude.session': [ClaudeSessionParams, SessionQueued]
  'telemetry.get': [null, TelemetryGet]
  'actions.get': [ActionQueryParams, ActionOutcome | null]
  'nodes.list': [null, NodesList]
  'nodes.get': [NodeGetParams, NodeDetail]
  'nodes.providers': [NodeIdParams, NodeProvidersOk]
  'nodes.claude': [NodeIdParams, NodeClaudeOk]
  'nodes.claude_roster': [NodeIdParams, NodeClaudeRosterOk]
  'nodes.claude_session': [NodeClaudeSessionParams, ClaudeSessionSent]
  'nodes.provider_model': [NodeProviderModelParams, ProviderModelSent]
  'nodes.provider_install': [NodeProviderInstallParams, ProviderInstallSent]
  'nodes.provider_power': [NodeProviderPowerParams, ProviderPowerSent]
  'nodes.runners': [NodeIdParams, NodeRunnersOk]
  'nodes.runner_start': [NodeRunnerStartParams, RunnerSent]
  'nodes.runner_stop': [NodeRunnerStopParams, RunnerSent]
  'nodes.set_desired': [SetDesired, SetDesiredOk]
  'nodes.command': [NodeCommandParams, CommandOk]
  'controller.rotate': [ControllerRotateParams, ControllerInfo]
  'apply.compare': [ApplyCompare, ApplyComparison]
  'nodes.write_file': [NodesWriteFileParams, NodesFileWritten]
  'enrollment.device': [EnrollmentDeviceParams, DeviceDecision]
  'enrollment.phone': [EnrollmentPhoneParams, PhoneDecision]
  'machines.write': [MachinesWriteParams, MachinesWritten]
  'machines.unknown': [null, MachinesUnknownRuns]
  'machines.rows': [MachinesRowsAsk, MachineRows]
  'gateway.sync': [GatewaySyncAsk, GatewaySynced]
  'site.draft.read': [null, SiteDraft]
  'site.draft.write': [SiteDraftWriteParams, SiteDraftWritten]
  'site.draft.handoff': [SiteDraftHandoffParams, SiteDraftHandedOff]
  'preferences.theme': [null, ThemePreference]
  'apply.preview': [null, ApplyPreviewed]
  'apply.site': [null, ApplySiteDocument]
  'apply.run': [ApplyRunParams, ApplyRan]
  'apply.discard': [ApplyRunParams, ApplyDiscarded]
  'updates.queue.read': [null, UpdatesQueue]
  'updates.queue.write': [UpdatesQueueWriteParams, UpdatesQueueWritten]
  'updates.queue.run': [UpdatesQueueRunParams, RootRunOk]
  'updates.handoff': [UpdatesHandoffParams, UpdatesHandedOff]
  'updates.runs': [UpdatesRunsParams, UpdatesRunList]
  'updates.list.read': [UpdatesListParams, UpdatesList]
  'updates.list.write': [UpdatesListWriteParams, UpdatesListWritten]
  'root.run': [RootRunParams, RootRunOk]
  'root.follow': [RootFollowParams, RootFollowOk]
  'root.runs': [RootRunsParams, RootRunsOk]
  'santree.status': [null, SantreeStatus]
  'modules.call': [ModulesCallParams, ModuleCalled]
}
