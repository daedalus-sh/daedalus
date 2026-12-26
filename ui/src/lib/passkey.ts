import { get, post, type Refused } from './browser-sign-in'
import { isRecord } from './is-record'

// A passkey: a key this computer or phone keeps, opened with a finger, a face or its own code. The
// browser makes and uses it; the home asks a question, checks the answer and keeps the open half
// (agent/people/src/passkey.rs). An answer works once, and counts wherever a password does.

/** Whether this browser takes passkeys at the address this page has. */
export const TAKES_PASSKEYS =
  typeof window !== 'undefined' &&
  window.isSecureContext &&
  'credentials' in navigator &&
  typeof window.PublicKeyCredential === 'function'

/** ES256 and EdDSA, which are what the home checks. */
const KINDS = [
  { type: 'public-key', alg: -7 },
  { type: 'public-key', alg: -8 },
] as const

/** The person closed the browser's window, or nothing answered it. */
const CLOSED: Refused = {
  ok: false,
  error: 'closed',
  reason: 'No passkey was used. Try again when you are ready.',
}
/** Not possible in this browser, at this address: a password is the way. */
const CANNOT: Refused = {
  ok: false,
  error: 'cannot',
  reason: 'This browser does not take a passkey here. Use a password.',
}

const text = (b: ArrayBuffer): string =>
  btoa(String.fromCharCode(...new Uint8Array(b)))
    .replaceAll('+', '-')
    .replaceAll('/', '_')
    .replaceAll('=', '')
const raw = (s: string): Uint8Array<ArrayBuffer> =>
  Uint8Array.from(atob(s.replaceAll('-', '+').replaceAll('_', '/')), (c) => c.charCodeAt(0))

const isRefused = (v: unknown): v is Refused => isRecord(v) && v.ok === false

/** The browser's own refusal, for a person. */
const why = (e: unknown): Refused =>
  e instanceof DOMException && ['SecurityError', 'NotSupportedError'].includes(e.name)
    ? CANNOT
    : e instanceof DOMException && e.name === 'InvalidStateError'
      ? { ok: false, error: 'known', reason: 'This passkey is yours already.' }
      : CLOSED

type Asked = { challenge: string; name: string }

async function start(code?: string): Promise<Asked | Refused> {
  if (!TAKES_PASSKEYS) return CANNOT
  const v = await post('passkey/start', code === undefined ? {} : { code })
  if (isRefused(v)) return v
  return isRecord(v) && typeof v.challenge === 'string' && typeof v.name === 'string'
    ? { challenge: v.challenge, name: v.name }
    : CLOSED
}

/** A new passkey for `person`. `known`: theirs already, not made twice. */
export async function makePasskey(
  person: string,
  { code, known = [] }: { code?: string; known?: readonly string[] } = {},
): Promise<string | Refused> {
  const asked = await start(code)
  if ('ok' in asked) return asked
  try {
    const made = await navigator.credentials.create({
      publicKey: {
        challenge: raw(asked.challenge),
        rp: { id: asked.name, name: document.title || asked.name },
        user: {
          id: crypto.getRandomValues(new Uint8Array(16)),
          name: person,
          displayName: person,
        },
        pubKeyCredParams: [...KINDS],
        excludeCredentials: known.map((id) => ({ type: 'public-key', id: raw(id) })),
        authenticatorSelection: { residentKey: 'required', userVerification: 'required' },
        attestation: 'none',
      },
    })
    if (!(made instanceof PublicKeyCredential)) return CLOSED
    const answer = made.response as AuthenticatorAttestationResponse
    const data = answer.getAuthenticatorData?.()
    if (data === undefined) return CANNOT
    return JSON.stringify({
      id: made.id,
      client: text(answer.clientDataJSON),
      data: text(data),
      signature: '',
    })
  } catch (e) {
    return why(e)
  }
}

/** Shows a passkey this person has; the browser asks which. */
export async function askPasskey(): Promise<string | Refused> {
  const asked = await start()
  if ('ok' in asked) return asked
  try {
    const used = await navigator.credentials.get({
      publicKey: {
        challenge: raw(asked.challenge),
        rpId: asked.name,
        userVerification: 'required',
      },
    })
    if (!(used instanceof PublicKeyCredential)) return CLOSED
    const answer = used.response as AuthenticatorAssertionResponse
    return JSON.stringify({
      id: used.id,
      client: text(answer.clientDataJSON),
      data: text(answer.authenticatorData),
      signature: text(answer.signature),
    })
  } catch (e) {
    return why(e)
  }
}

export type Passkey = { id: string; createdAt: number; usedAt: number | null }
export type WaysIn = { password: boolean; passkeys: Passkey[] }

/** How the person of this browser proves who they are. */
export async function waysIn(): Promise<WaysIn> {
  const v = await get('passkeys')
  if (!isRecord(v) || !Array.isArray(v.passkeys)) return { password: true, passkeys: [] }
  return {
    password: v.password !== false,
    passkeys: v.passkeys.flatMap((p): Passkey[] =>
      isRecord(p) && typeof p.id === 'string' && typeof p.createdAt === 'number'
        ? [
            {
              id: p.id,
              createdAt: p.createdAt,
              usedAt: typeof p.usedAt === 'number' ? p.usedAt : null,
            },
          ]
        : [],
    ),
  }
}

/** What stands for the password once, from a passkey. */
export async function passkeyWord(): Promise<string | Refused> {
  const passkey = await askPasskey()
  if (typeof passkey !== 'string') return passkey
  const v = await post('passkey/again', { passkey })
  if (isRefused(v)) return v
  return isRecord(v) && typeof v.word === 'string' ? v.word : CLOSED
}
