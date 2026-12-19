import type { MediaData } from '../../data'

// What the Wanted pages share: their slice of the payload.

export type Wanted = Extract<MediaData, { tab: 'wanted' }>
