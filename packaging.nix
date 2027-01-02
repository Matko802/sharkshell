{ pkgs, lib, sourceOnly ? false }:
let
  version = (lib.importTOML ./sharkshelld/Cargo.toml).package.version;
  sourceAttrs = lib.optionalAttrs sourceOnly { allowSubstitutes = false; };

  qsConfig = pkgs.runCommand "sharkshell-config-${version}" ({
    src = pkgs.lib.cleanSource ./config;
    nativeBuildInputs = [ pkgs.qt6.qtshadertools ];
  } // sourceAttrs) ''
    mkdir -p $out/quickshell
    cp -r $src/. $out/quickshell/
    chmod -R u+w $out/quickshell/shaders
    qsb --qt6 -o $out/quickshell/shaders/liquid.frag.qsb $out/quickshell/shaders/liquid.frag
    test -s $out/quickshell/shaders/liquid.frag.qsb
    substituteInPlace $out/quickshell/modules/SettingsMenu.qml \
      --replace-fail '@SHARKSHELL_VERSION@' '${version}'
  '';

  matugenConfig = pkgs.runCommand "sharkshell-matugen-config-${version}" ({
    src = ./matugen;
  } // sourceAttrs) ''
    mkdir -p $out/matugen/templates
    cp $src/templates/kitty.conf $src/templates/niri-borders.kdl $src/templates/metrolist.properties $out/matugen/templates/
    sed "s|@TEMPLATE_DIR@|$out/matugen/templates|g" $src/config.toml > $out/matugen/config.toml
  '';

  sharkshelld = pkgs.callPackage ./sharkshelld.nix { inherit sourceOnly; };

  lowmem = pkgs.runCommand "sharkshell-lowmem-${version}" sourceAttrs ''
    mkdir -p $out/lib
    ${pkgs.rustc}/bin/rustc --edition 2024 --crate-type cdylib -C opt-level=2 -C panic=abort -C strip=symbols -C linker=${pkgs.stdenv.cc}/bin/cc -o $out/lib/libsharkshell-lowmem.so ${./lowmem.rs}
  '';

  departureFont = pkgs.nerd-fonts.departure-mono;
  departureFontFile = "${departureFont}/share/fonts/opentype/NerdFonts/DepartureMono/DepartureMonoNerdFont-Regular.otf";

  sharkColorsBin = pkgs.runCommand "shark-colors-${version}" sourceAttrs ''
    mkdir -p $out/bin
    ln -s ${sharkshelld}/bin/shark-colors $out/bin/shark-colors
  '';

  ipcNames = [
    "lock"
    "powermenu"
    "bar"
    "emojipicker"
    "launcher"
    "settingsmenu"
    "quicksettings"
    "clipboard"
    "clockmenu"
    "colorpicker"
    "perfprofile"
    "playpause"
    "calculator"
  ];

  sharkshell = pkgs.symlinkJoin ({
    name = "sharkshell-${version}";
    paths = [ pkgs.quickshell sharkColorsBin sharkshelld ];
    buildInputs = [ pkgs.makeWrapper ];
    postBuild = ''
      mkdir -p "$out/libexec" "$out/share" "$out/share/fonts/sharkshell"
      ln -sfn ${qsConfig}/quickshell "$out/share/quickshell"
      ln -sfn ${matugenConfig}/matugen "$out/share/matugen"
      cp ${departureFontFile} "$out/share/fonts/sharkshell/DepartureMonoNerdFont-Regular.otf"
      cp ${./config/fonts/material-icons.ttf} "$out/share/fonts/sharkshell/material-icons.ttf"
      cp ${./config/fonts/material-icons-outlined.otf} "$out/share/fonts/sharkshell/material-icons-outlined.otf"
      ln -sfn ${pkgs.quickshell}/bin/.quickshell-wrapped "$out/libexec/sharkshell-qs"
      rm -f "$out/bin/quickshell" "$out/bin/qs" "$out/bin/.quickshell-wrapped"
      makeWrapper "$out/libexec/sharkshell-qs" "$out/libexec/sharkshell-ui" \
        --argv0 sharkshell \
        --set SHARKSHELL_DAEMON 1 \
        --set QS_CONFIG_PATH "$out/share/quickshell" \
        --set SHARKSHELL_TEXT_FONT "${departureFontFile}" \
        --set SHARKSHELL_MATERIAL_ICON_FONT "$out/share/quickshell/fonts/material-icons.ttf" \
        --prefix LD_PRELOAD : "${lowmem}/lib/libsharkshell-lowmem.so" \
        --set LOWMEM_PERIOD_MS 1000 \
        --set LIBVA_MESSAGING_LEVEL 1 \
        --set MALLOC_ARENA_MAX 2 \
        --set MALLOC_CONF "narenas:2,tcache_max:4096,dirty_decay_ms:0,muzzy_decay_ms:0" \
        --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath [ pkgs.vulkan-loader pkgs.libglvnd ]}:/run/opengl-driver/lib" \
        --set QSG_NO_DEPTH_BUFFER 1 \
        --set QSG_NO_STENCIL_BUFFER 1 \
        --prefix PATH : "${lib.makeBinPath [ pkgs.imagemagick pkgs.ffmpeg-headless pkgs.networkmanager pkgs.cliphist pkgs.wl-clipboard pkgs.wtype pkgs.libnotify pkgs.coreutils pkgs.gnugrep pkgs.grim pkgs.xdg-utils pkgs.xclip pkgs.iproute2 pkgs.openrgb-with-all-plugins sharkshelld ]}:$out/bin" \
        --prefix XDG_DATA_DIRS : "$out/share" \
        --prefix XDG_DATA_DIRS : "/run/opengl-driver/share" \
        --prefix QT_PLUGIN_PATH : "${pkgs.qt6.qtbase}/${pkgs.qt6.qtbase.qtPluginPrefix}" \
        --prefix QT_PLUGIN_PATH : "${pkgs.qt6Packages.qtdeclarative}/${pkgs.qt6.qtbase.qtPluginPrefix}" \
        --prefix QT_PLUGIN_PATH : "${pkgs.qt6Packages.qtwayland}/${pkgs.qt6.qtbase.qtPluginPrefix}" \
        --prefix QT_PLUGIN_PATH : "${pkgs.qt6Packages.qtsvg}/${pkgs.qt6.qtbase.qtPluginPrefix}" \
        --prefix QT_PLUGIN_PATH : "${pkgs.qt6Packages.qtimageformats}/${pkgs.qt6.qtbase.qtPluginPrefix}" \
        --prefix QT_PLUGIN_PATH : "${pkgs.qt6Packages.qtmultimedia}/${pkgs.qt6.qtbase.qtPluginPrefix}" \
        --prefix NIXPKGS_QT6_QML_IMPORT_PATH : "${pkgs.qt6Packages.qtdeclarative}/${pkgs.qt6.qtbase.qtQmlPrefix}" \
        --prefix NIXPKGS_QT6_QML_IMPORT_PATH : "${pkgs.qt6Packages.qtwayland}/${pkgs.qt6.qtbase.qtQmlPrefix}" \
        --prefix NIXPKGS_QT6_QML_IMPORT_PATH : "${pkgs.qt6Packages.qtmultimedia}/${pkgs.qt6.qtbase.qtQmlPrefix}" \
        --prefix NIXPKGS_QT6_QML_IMPORT_PATH : "$out/lib/qt-6/qml" \
        --prefix QML2_IMPORT_PATH : "$out/lib/qt-6/qml" \
        --prefix QML2_IMPORT_PATH : "${pkgs.qt6Packages.qt5compat}/${pkgs.qt6.qtbase.qtQmlPrefix}" \
        --prefix QML2_IMPORT_PATH : "${pkgs.qt6Packages.qtmultimedia}/${pkgs.qt6.qtbase.qtQmlPrefix}" \
        --prefix QML_IMPORT_PATH : "$out/lib/qt-6/qml" \
        --prefix QML_IMPORT_PATH : "${pkgs.qt6Packages.qtmultimedia}/${pkgs.qt6.qtbase.qtQmlPrefix}" \
        --suffix QML2_IMPORT_PATH : "''${SHARKSHELL_EXTRA_QML_PATH-}" \
        --suffix QML_IMPORT_PATH : "''${SHARKSHELL_EXTRA_QML_PATH-}" \
        --run 'if [ -z "''${QSG_RHI_BACKEND-}" ] && [ -z "''${QT_QUICK_BACKEND-}" ]; then renderer="''${SHARKSHELL_RENDERER:-auto}"; renderer="''${renderer,,}"; case "$renderer" in vulkan|vk) export QSG_RHI_BACKEND=vulkan; unset QT_QUICK_BACKEND ;; opengl|gl|egl|gles) export QSG_RHI_BACKEND=opengl; unset QT_QUICK_BACKEND ;; software|cpu|skia) export QT_QUICK_BACKEND=software; unset QSG_RHI_BACKEND ;; *) backend="$(${sharkshelld}/bin/sharkshelld probe-renderer 2>/dev/null || true)"; case "$backend" in vulkan) export QSG_RHI_BACKEND=vulkan; unset QT_QUICK_BACKEND ;; opengl) export QSG_RHI_BACKEND=opengl; unset QT_QUICK_BACKEND ;; *) export QT_QUICK_BACKEND=software; unset QSG_RHI_BACKEND ;; esac ;; esac; fi' \
        --run 'mkdir -p "''${XDG_CACHE_HOME:-$HOME/.cache}/sharkshell/qmlcache"; export QML_DISK_CACHE_PATH="''${XDG_CACHE_HOME:-$HOME/.cache}/sharkshell/qmlcache"' \
        --run 'if [ ! -e /proc/driver/nvidia/version ]; then export VDPAU_DRIVER=va_gl VDPAU_DRIVER_PATH="${pkgs.libvdpau-va-gl}/lib/vdpau"; fi' \
        --run 'export QT_LOGGING_RULES="''${QT_LOGGING_RULES:+$QT_LOGGING_RULES;}default.info=false;qt.multimedia.ffmpeg.info=false;qt.multimedia.ffmpeg.mediadataholder.info=false"'
      rm -f "$out/bin/sharkshell"
      makeWrapper ${sharkshelld}/bin/sharkshelld "$out/bin/sharkshell" \
        --argv0 sharkshell \
        --set QS_CONFIG_PATH "$out/share/quickshell" \
        --set SHARKSHELL_ADW_GTK3_THEME "${pkgs.adw-gtk3}/share/themes/adw-gtk3" \
        --set SHARKSHELL_ADW_GTK3_DARK_THEME "${pkgs.adw-gtk3}/share/themes/adw-gtk3-dark" \
        --set SHARKSHELL_ADWAITA_ICON_THEME "${pkgs.adwaita-icon-theme}/share/icons/Adwaita" \
        --set SHARKSHELL_MATERIAL_ICON_FONT "$out/share/quickshell/fonts/material-icons.ttf" \
        --set MALLOC_ARENA_MAX 1 \
        --set MALLOC_TRIM_THRESHOLD_ 131072 \
        --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath [ pkgs.vulkan-loader pkgs.libglvnd ]}:/run/opengl-driver/lib" \
        --prefix PATH : "$out/libexec:$out/bin:${lib.makeBinPath [ pkgs.networkmanager pkgs.imagemagick pkgs.ffmpeg-headless pkgs.cliphist pkgs.wl-clipboard pkgs.xclip pkgs.iproute2 pkgs.openrgb-with-all-plugins pkgs.gtk3 pkgs.fontconfig ]}"
      rm -f "$out/bin/sharkshellctl"
      cp ${sharkshelld}/bin/sharkshellctl "$out/bin/sharkshellctl"
      for n in ${pkgs.lib.concatStringsSep " " ipcNames}; do
        ln -sfn sharkshellctl "$out/bin/$n"
      done
    '';
    meta = {
      mainProgram = "sharkshell";
      description = "Sharkshell Quickshell desktop shell with a native Rust daemon";
      homepage = "https://github.com/Matko802/sharkshell";
      license = pkgs.lib.licenses.mit;
      platforms = pkgs.lib.platforms.linux;
    };
  } // sourceAttrs);
in {
  inherit qsConfig sharkshell matugenConfig sharkColorsBin sharkshelld;
}
