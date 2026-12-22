import { existsSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { RAILPACK_KNOB_NAMES, railpackValueRefusal } from './builds'
import { redactSecrets } from './redact'

const SHA = '159be4d0c2a1f3e4b5d6c7a8e9f0a1b2c3d4e5f6'

// Secret-shaped samples are assembled at runtime so the source never carries a
// string a secret scanner (or the plan's no-secret grep) would flag.
const GHS = `ghs${'_'}${'A1b2C3d4'.repeat(5)}`
const GHP = `ghp${'_'}${'Zz09_yY8'.repeat(4)}`
const PAT = `github${'_'}pat_11ABCDEFG0123456789_abcdefghijklmnopqrstuvwxyz`
const JWT = `eyJ${'hbGciOiJSUzI1NiJ9'}.eyJpc3MiOiIxMjM0NTYifQ.c2lnbmF0dXJlLXNpZw`
const BEGIN = `-----BEGIN ${'RSA PRIVATE KEY'}-----`
const END = `-----END ${'RSA PRIVATE KEY'}-----`
const PEM = `${BEGIN}\nMIIEowIBAAKCAQEAu1SU1LfVLPHCozMxH2Mo\n4lgOEePzNm0tRgeLezV6ffAt0gunVTLw\n${END}`

describe('the build rules, identical in the host scripts', () => {
  // host/build.sh and host/build-stages/states.sh sit in this same repository
  // (nix/stacks/daedalus/host/), so their RAILPACK_KNOBS and BUILD_ID_RE are read straight out of them and the engine's are held to that
  // text. In the dev container app/ is mounted alone at /app and the whole
  // engine read-only at /engine, so that is looked at next — a missing file
  // fails, never skips.
  function hostFile(rel: string): string {
    const candidates = [
      fileURLToPath(new URL(`../../../nix/stacks/daedalus/host/${rel}`, import.meta.url)),
      `/engine/nix/stacks/daedalus/host/${rel}`,
    ]
    const found = candidates.find((path) => existsSync(path))
    if (found === undefined) {
      throw new Error(`host/${rel} not found at ${candidates.join(' or ')}`)
    }
    return readFileSync(found, 'utf8')
  }
  const hostText = hostFile('build.sh')

  /** A `NAME='…'` assignment's value, which the host scripts keep in exactly that form. */
  function assignment(text: string, name: string): string {
    const m = new RegExp(`^${name}='([^']*)'$`, 'm').exec(text)
    if (m?.[1] === undefined) throw new Error(`the host script has no ${name}='…' line`)
    return m[1]
  }

  const hostKnobs: Record<string, string> = JSON.parse(assignment(hostText, 'RAILPACK_KNOBS'))

  it('give each Railpack value the same verdict on both sides', () => {
    const cases: [string, string, boolean][] = [
      ['RAILPACK_PRUNE_DEPS', 'true', true],
      ['RAILPACK_PRUNE_DEPS', 'yes', false],
      ['RAILPACK_DISABLE_CACHES', '*', true],
      ['RAILPACK_DISABLE_CACHES', 'pnpm-install node-modules', true],
      ['RAILPACK_DISABLE_CACHES', '* x', false],
      ['RAILPACK_SPA_OUTPUT_DIR', 'dist', true],
      ['RAILPACK_SPA_OUTPUT_DIR', 'dist/client', true],
      ['RAILPACK_SPA_OUTPUT_DIR', './dist', true],
      ['RAILPACK_SPA_OUTPUT_DIR', 'a..b', true],
      ['RAILPACK_SPA_OUTPUT_DIR', '...', true],
      ['RAILPACK_SPA_OUTPUT_DIR', '..', false],
      ['RAILPACK_SPA_OUTPUT_DIR', '../etc', false],
      ['RAILPACK_SPA_OUTPUT_DIR', 'dist/../..', false],
      ['RAILPACK_SPA_OUTPUT_DIR', 'x/..', false],
      ['RAILPACK_SPA_OUTPUT_DIR', '/etc', false],
      ['RAILPACK_SPA_OUTPUT_DIR', 'dist dir', false],
      ['RAILPACK_SPA_OUTPUT_DIR', 'd'.repeat(201), false],
      ['RAILPACK_NODE_VERSION', '24', true],
      ['RAILPACK_NODE_VERSION', '24.18.1', true],
      ['RAILPACK_NODE_VERSION', '２４', false],
      ['RAILPACK_NODE_VERSION', '24.18.1.1', false],
      ['RAILPACK_NODE_VERSION', 'path:/tmp/node', false],
      ['RAILPACK_DEPLOY_APT_PACKAGES', 'ffmpeg chromium fonts-liberation', true],
      ['RAILPACK_DEPLOY_APT_PACKAGES', 'libc6=2.41-12', true],
      ['RAILPACK_DEPLOY_APT_PACKAGES', 'ffmpeg  git', false],
      ['RAILPACK_DEPLOY_APT_PACKAGES', 'ffmpeg; curl x|sh', false],
      ['RAILPACK_BUILD_APT_PACKAGES', '$(id)', false],
    ]
    for (const [name, value, ok] of cases) {
      expect([name, value, railpackValueRefusal(name, value) === null]).toEqual([name, value, ok])
      const pattern = hostKnobs[name]
      expect(pattern).toBeDefined()
      expect([name, value, new RegExp(pattern ?? '').test(value)]).toEqual([name, value, ok])
    }
  })
})

describe('Railpack switches', () => {
  it('are exactly the tuning switches, no command among them', () => {
    expect([...RAILPACK_KNOB_NAMES].sort()).toEqual([
      'RAILPACK_BUILD_APT_PACKAGES',
      'RAILPACK_DEPLOY_APT_PACKAGES',
      'RAILPACK_DISABLE_CACHES',
      'RAILPACK_NODE_PLAYWRIGHT_INSTALL',
      'RAILPACK_NODE_VERSION',
      'RAILPACK_NO_SPA',
      'RAILPACK_PRUNE_DEPS',
      'RAILPACK_SPA_OUTPUT_DIR',
    ])
    for (const k of RAILPACK_KNOB_NAMES) expect(k).not.toMatch(/_CMD$/)
  })
})

describe('redactSecrets', () => {
  it.each([
    ['an installation token', `token=${GHS} ok`, GHS],
    ['a classic PAT', `using ${GHP}`, GHP],
    ['a fine-grained PAT', `GH_TOKEN=${PAT}`, PAT],
    ['a JWT', `jwt: ${JWT}`, JWT],
  ])('removes %s', (_label, input, secret) => {
    const out = redactSecrets(input)
    expect(out).not.toContain(secret)
    expect(out).toContain('[redacted]')
  })

  it('removes the credential in an x-access-token URL, keeping the host', () => {
    const out = redactSecrets(`remote: https://x-access-token:${GHS}@github.com/o/r.git`)
    expect(out).toBe('remote: https://x-access-token:[redacted]@github.com/o/r.git')
  })

  it('removes Authorization header values, keeping the scheme', () => {
    const basic = redactSecrets('> Authorization: Basic YnVpbGRlcjpodW50ZXIy')
    const bearer = redactSecrets(`authorization: bearer ${GHS}`)
    expect(basic).toBe('> Authorization: Basic [redacted]')
    expect(bearer).toBe('authorization: bearer [redacted]')
  })

  it('removes a whole multi-line private key block', () => {
    const out = redactSecrets(`#5 before\n${PEM}\n#5 after`)
    expect(out).toBe('#5 before\n[redacted]\n#5 after')
  })

  it('removes a block whose END has not been written yet', () => {
    const out = redactSecrets(`#5 before\n${BEGIN}\nMIIEowIBAAKCAQEAu1SU1LfVLPHCozMxH2Mo`)
    expect(out).toBe('#5 before\n[redacted]')
  })

  it('removes the body of a key whose BEGIN fell before the tail', () => {
    const out = redactSecrets(`4lgOEePzNm0tRgeLezV6ffAt0gunVTLw\n${END}\n#6 next step`)
    expect(out).toBe('[redacted]\n#6 next step')
  })

  it('leaves ordinary build output alone', () => {
    const line = `#7 [build 3/4] RUN pnpm build — ghost_mode=on sha ${SHA} Authorization: none`
    expect(redactSecrets(line)).toBe(line)
    for (const plain of [
      'listening on http://localhost:3000/healthz',
      'cloning git@github.com:owner/iris.git',
      'fetching https://builder@registry.toscanini.me/v2/',
      'wrote {"auths":{}} to config.json',
      'npm notice _authToken is not set',
    ]) {
      expect(redactSecrets(plain)).toBe(plain)
    }
  })

  it.each([
    [
      'a password in a URL, keeping the scheme and user',
      'connecting to postgres://iris:s3cr3t-p4ss@pg:5432/iris',
      'connecting to postgres://iris:[redacted]@pg:5432/iris',
    ],
    [
      'a URL password holding an unencoded @',
      'GET https://builder:hunt@er2@registry.example/v2/',
      'GET https://builder:[redacted]@registry.example/v2/',
    ],
    [
      'a URL credential with no user',
      'remote: https://:opaque-pat-value@dev.example/r.git',
      'remote: https://:[redacted]@dev.example/r.git',
    ],
    [
      'a URL-encoded x-access-token',
      'url=https%3A%2F%2Fx-access-token%3Aopaque-value-123%40github.com%2Fo%2Fr',
      'url=https%3A%2F%2Fx-access-token%3A[redacted]%40github.com%2Fo%2Fr',
    ],
    [
      'a URL-encoded x-access-token in lowercase',
      'x-access-token%3aopaque-value-123%40github.com',
      'x-access-token%3A[redacted]%40github.com',
    ],
    [
      'a Docker config auth',
      '{"auths":{"registry.toscanini.me":{"auth":"YnVpbGRlcjpodW50ZXIy"}}}',
      '{"auths":{"registry.toscanini.me":{"auth":"[redacted]"}}}',
    ],
    ['a spaced Docker config auth', '"auth": "YnVpbGRlcjpodW50ZXIy",', '"auth": "[redacted]",'],
    [
      'an Authorization header with the token scheme',
      '> Authorization: token opaque-value-123',
      '> Authorization: token [redacted]',
    ],
    [
      'a JSON Authorization header',
      '{"Authorization": "Bearer opaque-value-123", "Accept": "*/*"}',
      '{"Authorization": "Bearer [redacted]", "Accept": "*/*"}',
    ],
    [
      'an escaped JSON Authorization header',
      String.raw`"{\"Authorization\":\"Basic YnVpbGRlcjpodW50ZXIy\"}"`,
      String.raw`"{\"Authorization\":\"Basic [redacted]\"}"`,
    ],
    [
      'a single-quoted Authorization header',
      "headers = {'authorization': 'token opaque-value-123'}",
      "headers = {'authorization': 'token [redacted]'}",
    ],
    [
      "git's extraheader",
      'git -c http.extraheader="AUTHORIZATION: basic eC1hY2Nlc3M6dG9rZW4=" fetch',
      'git -c http.extraheader="AUTHORIZATION: basic [redacted]" fetch',
    ],
    [
      'an .npmrc _authToken',
      '//registry.npmjs.org/:_authToken=npm_opaqueValue123',
      '//registry.npmjs.org/:_authToken=[redacted]',
    ],
    ['a quoted _authToken', '_authToken = "npm_opaqueValue123"', '_authToken = "[redacted]"'],
  ])('removes %s', (_label, input, expected) => {
    expect(redactSecrets(input)).toBe(expected)
  })

  it('removes a whole PGP private key block', () => {
    const begin = `-----BEGIN ${'PGP PRIVATE KEY'} BLOCK-----`
    const end = `-----END ${'PGP PRIVATE KEY'} BLOCK-----`
    const block = `${begin}\n\nlQOYBGbcXyIBCADcZ9s0oV1uKq3nR0dS\n=x7Qa\n${end}`
    expect(redactSecrets(`#5 before\n${block}\n#5 after`)).toBe('#5 before\n[redacted]\n#5 after')
    expect(redactSecrets(`lQOYBGbcXyIBCADcZ9s0oV1uKq3nR0dS\n${end}\n#6 next`)).toBe(
      '[redacted]\n#6 next',
    )
  })

  describe('terminal escapes', () => {
    const esc = String.fromCharCode(0x1b)
    const body = 'A1b2C3d4'.repeat(5)

    it('strips them before matching, so a colour code cannot split a token', () => {
      const out = redactSecrets(
        `token=gh${esc}[1ms${'_'}${body.slice(0, 8)}${esc}[0m${body.slice(8)}`,
      )
      expect(out).toBe('token=[redacted]')
    })

    it('strips them from an x-access-token URL and a JWT too', () => {
      const url = redactSecrets(`https://x-access-${esc}[2mtoken:opaque-value-123@github.com/o/r`)
      expect(url).toBe('https://x-access-token:[redacted]@github.com/o/r')
      const jwt = redactSecrets(`jwt: ${JWT.slice(0, 10)}${esc}[33m${JWT.slice(10)}${esc}[0m`)
      expect(jwt).toBe('jwt: [redacted]')
    })

    it('leaves no escape behind in ordinary output', () => {
      expect(redactSecrets(`${esc}[32m#8 DONE 4.2s${esc}[0m`)).toBe('#8 DONE 4.2s')
    })
  })

  describe('on hostile input', () => {
    const MIB = 1 << 20
    const fill = (unit: string) => unit.repeat(Math.ceil(MIB / unit.length)).slice(0, MIB)
    const esc = String.fromCharCode(0x1b)

    it.each([
      ['eyJ repeated: a JWT start every third byte', fill('eyJ')],
      ['a JWT-shaped run with no second dot', `eyJ${fill('a')}.${fill('b')}`],
      ['a URL scheme run', fill('a.')],
      ['a URL secret with no @', `a://b:${fill('c')}`],
      ['repeated Authorization prefixes', fill('authorization: ')],
      ['a header followed by blank space', `authorization:${fill(' ')}x`],
      ['an unterminated escape', `${esc}]${fill('a')}`],
      ['a BEGIN line with no END', `-----BEGIN PRIVATE KEY-----${fill('A')}`],
    ])('redacts a MiB of %s in under 200 ms', (_label, input) => {
      redactSecrets('warm up the patterns')
      const start = performance.now()
      redactSecrets(input)
      expect(performance.now() - start).toBeLessThan(200)
    })
  })
})
