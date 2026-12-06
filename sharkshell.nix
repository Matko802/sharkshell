{ config, pkgs, lib, ... }:
let
  pkg = pkgs.callPackage ./packaging.nix { };
  cfg = config.services.sharkshell;
  user = cfg.user;
  home = config.users.users.${user}.home or "/home/${user}";
  name = config.users.users.${user}.name or user;
in {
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
      default = [ pkgs.upower pkgs.wtype pkgs.matugen pkgs.adw-gtk3 pkgs.power-profiles-daemon ];
      description = "Optional companion packages for sharkshell.";
    };

    powerProfiles = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Enable power-profiles-daemon so the power profile switcher changes system behavior.";
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ pkg.sharkshell ] ++ cfg.extraPackages;
    environment.variables.QUICKSHELL_FONT = cfg.fontName;
    environment.variables.SHARKSHELL_DAEMON_MANAGED = "1";
    qt.enable = true;

    services.power-profiles-daemon.enable = lib.mkIf cfg.powerProfiles (lib.mkDefault true);
    services.upower.enable = lib.mkDefault true;

    systemd.tmpfiles.rules = [
      "d ${home}/.config 0755 ${name} users -"
      "L+ ${home}/.config/quickshell - - - - ${pkg.qsConfig}/quickshell"
      "L+ ${home}/.config/matugen - - - - ${pkg.matugenConfig}/matugen"
    ];

    systemd.user.services.sharkshelld = {
      description = "Sharkshell state daemon";
      wantedBy = [ "graphical-session.target" ];
      partOf = [ "graphical-session.target" ];
      after = [ "graphical-session.target" ];
      path = [ pkgs.networkmanager pkgs.imagemagick pkgs.ffmpeg-headless ];
      serviceConfig = {
        ExecStart = "${pkg.sharkshelld}/bin/sharkshelld";
        Restart = "on-failure";
        RestartSec = 1;
      };
    };
  };
}
