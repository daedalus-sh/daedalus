import type { ReactNode } from 'react'
import { fetchBuilderTab } from '../../server/builds'
import { fetchImagesTab, fetchPackagesTab } from '../../server/registry'
import { BuilderView } from '../apps/builder'
import { NoRows } from '../home/rows'
import { type Live, live } from '../live'
import { PageStateSoon, ServerPage } from '../parts'
import { ImagesView, PackagesView } from '../registries'
import { MadeOf } from './made-of'

// What the server builds, and the two stores a build takes from and puts into.

const useBuilderTab = live(fetchBuilderTab, 30_000)
const useImages = live(fetchImagesTab, 60_000)
const usePackages = live(fetchPackagesTab, 60_000)

function Read<T>({ of, children }: { of: Live<T>; children: (d: T) => ReactNode }) {
  if (of.value !== null) return children(of.value)
  return (
    <>
      {!of.failed && <PageStateSoon />}
      <NoRows failed={of.failed} n={6} />
    </>
  )
}

export function Builds() {
  return (
    <ServerPage page="/server/builds">
      <MadeOf of="builds" />
      <Read of={useBuilderTab()}>{(d) => <BuilderView d={d} />}</Read>
    </ServerPage>
  )
}
export function Images() {
  return (
    <ServerPage page="/server/images">
      <Read of={useImages()}>{(d) => <ImagesView d={d} />}</Read>
    </ServerPage>
  )
}
export function Packages() {
  return (
    <ServerPage page="/server/packages">
      <Read of={usePackages()}>{(d) => <PackagesView d={d} />}</Read>
    </ServerPage>
  )
}
