// Markup → plain text, for the GitHub release bodies the dashboard reads
// (lib/dashboard/github.ts).
//
// Every output here reaches the page as a React text node, never as HTML, so
// none of this is what keeps a page safe. It is written the way a sanitizer
// has to be anyway, because the loose version was wrong on its own terms and
// CodeQL rightly said so: tags are removed until none are left, rather than in
// one pass that can splice a new one together.

/** Replaces `pattern` until the string stops changing. */
function untilStable(s: string, pattern: RegExp): string {
  let out = s
  let prev: string
  do {
    prev = out
    out = out.replace(pattern, '')
  } while (out !== prev)
  return out
}

/** Every `<…>` tag, removed. */
export function stripTags(s: string): string {
  return untilStable(s, /<[^>]+>/g)
}
