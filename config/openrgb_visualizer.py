import argparse
import ctypes
import ctypes.util
import json
import os
import re
import socket
import struct
import subprocess
import sys
import time

CAPTURE_DEVICE_SPECIFIER = 0x310
PROFILE_NAME = "sharkshell-visualizer"
PROTOCOL_VERSION = 6
CLIENT_FLAGS = 1 | 2 | 16 | 65536


def parse_wpctl_inspect(text):
    info = {}
    for line in text.splitlines():
        match = re.match(r"\s*(?:\*\s*)?([A-Za-z0-9_.-]+)\s*=\s*(.*?)\s*$", line)
        if not match:
            continue
        key = match.group(1)
        value = match.group(2)
        if len(value) >= 2 and value[0] == '"' and value[-1] == '"':
            value = value[1:-1]
        info[key] = value
    return info


def default_sink_info():
    try:
        output = subprocess.check_output(
            ["wpctl", "inspect", "@DEFAULT_AUDIO_SINK@"],
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=2,
        )
    except Exception:
        return {}
    return parse_wpctl_inspect(output)


def capture_devices():
    lib_name = (
        os.environ.get("SHARKSHELL_OPENAL_LIB")
        or ctypes.util.find_library("openal")
        or "libopenal.so.1"
    )
    try:
        library = ctypes.CDLL(lib_name)
    except OSError as exc:
        print(f"openrgb_visualizer: unable to load OpenAL: {exc}", file=sys.stderr)
        return []
    library.alcGetString.argtypes = [ctypes.c_void_p, ctypes.c_int]
    library.alcGetString.restype = ctypes.c_void_p
    start = library.alcGetString(None, CAPTURE_DEVICE_SPECIFIER)
    if not start:
        return []
    devices = []
    offset = 0
    current = bytearray()
    while offset < 65536:
        byte = ctypes.string_at(start + offset, 1)
        offset += 1
        if byte == b"\0":
            if not current:
                break
            devices.append(current.decode("utf-8", "replace"))
            current.clear()
        else:
            current.extend(byte)
    return devices


def choose_capture_device(devices, sink_info):
    if not devices:
        return -1
    description = str(sink_info.get("node.description", "")).casefold()
    nick = str(sink_info.get("node.nick", "")).casefold()
    node_name = str(sink_info.get("node.name", "")).casefold()
    best_index = -1
    best_score = 0
    for index, name in enumerate(devices):
        low = name.casefold()
        score = 0
        if "monitor" in low:
            score += 40
        if low.startswith("monitor of "):
            score += 20
        if description and description in low:
            score += 100
        if nick and nick in low:
            score += 70
        if node_name and node_name in low:
            score += 30
        if score > best_score:
            best_score = score
            best_index = index
    if best_index >= 0:
        return best_index
    for index, name in enumerate(devices):
        if "monitor" in name.casefold():
            return index
    return 0


def write_gui_config(state_dir):
    config_dir = os.path.join(state_dir, "OpenRGB")
    for sub in ("", "plugins", "plugins/settings", "plugins/settings/effect-profiles", "profiles", "logs"):
        os.makedirs(os.path.join(config_dir, sub), exist_ok=True)
    config = {
        "Plugins": {
            "plugins": [
                {
                    "description": "Provides a variety of custom effects",
                    "enabled": True,
                    "name": "OpenRGB Effects Plugin",
                },
                {
                    "description": "Sync colors with hardware measures",
                    "enabled": False,
                    "name": "OpenRGB Hardware Sync Plugin",
                },
            ]
        },
        "ProfileManager": {
            "exit_profile": {"enabled": False, "name": ""},
            "open_profile": {"enabled": False, "name": ""},
            "resume_profile": {"enabled": False, "name": ""},
            "service_shutdown_profile": {"enabled": False, "name": ""},
            "service_startup_profile": {"enabled": False, "name": ""},
            "suspend_profile": {"enabled": False, "name": ""},
        },
        "Server": {
            "all_controllers": False,
            "default_host": "127.0.0.1",
            "default_port": 6742,
            "legacy_workaround": False,
        },
        "UserInterface": {
            "geometry": {
                "height": 0,
                "load_geometry": False,
                "save_on_exit": False,
                "width": 0,
                "x": 0,
                "y": 0,
            },
            "language": "default",
            "minimize_on_close": False,
            "monochrome_tray_icon": False,
            "numerical_labels": False,
            "run_zone_checks": False,
            "show_led_view": True,
            "tabs_on_top": True,
        },
    }
    text = json.dumps(config, indent=2) + "\n"
    path = os.path.join(config_dir, "OpenRGB.json")
    try:
        with open(path, "r", encoding="utf-8") as handle:
            if handle.read() == text:
                return path
    except OSError:
        pass
    temporary = path + ".tmp"
    with open(temporary, "w", encoding="utf-8") as handle:
        handle.write(text)
    os.replace(temporary, path)
    return path


