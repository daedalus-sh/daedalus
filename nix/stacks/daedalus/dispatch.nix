# Who serves each operation while Phase 6 moves them from the app to Rust:
# the host's site/dispatch.json (read and form-checked by platform/site.nix
# through lib/dispatch-lib.nix), checked here against what the engine can
# actually serve, and handed to the controller as DAEDALUS_DISPATCH. Two
# kinds of id share the table:
#
#   a browser operation (agent/controller-core/catalog/browser.json)
#     node  the app serves it (the default for every id the file omits, but
#           those in agent/controller-core/catalog/rust-browser.json)
#     rust  the controller's handler serves it, after the app grants the
#           request (agent/README.md "Dispatch"); needs a Rust handler
#           (agent/controller-core/catalog/rust-handlers.json). The only
#           owner, and the default when the file omits the id, of an
#           operation whose app handler is gone
#           (agent/controller-core/catalog/rust-browser.json)
#     both  the app still serves it; the controller runs its handler beside
#           it on the same input and logs whether the two replies match.
#           Needs a handler, and a read or a write that only plans
#           (agent/controller-core/catalog/planned-writes.json): any other
#           write would run twice.
#   an MCP tool, as `mcp.<tool>` (agent/controller-core/catalog/mcp.json)
#     node  the app answers it
#     rust  the controller answers it, the app still checking the token
#           (agent/src/service/web/mcp.rs); needs a tool handler
#           (agent/controller-core/catalog/rust-mcp-tools.json). The
#           endpoint's own methods move once all its tools are `rust`.
#     both  the app answers it; the controller runs the tool after and logs
#           whether the two results match. Only a read tool.
#   a phone route's operation, as `phone.<operation>`
#   (agent/controller-core/catalog/phone.json)
#     node  the app answers the route
#     rust  the controller answers it in the app's words, the app still
#           checking the node token and auditing a write
#           (agent/src/service/web/phone.rs); needs a phone handler
#           (agent/controller-core/catalog/rust-phone.json)
#     both  the app answers it; the controller computes its own reply
#           after and logs whether the two match. Only a read route.
#   a tab input (a key of fleet.daedalus.metricInputs, or
#   actions.runners.host)
#     node  the app computes it
#     rust  the controller fills it inside the app's reply
#     both  the app computes it; the controller reads its own beside it
#           and logs whether the two match. Only for an input listed in
#           agent/controller-core/catalog/compared-inputs.json
#
# An input the catalog knows (agent/controller-core/catalog/inputs.json) that
# no enabled module provides is inactive: kept in the file, warned about,
# handed to the controller as DAEDALUS_DISPATCH_INACTIVE for its dispatch view,
# and never wired. Switching the module back on applies it again.
#
# Anything else is refused at evaluation with its path in the file, and the
# controller refuses the table again at start. The table is temporary: it
# goes with the app at 6.10.1.
# Part of the daedalus stack (daedalus.nix holds the switch); never imports
# its siblings.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  table = config.fleet.daedalus.dispatch;
  handled = builtins.fromJSON (
    builtins.readFile ../../../agent/controller-core/catalog/rust-handlers.json
  );
  # Every tab input the controller can fill: id -> the tag of its
  # DAEDALUS_<TAG>_SOCKET variable. A module still names its own inputs in
  # fleet.daedalus.metricInputs, inside its switch; this is what exists.
  inputs = builtins.fromJSON (builtins.readFile ../../../agent/controller-core/catalog/inputs.json);
  provided = config.fleet.daedalus.metricInputs;
  inactive = builtins.filter (id: inputs ? ${id} && !(provided ? ${id})) (builtins.attrNames table);
  # A provided input the catalog does not know, or knows by another tag.
  uncatalogued = lib.filterAttrs (id: tag: (inputs.${id} or null) != tag) provided;
  # [id, module, function, builder, mode]
  browser = lib.listToAttrs (
    map (row: lib.nameValuePair (builtins.elemAt row 0) row) (
      builtins.fromJSON (builtins.readFile ../../../agent/controller-core/catalog/browser.json)
    )
  );
  signIn =
    id:
    builtins.elemAt browser.${id} 3 == "publicFn"
    || builtins.elem id [
      "identity.session"
      "shell.login_shell"
    ];
  compared = builtins.fromJSON (
    builtins.readFile ../../../agent/controller-core/catalog/compared-inputs.json
  );
  # The writes that only plan beside the app at `both` (wave 6.8.2).
  planned = builtins.fromJSON (
    builtins.readFile ../../../agent/controller-core/catalog/planned-writes.json
  );
  # The inputs whose app reader is gone (6.0.5): on a host with the private
  # controller UI the controller fills each one a module provides, whatever the
  # file says, and the file may only give it to `rust` or leave it out.
  rustOnly = builtins.fromJSON (
    builtins.readFile ../../../agent/controller-core/catalog/rust-inputs.json
  );
  # The browser operations whose app handler is gone: only `rust` serves
  # them, as `node` or `both` would hand the call to a handler that throws or refuses
  # (6.1.6: the service reports and the T3 restart check; 6.2.4: the Updates
  # notes; 6.5.6: the site, settings and Apply operations; 6.7.7: the update
  # reads and writes; 6.8.6: the deploy, registry and settings operations;
  # 6.9.5: the Settings › MCP tokens operations),
  # and an id the file omits is `rust` (the controller defaults it too:
  # controller-core operations.rs).
  rustOnlyOps = builtins.fromJSON (
    builtins.readFile ../../../agent/controller-core/catalog/rust-browser.json
  );
  # The module boards' tabs the controller answers (`tab.read`, wave 6.10):
  # each moves on its own row, `tab.read.<module>.<tab>`
  # (agent/controller-core/catalog/rust-tabs.json).
  rustTabs = builtins.fromJSON (
    builtins.readFile ../../../agent/controller-core/catalog/rust-tabs.json
  );
  # `<module>.<tab>` -> the host module whose page reads it with its own code
  # (`<module>.<tab>.data.ts` under fleet.daedalus.modulePages): the
  # controller cannot run that code, so the tab stays the app's.
  hostData = lib.listToAttrs (
    lib.concatLists (
      lib.mapAttrsToList (
        id: dir:
        map (file: lib.nameValuePair (lib.removeSuffix ".data.ts" file) id) (
          builtins.filter (file: lib.hasSuffix ".data.ts" file) (builtins.attrNames (builtins.readDir dir))
        )
      ) config.fleet.daedalus.modulePages
    )
  );
  # `<module>.<tab>` the host's own modules declare as data
  # (`fleet.daedalus.calls.<module>.tabs`, modules-reader.nix): the
  # controller evaluates those (boards/declared.rs), so a tab only this host
  # draws is answerable all the same.
  hostTabs = lib.unique (
    lib.concatMap (d: builtins.attrNames d.tabs) (builtins.attrValues config.fleet.daedalus.calls)
  );
  tabOf = id: lib.removePrefix "tab.read." id;
  isTab = id: lib.hasPrefix "tab.read." id;
  isInput = id: inputs ? ${id} || id == "actions.runners.host";
  # An MCP tool, by its row `mcp.<tool>` (waves 6.9.2–6.9.3): [path, tool,
  # operation, mode] from agent/controller-core/catalog/mcp.json.
  mcpTools = lib.listToAttrs (
    map (row: lib.nameValuePair "mcp.${builtins.elemAt row 1}" row) (
      builtins.fromJSON (builtins.readFile ../../../agent/controller-core/catalog/mcp.json)
    )
  );
  mcpHandled = builtins.fromJSON (
    builtins.readFile ../../../agent/controller-core/catalog/rust-mcp-tools.json
  );
  # A phone route's operation, by its row `phone.<operation>` (wave 6.9.6):
  # [method, route, operations, mode] from agent/controller-core/catalog/phone.json,
  # one row per operation a route's body selects.
  phoneOps = lib.listToAttrs (
    lib.concatMap (
      row: map (op: lib.nameValuePair "phone.${op}" row) (lib.splitString " / " (builtins.elemAt row 2))
    ) (builtins.fromJSON (builtins.readFile ../../../agent/controller-core/catalog/phone.json))
  );
  phoneHandled = builtins.fromJSON (
    builtins.readFile ../../../agent/controller-core/catalog/rust-phone.json
  );
  refusal =
    id: value:
    if phoneOps ? ${id} then
      if value == "node" then
        null
      else if !(builtins.elem id phoneHandled) then
        "has no Rust phone handler (agent/controller-core/catalog/rust-phone.json)"
      else if value == "both" && builtins.elemAt phoneOps.${id} 3 != "R" then
        "only a read route can run beside the app: a write would run twice"
      else
        null
    # 6.9.5: the app serves no MCP; a row other than `rust` names an owner
    # that is gone.
    else if mcpTools ? ${id} then
      if value != "rust" then
        "the app no longer serves MCP (6.9.5): rust is its only owner"
      else if !(builtins.elem id mcpHandled) then
        "has no Rust tool handler (agent/controller-core/catalog/rust-mcp-tools.json)"
      else
        null
    else if isTab id then
      if value == "node" then
        null
      else if !(builtins.elem (tabOf id) rustTabs || builtins.elem (tabOf id) hostTabs) then
        "has no Rust board (agent/controller-core/catalog/rust-tabs.json)"
      else if hostData ? ${tabOf id} then
        "this box's own module ${hostData.${tabOf id}} reads it with its own code (page/${tabOf id}.data.ts), which the controller cannot run"
      else
        null
    else if id == "tab.read" && value != "node" then
      "tab.read moves per tab: name the row tab.read.<module>.<tab>"
    else if browser ? ${id} then
      if builtins.elem id rustOnlyOps && value != "rust" then
        "the app no longer serves this operation: rust is its only owner"
      else if value == "node" then
        null
      else if signIn id then
        "a sign-in operation stays with the app"
      else if builtins.elem id enrollmentDoors && appEnrolls then
        "the app still runs enrollment on this host (DAEDALUS_ENROLLMENT_OWNER unset or legacy, with wg-easy bound): the controller answers this only once enrollment is not the app's"
      else if !(builtins.elem id handled) then
        "has no Rust handler (agent/controller-core/catalog/rust-handlers.json)"
      else if
        value == "both" && builtins.elemAt browser.${id} 4 != "R" && !(builtins.elem id planned)
      then
        "only a read, or a write that only plans (agent/controller-core/catalog/planned-writes.json), can run beside the app: a write would run twice"
      else
        null
    else if isInput id then
      if builtins.elem id rustOnly && value != "rust" then
        "the app no longer reads this input (6.0.5): rust is its only owner"
      else if value == "both" && !(builtins.elem id compared) then
        "this input has no comparison path (agent/controller-core/catalog/compared-inputs.json): use node or rust"
      else
        null
    else
      "unknown operation: neither a browser operation, an MCP tool (mcp.<tool>), a phone operation (phone.<operation>) nor an input in agent/controller-core/catalog/inputs.json";
  refused = lib.filterAttrs (_: why: why != null) (lib.mapAttrs refusal table);
  # The table in force: the file, and `rust` for every operation whose app
  # handler is gone that the file omits.
  owners = lib.genAttrs rustOnlyOps (_: "rust") // table;
  moved = lib.filterAttrs (_: value: value != "node") owners;

  # The host path of a file the app reads through a stack's dashboard
  # contribution (`fleet.dashboard.<id>`: an env var naming a path inside one
  # of its read-only directory mounts). Null when no enabled stack hands the
  # app that file: the handler then answers as the app does with the variable
  # unset. Never a second declaration of where a stack keeps its files.
  dashboard = lib.attrValues config.fleet.dashboard;
  dashboardFile =
    name:
    let
      value = lib.findFirst (v: v != null) null (map (d: d.env.${name} or null) dashboard);
      mounts = map (
        volume:
        let
          parts = lib.splitString ":" volume;
        in
        {
          host = builtins.elemAt parts 0;
          inner = builtins.elemAt parts 1;
        }
      ) (lib.concatMap (d: d.volumes) dashboard);
      mount = lib.findFirst (m: value != null && lib.hasPrefix (m.inner + "/") value) null mounts;
    in
    if mount == null then null else mount.host + lib.removePrefix mount.inner value;
  # Operation id -> [the controller's variable, the app's variable]: the
  # status files a moved handler reads, handed over only while it runs.
  files = {
    "communications.bridge_report" = [
      "DAEDALUS_PROTON_BRIDGE_STATUS_FILE"
      "PROTON_BRIDGE_STATUS_FILE"
    ];
    "communications.matrix_report" = [
      "DAEDALUS_MATRIX_STATUS_FILE"
      "MATRIX_STATUS_FILE"
    ];
    "t3code.t3_restart_confirm" = [
      "DAEDALUS_T3CODE_STATUS_FILE"
      "T3CODE_STATUS_FILE"
    ];
    "tab.read.system.t3code" = [
      "DAEDALUS_T3CODE_STATUS_FILE"
      "T3CODE_STATUS_FILE"
    ];
    "tab.read.communications.proton" = [
      "DAEDALUS_PROTON_BRIDGE_STATUS_FILE"
      "PROTON_BRIDGE_STATUS_FILE"
    ];
    "tab.read.communications.matrix" = [
      "DAEDALUS_MATRIX_STATUS_FILE"
      "MATRIX_STATUS_FILE"
    ];
  };
  fileEnv = lib.concatMap (
    id:
    let
      pair = files.${id};
      path = dashboardFile (builtins.elemAt pair 1);
    in
    lib.optional (path != null) "${builtins.elemAt pair 0}=${path}"
  ) (builtins.filter (id: files ? ${id}) (builtins.attrNames moved));
  # A setting the app reads from a stack's dashboard contribution
  # (`fleet.dashboard.<id>.env`), as the app sees it: empty is unset. Null
  # when no enabled stack sets it.
  dashboardValue =
    name:
    let
      value = lib.findFirst (v: v != null) null (map (d: d.env.${name} or null) dashboard);
    in
    if value == "" then null else value;
  # The app's enrollment settings, for the two enrollment doors
  # (agent/src/service/web/site/enroll.rs): whether wg-easy is bound, and
  # who writes enrollment (host/legacy-enrollment.ts). The controller's
  # variable -> the app's.
  enrollmentSettings = {
    DAEDALUS_CONTROLLER_WG_EASY_URL = "WG_EASY_URL";
    DAEDALUS_CONTROLLER_WG_EASY_CREDENTIALS = "WG_EASY_CREDENTIALS";
    DAEDALUS_CONTROLLER_ENROLLMENT_OWNER = "DAEDALUS_ENROLLMENT_OWNER";
  };
  enrollmentDoors = [
    "enroll.confirm_enroll"
    "nodes.add_phone"
  ];
  # The app runs its own enrollment flow here: wg-easy bound, and no owner
  # or the app's (`enrollmentOwner` reads both as `legacy`). That flow writes
  # the app's tables; the controller cannot answer for it.
  appEnrolls =
    dashboardValue "WG_EASY_URL" != null
    && dashboardValue "WG_EASY_CREDENTIALS" != null
    && builtins.elem (dashboardValue "DAEDALUS_ENROLLMENT_OWNER") [
      null
      "legacy"
      "legacy-returned"
    ];
  # Handed over only while one of the doors runs in Rust.
  enrollmentEnv = lib.optionalAttrs (lib.any (id: moved ? ${id}) enrollmentDoors) (
    lib.filterAttrs (_: v: v != null) (lib.mapAttrs (_: dashboardValue) enrollmentSettings)
  );
