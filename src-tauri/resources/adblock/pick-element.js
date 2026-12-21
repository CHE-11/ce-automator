// Run in the tab's isolated world. Only the browser popup can save a selection.
((host) => {
  if (!/^https?:$/.test(location.protocol) || location.hostname.toLowerCase().replace(/\.+$/, "") !== host) {
    throw new Error("This tab changed sites. Reopen the ad blocker.");
  }
  globalThis.__ceCancelAdPick?.();
  const unique = (selector, node) => {
    const found = document.querySelectorAll(selector);
    return found.length === 1 && found[0] === node;
  };
  function anchor(node) {
    // Skip UUIDs and generated numeric IDs. Prefer semantic attributes to hashed classes.
    if (node.id && !/\d{6}|[a-f\d]{8}-[a-f\d]{4}-/i.test(node.id)) {
      const id = "#" + CSS.escape(node.id);
      if (unique(id, node)) return id;
    }
    for (const attr of ["data-testid", "data-ad-slot", "data-component-name", "aria-label", "role"]) {
      const value = node.getAttribute(attr);
      if (!value || value.length > 80) continue;
      const selector = node.localName + "[" + attr + '="' + CSS.escape(value) + '"]';
      if (unique(selector, node)) return selector;
    }
    return "";
  }
  function path(node) {
    const parts = [];
    for (let current = node; current && current !== document.body; current = current.parentElement) {
      const key = anchor(current);
      if (key) return [key, ...parts].join(" > ");
      let part = current.localName;
      const name = [...current.classList].find(value => value.length < 64 && /[-_]|ad|banner|promo/i.test(value));
      if (name) part += "." + CSS.escape(name);
      if (name && unique([part, ...parts].join(" > "), node)) return [part, ...parts].join(" > ");
      const siblings = [...current.parentElement.children].filter(child => child.localName === current.localName);
      if (siblings.length > 1) part += ":nth-of-type(" + (siblings.indexOf(current) + 1) + ")";
      parts.unshift(part);
    }
    return ["body", ...parts].join(" > ");
  }
  function choices(target) {
    const result = [];
    let inside = "";
    for (let node = target; node && node !== document.body && node !== document.documentElement; node = node.parentElement) {
      const key = anchor(node);
      const around = inside && node.localName + ":has(> " + inside + ")";
      // Growing from an ad iframe should keep its stable slot as the anchor.
      const selector = key || (around && unique(around, node) ? around : path(node));
      if (selector.length <= 1024 && unique(selector, node)) result.push(selector);
      inside = key || (inside && node.localName + " > " + inside);
    }
    return result;
  }
  return new Promise(resolve => {
    const shield = document.createElement("div");
    shield.id = "ce-adblock-picker";
    shield.style.cssText = "all:initial!important;position:fixed!important;inset:0!important;z-index:2147483647!important;cursor:crosshair!important";
    const shadow = shield.attachShadow({ mode: "closed" });
    const box = document.createElement("div");
    box.style.cssText = "position:fixed;pointer-events:none;box-sizing:border-box;border:2px solid #38bdf8;background:#38bdf82b;border-radius:3px;display:none";
    shadow.append(box);
    document.documentElement.append(shield);
    const controller = new AbortController();
    const options = { capture: true, signal: controller.signal };
    const timer = setTimeout(cancel, 120000);
    function finish(choices) {
      controller.abort();
      clearTimeout(timer);
      shield.remove();
      delete globalThis.__ceCancelAdPick;
      resolve({ choices });
    }
    function cancel() { finish([]); }
    globalThis.__ceCancelAdPick = cancel;
    function under(event) {
      // Intercept the click even when the target is a cross-origin ad iframe.
      const target = document.elementsFromPoint(event.clientX, event.clientY).find(el => el !== shield);
      return target && document.body.contains(target) && target !== document.body ? target : null;
    }
    shield.addEventListener("pointermove", event => {
      const rect = under(event)?.getBoundingClientRect();
      box.style.display = rect ? "block" : "none";
      if (rect) Object.assign(box.style, {
        left: rect.x + "px", top: rect.y + "px", width: rect.width + "px", height: rect.height + "px",
      });
    }, options);
    window.addEventListener("keydown", event => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      cancel();
    }, options);
    for (const name of ["pointerdown", "pointerup", "mousedown", "mouseup", "click", "contextmenu"]) {
      window.addEventListener(name, event => {
        event.stopImmediatePropagation();
        event.preventDefault();
        if (name === "contextmenu") return cancel();
        if (name !== "click") return;
        const target = under(event);
        if (target) finish(choices(target));
      }, options);
    }
    window.addEventListener("pagehide", cancel, options);
  });
})
