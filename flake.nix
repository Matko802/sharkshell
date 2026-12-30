{
  description = "sharkshell - Quickshell desktop shell backed by a native Rust daemon";

  nixConfig = {
    extra-substituters = [ "https://matko802.cachix.org" ];
    extra-trusted-public-keys = [ "matko802.cachix.org-1:XgfwWEXjAMFMhj2ukAN/33IHbXAmJj3A/LPJ4xdgFSk=" ];
  };

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    nixpkgs-pinned.url = "github:nixos/nixpkgs/nixos-unstable";
    qtengine = {
      url = "github:kossLAN/qtengine";
      inputs.nixpkgs.follows = "nixpkgs-pinned";
    };
  };

  outputs =
    { self, nixpkgs-pinned, qtengine, ... }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs-pinned.lib.genAttrs systems (system: f nixpkgs-pinned.legacyPackages.${system});
    in
    {
      packages = forAllSystems (pkgs:
        let
          sharkshellPkgs = pkgs.callPackage ./packaging.nix { };
          sharkshellSourcePkgs = pkgs.callPackage ./packaging.nix { sourceOnly = true; };
          sharkshelld = pkgs.callPackage ./sharkshelld.nix { };
        in {
          default = sharkshellPkgs.sharkshell;
          sharkshell = sharkshellPkgs.sharkshell;
          from-source = sharkshellSourcePkgs.sharkshell;
          sharkshell-config = sharkshellPkgs.qsConfig;
          shark-colors = sharkshellPkgs.sharkColorsBin;
          sharkshelld = sharkshelld;
        });

      overlays.default = final: _prev:
        let sharkshellPkgs = final.callPackage ./packaging.nix { };
        in {
          sharkshell = sharkshellPkgs.sharkshell;
          sharkshell-config = sharkshellPkgs.qsConfig;
        };

      nixosModules.default = import ./sharkshell.nix { inherit qtengine self; };

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            quickshell
            rustc
            cargo
            pkg-config
            pipewire
            libxkbcommon
            linux-pam
            cmake
            nasm
          ];
        };
      });
    };
}
