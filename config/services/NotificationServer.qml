pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Services.Notifications

Scope {
  id: root

  property bool dnd: false
  property var notifications: []
  property var hiddenToasts: []

  property int meaningfulCount: 0
  property int revision: 0
  property int _localSeq: -1

  function isMeaningful(n) {
    if (!n) return false
    const s = (n.summary || "").trim()
    const b = (n.body || "").trim()
    const im = n.image ? String(n.image) : ""
    return s !== "" || b !== "" || im !== ""
  }

  ListModel { id: popupModel }
  property alias popupModel: popupModel

  ListModel { id: centerModel }
  property alias centerModel: centerModel

  function centerIndex(id) {
    for (let i = 0; i < centerModel.count; i++)
      if (centerModel.get(i).notifId === id) return i
    return -1
  }

  function centerRemove(id) {
    const i = centerIndex(id)
    if (i >= 0) {
      centerModel.remove(i)
      root.revision++
    }
  }

  function centerInsert(notif) {
    centerRemove(notif.id)
    centerModel.insert(0, {
      notifId: notif.id,
      app: notif.appName || notif.desktopEntry || "notification",
      desktopEntry: notif.desktopEntry || "",
      appName: notif.appName || "",
      appIcon: notif.appIcon || "",
      summary: notif.summary || "",
      body: notif.body || "",
      urgency: notif.urgency ?? 1,
      expireTimeout: notif.expireTimeout ?? 0,
      image: notif.image || "",
      time: root.stamp()
    })
    root.revision++
  }

  function stamp() {
    const d = new Date()
    const pad = n => String(n).padStart(2, "0")
    return pad(d.getHours()) + ":" + pad(d.getMinutes())
  }

  function collectActions(notif) {
    const out = []
    if (notif && notif.actions) {
      for (let i = 0; i < notif.actions.length; i++) {
        const a = notif.actions[i]
        if (!a || a.identifier === "default")
          continue
        out.push({ id: a.identifier, text: a.text || a.identifier })
      }
    }
    return out
  }

  function actionFor(id, actId) {
    const live = root.notifications.find(n => n && n.id === id) || null
    if (!live || !live.actions)
      return null
    for (let i = 0; i < live.actions.length; i++) {
      const a = live.actions[i]
      if (a && a.identifier === actId)
        return a
    }
    return null
  }

  function invokeAction(id, actId) {
    const a = root.actionFor(id, actId)
    if (!a)
      return
    try { a.invoke() } catch (e) {}
    root.dismissById(id)
  }

  NotificationServer {
    keepOnReload: true
    actionsSupported: true
    bodySupported: true
    imageSupported: true

    onNotification: notif => {
      notif.tracked = true
      if (!root.isMeaningful(notif))
        return
      root.notifications = root.notifications.filter(n => n && n.id !== notif.id)
      root.notifications = [notif, ...root.notifications]
      root.meaningfulCount = root.notifications.length
      root.centerInsert(notif)
      if ((root.dnd && notif.urgency !== NotificationUrgency.Critical) || ControlState.open || ClockState.open || SettingsState.open) {
        root.hiddenToasts = [...root.hiddenToasts, notif.id]
        return
      }
      addPopup(notif)
    }
  }

  function send(appName, appIcon, summary, body, urgency, expireTimeout) {
    const id = root._localSeq--
    const notif = {
      id: id,
      appName: appName || "",
      desktopEntry: "",
      appIcon: appIcon || "",
      summary: summary || "",
      body: body || "",
      urgency: urgency === undefined ? 1 : urgency,
      expireTimeout: expireTimeout === undefined ? 0 : expireTimeout,
      image: "",
      actions: [],
      local: true,
      dismiss: function() {}
    }
    root.notifications = [notif, ...root.notifications.filter(n => n && n.id !== id)]
    root.meaningfulCount = root.notifications.length
    root.centerInsert(notif)
    if ((root.dnd && notif.urgency !== NotificationUrgency.Critical) || ControlState.open || ClockState.open || SettingsState.open) {
      root.hiddenToasts = [...root.hiddenToasts, id]
      return id
    }
    root.addPopup(notif)
    return id
  }

  function addPopup(notif) {
    popupModel.insert(0, {
      notifId: notif.id,
      app: notif.appName || notif.desktopEntry || "notification",
      desktopEntry: notif.desktopEntry || "",
      appName: notif.appName || "",
      appIcon: notif.appIcon || "",
      summary: notif.summary || "",
      body: notif.body || "",
      urgency: notif.urgency ?? 1,
      expireTimeout: notif.expireTimeout ?? 0,
      image: notif.image || "",
      time: root.stamp(),
      actions: root.collectActions(notif),
      leaving: false
    })
    while (popupModel.count > 4)
      popupModel.remove(popupModel.count - 1)
    if (popupModel.count > 3) {
      for (var i = popupModel.count - 1; i >= 0; i--) {
        if (!popupModel.get(i).leaving) {
          if (i === 0) popupModel.remove(0)
          else popupModel.setProperty(i, "leaving", true)
          break
        }
      }
    }
  }

  function findPopupIndex(id) {
    for (let i = 0; i < popupModel.count; i++)
      if (popupModel.get(i).notifId === id) return i
    return -1
  }

  function removePopup(id) {
    const i = findPopupIndex(id)
    if (i >= 0) popupModel.remove(i)
    root.hiddenToasts = root.hiddenToasts.filter(x => x !== id)
  }

  function hideAllPopups() {
    popupModel.clear()
  }

  function dismiss(notif) {
    if (!notif)
      return
    try { notif.dismiss() } catch (e) {}
    root.notifications = root.notifications.filter(n => n && n.id !== notif.id)
    root.meaningfulCount = root.notifications.length
    root.centerRemove(notif.id)
    root.hiddenToasts = root.hiddenToasts.filter(x => x !== notif.id)
    const i = findPopupIndex(notif.id)
    if (i >= 0 && !popupModel.get(i).leaving)
      popupModel.setProperty(i, "leaving", true)
  }

  function dismissById(id) {
    const live = root.notifications.find(n => n && n.id === id) || null
    if (live) root.dismiss(live)
    else {
      root.centerRemove(id)
      root.hiddenToasts = root.hiddenToasts.filter(x => x !== id)
    }
    const i = findPopupIndex(id)
    if (i >= 0 && !popupModel.get(i).leaving)
      popupModel.setProperty(i, "leaving", true)
  }

  function clearAll() {
    root.notifications.forEach(n => { try { n.dismiss() } catch (e) {} })
    root.notifications = []
    root.meaningfulCount = 0
    root.centerModel.clear()
    root.revision++
    root.hiddenToasts = []
    popupModel.clear()
  }

  function setDnd(enabled) {
    root.dnd = enabled
    if (enabled) {
      for (let i = 0; i < popupModel.count; i++) {
        const row = popupModel.get(i)
        const live = root.notifications.find(n => n && n.id === row.notifId)
        if (!(live && live.urgency === NotificationUrgency.Critical))
          root.hiddenToasts = [...root.hiddenToasts, row.notifId]
      }
      popupModel.clear()
    }
  }

  function toggleDnd() { root.setDnd(!root.dnd) }

  function defaultAction(live) {
    if (!live || !live.actions)
      return null
    const acts = live.actions
    for (let i = 0; i < acts.length; i++) {
      const a = acts[i]
      if (!a)
        continue
      const text = String(a.text || "").toLowerCase()
      if (a.identifier === "default" || text === "view" || text === "open")
        return a
    }
    return null
  }

  function activate(id) {
    const live = root.notifications.find(n => n && n.id === id) || null
    if (!live)
      return false
    const action = root.defaultAction(live)
    if (action) {
      try {
        action.invoke()
      } catch (e) {
        console.log("[notif] default action failed:", e)
      }
    }
    AppFocus.focusPid(-1, live.desktopEntry || live.appName)
    return !!action
  }

  function focusPopup(id) {
    root.activate(id)
  }
}
