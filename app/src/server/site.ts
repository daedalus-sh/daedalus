import type { SiteEdit, SiteField, SiteState } from '../core/site'
import { asValidator, bool, is, withMessage } from '../lib/contract/decode'
import { controllerOwned } from '../lib/controller-owned'
import { isRecord } from '../lib/is-record'
import type { Site } from '../lib/site'
import { adminFn, readFn } from './fn'

// Server functions behind Settings › Site: the directory's state against what
// this box would write, the commit switch, and the edits an Apply carries.
// The controller serves every one since 6.5.6 (agent/src/service/web/site.rs
// and site/, the draft in its store): these keep their validators and their
// answers' shapes for the browser's calls.

/** The box's identity, for the browser. */
export const fetchSite = readFn.handler(async (): Promise<Site> => controllerOwned('site.get'))

export const fetchSiteState = readFn.handler(
  async (): Promise<SiteState> => controllerOwned('site.site_state'),
)

/** Whether the host commits after every write. Staging is never optional. */
export const setSiteCommit = adminFn
  .validator(asValidator(withMessage(bool, 'expected a boolean')))
  .handler(async (): Promise<boolean> => controllerOwned('site.set_site_commit'))

/** Committed, desired and the difference — the editable tabs render from this. */
export const fetchSiteEdit = readFn.handler(
  async (): Promise<SiteEdit> => controllerOwned('site.site_edit'),
)

/**
 * Any plain object, passed through as it arrived: the patch is decoded as a
 * WHOLE document by the controller, not field by field here.
 */
const sitePatch = withMessage(
  is((v: unknown): v is Partial<Record<SiteField, unknown>> => isRecord(v), 'a patch object'),
  'expected a patch object',
)

/** Record an edit to the desired document. */
export const saveSiteEditFn = adminFn
  .validator(asValidator(sitePatch))
  .handler(async (): Promise<SiteEdit> => controllerOwned('site.save_site_edit'))

/** Whether the engine override is on in the COMMITTED site.json. */
export const fetchEngineOverride = readFn.handler(
  async (): Promise<boolean> => controllerOwned('site.engine_override'),
)
