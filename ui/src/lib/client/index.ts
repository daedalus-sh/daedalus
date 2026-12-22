import { browser } from './browser.ts'
import { desktop } from './desktop.ts'
import type { Client } from './types.ts'

export const client: Client = desktop() ?? browser
