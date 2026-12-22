import type { Account, OperatorAccount, ProfilePatch, ProfileRead } from '../core/settings/types'
import { asValidator, is, literal, obj, withMessage } from '../lib/contract/decode'
import { controllerOwned } from '../lib/controller-owned'
import { PICTURE_TYPES } from '../lib/profile-fields'
import { adminFn, readFn } from './fn'

// Behind the Profile page (agent/src/service/web/site/profile.rs).

// `satisfies` rather than a bare `as const`: a key here that ProfilePatch
// lacks is a compile error, not a validator that lets through a field
// updateProfile does not write. The other direction is not checked — a field
// added to ProfilePatch must be added here too, or a save refuses it.
const PATCH_KEYS = [
  'username',
  'firstName',
  'lastName',
  'displayName',
  'email',
] as const satisfies readonly (keyof ProfilePatch)[]

export const fetchProfile = readFn.handler(
  async (): Promise<ProfileRead> => controllerOwned('profile.profile'),
)

/** The rail's account button, on every page. */
export const fetchAccount = readFn.handler(
  async (): Promise<Account | null> => controllerOwned('profile.account'),
)

// Kept as a plain check rather than a decoder: the keys are open-ended, and
// each refusal names the key it refused.
export const saveProfileFn = adminFn
  .validator((data: unknown): ProfilePatch => {
    if (data === null || typeof data !== 'object') throw new Error('not a profile edit')
    const out: ProfilePatch = {}
    for (const [k, v] of Object.entries(data)) {
      if (!(PATCH_KEYS as readonly string[]).includes(k))
        throw new Error(`${k} is not a profile field`)
      if (typeof v !== 'string') throw new Error(`${k} must be text`)
      out[k as (typeof PATCH_KEYS)[number]] = v
    }
    return out
  })
  .handler(async (): Promise<ProfileRead> => controllerOwned('profile.save_profile'))

const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/

const pictureUpload = withMessage(
  obj({
    contentType: withMessage(literal(...PICTURE_TYPES), 'a PNG or JPEG is what Pocket ID accepts'),
    base64: withMessage(
      is((v: unknown): v is string => typeof v === 'string' && BASE64.test(v), 'base64'),
      'the picture did not arrive as base64',
    ),
  }),
  'not a picture',
)

export const uploadProfilePictureFn = adminFn
  .validator(asValidator(pictureUpload))
  .handler(async (): Promise<{ ok: true }> => controllerOwned('profile.upload_profile_picture'))

export const resetProfilePictureFn = adminFn.handler(
  async (): Promise<{ ok: true }> => controllerOwned('profile.reset_profile_picture'),
)

/** The Linux account the box runs as, for the Profile page's one card about this machine. */
export const fetchOperator = readFn.handler(
  async (): Promise<OperatorAccount> => controllerOwned('profile.operator'),
)
