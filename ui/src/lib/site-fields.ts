import type { SiteField } from '../core/site'
import type { SiteDocument } from '../core/site/file'
import type { ReservedLabels } from './hostname'

// The client half of editing site.json: reading a dotted field out of the
// document, and the light, local validators the inputs run before a save.
//
// The server is the real validator — it decodes the whole document and
// refuses a bad type — so what is checked here is only what turns a red
// input box into the difference between "fix the typo" and "failed rebuild":
// an address that is not an address, a hostname that is not hostname-shaped,
// a lease dnsmasq would reject at startup. Nothing here reaches for node.

export function getSiteField(doc: SiteDocument, field: SiteField): unknown {
  return field.split('.').reduce<unknown>((o, k) => (o as Record<string, unknown>)[k], doc)
}

const OCTET = /^(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)$/

/** A dotted quad. */
export function ipv4Error(value: string): string | null {
  const v = value.trim()
  if (v === '') return 'Put an address here.'
  const parts = v.split('.')
  if (parts.length !== 4 || !parts.every((p) => OCTET.test(p))) {
    return 'That is not an address: four numbers from 0 to 255, with dots between.'
  }
  return null
}

/** One label: letters, digits, inner hyphens. */
const LABEL = /^[a-z0-9]([a-z0-9-]*[a-z0-9])?$/i

/** Hostname-shaped: labels joined by dots, 253 characters at most. */
export function hostnameShapeError(value: string): string | null {
  const v = value.trim()
  if (v === '') return 'Put a name here.'
  if (v.length > 253) return 'That is too long.'
  if (!v.split('.').every((l) => l.length > 0 && l.length <= 63 && LABEL.test(l))) {
    return 'Only letters, digits and hyphens, with dots between the parts.'
  }
  return null
}

/**
 * The control plane's name: the one label in front of the domain. Lower-case,
 * because that is what the build asserts for every published hostname, and
 * never one of the reserved labels — the same list an app's hostname is held
 * to (`reserved`, lib/hostname.ts), since the control plane is published
 * exactly like one.
 */
export function controlPlaneLabelError(
  value: string,
  reserved: ReservedLabels = {},
): string | null {
  const v = value.trim()
  if (v === '') return 'Put a name here.'
  if (v.length > 63) return '63 letters at most.'
  if (!/^[a-z0-9]([a-z0-9-]*[a-z0-9])?$/.test(v)) {
    return 'Only lowercase letters, digits and hyphens between them.'
  }
  const why = Object.hasOwn(reserved, v) ? reserved[v] : undefined
  if (why) return `${v} ${why} Pick another name.`
  return null
}

/** dnsmasq's lease syntax: a number with an optional unit, or `infinite`. */
export function leaseTimeError(value: string): string | null {
  const v = value.trim()
  if (v === '') return 'Put a time here.'
  if (!/^\d+[smhdw]?$/.test(v) && v !== 'infinite') {
    return 'A number and s, m, h, d or w after it, as in 24h. Or infinite.'
  }
  return null
}

/** A Linux interface name: 1–15 characters, no whitespace or slash. */
export function interfaceError(value: string): string | null {
  const v = value.trim()
  if (v === '') return null // null in the document: "let the kernel pick"
  if (v.length > 15 || /[\s/]/.test(v))
    return 'That is not the name of a network card: 15 letters at most, no spaces.'
  return null
}

/** An address, loosely: something@something. */
export function mailAddressError(value: string): string | null {
  const v = value.trim()
  if (v === '') return 'Put an address here.'
  const at = v.indexOf('@')
  if (at < 1 || at === v.length - 1 || /\s/.test(v)) return 'That is not a mail address.'
  return null
}

/** Pi-hole upstreams: an IPv4 or IPv6 address, each optionally `#port`. */
export function upstreamsError(list: readonly string[]): string | null {
  if (list.length === 0) return 'Keep at least one, or no name can be looked up.'
  for (const raw of list) {
    const [addr, port, ...rest] = raw.split('#')
    if (rest.length > 0 || addr === undefined || addr === '') return `${raw} is not an address.`
    if (port !== undefined && !/^\d{1,5}$/.test(port))
      return `${raw}: what is after # has to be a number.`
    const v6 = addr.includes(':') && /^[0-9a-f:.]+$/i.test(addr)
    if (!v6 && ipv4Error(addr) !== null) return `${raw} is not an address.`
  }
  return null
}

/** The textarea's lines as the document's list: trimmed, blanks dropped. */
export function parseUpstreams(text: string): string[] {
  return text
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l !== '')
}

/** Why a value cannot be the nightly restart's time, or null. Blank means there is none. */
export function dailyResetError(value: string): string | null {
  const v = value.trim()
  return v === '' || /^([01]?\d|2[0-3]):[0-5]\d$/.test(v) ? null : 'A time like 04:00.'
}
