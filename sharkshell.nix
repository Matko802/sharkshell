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
  calibrationScript = pkgs.writeShellScript "sharkshell-battery-calibration" ''
    set -eu
    state_dir="/var/lib/sharkshell"
    stamp="$state_dir/battery-calibration.stamp"
    backup="$state_dir/battery-calibration-thresholds"
    interval=${toString (cfg.batteryCalibration.intervalDays * 86400)}
    tlp=${config.services.tlp.package}/bin/tlp
    cat=${pkgs.coreutils}/bin/cat
    date=${pkgs.coreutils}/bin/date
    mkdir=${pkgs.coreutils}/bin/mkdir
    rm=${pkgs.coreutils}/bin/rm
    sleep=${pkgs.coreutils}/bin/sleep

    restore_thresholds() {
      if [ ! -f "$backup" ]; then
        return 0
      fi
      while IFS='|' read -r dir start end; do
        if [ -z "$dir" ]; then
          continue
        fi
        if [ "$start" != "-" ] && [ -e "$dir/charge_control_start_threshold" ]; then
          printf '%s\n' "$start" > "$dir/charge_control_start_threshold"
        fi
        if [ "$end" != "-" ] && [ -e "$dir/charge_control_end_threshold" ]; then
          printf '%s\n' "$end" > "$dir/charge_control_end_threshold"
        fi
      done < "$backup"
      $rm -f "$backup"
    }

    save_thresholds() {
      $rm -f "$backup"
      for dir in /sys/class/power_supply/*; do
        if [ ! -r "$dir/type" ]; then
          continue
        fi
        if [ "$($cat "$dir/type")" != "Battery" ]; then
          continue
        fi
        if [ ! -e "$dir/charge_control_end_threshold" ]; then
          continue
        fi
        start="-"
        if [ -r "$dir/charge_control_start_threshold" ]; then
          start=$($cat "$dir/charge_control_start_threshold")
        fi
        end=$($cat "$dir/charge_control_end_threshold")
        printf '%s|%s|%s\n' "$dir" "$start" "$end" >> "$backup"
      done
    }

    ac_online() {
      for dir in /sys/class/power_supply/*; do
        if [ ! -r "$dir/type" ]; then
          continue
        fi
        if [ "$($cat "$dir/type")" = "Battery" ]; then
          continue
        fi
        if [ ! -r "$dir/online" ]; then
          continue
        fi
        if [ "$($cat "$dir/online")" = "1" ]; then
          return 0
        fi
      done
      return 1
    }

    $mkdir -p "$state_dir"

    if [ -f "$backup" ]; then
      restore_thresholds
    fi

    now=$($date +%s)
    if [ ! -f "$stamp" ]; then
      printf '%s\n' "$now" > "$stamp"
      exit 0
    fi

    last=$($cat "$stamp" 2>/dev/null || printf '0')
    if [ $((now - last)) -lt "$interval" ]; then
      exit 0
    fi

    if ! ac_online; then
      exit 0
    fi

    battery_present=0
    for dir in /sys/class/power_supply/*; do
      if [ ! -r "$dir/type" ]; then
        continue
      fi
      if [ "$($cat "$dir/type")" = "Battery" ] && [ -e "$dir/charge_control_end_threshold" ]; then
        battery_present=1
        break
      fi
    done
    if [ "$battery_present" -ne 1 ]; then
      exit 0
    fi

    printf '%s\n' "$now" > "$stamp"
    save_thresholds
    if ! "$tlp" recalibrate; then
      restore_thresholds
      exit 1
    fi

    waited=0
    while [ "$waited" -lt 21600 ]; do
      if ! ac_online; then
        break
      fi
      full=0
      for dir in /sys/class/power_supply/*; do
        if [ ! -r "$dir/type" ]; then
          continue
        fi
        if [ "$($cat "$dir/type")" != "Battery" ]; then
          continue
        fi
        status=$($cat "$dir/status" 2>/dev/null || true)
        capacity=$($cat "$dir/capacity" 2>/dev/null || printf '0')
        if [ "$status" = "Full" ] || [ "$capacity" -ge 100 ]; then
          full=1
          break
        fi
      done
      if [ "$full" -eq 1 ]; then
        break
      fi
      $sleep 30
      waited=$((waited + 30))
    done

    restore_thresholds
  '';
in {
  imports = [ qtengine.nixosModules.default ];

  options.services.sharkshell = {
    enable = lib.mkEnableOption "sharkshell Quickshell desktop shell";

    package = lib.mkOption {
      type = lib.types.package;
      default = pkg.sharkshell;
      description = "The sharkshell package.";
    };

    user = lib.mkOption {
      type = lib.types.str;
      default = "matko";
      description = "User owning the ~/.config/quickshell and ~/.config/matugen symlinks and granted access to battery charge threshold and backlight sysfs files.";
    };

    fontName = lib.mkOption {
      type = lib.types.str;
      default = "DepartureMono Nerd Font";
      description = "Font exported to Quickshell as QUICKSHELL_FONT.";
    };

    extraPackages = lib.mkOption {
      type = lib.types.listOf lib.types.package;
      default = with pkgs; [
        brightnessctl
        cliphist
        coreutils
        curl
        dconf
        ffmpeg-headless
        fontconfig
        gamemode
        gnugrep
        grim
        gtk3
        imagemagick
        iproute2
        libnotify
        matugen
        networkmanager
        openrgb-with-all-plugins
        satty
        snixembed
        tlp
        upower
        wl-clipboard
        wtype
        xclip
        xdg-utils
        xwayland-satellite
      ];
      description = "Runtime packages and companions for sharkshell.";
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

    batteryCalibration = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = "Periodically recalibrate the battery with TLP while on AC power.";
      };

      intervalDays = lib.mkOption {
        type = lib.types.ints.positive;
        default = 90;
        description = "Minimum number of days between automatic battery recalibrations.";
      };
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ] ++ cfg.extraPackages ++ themePackages;

    fonts = {
      fontDir.enable = lib.mkDefault true;
      packages = [ cfg.package pkgs.noto-fonts-color-emoji ];
      fontconfig = {
        enable = lib.mkDefault true;
        antialias = lib.mkDefault true;
        hinting = {
          enable = lib.mkDefault true;
          style = lib.mkDefault "slight";
        };
        subpixel = {
          rgba = lib.mkDefault "rgb";
          lcdfilter = lib.mkDefault "default";
        };
        defaultFonts = {
          monospace = lib.mkDefault [ cfg.fontName ];
          sansSerif = lib.mkDefault [ cfg.fontName ];
          serif = lib.mkDefault [ cfg.fontName ];
          emoji = lib.mkDefault [ "Noto Color Emoji" ];
        };
        localConf = lib.mkDefault ''
          <fontconfig>
            <alias>
              <family>sans-serif</family>
              <prefer><family>${cfg.fontName}</family></prefer>
            </alias>
            <alias>
              <family>serif</family>
              <prefer><family>${cfg.fontName}</family></prefer>
            </alias>
            <alias>
              <family>monospace</family>
              <prefer><family>${cfg.fontName}</family></prefer>
            </alias>
          </fontconfig>
        '';
      };
    };

    nix.settings.extra-substituters = [ "https://matko802.cachix.org" ];
    nix.settings.extra-trusted-public-keys = [ "matko802.cachix.org-1:XgfwWEXjAMFMhj2ukAN/33IHbXAmJj3A/LPJ4xdgFSk=" ];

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

    environment.etc."xdg/gtk-3.0/settings.ini".text = ''
      [Settings]
      gtk-theme-name=Adwaita
      gtk-icon-theme-name=Adwaita
      gtk-font-name=${cfg.fontName} 10
      gtk-cursor-theme-name=Adwaita
      gtk-cursor-theme-size=24
      gtk-application-prefer-dark-theme=1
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
    services.tlp.settings = lib.mkIf cfg.powerProfiles {
      TLP_AUTO_SWITCH = lib.mkDefault 0;
      TLP_PROFILE_DEFAULT = lib.mkDefault "BAL";
      PLATFORM_PROFILE_ON_AC = lib.mkDefault "balanced";
    };
    services.power-profiles-daemon.enable = lib.mkIf cfg.powerProfiles (lib.mkForce false);
    services.upower.enable = lib.mkDefault true;

    systemd.services.sharkshell-battery-calibration = lib.mkIf (cfg.batteryCalibration.enable && config.services.tlp.enable) {
      description = "Periodic battery recalibration";
      serviceConfig = {
        Type = "oneshot";
        StateDirectory = "sharkshell";
        TimeoutStartSec = "infinity";
        ExecStart = calibrationScript;
      };
    };

    systemd.timers.sharkshell-battery-calibration = lib.mkIf (cfg.batteryCalibration.enable && config.services.tlp.enable) {
      description = "Periodic battery recalibration timer";
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnCalendar = "daily";
        Persistent = true;
      };
    };

    assertions = [
      {
        assertion = !cfg.chargeThreshold.enable
          || cfg.chargeThreshold.start == null
          || cfg.chargeThreshold.end == null
          || cfg.chargeThreshold.start < cfg.chargeThreshold.end;
        message = "services.sharkshell.chargeThreshold.start must be lower than chargeThreshold.end";
      }
    ];

    services.udev.extraRules = ''
      SUBSYSTEM=="backlight", ACTION=="add|change", TEST=="brightness", RUN+="${pkgs.coreutils}/bin/chown ${user}:${group} $sys$devpath/brightness"
      SUBSYSTEM=="backlight", ACTION=="add|change", TEST=="brightness", RUN+="${pkgs.coreutils}/bin/chmod 0644 $sys$devpath/brightness"
      SUBSYSTEM=="leds", ACTION=="add|change", KERNEL=="*kbd_backlight*", TEST=="brightness", RUN+="${pkgs.coreutils}/bin/chown ${user}:${group} $sys$devpath/brightness"
      SUBSYSTEM=="leds", ACTION=="add|change", KERNEL=="*kbd_backlight*", TEST=="brightness", RUN+="${pkgs.coreutils}/bin/chmod 0644 $sys$devpath/brightness"
    ''
      + lib.optionalString cfg.chargeThreshold.enable ''
        SUBSYSTEM=="power_supply", ACTION=="add|change", TEST=="charge_control_end_threshold", RUN+="${pkgs.coreutils}/bin/chown ${user}:${group} $sys$devpath/charge_control_end_threshold"
        SUBSYSTEM=="power_supply", ACTION=="add|change", TEST=="charge_control_end_threshold", RUN+="${pkgs.coreutils}/bin/chmod 0644 $sys$devpath/charge_control_end_threshold"
        SUBSYSTEM=="power_supply", ACTION=="add|change", TEST=="charge_control_start_threshold", RUN+="${pkgs.coreutils}/bin/chown ${user}:${group} $sys$devpath/charge_control_start_threshold"
        SUBSYSTEM=="power_supply", ACTION=="add|change", TEST=="charge_control_start_threshold", RUN+="${pkgs.coreutils}/bin/chmod 0644 $sys$devpath/charge_control_start_threshold"
      ''
      + lib.optionalString (cfg.chargeThreshold.enable && cfg.chargeThreshold.start != null) ''
        SUBSYSTEM=="power_supply", ACTION=="add", TEST=="charge_control_start_threshold", ATTR{charge_control_start_threshold}="${toString cfg.chargeThreshold.start}"
      ''
      + lib.optionalString (cfg.chargeThreshold.enable && cfg.chargeThreshold.end != null) ''
        SUBSYSTEM=="power_supply", ACTION=="add", TEST=="charge_control_end_threshold", ATTR{charge_control_end_threshold}="${toString cfg.chargeThreshold.end}"
      '';

    systemd.tmpfiles.rules = [
      "d ${home}/.config 0755 ${name} ${group} -"
      "L+ ${home}/.config/quickshell - - - - ${pkg.qsConfig}/quickshell"
      "L+ ${home}/.config/matugen - - - - ${pkg.matugenConfig}/matugen"
    ];
  };
}
