# The four test computers

What is true of four homes, in the words of the rows (`../src/rows.rs`). Every
shape of the plan must describe all four.

| File | Home |
|---|---|
| `this-server.json` | A NixOS server with everything on it |
| `one-mac.json` | One Mac alone |
| `two-homes.json` | Two computers in two places, two domains |
| `strangers-linux.json` | A Linux with no domain and no router access |

Each has the same three catalog apps: Stirling-PDF needs nothing, Ryot needs a
database, Calibre-Web has a large library.

- `computers`: `folder` is the one Daedalus folder on that computer.
- `domains`: domain → account.
- `addresses`: name → app → door. A door is named by its computer.
- `homes`: thing → home → number. The number rises each time the home changes.
- `apps`: what each app needs, and its folders. `kind` is `state`, `library` or
  `cache`. `owner` is an app, or `person:` and a name. `at` is there only when
  the folder is not in the Daedalus folder. Calibre's library is `state`,
  because a live database file is in it.
- `mail` is left out where there is no relay.

`../tests/computers.rs` hands these rows to the resolver as they are and makes
the plan of each app on each computer. All of them work. `not-yet.json` is for
what does not, with the reason and the wave that fixes it; it is empty, and the
two must agree exactly. Never add an entry to make a change pass.

"Works" here means that there is a plan and it says what is true. Whether the
runner of that computer can carry it out is another question: the runner
answers it (`../src/document.rs`, `Runner::check`).
