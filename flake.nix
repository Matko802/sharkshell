{
  description = "sharkshell - Quickshell desktop shell backed by a native Rust daemon";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    qtengine = {
      url = "github:kossLAN/qtengine";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { self, nixpkgs, qtengine }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (pkgs:
        let
          sharkshellPkgs = pkgs.callPackage ./packaging.nix { };
          sharkshelld = pkgs.callPackage ./sharkshelld.nix { };
        in {
          default = sharkshellPkgs.sharkshell;
          sharkshell = sharkshellPkgs.sharkshell;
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
