pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Services.Mpris
import Quickshell.Wayland

Item {
    id: root

    property bool enabled: true

    readonly property int dimTimeout: 30
    property int lockTimeout: 300
    property int screenOffDelay: 300
    property int lockedScreenOffDelay: 60
    property int suspendTimeout: 900
    readonly property int lockDef: 300
    readonly property int screenOffDef: 300
    readonly property int lockedScreenOffDef: 60
    readonly property int suspendDef: 900
    readonly property int _screenOffSec: screenOffDelay > 0 ? Math.max(screenOffDelay, 30) : 0
    readonly property int _lockedScreenOffSec: lockedScreenOffDelay < 0 ? _screenOffSec
        : (lockedScreenOffDelay > 0 ? Math.max(lockedScreenOffDelay, 10) : 0)

    property int _idleSeconds: 0
    property int _offSeconds: 0
    property bool screenIsOff: false

    property bool lockStageArmed: true
    property bool screenOffStageArmed: true
    property bool suspendStageArmed: true

    readonly property real dimRatio: 0.3
    property bool dimmed: false
    property real _dimBase: -1
    property real _dimTarget: -1

    property bool mediaPlaying: {
        const ps = Mpris.players ? Mpris.players.values : []
        for (let i = 0; i < ps.length; i++) {
            if (ps[i] && ps[i].isPlaying) return true
        }
        return false
    }
    property bool mediaPaused: {
        const ps = Mpris.players ? Mpris.players.values : []
        let any = false
        for (let i = 0; i < ps.length; i++) {
            if (!ps[i]) continue
            any = true
            if (ps[i].isPlaying) return false
        }
        return any
    }
    property bool audioActive: false
    property bool gameMode: false
    property bool fullscreenActive: false
    readonly property bool gaming: gameMode || fullscreenActive
    property bool stayAwake: false
    property bool taskRunning: false
    property bool opencodeRunning: false
    readonly property bool inhibited: stayAwake || gaming || mediaPlaying || (audioActive && !mediaPaused)
    readonly property bool sessionInhibited: inhibited || taskRunning || opencodeRunning

    onInhibitedChanged: {
        root._restartTimers()
        root.undimScreen()
    }
    onTaskRunningChanged: root._restartTimers()

    function _setScreen(off) {
        if (off === root.screenIsOff)
            return
        root.screenIsOff = off
        const action = off ? "power-off-monitors" : "power-on-monitors"
        screenProc.command = ["sh", "-c", "command -v niri >/dev/null 2>&1 && exec niri msg action " + action + " 2>/dev/null || true"]
        screenProc.running = true
    }

    Process {
        id: screenProc
        running: false
    }

    function _restartTimers() {
        root._idleSeconds = 0
        root._offSeconds = 0
        root.lockStageArmed = true
        root.screenOffStageArmed = true
        root.suspendStageArmed = true
    }

    function markActive() {
        root._restartTimers()
        root.undimScreen()
        root._setScreen(false)
    }

    function dimScreen() {
        if (root.dimmed || root.screenIsOff)
            return
        root.dimmed = true
        if (!BrightnessState.available || BrightnessState.bright < 0)
            return
        root._dimBase = BrightnessState.bright
        root._dimTarget = root._dimBase * root.dimRatio
        BrightnessState.set(root._dimTarget)
    }

    function undimScreen() {
        if (!root.dimmed)
            return
        root.dimmed = false
        const base = root._dimBase
        const target = root._dimTarget
        root._dimBase = -1
        root._dimTarget = -1
        if (base < 0)
            return
        const cur = BrightnessState.bright
        if (cur >= 0 && Math.abs(cur - target) > 0.08 && Math.abs(cur - base) > 0.08)
            return
        BrightnessState.set(base)
    }

    function setLockTimeout(v) {
        v = Math.round(v)
        if (isNaN(v)) return
        root.lockTimeout = Math.min(1800, Math.max(0, v))
    }

    function setScreenOffDelay(v) {
        v = Math.round(v)
        if (isNaN(v)) return
        root.screenOffDelay = Math.min(1800, Math.max(0, v))
    }

    function setLockedScreenOffDelay(v) {
        v = Math.round(v)
        if (isNaN(v)) return
        root.lockedScreenOffDelay = Math.min(3600, Math.max(-1, v))
    }

    function setSuspendTimeout(v) {
        v = Math.round(v)
        if (isNaN(v)) return
        root.suspendTimeout = Math.min(3600, Math.max(0, v))
    }

    onLockTimeoutChanged: lockTimeoutFile.setText(String(root.lockTimeout))
    onScreenOffDelayChanged: screenOffDelayFile.setText(String(root.screenOffDelay))
    onLockedScreenOffDelayChanged: lockedScreenOffDelayFile.setText(String(root.lockedScreenOffDelay))
    onSuspendTimeoutChanged: suspendTimeoutFile.setText(String(root.suspendTimeout))

    IpcHandler {
        target: "idle"
        function setLock(v: real): void { root.setLockTimeout(v) }
        function setScreenOff(v: real): void { root.setScreenOffDelay(v) }
        function setLockedScreenOff(v: real): void { root.setLockedScreenOffDelay(v) }
        function setSuspend(v: real): void { root.setSuspendTimeout(v) }
    }

    FileView {
        id: lockTimeoutFile
        path: Quickshell.env("HOME") + "/.cache/sharkshell/lock-timeout"
        watchChanges: true
        printErrors: false
        onLoaded: {
            const v = parseInt(text().trim())
            if (!isNaN(v)) root.lockTimeout = Math.min(1800, Math.max(0, v))
        }
        onFileChanged: reload()
    }

    FileView {
        id: screenOffDelayFile
        path: Quickshell.env("HOME") + "/.cache/sharkshell/screenoff-delay"
        watchChanges: true
        printErrors: false
        onLoaded: {
            const v = parseInt(text().trim())
            if (!isNaN(v)) root.screenOffDelay = Math.min(1800, Math.max(0, v))
        }
        onFileChanged: reload()
    }

    FileView {
        id: lockedScreenOffDelayFile
        path: Quickshell.env("HOME") + "/.cache/sharkshell/locked-screenoff-delay"
        watchChanges: true
        printErrors: false
        onLoaded: {
            const v = parseInt(text().trim())
            if (!isNaN(v)) root.lockedScreenOffDelay = Math.min(3600, Math.max(-1, v))
        }
        onFileChanged: reload()
    }

    FileView {
        id: suspendTimeoutFile
        path: Quickshell.env("HOME") + "/.cache/sharkshell/suspend-timeout"
        watchChanges: true
        printErrors: false
        onLoaded: {
            const v = parseInt(text().trim())
            if (!isNaN(v)) root.suspendTimeout = Math.min(3600, Math.max(0, v))
        }
        onFileChanged: reload()
    }

    function toggle() {
        enabled = !enabled
    }

    IdleMonitor {
        id: nativeIdle
        enabled: root.enabled
        timeout: 1
        respectInhibitors: true
        onIsIdleChanged: if (!isIdle) root.markActive()
    }

    Process {
        id: activityWatch
        running: root.enabled
        command: Daemon.guarded(["sh", "-c", "command -v mmsg >/dev/null 2>&1 && exec mmsg watch all-devices || exit 0"])
        stdout: SplitParser {
            onRead: _ => root.markActive()
        }
    }

    Connections {
        target: Daemon
        function onMessage(msg) {
            if (msg && msg.type === "activity" && root.enabled)
                root.markActive()
        }
    }

    Connections {
        target: LockState
        function onLockedChanged() {
            root._offSeconds = 0
            root.screenOffStageArmed = true
            if (LockState.locked) {
                root.undimScreen()
            } else {
                root._idleSeconds = 0
                root.lockStageArmed = true
                root.undimScreen()
                root._setScreen(false)
            }
        }
    }

    Timer {
        interval: root.gameMode ? 10000 : 12000
        running: root.enabled
        repeat: true
        triggeredOnStart: true
        onTriggered: {
            gameCheck.running = true
            if (!root.mediaPlaying)
                audioCheck.running = true
            procCheck.running = true
        }
    }

    Process {
        id: mkdirProc
        running: true
        command: ["bash", "-c", "mkdir -p \"$HOME/.cache/sharkshell\""]
    }

    Process {
        id: gameCheck
        command: ["sh", "-c", "command -v gamemoded >/dev/null 2>&1 && gamemoded -s 2>/dev/null | grep -qi 'is active'"]
        onExited: (exitCode) => {
            root.gameMode = exitCode === 0
        }
    }

    Process {
        id: audioCheck
        command: ["sh", "-c", "pw-dump 2>/dev/null | awk '/^  \\{$/ { b=\"\"; f=1; next } /^  \\},?$/ { if (f && b ~ /\"media.class\"[[:space:]]*:[[:space:]]*\"Stream\\/Output\\/Audio\"/ && b ~ /\"state\"[[:space:]]*:[[:space:]]*\"running\"/ && b !~ /\"pulse.corked\"[[:space:]]*:[[:space:]]*true/ && b !~ /\"node.name\"[[:space:]]*:[[:space:]]*\"alsa_(playback|capture)\\./) { print \"P\"; exit } f=0; next } f { b = b \"\\n\" $0 }' | grep -q P"]
        onExited: (exitCode) => {
            root.audioActive = (exitCode === 0)
        }
    }

    Process {
        id: procCheck
        command: ["sh", "-c", "t=0; o=0; for f in /proc/[0-9]*/comm; do read -r c < \"$f\" 2>/dev/null || continue; case $c in nh|nix|nixos-rebuild) t=1;; opencode|.opencode*) o=1;; esac; done; echo \"$t $o\""]
        stdout: SplitParser {
            onRead: line => {
                const p = String(line).trim().split(" ")
                root.taskRunning = p[0] === "1"
                root.opencodeRunning = p[1] === "1"
            }
        }
    }

    Timer {
        id: idleClock
        interval: 1000
        running: root.enabled
        repeat: true
        onTriggered: {
            if (!nativeIdle.isIdle) {
                root._idleSeconds = 0
                root._offSeconds = 0
                return
            }
            if (LockState.locked) {
                if (root.sessionInhibited)
                    root._idleSeconds = 0
                else
                    root._idleSeconds += 1
                root._offSeconds += 1
                if (root._lockedScreenOffSec > 0 && root._offSeconds >= Math.max(0, root._lockedScreenOffSec - root.dimTimeout))
                    root.dimScreen()
                if (root.screenOffStageArmed && root._lockedScreenOffSec > 0 && root._offSeconds >= root._lockedScreenOffSec) {
                    root._setScreen(true)
                    root.screenOffStageArmed = false
                }
                if (!root.sessionInhibited && root.suspendStageArmed && root.suspendTimeout > 0 && root._idleSeconds >= root.suspendTimeout) {
                    suspendProc.running = true
                    root.suspendStageArmed = false
                }
                return
            }
            if (root.inhibited) {
                root._idleSeconds = 0
                root._offSeconds = 0
                root.lockStageArmed = true
                root.screenOffStageArmed = true
                root.suspendStageArmed = true
                return
            }
            root._idleSeconds += 1
            root._offSeconds += 1
            if (root.sessionInhibited) {
                root.lockStageArmed = true
                root.screenOffStageArmed = true
                root.suspendStageArmed = true
                return
            }
            if (root.lockStageArmed && root.lockTimeout > 0 && root._idleSeconds >= root.lockTimeout) {
                LockState.locked = true
                root.lockStageArmed = false
            }
            if (root.screenOffStageArmed && root._screenOffSec > 0 && root._offSeconds >= root._screenOffSec) {
                root._setScreen(true)
                root.screenOffStageArmed = false
            }
            if (root.suspendStageArmed && root.suspendTimeout > 0 && root._idleSeconds >= root.suspendTimeout) {
                suspendProc.running = true
                root.suspendStageArmed = false
            }
        }
    }

    Process { id: suspendProc; command: ["systemctl", "suspend"] }
}
