{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "sharkshelld";
  version = "0.1.0";

  src = ./sharkshelld;
  cargoLock.lockFile = ./sharkshelld/Cargo.lock;

  meta = {
    description = "Sharkshell state daemon (niri IPC, desktop watching, system stats)";
    license = pkgs.lib.licenses.mit;
    platforms = pkgs.lib.platforms.linux;
    mainProgram = "sharkshelld";
  };
}
