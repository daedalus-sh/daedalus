import { useRouterState } from '@tanstack/react-router'
import { type ReactNode, useCallback, useMemo, useState } from 'react'
import type { Account } from '../../core/settings/types'
import { placeDots } from '../../lib/home'
import type { ModuleManifest } from '../../lib/modules/manifest'
import type { ThemeChoice } from '../../lib/theme'
import { ConnectionNotice } from '../connection'
import { ControllerBanner } from '../controller-banner'
import { EngineOverrideBanner } from '../engine-override-banner'
import { useVerdict } from '../home/reads'
import { PendingApplyBar } from '../pending-apply-bar'
import { isAlone, useOwn } from '../this-computer/own'
import { Bar } from './bar'
import { useOpen } from './open'
import { PhonePlaces, PhoneTop } from './phone'
import { Search } from './search'
import { Tips } from './tips'
import { useBar } from './use-bar'
import { useKeys } from './use-keys'

/**
 * The frame around every page: the bar at the left, the page as a sheet beside it, and on a phone the
 * places at the bottom. The window scrolls, so a phone's own gestures and the router's scroll memory
 * work as everywhere; the sheet's round corners are drawn over it.
 */
export function Shell({
  children,
  theme,
  account,
  modules,
  engineOverride,
}: {
  children: ReactNode
  theme: ThemeChoice
  account: Promise<Account | null>
  modules: ModuleManifest[]
  engineOverride: boolean
}) {
  const path = useRouterState({ select: (s) => s.location.href })
  const open = useOpen(modules)
  const alone = isAlone(useOwn())
  const { peek, toggle, close } = useBar(path)
  const { value: verdict } = useVerdict()
  const dots = useMemo(() => placeDots(verdict, modules), [verdict, modules])
  const [searching, setSearching] = useState(false)
  const search = useCallback(() => setSearching(true), [])
  useKeys({ open, modules, alone, peek, fold: toggle, unpeek: close, search: setSearching })
  const person = { account, theme }

  return (
    <>
      <Search
        open={searching}
        onOpenChange={setSearching}
        modules={modules}
        theme={theme}
        onFold={toggle}
      />
      <div
        aria-hidden="true"
        className="pointer-events-none fixed inset-y-0 right-0 left-(--sidebar-w) z-10 rounded-l-[14px] shadow-[0_0_0_1px_var(--border),0_0_0_20px_var(--sidebar)] max-rail:hidden"
      />
      <Bar
        open={open}
        modules={modules}
        dots={dots}
        {...person}
        peek={peek}
        alone={alone}
        onFold={toggle}
        onClose={close}
        onSearch={search}
      />
      {/* A side panel gets a column of its own where there is room, and lies over the page where not. */}
      <main className="relative ml-(--sidebar-w) min-h-dvh bg-background transition-[padding] duration-[180ms] ease-(--glide) motion-reduce:transition-none max-rail:ml-0 min-[77.5rem]:[body:has([data-side-panel])_&]:pr-[448px]">
        <div
          aria-hidden="true"
          className="fixed inset-x-0 top-0 z-20 hidden h-(--inset-top) bg-background/88 backdrop-blur-xl max-rail:block"
        />
        <PhoneTop open={open} alone={alone} {...person} onSearch={search} />
        <div className="pt-[calc(56px+var(--inset-top))] pr-[calc(56px+env(safe-area-inset-right))] pb-24 pl-14 max-[62.5rem]:px-8 max-rail:pt-[calc(16px+var(--inset-top))] max-rail:pr-[calc(20px+env(safe-area-inset-right))] max-rail:pb-[calc(112px+env(safe-area-inset-bottom))] max-rail:pl-[calc(20px+env(safe-area-inset-left))] max-rail:[[data-phone-bar]+&]:pt-3">
          <div className="@container/page relative mx-auto max-w-[1072px] min-[106.25rem]:max-w-[1320px]">
            <ConnectionNotice />
            <EngineOverrideBanner on={engineOverride} />
            <ControllerBanner />
            {children}
          </div>
        </div>
        <PendingApplyBar />
      </main>
      <Tips />
      {!alone && <PhonePlaces open={open} modules={modules} dots={dots} />}
    </>
  )
}
