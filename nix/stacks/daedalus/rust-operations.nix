# The operations the controller serves itself instead of the app: the host's
# list, checked against the engine's list of the ones with a Rust handler
# (agent/controller-core/catalog/rust-handlers.json), and handed to the
# controller, which refuses to start on an id it cannot serve. Node keeps
# authorizing each request (agent/README.md "Rust-owned operations").
# Part of the daedalus stack (daedalus.nix holds the switch); never imports
# its siblings.
{ config, lib, ... }:

let
  handled = builtins.fromJSON (
    builtins.readFile ../../../agent/controller-core/catalog/rust-handlers.json
  );
  selected = config.fleet.daedalus.rustOperations;
  unhandled = builtins.filter (id: !(builtins.elem id handled)) selected;
in
{
  options.fleet.daedalus.rustOperations = lib.mkOption {
    type = lib.types.listOf (lib.types.strMatching "[a-z][a-z0-9_.]*");
    default = [ ];
    example = [ "settings.timezones" ];
    description = ''
      Browser operations (ids of the operation catalog) the Rust controller
      serves on the private UI's two channels, the browser's POST and the
      reader's GET, in place of the app. The app still decides who may call
      each one: the controller asks it, request by request, and runs its own
      handler only on that grant. Each id must have a Rust handler (the
      engine's `agent/controller-core/catalog/rust-handlers.json`); empty, the
      default, leaves every operation with the app. Needs `privateWeb`.
    '';
  };

  config = lib.mkIf (config.fleet.modules.daedalus.enable && selected != [ ]) {
    assertions = [
      {
        assertion = unhandled == [ ];
        message = "fleet.daedalus.rustOperations names ${lib.concatStringsSep ", " unhandled}, which has no Rust handler (agent/controller-core/catalog/rust-handlers.json).";
      }
      {
        assertion = lib.allUnique selected;
        message = "fleet.daedalus.rustOperations names an operation twice.";
      }
      {
        assertion = config.fleet.daedalus.privateWeb;
        message = "fleet.daedalus.rustOperations requires fleet.daedalus.privateWeb: only the private controller UI routes operations.";
      }
    ];
    systemd.services.daedalus-controller.serviceConfig.Environment = [
      "DAEDALUS_RUST_OPERATIONS=${lib.concatStringsSep "," selected}"
    ];
  };
}
