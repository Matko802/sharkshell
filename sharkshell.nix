{ qtengine }:
{ config, pkgs, lib, ... }:
let
  pkg = pkgs.callPackage ./packaging.nix { };
  cfg = config.services.sharkshell;
  user = cfg.user;
  home = config.users.users.${user}.home or "/home/${user}";
  name = config.users.users.${user}.name or user;
  group = config.users.users.${user}.group or "users";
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
      default = [
        pkgs.upower
        pkgs.wtype
        pkgs.matugen
        pkgs.tlp
        pkgs.wl-clipboard
        pkgs.cliphist
        pkgs.satty
        pkgs.xwayland-satellite
        pkgs.libnotify
        pkgs.snixembed
      ];
      description = "Optional companion packages for sharkshell.";
    };

    powerProfiles = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Enable TLP with its power-profiles DBus interface so the power profile switcher changes system behavior.";
    };

    chargeThreshold = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = "Grant the sharkshell user access to laptop battery charge threshold sysfs files.";
      };

      start = lib.mkOption {
        type = lib.types.nullOr (lib.types.ints.between 0 100);
        default = null;
        description = "Default battery charge start threshold percentage applied when the battery appears.";
      };

      end = lib.mkOption {
        type = lib.types.nullOr (lib.types.ints.between 0 100);
        default = null;
        description = "Default battery charge end threshold percentage applied when the battery appears.";
      };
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

    services.tlp.enable = lib.mkIf cfg.powerProfiles (lib.mkDefault true);
    services.tlp.pd.enable = lib.mkIf cfg.powerProfiles (lib.mkDefault true);
    services.power-profiles-daemon.enable = lib.mkIf cfg.powerProfiles (lib.mkForce false);
    services.upower.enable = lib.mkDefault true;

    assertions = [
      {
        assertion = !cfg.chargeThreshold.enable
          || cfg.chargeThreshold.start == null
          || cfg.chargeThreshold.end == null
          || cfg.chargeThreshold.start < cfg.chargeThreshold.end;
        message = "services.sharkshell.chargeThreshold.start must be lower than chargeThreshold.end";
      }
    ];

    services.udev.extraRules =
      lib.optionalString cfg.chargeThreshold.enable ''
        SUBSYSTEM=="power_supply", KERNEL=="BAT*", ACTION=="add|change", TEST=="$sys/charge_control_end_threshold", RUN+="${pkgs.coreutils}/bin/chown ${user}:${group} $sys/charge_control_end_threshold"
        SUBSYSTEM=="power_supply", KERNEL=="BAT*", ACTION=="add|change", TEST=="$sys/charge_control_end_threshold", RUN+="${pkgs.coreutils}/bin/chmod 0644 $sys/charge_control_end_threshold"
        SUBSYSTEM=="power_supply", KERNEL=="BAT*", ACTION=="add|change", TEST=="$sys/charge_control_start_threshold", RUN+="${pkgs.coreutils}/bin/chown ${user}:${group} $sys/charge_control_start_threshold"
        SUBSYSTEM=="power_supply", KERNEL=="BAT*", ACTION=="add|change", TEST=="$sys/charge_control_start_threshold", RUN+="${pkgs.coreutils}/bin/chmod 0644 $sys/charge_control_start_threshold"
      ''
      + lib.optionalString (cfg.chargeThreshold.enable && cfg.chargeThreshold.start != null) ''
        SUBSYSTEM=="power_supply", KERNEL=="BAT*", ACTION=="add", TEST=="$sys/charge_control_start_threshold", ATTR{charge_control_start_threshold}="${toString cfg.chargeThreshold.start}"
      ''
      + lib.optionalString (cfg.chargeThreshold.enable && cfg.chargeThreshold.end != null) ''
        SUBSYSTEM=="power_supply", KERNEL=="BAT*", ACTION=="add", TEST=="$sys/charge_control_end_threshold", ATTR{charge_control_end_threshold}="${toString cfg.chargeThreshold.end}"
      '';

    systemd.tmpfiles.rules = [
      "d ${home}/.config 0755 ${name} users -"
      "L+ ${home}/.config/quickshell - - - - ${pkg.qsConfig}/quickshell"
      "L+ ${home}/.config/matugen - - - - ${pkg.matugenConfig}/matugen"
    ];
  };
}
