{ pkgs }:
let
  version = (pkgs.lib.importTOML ./sharkshelld/Cargo.toml).package.version;
  depsSrc = pkgs.runCommand "source" { } ''
    mkdir -p $out/src
    cp ${./sharkshelld/Cargo.toml} $out/Cargo.toml
    cp ${./sharkshelld/Cargo.lock} $out/Cargo.lock
    printf 'fn main() {}\n' > $out/src/main.rs
    printf 'fn main() {}\n' > $out/src/ctl.rs
    printf 'fn main() {}\n' > $out/src/colors.rs
    printf 'fn main() {}\n' > $out/src/gamescope_clipboard.rs
    mkdir -p $out/src/bar
    printf 'fn main() {}\n' > $out/src/bar/main.rs
    touch $out/src/bar/model.rs
    touch $out/src/bar/draw.rs
    touch $out/src/bar/icons.rs
    touch $out/src/bar/tray.rs
  '';
  appSrc = pkgs.runCommand "source" { } ''
    mkdir -p $out/fonts
    cp ${./sharkshelld/Cargo.toml} $out/Cargo.toml
    cp ${./sharkshelld/Cargo.lock} $out/Cargo.lock
    cp -r ${./sharkshelld/src} $out/src
    cp ${./config/fonts/material-icons.ttf} $out/fonts/material-icons.ttf
  '';
  deps = pkgs.rustPlatform.buildRustPackage {
    pname = "sharkshelld-deps";
    inherit version;
    src = depsSrc;
    cargoLock.lockFile = ./sharkshelld/Cargo.lock;
    nativeBuildInputs = [ pkgs.cmake pkgs.nasm ];
    doCheck = false;
    dontFixup = true;
    installPhase = ''
      mkdir -p $out
      cp -r target/. $out/
    '';
  };
in
pkgs.rustPlatform.buildRustPackage {
  pname = "sharkshelld";
  inherit version;

  src = appSrc;
  cargoLock.lockFile = ./sharkshelld/Cargo.lock;
  nativeBuildInputs = [ pkgs.cmake pkgs.nasm ];
  preBuild = ''
    rm -rf target
    cp -r ${deps} target
    chmod -R u+w target
    find target -path '*/.fingerprint/sharkshelld-*' -exec rm -rf {} +
    find target -path '*/release/deps/sharkshelld-*' -exec rm -rf {} +
    find target -path '*/release/deps/sharkshellctl-*' -exec rm -rf {} +
    find target -path '*/release/deps/sharkshell_bar-*' -exec rm -rf {} +
    find target -path '*/release/deps/shark_colors-*' -exec rm -rf {} +
    find target -path '*/release/deps/gamescope_clipboard-*' -exec rm -rf {} +
    find target -path '*/release/sharkshelld*' -exec rm -rf {} +
    find target -path '*/release/sharkshellctl*' -exec rm -rf {} +
    find target -path '*/release/sharkshell-bar*' -exec rm -rf {} +
    find target -path '*/release/shark-colors*' -exec rm -rf {} +
    find target -path '*/release/gamescope-clipboard*' -exec rm -rf {} +
  '';

  meta = {
    description = "Sharkshell state daemon (niri IPC, desktop watching, system stats)";
    license = pkgs.lib.licenses.mit;
    platforms = pkgs.lib.platforms.linux;
    mainProgram = "sharkshelld";
  };
}
