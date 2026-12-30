{ pkgs, sourceOnly ? false }:
let
  version = (pkgs.lib.importTOML ./sharkshelld/Cargo.toml).package.version;
  departureFontFile = "${pkgs.nerd-fonts.departure-mono}/share/fonts/opentype/NerdFonts/DepartureMono/DepartureMonoNerdFont-Regular.otf";
  sourceAttrs = pkgs.lib.optionalAttrs sourceOnly { allowSubstitutes = false; };
  depsSrc = pkgs.runCommand "source" sourceAttrs ''
    mkdir -p $out/src/gpu
    cp ${./sharkshelld/Cargo.toml} $out/Cargo.toml
    cp ${./sharkshelld/Cargo.lock} $out/Cargo.lock
    cp ${./sharkshelld/build.rs} $out/build.rs
    cp -r ${./sharkshelld/vendor} $out/vendor
    cp ${./sharkshelld/src/gpu/shader.wgsl} $out/src/gpu/shader.wgsl
    printf 'fn main() {}\n' > $out/src/main.rs
    printf 'fn main() {}\n' > $out/src/ctl.rs
    printf 'fn main() {}\n' > $out/src/colors.rs
    printf 'fn main() {}\n' > $out/src/gamescope_clipboard.rs
  '';
  appSrc = pkgs.runCommand "source" sourceAttrs ''
    mkdir -p $out/fonts $out/assets
    cp ${./sharkshelld/Cargo.toml} $out/Cargo.toml
    cp ${./sharkshelld/Cargo.lock} $out/Cargo.lock
    cp ${./sharkshelld/build.rs} $out/build.rs
    cp -r ${./sharkshelld/vendor} $out/vendor
    cp -r ${./sharkshelld/src} $out/src
    cp ${./config/fonts/material-icons.ttf} $out/fonts/material-icons.ttf
    cp ${./config/fonts/material-icons-outlined.otf} $out/fonts/material-icons-outlined.otf
    cp ${./config/assets/watchshark.png} $out/assets/watchshark.png
  '';
  deps = pkgs.rustPlatform.buildRustPackage ({
    pname = "sharkshelld-deps";
    inherit version;
    src = depsSrc;
    cargoLock.lockFile = ./sharkshelld/Cargo.lock;
    nativeBuildInputs = [ pkgs.cmake pkgs.nasm pkgs.pkg-config ];
    buildInputs = [ pkgs.libxkbcommon pkgs.pipewire pkgs.linux-pam ];
    doCheck = false;
    dontFixup = true;
    installPhase = ''
      mkdir -p $out
      cp -r target/. $out/
    '';
  } // sourceAttrs);
in
pkgs.rustPlatform.buildRustPackage ({
  pname = "sharkshelld";
  inherit version;

  src = appSrc;
  cargoLock.lockFile = ./sharkshelld/Cargo.lock;
  nativeBuildInputs = [ pkgs.cmake pkgs.nasm pkgs.pkg-config ];
  buildInputs = [ pkgs.libxkbcommon pkgs.pipewire pkgs.linux-pam ];
  preCheck = ''
    export SHARKSHELL_TEXT_FONT="${departureFontFile}"
  '';
  preBuild = ''
    rm -rf target
    cp -r ${deps} target
    chmod -R u+w target
    for dir in $(find target -path '*/.fingerprint/sharkshelld-*' -type d); do
      if [ ! -e "$dir/build-script-build-script-build" ] && [ ! -e "$dir/run-build-script-build-script-build" ]; then
        rm -rf "$dir"
      fi
    done
    find target -path '*/release/deps/sharkshelld-*' -exec rm -rf {} +
    find target -path '*/release/deps/sharkshellctl-*' -exec rm -rf {} +
    find target -path '*/release/deps/shark_colors-*' -exec rm -rf {} +
    find target -path '*/release/deps/gamescope_clipboard-*' -exec rm -rf {} +
    find target -path '*/release/sharkshelld*' -exec rm -rf {} +
    find target -path '*/release/sharkshellctl*' -exec rm -rf {} +
    find target -path '*/release/shark-colors*' -exec rm -rf {} +
    find target -path '*/release/gamescope-clipboard*' -exec rm -rf {} +
  '';

  meta = {
    description = "Sharkshell state daemon (niri IPC, desktop watching, system stats)";
    license = pkgs.lib.licenses.mit;
    platforms = pkgs.lib.platforms.linux;
    mainProgram = "sharkshelld";
  };
} // sourceAttrs)
