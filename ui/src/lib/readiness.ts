// What a new app's repository says of itself before it is added. Nothing here prevents adding it: its
// first build is where it is found out.

/** `unknown` is an honest answer, not a failure: an image kept elsewhere cannot be seen from here. */
export type CheckState = 'ok' | 'warn' | 'unknown'
export type Check = { id: string; label: string; state: CheckState; detail: string }

export type ImageState = 'present' | 'missing' | 'unverifiable'
/** How the repository wants to be built, as GitHub answers; `unknown` when it does not. */
export type RepoBuild = 'railpack' | 'dockerfile' | 'none' | 'unknown'

const BUILD: Record<RepoBuild, Omit<Check, 'id'>> = {
  railpack: { label: 'It says how to build it', state: 'ok', detail: 'In its railpack.json' },
  dockerfile: { label: 'It says how to build it', state: 'ok', detail: 'In its Dockerfile' },
  none: {
    label: 'It does not say how to build it',
    state: 'warn',
    detail:
      'There is no railpack.json and no Dockerfile. Most apps need one: a start command, and the versions it is built with. You can still add it and see.',
  },
  unknown: {
    label: 'How it is built is not known',
    state: 'unknown',
    detail: 'GitHub did not answer',
  },
}

const IMAGE: Record<ImageState, (image: string) => Omit<Check, 'id'>> = {
  present: (image) => ({ label: 'It was built before', state: 'ok', detail: image }),
  missing: (image) => ({ label: 'Not built yet', state: 'ok', detail: `It will be ${image}` }),
  unverifiable: (image) => ({
    label: 'Its image is kept elsewhere',
    state: 'unknown',
    detail: `${image} cannot be seen from here`,
  }),
}

export const readiness = (input: {
  imageState: ImageState
  effectiveImage: string
  repoBuild: RepoBuild
}): Check[] => [
  { id: 'build-config', ...BUILD[input.repoBuild] },
  { id: 'image', ...IMAGE[input.imageState](input.effectiveImage) },
]
