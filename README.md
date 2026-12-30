# sharkshell

My quickshell desktop shell.

![screenshot](screenshot.png)

## Install

Cached build following the latest successful build of `main`:

```nix
inputs.sharkshell.url = "github:Matko802/sharkshell/release";
```

Build from source using the current `main` without the precompiled cache:

```sh
nix build github:Matko802/sharkshell/main#from-source
```

Binaries are published to the Cachix cache `https://matko802.cachix.org`. Pass `--accept-flake-config` or set `nix.settings.accept-flake-config = true` to trust the cache settings declared by the flake; the NixOS module also adds the cache to `nix.settings`.
