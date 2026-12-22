export type Status = {
  live: boolean
  ended: boolean
  clock: number
  ops: number
  bytes: number
  holding: boolean
  lost: string | null
}
