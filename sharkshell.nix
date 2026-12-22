{ qtengine }:
{ config, pkgs, lib, ... }:
let
  pkg = pkgs.callPackage ./packaging.nix { };
  cfg = config.services.sharkshell;
  user = cfg.user;
  home = config.users.users.${user}.home or "/home/${user}";
  name = config.users.users.${user}.name or user;
  themePackages = (with pkgs; [
    adw-gtk3
    adwaita-icon-theme
    hicolor-icon-theme
    gnome-themes-extra
    gsettings-desktop-schemas
    gtk3
    gtk4
  ]) ++ (with pkgs.kdePackages; [
    breeze
    breeze.qt5
  ]);
in {
  imports = [ qtengine.nixosModules.default ];

  options.services.sharkshell = {
    enable = lib.mkEnableOption "sharkshell Quickshell desktop shell";

    user = lib.mkOption {
      type = lib.types.str;
      default = "matko";
      description = "User owning the ~/.config/quickshell and ~/.config/matugen symlinks.";
    };

    fontName = lib.mkOption {
      type = lib.types.str;
      default = "DepartureMono Nerd Font";
      description = "Font exported to Quickshell as QUICKSHELL_FONT.";
    };

    extraPackages = lib.mkOption {
      type = lib.types.listOf lib.types.package;
      default = [ pkgs.upower pkgs.wtype pkgs.matugen pkgs.power-profiles-daemon ];
      description = "Optional companion packages for sharkshell.";
    };

    powerProfiles = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Enable power-profiles-daemon so the power profile switcher changes system behavior.";
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ pkg.sharkshell ] ++ cfg.extraPackages ++ themePackages;
    environment.variables.QUICKSHELL_FONT = cfg.fontName;
    environment.sessionVariables = {
      XCURSOR_THEME = "Adwaita";
      XCURSOR_SIZE = "24";
    };
    qt.enable = true;

    xdg.portal = {
      enable = true;
      extraPortals = [
        pkgs.xdg-desktop-portal-gtk
        pkgs.xdg-desktop-portal-gnome
      ];
      config.niri = {
        default = [ "gnome" "gtk" ];
        "org.freedesktop.impl.portal.Access" = [ "gtk" ];
        "org.freedesktop.impl.portal.FileChooser" = [ "gtk" ];
        "org.freedesktop.impl.portal.Notification" = [ "gtk" ];
        "org.freedesktop.impl.portal.Secret" = [ "gnome-keyring" ];
        "org.freedesktop.impl.portal.ScreenCast" = [ "gnome" ];
        "org.freedesktop.impl.portal.RemoteDesktop" = [ "gnome" ];
      };
    };

    xdg.icons.fallbackCursorThemes = [ "Adwaita" ];

    programs.dconf = {
      enable = true;
      profiles.user.databases = [{
        settings = {
          "org/gnome/desktop/interface" = {
            cursor-theme = "Adwaita";
            cursor-size = lib.gvariant.mkInt32 24;
          };
        };
        locks = [
          "/org/gnome/desktop/interface/document-font-name"
          "/org/gnome/desktop/interface/cursor-theme"
          "/org/gnome/desktop/interface/cursor-size"
        ];
      }];
    };

    programs.qtengine.enable = true;

    environment.etc."xdg/kdeglobals".text = ''
      [General]
      BrowserApplication=zen-beta.desktop
    '';

    systemd.user.services.xdg-desktop-portal = {
      overrideStrategy = "asDropin";
      unitConfig.After = [ "xdg-desktop-portal-gnome.service" ];
      unitConfig.Wants = [ "xdg-desktop-portal-gnome.service" ];
      unitConfig.PartOf = [ "xdg-desktop-portal-gnome.service" ];
    };

    systemd.user.services.xdg-desktop-portal-gnome = {
      overrideStrategy = "asDropin";
      unitConfig.After = [ "niri.service" ];
      serviceConfig.ExecStartPre = "${pkgs.writeShellScript "wait-for-niri-mutter" ''
        i=0
        while [ "$i" -lt 300 ]; do
          if ${pkgs.systemd}/bin/busctl --user --no-pager status org.gnome.Mutter.ScreenCast >/dev/null 2>&1 \
            && ${pkgs.systemd}/bin/busctl --user --no-pager status org.gnome.Mutter.ServiceChannel >/dev/null 2>&1; then
            exit 0
          fi
          ${pkgs.coreutils}/bin/sleep 0.1
          i=$((i + 1))
        done
        exit 0
      ''}";
    };

    systemd.user.services.gtk-flatpak-theme = {
      description = "Expose GTK themes and icons to Flatpak apps";
      wantedBy = [ "default.target" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      script = ''
        mkdir -p "$HOME/.local/share/themes" "$HOME/.local/share/icons"

        ln -sfn "${pkgs.adw-gtk3}/share/themes/adw-gtk3" "$HOME/.local/share/themes/adw-gtk3"
        ln -sfn "${pkgs.adw-gtk3}/share/themes/adw-gtk3-dark" "$HOME/.local/share/themes/adw-gtk3-dark"
        ln -sfn "${pkgs.adwaita-icon-theme}/share/icons/Adwaita" "$HOME/.local/share/icons/Adwaita"

        for link in "$HOME/.local/share/icons/Papirus" "$HOME/.local/share/icons/Papirus-Dark"; do
          if [ -L "$link" ]; then rm -f "$link"; fi
        done
      '';
    };

    systemd.user.services.qtengine-dbus-propagation = {
      description = "Propagate QT_QPA_PLATFORMTHEME to systemd/dbus for qtengine";
      wantedBy = [ "default.target" ];
      before = [ "graphical-session.target" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${pkgs.dbus}/bin/dbus-update-activation-environment --systemd --all";
      };
    };

    system.activationScripts.matkosAmoledTheme = lib.stringAfter [ "etc" ] ''
      mkdir -p /usr/share/icons /usr/share/themes
      ln -sfn ${pkgs.adwaita-icon-theme}/share/icons/Adwaita /usr/share/icons/Adwaita
      ln -sfn ${pkgs.adw-gtk3}/share/themes/adw-gtk3 /usr/share/themes/adw-gtk3
      ln -sfn ${pkgs.adw-gtk3}/share/themes/adw-gtk3-dark /usr/share/themes/adw-gtk3-dark
    '';
    systemd.user.targets.nixos-fake-graphical-session.wantedBy = [ "default.target" ];

    services.power-profiles-daemon.enable = lib.mkIf cfg.powerProfiles (lib.mkDefault true);
    services.upower.enable = lib.mkDefault true;

    systemd.tmpfiles.rules = [
      "d ${home}/.config 0755 ${name} users -"
      "L+ ${home}/.config/quickshell - - - - ${pkg.qsConfig}/quickshell"
      "L+ ${home}/.config/matugen - - - - ${pkg.matugenConfig}/matugen"
    ];
  };
}