in
{
  options.fleet.daedalus.dispatch = lib.mkOption {
    type = lib.types.attrsOf (
      lib.types.enum [
        "node"
        "both"
        "rust"
      ]
    );
    default = { };
    example = {
      "settings.timezones" = "both";
      "system.memory.metrics" = "rust";
    };
    description = ''
      Who serves each operation during the move to Rust: operation id →
      `node`, `both` or `rust`. Defined from the host's `site/dispatch.json`
      by `platform/site.nix`; set it there, not here. An id it omits stays
      with the app, unless the app's handler for it is gone
      (`agent/controller-core/catalog/rust-browser.json`): that one is
      `rust`. `fleet.daedalus.dispatchOwners` is the table in force. See
      `nix/stacks/daedalus/dispatch.nix` for what each value means and needs.
    '';
  };
  options.fleet.daedalus.dispatchOwners = lib.mkOption {
    type = lib.types.attrsOf lib.types.str;
    readOnly = true;
    default = owners;
    defaultText = lib.literalMD "`fleet.daedalus.dispatch`, with `rust` for each id of `agent/controller-core/catalog/rust-browser.json` it omits";
    description = ''
      The owner in force of each operation the host names or the engine
      gives to Rust: `fleet.daedalus.dispatch`, with `rust` for every
      operation whose app handler is gone that the file omits. What a stack
      reads to ask whether Rust serves an operation; an id absent here is the
      app's.
    '';
  };

  config = lib.mkIf config.fleet.modules.daedalus.enable {
    assertions =
      lib.mapAttrsToList (id: why: {
        assertion = false;
        message = "site/dispatch.json operations.${id}: ${why}.";
      }) refused
      ++ lib.mapAttrsToList (id: tag: {
        assertion = false;
        message = "fleet.daedalus.metricInputs.${id} = \"${tag}\" is not in agent/controller-core/catalog/inputs.json: add it there with the same tag.";
      }) uncatalogued;
    warnings = map (
      id:
      "site/dispatch.json operations.${id}: no enabled module provides this input; it stays in the file, inactive, until one does."
    ) inactive;
    # The controller follows site/dispatch.json as committed (web/dispatch.rs),
    # read with this git; the inactive ids beside it.
    systemd.services.daedalus-controller.environment = {
      DAEDALUS_GIT = lib.getExe pkgs.git;
    }
    // enrollmentEnv
    // lib.optionalAttrs (inactive != [ ]) {
      DAEDALUS_DISPATCH_INACTIVE = builtins.toJSON inactive;
    };
    # The file's table as committed; the controller adds the defaults itself.
    systemd.services.daedalus-controller.serviceConfig.Environment =
      lib.optional (table != { }) (builtins.toJSON "DAEDALUS_DISPATCH=${builtins.toJSON table}")
      ++ fileEnv;
  };
}
