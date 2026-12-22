// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  Account,
  OperatorAccount,
  Profile,
  ProfileRead,
} from '../lib/operation-types'

export const fetchAccount = operation<
  undefined,
  Account | null
>('profile.account', 'R')

export const fetchOperator = operation<
  undefined,
  OperatorAccount
>('profile.operator', 'R')

export const fetchProfile = operation<
  undefined,
  ProfileRead
>('profile.profile', 'R')

export const resetProfilePictureFn = operation<
  undefined,
  { ok: true }
>('profile.reset_profile_picture', 'W')

export const saveProfileFn = operation<
  Partial<Pick<Profile, 'displayName' | 'username' | 'firstName' | 'lastName' | 'email'>>,
  ProfileRead
>('profile.save_profile', 'W')

export const uploadProfilePictureFn = operation<
  { contentType: 'image/png' | 'image/jpeg'; base64: string },
  { ok: true }
>('profile.upload_profile_picture', 'W')
