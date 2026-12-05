# sops-nix host configuration. Secrets are age-encrypted *.sops files
# tracked in the host's git (its `.sops.yaml` names the recipients); at
# activation sops-nix decrypts each declared `sops.secrets.<name>` to
# /run/secrets/<name> (tmpfs — never touches disk) with the declared
# owner/mode. Stacks reference them via
# `config.sops.secrets."<name>".path` in environmentFiles / volumes.
#
# Rootless-podman note: secrets read by containers need
# `owner = <the operator>` — podman runs as the operator and reads env files /
# bind-mount sources with their uid before the userns remap.
{ lib, ... }:

{
  # The host's decryption identity: by default derived from its SSH host key
  # at activation. A host that wants another — an age key file of its own,
  # which is what a post-quantum recipient needs, since none can be derived
  # from an SSH key — sets `sops.age.keyFile` and empties this list. The file
  # must be on a filesystem mounted before activation.
  #
  # Changing the identity means re-encrypting (sops updatekeys) with the new
  # recipient — do that BEFORE the old key is destroyed.
  sops.age.sshKeyPaths = lib.mkDefault [ "/etc/ssh/ssh_host_ed25519_key" ];
}
