import type { GithubAppState } from '../../core/settings/types'
import type { GithubAppKind } from '../../lib/github-app'
import type { Tone } from '../../lib/tone'

// The words that differ between the box's two GitHub Apps. Everything else on
// their cards is shared (./github-app.tsx, ./github-app-steps.tsx).

type AppCopy = {
  title: string
  description: string
  /** The first sentences of the create form: what this App is for. */
  create: (owner: string) => string
  createButton: string
  /** The chip beside the title. The runners App never reaches the installed states. */
  state: Record<GithubAppState, { tone: Tone; label: string }>
  notice: {
    created: { title: string; body: string }
    installed: { title: string; body: string }
    pendingTitle: string
    failedTitle: string
    /** The callback code `already-created`, which names the App. */
    alreadyCreated: string
  }
}

export const APP_COPY: Record<GithubAppKind, AppCopy> = {
  builds: {
    title: 'GitHub App',
    description: 'The box’s own App, which is how it talks to GitHub once created and installed.',
    create: (owner) => `The box registers an App of its own under ${owner}.`,
    createButton: 'Create GitHub App…',
    state: {
      none: { tone: 'muted', label: 'not created' },
      created: { tone: 'warn', label: 'not installed' },
      installed: { tone: 'ok', label: 'installed' },
      'installed-elsewhere': { tone: 'warn', label: 'installed elsewhere' },
      'pending-apply': { tone: 'warn', label: 'waiting for Apply' },
    },
    notice: {
      created: {
        title: 'GitHub App created',
        body: 'Its private key and secrets are encrypted and the Apply has started. Install the App once the rebuild finishes.',
      },
      installed: {
        title: 'Installed on GitHub',
        body: 'The box is fetching access now; this can take a minute.',
      },
      pendingTitle: 'GitHub App created, but not applied',
      failedTitle: 'The GitHub App was not set up',
      alreadyCreated:
        'This box already has a GitHub App, and this creation was not started as a replacement.',
    },
  },
  runners: {
    title: 'Runners App',
    description:
      'A second App, which registers self-hosted Actions runners on the repositories you install it on.',
    create: (owner) =>
      `The box registers a second App under ${owner}. It registers self-hosted Actions runners on the repositories you install it on. It can change those repositories’ settings, so install it only where you want your machines to run jobs.`,
    createButton: 'Create Runners App…',
    state: {
      none: { tone: 'muted', label: 'not created' },
      created: { tone: 'ok', label: 'created' },
      installed: { tone: 'ok', label: 'created' },
      'installed-elsewhere': { tone: 'ok', label: 'created' },
      'pending-apply': { tone: 'warn', label: 'waiting for Apply' },
    },
    notice: {
      created: {
        title: 'Runners App created',
        body: 'Its private key and secrets are encrypted and the Apply has started. Once the rebuild finishes, install the App only on the repositories whose jobs may run on your machines.',
      },
      installed: {
        title: 'Runners App installed',
        body: 'The box can now register runners on the repositories you picked.',
      },
      pendingTitle: 'Runners App created, but not applied',
      failedTitle: 'The Runners App was not set up',
      alreadyCreated:
        'This box already has a Runners App, and this creation was not started as a replacement.',
    },
  },
}

/** Under the runners App's install button: its install list is the opt-in. */
export const RUNNERS_INSTALL_NOTE =
  'Install it only on the repositories whose jobs may run on your machines. It can change those repositories’ settings. The list on GitHub is the opt-in, and this page cannot see it.'
