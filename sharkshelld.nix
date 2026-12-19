{ pkgs }:
let
  version = (pkgs.lib.importTOML ./sharkshelld/Cargo.toml).package.version;
in
pkgs.rustPlatform.buildRustPackage {
  pname = "sharkshelld";
  inherit version;

  src = ./sharkshelld;
  cargoLock.lockFile = ./sharkshelld/Cargo.lock;
  nativeBuildInputs = [ pkgs.cmake pkgs.nasm ];

  meta = {
    description = "Sharkshell state daemon (niri IPC, desktop watching, system stats)";
    license = pkgs.lib.licenses.mit;
    platforms = pkgs.lib.platforms.linux;
    mainProgram = "sharkshelld";
  };
}
