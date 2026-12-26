// The page "Two computers in ten minutes", typed, with the names filled in.
import names from "../../../agent/names/names.json";
import { REPO_URL, SITE_URL } from "~/names";
import page from "./two-computers.json";

/** On a screen of the product, code, or neither. */
export type Piece = { text: string; screen?: true };

const FILL: Record<string, string> = {
  product: names.product,
  app: names.app,
  site: SITE_URL,
  dmg: `${REPO_URL}/releases/latest/download/${names.service}-macos.dmg`,
  iphone: page.iphone ?? "#",
};

export const fill = (text: string): string => text.replace(/\{(\w+)\}/g, (all, name: string) => FILL[name] ?? all);

export const pieces = (text: string): Piece[] =>
  fill(text)
    .split("**")
    .map((t, i): Piece => (i % 2 === 1 ? { text: t, screen: true } : { text: t }))
    .filter((p) => p.text !== "");

export interface Way {
  on?: string;
  before?: string;
  do: string[];
  code?: string;
  link?: { text: string; to: string };
}

export interface Step extends Partial<Way> {
  id: string;
  ways?: Way[];
  see: string;
}

export interface TwoComputers {
  ready: boolean;
  title: string;
  lead: string;
  before: Array<{ name: string; body: string }>;
  parts: Array<{ title: string; steps: Step[] }>;
  after: Array<{ name: string; body: string }>;
}

export const TWO_COMPUTERS: TwoComputers = page;
