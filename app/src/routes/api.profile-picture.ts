import { createFileRoute } from '@tanstack/react-router'
import { makeCtx } from '../core/ctx'
import { profilePicture } from '../core/settings/profile'

// The signed-in person’s Pocket ID picture, for the Profile page and the rail.
//
// Proxied rather than an <img> pointed at the IdP: the account is resolved from
// the request, never the page (core/settings/profile.ts), so the page never needs to
// know or send a user id, and a picture that was just replaced is revalidated
// here instead of served from what the browser kept of Pocket ID's origin.
export const Route = createFileRoute('/api/profile-picture')({
  server: {
    handlers: {
      GET: async () => {
        // No account is bound to the controller's person (server/profile.ts
        // `who`), so this answers 404 until Profile moves to the controller.
        const picture = await profilePicture(await makeCtx(), { sub: null })
        // A plain 404, not the router's not-found: this answers an <img>.
        if (picture === null) return new Response(null, { status: 404 })
        return new Response(new Uint8Array(picture.bytes), {
          headers: {
            'content-type': picture.contentType,
            // A change through daedalus is a new `?v=` on the URL, so a short
            // cache only delays an edit made in Pocket ID's own UI.
            'cache-control': 'private, max-age=300',
            'x-content-type-options': 'nosniff',
          },
        })
      },
    },
  },
})
