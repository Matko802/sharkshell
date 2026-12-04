{ pkgs, lib }:
let
  qsConfig = pkgs.runCommand "sharkshell-config" { src = pkgs.lib.cleanSource ./config; } ''
    mkdir -p $out/quickshell
    cp -r $src/. $out/quickshell/
  '';

  matugenConfig = pkgs.runCommand "sharkshell-matugen-config" { src = ./matugen; } ''
    mkdir -p $out/matugen/templates
    cp $src/templates/kitty.conf $src/templates/niri-borders.kdl $out/matugen/templates/
    sed "s|@TEMPLATE_DIR@|$out/matugen/templates|g" $src/config.toml > $out/matugen/config.toml
  '';

  outputPower = pkgs.callPackage ./output-power.nix { };
  sharkshelld = pkgs.callPackage ./sharkshelld.nix { };

  sharkColors = pkgs.python3.withPackages (ps: [ ps.materialyoucolor ps.pillow ]);
  sharkColorsBin = pkgs.writeShellScriptBin "shark-colors"
    "exec ${sharkColors}/bin/python3 ${./scripts/shark-colors} \"$@\"";

  ipcSpecs = [
    { name = "lock"; target = "lock"; action = "lock"; }
    { name = "powermenu"; target = "power"; action = "toggle"; }
    { name = "bar"; target = "bar"; action = "toggle"; }
    { name = "emojipicker"; target = "emoji"; action = "toggle"; }
    { name = "launcher"; target = "launcher"; action = "toggle"; }
    { name = "settingsmenu"; target = "settings"; action = "toggle"; }
    { name = "clipboard"; target = "clipboard"; action = "toggle"; }
    { name = "clockmenu"; target = "clock"; action = "toggle"; }
    { name = "perfprofile"; target = "perf"; action = "cycle"; }
  ];

  ipcCmdsPkg = pkgs.runCommand "sharkshell-ipc-cmds" { } ''
    mkdir -p $out/bin
    ${pkgs.lib.concatMapStringsSep "\n" (s: ''
      cat > $out/bin/${s.name} <<'EOF'
      #!${pkgs.runtimeShell}
      exec ${pkgs.quickshell}/bin/quickshell ipc call ${s.target} ${s.action} "$@"
      EOF
      chmod +x $out/bin/${s.name}
    '') ipcSpecs}
  '';

  sharkshell = pkgs.symlinkJoin {
    name = "sharkshell";
    paths = [ pkgs.quickshell sharkColorsBin ipcCmdsPkg sharkshelld ];
    buildInputs = [ pkgs.makeWrapper ];
    postBuild = ''
      mkdir -p "$out/lib/qt-6/qml/Quickshell"
      ln -sfn ${outputPower}/lib/qt-6/qml/Quickshell/Power "$out/lib/qt-6/qml/Quickshell/Power"
      mkdir -p "$out/libexec"
      ln -sfn ${pkgs.quickshell}/bin/.quickshell-wrapped "$out/libexec/sharkshell"
      rm -f "$out/bin/quickshell"
      makeWrapper "$out/libexec/sharkshell" "$out/bin/quickshell" \
        --argv0 sharkshell \
        --prefix PATH : "${lib.makeBinPath [ pkgs.imagemagick pkgs.cliphist pkgs.coreutils pkgs.xdg-utils sharkshelld ]}" \
        --prefix XDG_DATA_DIRS : "$out/share" \
        --prefix QT_PLUGIN_PATH : "${pkgs.qt6.qtbase}/${pkgs.qt6.qtbase.qtPluginPrefix}" \
        --prefix QT_PLUGIN_PATH : "${pkgs.qt6Packages.qtdeclarative}/${pkgs.qt6.qtbase.qtPluginPrefix}" \
        --prefix QT_PLUGIN_PATH : "${pkgs.qt6Packages.qtwayland}/${pkgs.qt6.qtbase.qtPluginPrefix}" \
        --prefix QT_PLUGIN_PATH : "${pkgs.qt6Packages.qtsvg}/${pkgs.qt6.qtbase.qtPluginPrefix}" \
        --prefix QT_PLUGIN_PATH : "${pkgs.qt6Packages.qtimageformats}/${pkgs.qt6.qtbase.qtPluginPrefix}" \
        --prefix NIXPKGS_QT6_QML_IMPORT_PATH : "${pkgs.qt6Packages.qtdeclarative}/${pkgs.qt6.qtbase.qtQmlPrefix}" \
        --prefix NIXPKGS_QT6_QML_IMPORT_PATH : "${pkgs.qt6Packages.qtwayland}/${pkgs.qt6.qtbase.qtQmlPrefix}" \
        --prefix NIXPKGS_QT6_QML_IMPORT_PATH : "$out/lib/qt-6/qml" \
        --prefix QML2_IMPORT_PATH : "$out/lib/qt-6/qml" \
        --prefix QML2_IMPORT_PATH : "${pkgs.qt6Packages.qt5compat}/${pkgs.qt6.qtbase.qtQmlPrefix}" \
        --prefix QML_IMPORT_PATH : "$out/lib/qt-6/qml" \
        --suffix QML2_IMPORT_PATH : "''${SHARKSHELL_EXTRA_QML_PATH-}" \
        --suffix QML_IMPORT_PATH : "''${SHARKSHELL_EXTRA_QML_PATH-}" \
        --run 'mkdir -p "''${XDG_CACHE_HOME:-$HOME/.cache}/sharkshell/qmlcache"; export QML_DISK_CACHE_PATH="''${XDG_CACHE_HOME:-$HOME/.cache}/sharkshell/qmlcache"'
      ln -s quickshell "$out/bin/sharkshell"
    '';
    meta = {
      mainProgram = "sharkshell";
      description = "Sharkshell Quickshell desktop shell (wrapped quickshell + Power plugin)";
      homepage = "https://github.com/Matko802/sharkshell";
      license = pkgs.lib.licenses.mit;
      platforms = pkgs.lib.platforms.linux;
    };
  };
in {
  inherit qsConfig sharkshell matugenConfig sharkColorsBin;
}
