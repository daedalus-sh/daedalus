# daedalus-site — where the control plane keeps the site's pending edits
# (Daedalus 1.0 area 6.5). Part of the daedalus stack (daedalus.nix holds the
# switch); never imports its siblings. The controller's half is a flag in its
# config (controller.nix reads `fleet.daedalus.siteDraft`); the app's half
# reads /export/draft.json (app host/contract/domains/draft.ts).
{ config, lib, ... }:

{
  options.fleet.daedalus.siteDraft = lib.mkOption {
    type = lib.types.enum [
      "settings"
      "store"
    ];
    default = "settings";
    description = ''
      Where the site draft (the edits an Apply has not taken yet) lives.
      `settings`: the app's `site.draft` setting in its database.
      `store` (Daedalus 1.0 wave 6.5.3): the controller's store, behind
      `site.draft.*`. The app moves the draft at its first read after the
      switch, either way: into the store when this says `store`, and the
      latest revision back into the setting when it says `settings` again.
      Only one place holds the draft at a time.
    '';
  };

  config = lib.mkIf config.fleet.modules.daedalus.enable {
    fleet.export.domains.draft.data.owner = config.fleet.daedalus.siteDraft;
  };
}
