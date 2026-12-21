import { createFileRoute } from '@tanstack/react-router'
import { onControllerSocket } from '../core/bridge'

// The controller's one read of the preferences it took over (wave 6.5.6,
// agent controller/api/apply/carry.rs): the commit switch and the theme as
// this app's `settings` rows hold them, `null` for a row there is not or
// that does not read. Only on the controller's socket, GET, no query; the
// controller asks until it has carried them once, then never again. Nothing
// is written here.
export const Route = createFileRoute('/api/controller/preferences')({
  server: {
    handlers: {
      GET: async ({ request }) => {
        if (!onControllerSocket() || new URL(request.url).search !== '') {
          return new Response(null, { status: 404 })
        }
        const { readSetting, SETTING_KEYS } = await import('../lib/repo/settings')
        const { isThemeChoice } = await import('../lib/theme')
        const [theme, siteCommit] = await Promise.all([
          readSetting(SETTING_KEYS.theme, isThemeChoice),
          readSetting(SETTING_KEYS.siteCommit, (v): v is boolean => typeof v === 'boolean'),
        ])
        return Response.json(
          { version: 1, theme: theme ?? null, siteCommit: siteCommit ?? null },
          { headers: { 'cache-control': 'no-store' } },
        )
      },
    },
  },
})
