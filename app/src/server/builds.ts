import type { BuilderData, BuildNowResult, CancelBuildResult } from '../lib/apps/replies'
import type { BuildCommit, BuildSummary, BuildView, LiveBuild } from '../lib/build-display'
import { type BuildSettingsPatch, validateBuildSettings } from '../lib/build-settings'
import { BUILD_SHA_RE } from '../lib/builds'
import { asValidator, is, obj, str, withMessage } from '../lib/contract/decode'
import { appNameField, pageSizeField } from '../lib/contract/fields'
import { controllerOwned } from '../lib/controller-owned'
import type { Result } from '../lib/result'
import { adminFn, readFn } from './fn'

// Server functions behind the build UI: the builds board, the build page, the
// Build now, Cancel and Retry report buttons and an app's build settings.
// Since 6.8.6 the controller serves every one (agent/src/service/web/deploy);
// what stays here is each request's shape, its gate and its reply type
// (lib/controller-owned.ts says why). The request decoders are client-safe and
// imported statically on purpose: what a request has to prove should be
// legible from the top of the file.

/** `{ app }`: an app named by the page asking. */
const appRequest = withMessage(obj({ app: appNameField }), 'expected an app name')

/** `{ app, id }`: a build, named under the app whose page is asking. */
const buildRequest = withMessage(
  obj({ id: withMessage(str, 'expected a build id'), app: appNameField }),
  'expected a build',
)

/** The recent builds of one app, newest first; null when there is no such app. */
export const fetchBuilds = readFn
  // `limit` is clamped rather than refused: it is a page size, and the only
  // wrong answer is one that lets a request ask for the whole table.
  .validator(
    asValidator(
      withMessage(obj({ app: appNameField, limit: pageSizeField(50, 10) }), 'expected an app name'),
    ),
  )
  .handler(async (): Promise<BuildSummary[] | null> => controllerOwned('builds.list'))

/** Apps › Builder, the whole tab: fetched only while it is the open one. */
export const fetchBuilderTab = readFn.handler(
  async (): Promise<BuilderData> => controllerOwned('builds.builder_tab'),
)

/** Apps › Builder's "Now" board: every queued and running build, re-read while one is open. */
export const fetchBuilderNow = readFn.handler(
  async (): Promise<LiveBuild[]> => controllerOwned('builds.builder_now'),
)

export type BuildPageApp = {
  name: string
  stage: string
  effectiveHostname: string
  /** The facts the app rail needs to decide its conditional sections. */
  postgres: boolean
  egressContainer: string | null
  buildOnBox: boolean
}

/** The app around a build page: one row, for the rail and the Build again button. */
export const fetchBuildApp = readFn
  .validator(asValidator(appRequest))
  .handler(async (): Promise<BuildPageApp | null> => controllerOwned('builds.build_app'))

/**
 * One build as its page shows it: the row, its detection decoded, the cached
 * warnings, the log's last 64 KB, what became of the image, and a failed
 * GitHub report while there is one. Null for an unknown id, and for another
 * app's build under this app's URL.
 */
export const fetchBuild = readFn
  .validator(asValidator(buildRequest))
  .handler(async (): Promise<BuildView | null> => controllerOwned('builds.get'))

/** The author and message of a build's commit, asked of GitHub; null when GitHub cannot say. */
export const fetchBuildCommit = readFn
  .validator(
    asValidator(
      withMessage(
        obj({
          app: appNameField,
          sha: withMessage(
            is((v: unknown): v is string => typeof v === 'string' && BUILD_SHA_RE.test(v), 'a sha'),
            'expected a commit sha',
          ),
        }),
        'expected an app name',
      ),
    ),
  )
  .handler(async (): Promise<BuildCommit | null> => controllerOwned('builds.build_commit'))

/** What Build now and Cancel answer. */
export type { BuildNowResult, CancelBuildResult }

/** Build now, under the identity the admin gate admitted. */
export const buildNowFn = adminFn
  .validator(asValidator(appRequest))
  .handler(async (): Promise<BuildNowResult> => controllerOwned('build.now'))

/** Cancel a queued or running build. */
export const cancelBuildFn = adminFn
  .validator(asValidator(buildRequest))
  .handler(async (): Promise<CancelBuildResult> => controllerOwned('build.cancel'))

export type RetryReportResult = Result<null>

/**
 * Retry report: forget a build's failed GitHub report and post it now. Not ok
 * when GitHub refuses again, with what it said.
 */
export const retryReportFn = adminFn
  .validator(asValidator(buildRequest))
  .handler(async (): Promise<RetryReportResult> => controllerOwned('builds.retry_report'))

export type BuildSettingsResult = Result<null>

/**
 * Apps › <name> › Settings › Builds. The fields are engine-only, so a save
 * here never reaches the Apply bar or a rebuild.
 */
export const setBuildSettingsFn = adminFn
  .validator(
    (input: { app: string } & BuildSettingsPatch): { app: string; patch: BuildSettingsPatch } =>
      validateBuildSettings(input),
  )
  .handler(async (): Promise<BuildSettingsResult> => controllerOwned('builds.set_build_settings'))
