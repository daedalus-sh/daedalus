/** On the clipboard, the older way where the newer is refused. Rejects when neither took it. */
export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text)
  } catch {
    const held = document.activeElement
    const box = document.createElement('textarea')
    box.value = text
    box.readOnly = true
    box.className = 'fixed top-0 left-0 opacity-0'
    // Inside an open dialog: it takes the focus back from anything outside itself.
    ;(held?.closest('[role=dialog]') ?? document.body).append(box)
    box.select()
    const took = document.execCommand('copy')
    box.remove()
    if (held instanceof HTMLElement) held.focus()
    if (!took) throw new Error('This browser does not let the page copy. Select the text instead.')
  }
}
