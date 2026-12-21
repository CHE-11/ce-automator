﻿// WebView2 exposes Document PiP but can reject requestWindow with "Internal error: no window".
// A same-origin child lets Teams mount its own meeting controls without rejoining the call.
(() => {
  if (window !== top || !["https://teams.microsoft.com", "https://teams.cloud.microsoft", "https://teams.live.com"].includes(location.origin)) return;
  const pip = window.documentPictureInPicture;
  let child = null;
  let autoHandler = null;
  let automatic = false;
  let autoTimer;
  let actionDelivered = false;
  let reported = false;
  let inCall = false;
  const host = window.__ceHost || window.chrome?.webview;

  function report() {
    const live = !!(inCall || child || pip?.window || document.pictureInPictureElement);
    if (live === reported) return;
    host?.postMessage(JSON.stringify({ type: "ce-meeting-live", live }));
    reported = live;
  }

  function closeChild() {
    const old = child;
    child = null;
    if (old && !old.closed) old.close();
    report();
  }

  function cancelAuto() {
    clearTimeout(autoTimer);
    actionDelivered = false;
    automatic = false;
  }

  function openChild(options = {}) {
    if (child && !child.closed) return child;
    const width = Math.min(960, Math.max(240, Number(options.width) || 400));
    const height = Math.min(720, Math.max(160, Number(options.height) || 300));
    const w = window.open("about:blank#ce-meeting-pip", "_blank", "popup,width=" + width + ",height=" + height);
    if (!w) throw new DOMException("Meeting window blocked", "NotAllowedError");
    child = w;
    w.document.title = "Teams meeting";
    w.addEventListener("pagehide", () => {
      if (child === w) {
        child = null;
        report();
      }
    }, { once: true });
    report();
    return w;
  }

  if (pip) {
    const request = pip.requestWindow.bind(pip);
    const getWindow = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(pip), "window").get;
    Object.defineProperty(pip, "window", {
      configurable: true,
      get: () => child && !child.closed ? child : getWindow.call(pip)
    });
    pip.requestWindow = async (options) => {
      if (child && !child.closed) return child;
      // Avoid waiting for native PiP on a hidden WebView2 controller.
      // Use the browser-managed window directly during a meeting tab switch.
      if (document.hidden && !inCall) update();
      if (document.hidden && inCall) {
        automatic = true;
        clearTimeout(autoTimer);
      } else {
        try {
          return await request(options);
        } catch (error) {
          if (error.name !== "InvalidStateError" || !/no window/i.test(error.message)) throw error;
        }
      }
      const w = openChild(options);
      pip.dispatchEvent(new DocumentPictureInPictureEvent("enter", { window: w }));
      return w;
    };
  }

  // Embedded controllers do not always deliver the media session auto-PiP action.
  const session = navigator.mediaSession;
  if (session) {
    const set = session.setActionHandler.bind(session);
    session.setActionHandler = (action, handler) => {
      if (action !== "enterpictureinpicture") return set(action, handler);
      const wrapped = handler && ((details) => {
        if (document.hidden) {
          if (actionDelivered || pip?.window || document.pictureInPictureElement) return;
          actionDelivered = true;
          clearTimeout(autoTimer);
          update();
        }
        return handler(details);
      });
      set(action, wrapped);
      autoHandler = wrapped;
    };
  }

  function update() {
    if (child?.closed) child = null;
    const active = !!document.querySelector('#hangup-button,[data-tid="call-hangup"],[data-tid="hangup-button"]');
    if (inCall && !active) {
      cancelAuto();
      closeChild();
    }
    inCall = active;
    report();
  }

  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) {
      if (automatic) closeChild();
      cancelAuto();
      return;
    }
    update();
    if (!inCall || !autoHandler || actionDelivered || child || pip?.window || document.pictureInPictureElement) return;
    clearTimeout(autoTimer);
    autoTimer = setTimeout(async () => {
      if (document.hidden && inCall && autoHandler && !pip?.window && !document.pictureInPictureElement) {
        try {
          await autoHandler({ action: "enterpictureinpicture", enterPictureInPictureReason: "contentoccluded" });
        } catch (error) {
          console.warn("Teams auto-PiP failed", error);
        }
      }
    }, 300);
  });
  window.addEventListener("pagehide", () => {
    cancelAuto();
    closeChild();
  });
  setInterval(update, 1000);
})();
