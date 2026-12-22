import { describe, expect, it } from 'vitest'
import { secretKeyError } from './secret-keys'

// The charset is the wall in front of `sops set`'s index argument on the host,
// so what is pinned here is what a NAME may be — not formatting taste. The
// same rule is written three times by design (browser, server function, host
// agent); these tests are the one place it is stated as a list of cases, and
// nix/stacks/daedalus/host/secret-set.sh's `case` must agree with them.

describe('secretKeyError', () => {
  it('accepts the names an environment variable actually has', () => {
    for (const key of ['INVITE_CODE', 'A', '_LEADING', 'X9', 'a_lower_one', '_']) {
      expect(secretKeyError(key)).toBeNull()
    }
  })

  it('refuses anything that is not one, naming the rule and never the value', () => {
    for (const key of [
      '9LEADING_DIGIT',
      'HAS-HYPHEN',
      'HAS SPACE',
      'HAS.DOT',
      'HAS/SLASH',
      'HAS"QUOTE',
      "HAS'QUOTE",
      'HAS]BRACKET',
      'HAS\nNEWLINE',
      'HAS$DOLLAR',
      'HAS\\BACKSLASH',
      'é',
    ]) {
      expect(secretKeyError(key), key).not.toBeNull()
    }
  })

  it('refuses an empty name, and anything that is not a string', () => {
    expect(secretKeyError('')).toBe('no variable name was given')
    expect(secretKeyError(undefined)).not.toBeNull()
    expect(secretKeyError(null)).not.toBeNull()
    expect(secretKeyError(42)).not.toBeNull()
    expect(secretKeyError({ toString: () => 'OK' })).not.toBeNull()
  })

  it('bounds the length, so a name cannot become a payload', () => {
    expect(secretKeyError('A'.repeat(64))).toBeNull()
    expect(secretKeyError('A'.repeat(65))).not.toBeNull()
  })

  it("refuses sops's own dotenv rows, which are metadata and not variables", () => {
    // Setting one of these would rewrite the file's MAC or its recipient list
    // rather than add a secret — and listing one would show the operator a
    // "variable" they can neither have set nor use.
    for (const key of ['sops_mac', 'sops_version', 'sops_age__list_0__map_enc']) {
      expect(secretKeyError(key), key).not.toBeNull()
    }
    // Only that exact prefix, and case-sensitively: SOPS_TOKEN is a name an
    // app may legitimately want.
    expect(secretKeyError('SOPS_TOKEN')).toBeNull()
  })
})
