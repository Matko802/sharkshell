# sharkshell

My quickshell desktop shell.

![screenshot](screenshot.png)

## Install

Prebuilt from the latest successful `main` build:

```nix
inputs.sharkshell.url = "github:Matko802/sharkshell/release";
```

Build the current `main` from source, without the precompiled cache:

```sh
nix build github:Matko802/sharkshell/main#from-source
```

Prebuilt binaries are published to the Cachix cache `https://matko802.cachix.org`. Pass `--accept-flake-config` or set `nix.settings.accept-flake-config = true` to trust the cache settings in the flake. The NixOS module adds the cache to `nix.settings` for you.
