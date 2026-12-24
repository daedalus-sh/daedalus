// Adding an app you made: its repository, then what it is called, who can open it and what it may use.
// The route (routes/apps.new.tsx) says what adding one means.

import { Link, useRouter } from '@tanstack/react-router'
import { useEffect, useState } from 'react'
import type { Repo } from '../../lib/apps/replies'
import { appNameError, fullHostname, hostnameError } from '../../lib/hostname'
import { goFresh } from '../../lib/known'
import { readiness } from '../../lib/readiness'
import { defaultImage } from '../../lib/site'
import { useSite } from '../../lib/site-context'
import type { NewAppStage } from '../../lib/stage'
import { createAppFn, fetchAppPreflight, type fetchNewAppOptions } from '../../server/registry'
import { Segmented } from '../controls'
import { PlaceHead } from '../place-head'
import { Toggle } from '../slider'
import { MONO } from '../tokens'
import { Alert, AlertDescription } from '../ui/alert'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Section } from '../viz'
import { CanItBeBuilt } from './readiness'
import { RepoPicker } from './repo-picker'
import { SettingRow } from './setting-row'
import { WizardField } from './wizard-field'

type Options = Awaited<ReturnType<typeof fetchNewAppOptions>>
type Preflight = Awaited<ReturnType<typeof fetchAppPreflight>>

export function Wizard({ options }: { options: Options }) {
  const [repo, setRepo] = useState<Repo | null>(null)
  const [search, setSearch] = useState('')
  return repo === null ? (
    <>
      <PlaceHead page="/catalog" sub="An app you made">
        Pick its repository on GitHub.
      </PlaceHead>
      {options.error !== null && (
        <Alert variant="warning" className="mb-5">
          <AlertDescription>
            <p className="m-0">
              The repositories could not be read: {options.error} The connection to GitHub is in{' '}
              <Link to="/settings" search={{ tab: 'accounts' }}>
                Settings, Accounts
              </Link>
              .
            </p>
          </AlertDescription>
        </Alert>
      )}
      <RepoPicker
        repos={options.repos}
        taken={options.taken}
        search={search}
        onSearch={setSearch}
        onPick={setRepo}
      />
    </>
  ) : (
    <>
      <PlaceHead page="/catalog" sub={`Add ${repo.name}`} />
      <Form key={repo.name} repo={repo} options={options} onOther={() => setRepo(null)} />
    </>
  )
}

const HELP: Record<NewAppStage, string> = {
  lab: 'Whoever is at home, or on your VPN',
  live: 'Anyone on the internet who has the address',
}

