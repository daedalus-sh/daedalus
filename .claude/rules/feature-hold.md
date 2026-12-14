# New features wait for the Rust backend

The Node backend in `app/` is being replaced, one area at a time, by the
box's Rust agent (`PLAN.md`, "The phases", phase 6). A feature added to
Node now is built twice: once here, and again days later in Rust. So until
Node is removed:

- **A fix lands.** Something that worked and is broken, a wrong value, a
  crash, a security hole: fix it in Node as usual.
- **A new feature does not.** Write it as one row in `PLAN.md` under
  "Held", in the table "Noted since the hold began": what it is in one
  line, and the phase 6 area that will hold its code. Then tell the person
  who asked that you held it, and where.
- **Not held:** a new module or stack, nix work under `nix/`, and work
  inside the Rust agent (`agent/`, `session-host/`). Those are where the
  new code goes.

When in doubt, the test is: would this code have to be written again in
Rust? If yes, and nothing is broken, it is a feature. Hold it.

Two more things follow from the same reason:

- **A screen the plan builds new** (Settings › Infrastructure, Settings ›
  Network, the catalog, Features, people and devices) is built once, on
  Rust, in its area. Never build a Node version first.
- **A held feature is not built inside a port.** An area is checked by
  comparing the Rust answers with Node's, and a new feature would spoil
  that compare. A small held feature lands as its own change after its
  area does; a large one waits for after 1.0.

When an area lands, read the held rows that name it, and delete a row in
the same commit that lands its feature.
