import { createRootRoute, HeadContent, Scripts, useRouterState } from "@tanstack/react-router";
import { Footer } from "~/components/footer";
import { Nav } from "~/components/nav";
import { NotFound } from "~/components/not-found";

// Imported as ?url and declared as a <link> below — a bare CSS import is
// injected by JS after the client bundle evaluates, so the SSR document
// would arrive unstyled and repaint.
import stylesCss from "../styles.css?url";
import { SITE_URL } from "~/names";

const OG_ALT = "Your next computer is all of them. Small pixel birds stand on a dotted hill under an orange sun.";

// Only tags that are byte-identical on EVERY page belong here. Anything a
// page OWNS — title, description, canonical, and the og/twitter pair that
// carries them — is built by `pageHead` in the route itself. Declared here,
// they were inherited: /docs shipped a canonical pointing at `/` and previewed
// with the landing page's headline. See src/site-head.ts.
export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: "utf-8" },
      { name: "viewport", content: "width=device-width, initial-scale=1" },
      { name: "theme-color", content: "#fafaf9", media: "(prefers-color-scheme:light)" },
      { name: "theme-color", content: "#121212", media: "(prefers-color-scheme:dark)" },
      { property: "og:type", content: "website" },
      { property: "og:site_name", content: "daedalus" },
      { property: "og:image", content: `${SITE_URL}/og.png` },
      // the card's real size and type, so a crawler lays the preview out without fetching the file first
      { property: "og:image:width", content: "1200" },
      { property: "og:image:height", content: "630" },
      { property: "og:image:type", content: "image/png" },
      { property: "og:image:alt", content: OG_ALT },
      { name: "twitter:card", content: "summary_large_image" },
      { name: "twitter:image", content: `${SITE_URL}/og.png` },
      { name: "twitter:image:alt", content: OG_ALT },
    ],
    links: [
      { rel: "icon", href: "/favicon.svg", type: "image/svg+xml" },
      { rel: "icon", href: "/favicon.png", type: "image/png" },
      { rel: "apple-touch-icon", href: "/apple-touch-icon.png" },
    ],
  }),
  shellComponent: RootDocument,
  notFoundComponent: NotFound,
});

function RootDocument({ children }: { children: React.ReactNode }) {
  // GitHub Pages serves /404.html at whatever address was asked for, and the router would match that
  // address, not /404.html: hydrating there could only fail. The page is a heading and a link, so it
  // ships as plain HTML; the nav's sheet still opens, since it is a <details>.
  const staticPage = useRouterState({ select: (s) => s.matches.some((m) => m.routeId === "/404.html") });
  return (
    <html lang="en" className="bg-page">
      <head>
        <link rel="stylesheet" href={stylesCss} />
        <HeadContent />
      </head>
      <body className="bg-page text-ink-1 antialiased">
        {/* shown under the bar on the content's edge when a keyboard reaches it (styles.css) */}
        <a href="#main" className="skip-link">
          Skip to content
        </a>
        <Nav />
        {children}
        <Footer />
        {staticPage ? null : <Scripts />}
      </body>
    </html>
  );
}
