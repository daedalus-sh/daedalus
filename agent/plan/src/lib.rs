//! daedalus-plan: a site's modules and the choices made for them, resolved into
//! what each machine runs. Data in, data out: it reads no file, asks no
//! machine and holds no secret's value, so every Controller makes the same
//! plan on every system. NixOS runs the command (main.rs) while it evaluates
//! and builds from the answer (nix/platform/runner); any other Controller
//! calls `resolve`.

pub mod document;
pub mod manifest;
pub mod names;
pub mod parts;
pub mod places;
pub mod resolve;
pub mod rows;
