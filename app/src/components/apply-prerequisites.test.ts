import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it, vi } from 'vitest'
import { ApplyPrerequisites, type Step } from './apply-prerequisites'

const guided: Step = {
  id: 'dns',
  target: 'Laptop · Home Wi-Fi',
  mode: 'guided',
  reason: 'Resolve the private service name.',
  current: 'Automatic DNS',
  desired: '192.0.2.5',
  impact: 'Affects lookups on this network.',
  undo: 'Restore automatic DNS.',
  instructions: ['Select the active network.', 'Enter the resolver address.'],
  settings: 'network',
}

function preview(steps: Step[], busy = false) {
  const onVerify = vi.fn()
  const html = renderToStaticMarkup(createElement(ApplyPrerequisites, { steps, busy, onVerify }))
  expect(onVerify).not.toHaveBeenCalled()
  return html
}

it('does not show a panel when the controller has no outstanding steps', () => {
  expect(preview([])).toBe('')
})

it('shows selectable values, the owning network, numbered guidance and only a check action', () => {
  const html = preview([guided])
  for (const value of [
    guided.target,
    guided.reason,
    guided.current,
    guided.desired,
    guided.impact,
    guided.undo,
  ]) {
    expect(html).toContain(value)
  }
  expect(html).toContain('select-all')
  expect(html).toContain('Network settings')
  expect(html).toMatch(
    /<ol[^>]*><li>Select the active network\.<\/li><li>Enter the resolver address\.<\/li><\/ol>/,
  )
  expect(html).toContain('aria-label="Verify on Laptop · Home Wi-Fi"')
  expect(html).toContain('type="button"')
  expect(html.match(/<button /g)).toHaveLength(1)
  expect(html).not.toContain('disabled=""')
  expect(preview([guided], true)).toContain('disabled=""')
})

it('explains automatic and approval steps without offering action or manual confirmation', () => {
  const html = preview([
    { ...guided, id: 'auto', mode: 'automatic' },
    { ...guided, id: 'allow', mode: 'approval' },
  ])
  expect(html).toContain('Automatic')
  expect(html).toContain('Requires approval')
  expect(html).toContain('If you decline')
  expect(html).not.toContain('<button')
  expect(html).not.toContain('<ol')
})

it('blocks the entire plan before directing anyone to make changes', () => {
  const html = preview([
    guided,
    { ...guided, id: 'blocked', mode: 'unsupported', instructions: ['Choose a different host.'] },
  ])
  expect(html).toContain('role="alert"')
  expect(html).toContain('Apply is blocked')
  expect(html).toContain('Choose a different host.')
  expect(html).not.toContain('Enter the resolver address.')
  expect(html).not.toContain('<button')
})

it('renders untrusted instructions as plain text and never opens a settings link', () => {
  const html = preview([
    { ...guided, instructions: ['<a href="https://example.invalid">open</a>'] },
  ])
  expect(html).toContain('&lt;a href=')
  expect(html).not.toMatch(/<a\b/)
})
