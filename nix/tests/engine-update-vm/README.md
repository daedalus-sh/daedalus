# Engine updater VM

Run in the engine repository on a Linux builder with KVM. Use the checkout
for the test sources and its locked nixpkgs for the guest.

```sh
nix build --no-link --impure --expr '
  let engine = builtins.getFlake (toString ./.);
  in import ./nix/tests/engine-update-vm {
    pkgs = engine.inputs.nixpkgs.legacyPackages.x86_64-linux;
  }'
```

The guest uses local Git repositories and fixture data. The rebuild adapter
checks the staged files and committed revision and selects a prebuilt guest
generation. The actual switch runs inside the VM. This exercises the update
driver and service recovery. A real button update on the host remains a
separate acceptance check.

The update starts as the button starts it: `engine.update` posted to the
controller's web socket under the owner's session. After each terminal result
the guest checks the matching run in the store, so recovery is proven to work
without a reader or another update request.
