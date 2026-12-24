// What Daedalus is called, from the one place (agent/names/names.json).
import names from "../../agent/names/names.json";

export const REPO_URL = `https://github.com/${names.repo}`;
export const SITE_URL = `https://${names.site}`;
/** Where Nix gets the engine from. */
export const FLAKE = `github:${names.repo}`;
/** The Homebrew tap, as `brew` names it. */
export const TAP = names.tap;
