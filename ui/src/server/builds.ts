// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  BuildCommit,
  BuildNowResult,
  BuildPageApp,
  BuildSettingsPatch,
  BuildSettingsResult,
  BuildSummary,
  BuildView,
  BuilderData,
  CancelBuildResult,
  LiveBuild,
  RetryReportResult,
} from '../lib/operation-types'

export const cancelBuildFn = operation<
  { id: string; app: string },
  CancelBuildResult
>('build.cancel', 'W')

export const buildNowFn = operation<
  { app: string },
  BuildNowResult
>('build.now', 'W')

export const fetchBuildApp = operation<
  { app: string },
  BuildPageApp | null
>('builds.build_app', 'R')

export const fetchBuildCommit = operation<
  { app: string; sha: string },
  BuildCommit | null
>('builds.build_commit', 'R')

export const fetchBuilderNow = operation<
  undefined,
  LiveBuild[]
>('builds.builder_now', 'R')

export const fetchBuilderTab = operation<
  undefined,
  BuilderData
>('builds.builder_tab', 'R')

export const fetchBuild = operation<
  { id: string; app: string },
  BuildView | null
>('builds.get', 'R')

export const fetchBuilds = operation<
  { app: string; limit?: number },
  BuildSummary[] | null
>('builds.list', 'R')

export const retryReportFn = operation<
  { id: string; app: string },
  RetryReportResult
>('builds.retry_report', 'W')

export const setBuildSettingsFn = operation<
  { app: string } & BuildSettingsPatch,
  BuildSettingsResult
>('builds.set_build_settings', 'W')
