// The landing is plain HTML, CSS and JS (public/landing), with none of the site's React or Tailwind.
// It is the front page: its document moves to the root, its files stay under /landing/. Runs after
// `vite build` (package.json "build").

import { renameSync } from "node:fs";
import { fileURLToPath } from "node:url";

const at = (p) => fileURLToPath(new URL(`../dist/client/${p}`, import.meta.url));
renameSync(at("landing/index.html"), at("index.html"));