def make_profile(brightness, fps, audio_device):
    return {
        "profile_name": PROFILE_NAME,
        "profile_version": 6,
        "plugins": {
            "OpenRGB Effects Plugin": {
                "version": 2,
                "Effects": [
                    {
                        "AllowOnlyFirst": False,
                        "AutoStart": True,
                        "Brightness": brightness,
                        "ControllerZones": [],
                        "CustomSettings": {
                            "AnimationSpeed": 100,
                            "BackgroundBrightness": 25,
                            "BackgroundMode": 20,
                            "BackgroundTimeout": 120,
                            "ForegroundMode": 14,
                            "ReactiveBackground": False,
                            "SilentBackground": False,
                            "SingleColorMode": 12,
                            "audio_settings": {
                                "amplitude": 100,
                                "audio_device": audio_device,
                                "avg_mode": 0,
                                "avg_size": 8,
                                "decay": 80,
                                "equalizer": [1.0] * 16,
                                "filter_constant": 1.0,
                                "nrml_ofst": 0.04,
                                "nrml_scl": 0.5,
                                "window_mode": 0,
                            },
                        },
                        "EffectClassName": "AudioVisualizer",
                        "FPS": fps,
                        "RandomColors": False,
                        "SelectAll": True,
                        "Slider2Val": 1,
                        "Speed": 1,
                        "Temperature": 0,
                        "Tint": 0,
                        "UserColors": [],
                    }
                ],
            }
        },
    }


def send_packet(sock, packet_id, data=b"", dev_id=0):
    header = struct.pack("<4sIII", b"ORGB", dev_id, packet_id, len(data))
    sock.sendall(header + data)


def recv_exact(sock, size):
    buffer = bytearray()
    while len(buffer) < size:
        chunk = sock.recv(size - len(buffer))
        if not chunk:
            raise ConnectionError("OpenRGB server closed the connection")
        buffer.extend(chunk)
    return bytes(buffer)


def recv_packet(sock, timeout):
    sock.settimeout(timeout)
    header = recv_exact(sock, 16)
    magic, dev_id, packet_id, size = struct.unpack("<4sIII", header)
    if magic != b"ORGB":
        raise ConnectionError("Invalid OpenRGB SDK magic")
    data = recv_exact(sock, size) if size else b""
    return dev_id, packet_id, data


def wait_for_packet(sock, wanted_id, timeout):
    deadline = time.monotonic() + timeout
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError(f"Timed out waiting for packet {wanted_id}")
        _, packet_id, data = recv_packet(sock, remaining)
        if packet_id == wanted_id:
            return data


def wait_for_ack(sock, acked_id, timeout):
    deadline = time.monotonic() + timeout
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError(f"Timed out waiting for acknowledgement of packet {acked_id}")
        _, packet_id, data = recv_packet(sock, remaining)
        if packet_id == 10 and len(data) >= 8:
            reported_id, status = struct.unpack("<II", data[:8])
            if reported_id == acked_id:
                if status != 0:
                    raise RuntimeError(
                        f"OpenRGB server rejected packet {acked_id} with status {status}"
                    )
                return


def apply_profile(host, port, profile):
    packet = json.dumps(profile, separators=(",", ":")).encode("utf-8") + b"\0"
    with socket.create_connection((host, port), timeout=3) as sock:
        send_packet(sock, 40, struct.pack("<I", PROTOCOL_VERSION))
        wait_for_packet(sock, 40, 3)
        send_packet(sock, 52, struct.pack("<I", CLIENT_FLAGS))
        wait_for_packet(sock, 53, 3)
        send_packet(sock, 154, packet)
        wait_for_ack(sock, 154, 5)
        send_packet(sock, 152, PROFILE_NAME.encode("utf-8") + b"\0")
        wait_for_ack(sock, 152, 6)


def command_apply(args):
    brightness = max(0, min(100, int(args.brightness)))
    fps = max(1, min(60, int(args.fps)))
    write_gui_config(args.state_dir)
    devices = capture_devices()
    audio_device = choose_capture_device(devices, default_sink_info())
    profile = make_profile(brightness, fps, audio_device)
    apply_profile(args.host, args.port, profile)


def command_devices(_args):
    devices = capture_devices()
    sink = default_sink_info()
    selected = choose_capture_device(devices, sink)
    print(
        json.dumps(
            {
                "sink": sink,
                "capture_devices": devices,
                "selected": selected,
                "selected_name": devices[selected] if 0 <= selected < len(devices) else "",
            },
            indent=2,
        )
    )


def main():
    parser = argparse.ArgumentParser()
    subparsers = parser.add_subparsers(dest="command", required=True)
    apply_parser = subparsers.add_parser("apply")
    apply_parser.add_argument("--state-dir", required=True)
    apply_parser.add_argument("--brightness", type=int, default=100)
    apply_parser.add_argument("--fps", type=int, default=60)
    apply_parser.add_argument("--host", default="127.0.0.1")
    apply_parser.add_argument("--port", type=int, default=6742)
    subparsers.add_parser("devices")
    args = parser.parse_args()
    try:
        if args.command == "apply":
            command_apply(args)
        elif args.command == "devices":
            command_devices(args)
    except Exception as exc:
        print(f"openrgb_visualizer: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