function Form({ repo, options, onOther }: { repo: Repo; options: Options; onOther: () => void }) {
  const site = useSite()
  const router = useRouter()
  // Its name is the repository's: its builds and its image are found by it.
  const { name } = repo
  const [description, setDescription] = useState(repo.description ?? '')
  const [postgres, setPostgres] = useState(false)
  const [objectStorage, setObjectStorage] = useState(false)
  const [litellm, setLitellm] = useState(false)
  const [prometheus, setPrometheus] = useState(false)
  const [image, setImage] = useState('')
  const [hostname, setHostname] = useState('')
  const [stage, setStage] = useState<NewAppStage>('lab')

  const [preflight, setPreflight] = useState<Preflight | null>(null)
  const [asking, setAsking] = useState(false)
  const [again, setAgain] = useState(0)
  const { run, busy, error } = useAction()
  // Added, but not linked to its repository (lib/apps/create.ts createAppLinked).
  const [unlinked, setUnlinked] = useState<string | null>(null)

  const nameErr = appNameError(name, options.taken, options.reservedLabels)
  const hostErr = hostnameError(site, fullHostname(site, hostname))
  const host = fullHostname(site, hostname) || `${name}.${site.baseDomain}`

  // biome-ignore lint/correctness/useExhaustiveDependencies: `again` asks once more.
  useEffect(() => {
    let live = true
    setAsking(true)
    // After a pause in the typing: each answer is read afresh from the registry and GitHub.
    const t = setTimeout(() => {
      fetchAppPreflight({ data: { name, image: image.trim() || null } })
        .then(
          (p) => live && setPreflight(p),
          () => undefined,
        )
        .finally(() => live && setAsking(false))
    }, 350)
    return () => {
      live = false
      clearTimeout(t)
    }
  }, [name, image, again])

  const add = () =>
    run(
      () =>
        createAppFn({
          data: {
            app: {
              name,
              stage,
              description: description.trim(),
              postgres,
              objectStorage,
              litellm,
              prometheus,
              image: image.trim() || null,
              hostname: fullHostname(site, hostname) || null,
            },
          },
        }),
      {
        invalidate: false,
        onDone: (r) =>
          r.link.ok
            ? goFresh(() =>
                router.navigate({
                  to: '/apps/$name',
                  params: { name },
                  search: { tab: 'overview' },
                }),
              )
            : setUnlinked(r.link.reason),
      },
    )

  const ready = nameErr === null && hostErr === null && !busy && !asking && unlinked === null
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        if (ready) add()
      }}
      className="grid grid-cols-[minmax(0,5fr)_minmax(0,4fr)] items-start gap-x-14 gap-y-11 pb-24 @max-[52rem]/page:grid-cols-1"
    >
      <div className="flex min-w-0 flex-col gap-11">
        <Section title="Name">
          <div>
            <SettingRow name="Name" help="The repository’s">
              <b className="font-semibold">{name}</b>
            </SettingRow>
            <WizardField
              label="Address"
              hint={`One name under ${site.baseDomain}`}
              value={hostname}
              placeholder={`${name}.${site.baseDomain}`}
              error={hostErr}
              onChange={setHostname}
            />
            <SettingRow name="Who can open it" help={HELP[stage]}>
              <Segmented
                value={stage}
                onChange={setStage}
                label="Who can open it"
                options={[
                  { value: 'lab', label: 'At home only' },
                  { value: 'live', label: 'Anyone' },
                ]}
              />
            </SettingRow>
            <WizardField
              label="What it is"
              hint="One line, under its name"
              value={description}
              onChange={setDescription}
            />
            <WizardField
              label="Image"
              hint="Empty is the one built here"
              value={image}
              placeholder={defaultImage(site, name)}
              onChange={setImage}
            />
          </div>
        </Section>
        <Section title="What it can use">
          <div>
            <Toggle
              checked={postgres}
              onChange={setPostgres}
              label="Database"
              hint="A database of its own, as DATABASE_URL"
            />
            <Toggle
              checked={objectStorage}
              onChange={setObjectStorage}
              label="Files"
              hint="Room for uploads, as S3_*"
            />
            <Toggle
              checked={litellm}
              onChange={setLitellm}
              label="AI"
              hint="The models of your home, at LITELLM_BASE_URL. The key is a secret you add"
            />
            <Toggle
              checked={prometheus}
              onChange={setPrometheus}
              label="Its own numbers"
              hint="Reads /metrics from it. Only when the app has that page"
            />
          </div>
          <p className="m-0 text-muted-foreground text-ui">
            All of it can be changed later. Passwords and keys go on its Secrets page once it is
            here; it signs people in with Pocket ID, and is asked for /api/healthz to see that it
            answers.
          </p>
        </Section>
      </div>
      <div className="flex min-w-0 flex-col gap-8">
        <CanItBeBuilt
          checks={
            preflight === null
              ? null
              : readiness({
                  imageState: preflight.imageState,
                  effectiveImage: preflight.effectiveImage,
                  repoBuild: preflight.repoBuild,
                })
          }
          name={name}
          wrong={nameErr}
          host={host}
          asking={asking}
          onAgain={() => setAgain((n) => n + 1)}
        />
        <section className="rounded-xl bg-raised p-5">
          <h2 className="m-0 font-semibold text-body">Then</h2>
          <p className="mt-0.5 mb-4 text-muted-foreground">
            It is built, a few minutes the first time. Then you apply once, and it opens. Each push
            to its main branch builds it again.
          </p>
          <p className="-mt-2 mb-4 text-muted-foreground text-ui">
            Its container is <span className={MONO}>app-{name}</span>
            {postgres && (
              <>
                , its database and the role that owns it are <span className={MONO}>{name}</span>
              </>
            )}
            .
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <Button type="submit" disabled={!ready}>
              {busy ? 'Adding…' : 'Add and build'}
            </Button>
            <Button type="button" variant="ghost" onClick={onOther} disabled={busy}>
              Another repository
            </Button>
          </div>
          {error !== null && (
            <p role="alert" className="mt-3 mb-0 text-danger-ink text-ui">
              {error}
            </p>
          )}
          {unlinked !== null && (
            <p role="alert" className="mt-3 mb-0 text-warning text-ui">
              {name} was added, but it cannot be built yet: {unlinked} Try “Build now” in{' '}
              <Link to="/apps/$name" params={{ name }} search={{ tab: 'deployments' }}>
                What changed
              </Link>
              .
            </p>
          )}
        </section>
      </div>
    </form>
  )
}
