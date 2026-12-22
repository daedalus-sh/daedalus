import { describe, expect, it } from 'vitest'
import {
  asValidator,
  DecodeError,
  decode,
  int,
  is,
  literal,
  nullable,
  obj,
  optional,
  str,
  withMessage,
} from './decode'

describe('combinators', () => {
  it('literal names its alternatives', () => {
    const stage = literal('off', 'lab', 'live')
    expect(decode(stage, 'lab')).toBe('lab')
    expect(() => decode(stage, 'prod')).toThrow('off | lab | live')
  })

  it('nullable and optional are different absences', () => {
    expect(decode(nullable(str), null)).toBeNull()
    expect(() => decode(nullable(str), undefined)).toThrow(DecodeError)
    expect(decode(optional(str, 'dflt'), undefined)).toBe('dflt')
    expect(() => decode(optional(str, 'dflt'), null)).toThrow(DecodeError)
  })
})

describe('hostile input', () => {
  it('obj reads own keys only', () => {
    const d = obj({ toString: optional(str, 'absent'), constructor: optional(str, 'absent') })
    const empty = decode(d, JSON.parse('{}'))
    expect(empty.toString).toBe('absent')
    expect(empty.constructor).toBe('absent')
    expect(decode(d, { toString: 'given' }).toString).toBe('given')
  })

  it('int refuses the numbers num rounds', () => {
    expect(decode(int, 123456)).toBe(123456)
    // 2^53 + 1 is not a double: `num` answered 9007199254740992 for it.
    expect(() => decode(int, Number.MAX_SAFE_INTEGER + 2)).toThrow('below 2^53')
    expect(() => decode(int, 1.5)).toThrow('below 2^53')
    expect(() => decode(int, Number.POSITIVE_INFINITY)).toThrow('below 2^53')
    expect(() => decode(int, Number.NaN)).toThrow('below 2^53')
    expect(() => decode(int, '3')).toThrow('expected a whole number, got string')
    // -0 round-trips through JSON as 0, so an id that keeps it fails Object.is
    // against the same id read back.
    expect(Object.is(decode(int, -0), 0)).toBe(true)
  })
})

describe('server-function inputs', () => {
  const isEven = (v: unknown): v is number => typeof v === 'number' && v % 2 === 0

  it('is reuses a type guard and names what it expected', () => {
    expect(decode(is(isEven, 'an even number'), 4)).toBe(4)
    expect(() => decode(obj({ n: is(isEven, 'an even number') }), { n: 3 })).toThrow(
      'n: expected an even number, got number',
    )
  })

  it('withMessage replaces a DecodeError with exactly its sentence', () => {
    const d = withMessage(obj({ id: str }), 'expected { id }')
    expect(decode(d, { id: 'x' })).toEqual({ id: 'x' })
    const thrown = (() => {
      try {
        decode(d, { id: 1 })
        return null
      } catch (e) {
        return e
      }
    })()
    expect(thrown).toBeInstanceOf(Error)
    expect(thrown).not.toBeInstanceOf(DecodeError)
    expect((thrown as Error).message).toBe('expected { id }')
  })

  it('withMessage lets an inner sentence through, so the field that failed speaks', () => {
    const d = withMessage(obj({ tab: withMessage(str, 'expected a tab') }), 'expected a form')
    expect(() => decode(d, null)).toThrow(/^expected a form$/)
    expect(() => decode(d, { tab: 1 })).toThrow(/^expected a tab$/)
  })

  it('asValidator decodes from the root', () => {
    const v = asValidator(obj({ id: str }))
    expect(v({ id: 'x', extra: 1 })).toEqual({ id: 'x' })
    expect(() => v({})).toThrow('id: expected a string, got undefined')
  })
})
