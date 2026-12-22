// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  Site,
  SiteEdit,
  SiteEditFields,
  SiteState,
} from '../lib/operation-types'

export const fetchEngineOverride = operation<
  undefined,
  boolean
>('site.engine_override', 'R')

export const fetchSite = operation<
  undefined,
  Site
>('site.get', 'R')

export const saveSiteEditFn = operation<
  SiteEditFields,
  SiteEdit
>('site.save_site_edit', 'W')

export const setSiteCommit = operation<
  boolean,
  boolean
>('site.set_site_commit', 'W')

export const fetchSiteEdit = operation<
  undefined,
  SiteEdit
>('site.site_edit', 'R')

export const fetchSiteState = operation<
  undefined,
  SiteState
>('site.site_state', 'R')
