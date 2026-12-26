// Every **word** of the page "Two computers in ten minutes" (src/data/two-computers.json) is a button,
// a label or a title that a screen of the product still has, in the files its step names: a renamed
// button fails here, and says which step. Runs before `vite build`, and in CI with every change of the
// product (.github/workflows/ci.yml). `node scripts/check-words.mjs`, with nothing installed.

import { readdirSync, readFileSync, statSync } from "node:fs";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../", import.meta.url));
const page = JSON.parse(readFileSync(`${root}website/src/data/two-computers.json`, "utf8"));
const names = JSON.parse(readFileSync(`${root}agent/names/names.json`, "utf8"));

const files = (path) =>
  statSync(root + path).isDirectory()
    ? readdirSync(root + path).flatMap((f) => files(`${path}/${f}`))
    : /\.(tsx?|rs|swift)$/.test(path) && !/test/i.test(path)
      ? [path]
      : [];

/** A source as its words: no comment, one space between words, `…` for what is filled in. */
function words(path) {
  let text = readFileSync(root + path, "utf8")
    .replace(/\/\*.*?\*\//gs, "")
    .replace(/^\s*\/\/.*$/gm, "")
    .replace(/\\\([^()]*\)/g, "…");
  for (let was = ""; was !== text; ) {
    was = text;
    text = text.replace(/\$?\{[A-Za-z0-9_.?]+\}/g, "…");
  }
  return text.replace(/\s+/g, " ");
}

const literal = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const wrong = [];
let checked = 0;

function look(step, texts, from = []) {
  const found = texts.flatMap((t) => [...(t ?? "").matchAll(/\*\*(.+?)\*\*/g)].map((m) => m[1]));
  const sources = found.length > 0 ? from.flatMap(files).map(words) : [];
  for (const word of found) {
    checked++;
    const shown = word.replaceAll("{product}", names.product);
    // The whole of a label: between quotes, or between tags.
    const whole = new RegExp(`(["'\`>]) ?${literal(shown)} ?(["'\`<])`);
    if (!sources.some((s) => whole.test(s)))
      wrong.push(`${step}: no screen says “${shown}” (${from.join(", ") || "its step names no file"})`);
  }
}

const ids = new Set();
for (const step of page.parts.flatMap((p) => p.steps)) {
  if (ids.has(step.id)) wrong.push(`${step.id} is there twice`);
  ids.add(step.id);
  const ways = (step.ways ?? []).flatMap((w) => [w.before, ...w.do]);
  look(step.id, [step.before, ...(step.do ?? []), ...ways, step.see], step.from);
}
for (const row of [...page.before, ...page.after]) look(row.name, [row.body], row.from);
if (page.ready && page.iphone === null)
  wrong.push("the page is ready, but says nowhere to get the app for the phone (`iphone`)");

for (const w of wrong) console.error(`check-words: ${w}`);
if (wrong.length > 0) process.exit(1);
console.log(`check-words: ${checked} words of the page are on the screens of the product`);
