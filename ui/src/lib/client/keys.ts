const MAC = /Mac|iPhone|iPad/.test(navigator.platform)

/** What opens Search, as this keyboard has it. */
export const SEARCH_KEY = MAC ? '⌘K' : 'Ctrl K'
