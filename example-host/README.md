# A machine run by Daedalus

A complete configuration: what `/etc/nixos` holds on a machine Daedalus runs.
Nobody writes it by hand. On a fresh NixOS,

    sudo nix --extra-experimental-features "nix-command flakes" run github:daedalus-sh/daedalus#init

asks three questions and writes it. This one is that command's output for a
machine called `box` owned by `alice`, plus what an owner adds later:

- `custom/accounts.nix`: an e-mail, a GitHub account, a mail relay;
- in `site/`: a domain and its accounts, more modules and their images, one
  app, two other machines (`agent/init/example/site/` holds just those parts);
- `site/vault/`: placeholders where the locked secrets go
  (`site/vault/modules/README.md`).

Every value is a documentation value. `site/` is written by Daedalus from its
pages; `custom/` and `modules/` are the owner's.

`cargo test -p daedalus-init` fails when this folder is not what the command
writes; `DAEDALUS_WRITE_EXAMPLE=1` before it writes the files again. `nix flake
check` evaluates it as a whole machine, and `site/` is the one sample of each
file that both Nix and the app read.
