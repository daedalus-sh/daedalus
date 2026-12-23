import { browser } from './browser.ts'
import { desktop } from './desktop.ts'
import { phone } from './phone.ts'
import type { Client } from './types.ts'

export const client: Client = desktop() ?? phone() ?? browser
