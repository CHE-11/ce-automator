// Called by WebView2 at ContentLoading for an enabled site only.
((site, hideListings = true) => {
  const host = location.hostname.toLowerCase().replace(/\.+$/, "");
  if (host !== site && !host.endsWith("." + site)) return;
  const flag = "data-ce-sponsored";
  const marked = "[" + flag + "]";
  const amazon = site === "amazon.com";
  const outlook = site === "outlook.com" || site === "outlook.live.com";
  const card = outlook
    ? "#MailList #OwaContainer"
    : amazon
    ? ".s-result-item"
    : '[data-testid="sponsored-listing"], [data-testid="sponsored-three-sku"], li.slContainer, .product-list-item';
  const explicit = amazon
    ? ".AdHolder"
    : '[data-testid="sponsored-listing"], [data-testid="sponsored-three-sku"]';
  const labels = amazon
    ? '.puis-sponsored-label-text, .s-sponsored-label-info-icon, [aria-label^="Sponsored ad from " i], ' +
      '[aria-label^="Sponsored Ad - " i], [aria-label^="View Sponsored information" i], ' +
      '[aria-label="Leave feedback on Sponsored ad" i], [aria-label^="Sponsored video," i]'
    : ".sponsored, .sponsored-content";

  function sponsored(item) {
    if (!item.matches(card)) return false;
    if (outlook) {
      // Outlook places the ad badge beside its menu, outside the virtual message list.
      if (item.closest('[data-testid="virtuoso-item-list"], [role="option"], [data-convid]')) return false;
      for (const menu of item.querySelectorAll('button[aria-haspopup="true"]')) {
        const badge = menu.previousElementSibling;
        if (badge?.matches("div") && badge.textContent.trim() === "Ad") return true;
      }
      return false;
    }
    if (item.matches(explicit)) return true;
    // A label inside a nested result belongs to that result, not its parent widget.
    for (const label of item.querySelectorAll(labels)) {
      if (label.closest(card) === item) return true;
    }
    return false;
  }

  let count = 0;
  let message;
  function notify() {
    if (count === 1) {
      const toast = document.createElement("div");
      toast.id = "ce-sponsored-toast";
      toast.style.cssText = "all:initial!important;position:fixed!important;bottom:20px!important;" +
        "right:20px!important;z-index:2147483647!important;pointer-events:none!important";
      message = document.createElement("div");
      message.id = "ce-sponsored-message";
      message.setAttribute("role", "status");
      message.style.cssText = "background:#27272a;color:#fafafa;border:1px solid #52525b;" +
        "border-radius:12px;padding:12px 16px;box-shadow:0 6px 24px #0004;font:500 14px/20px system-ui";
      toast.attachShadow({ mode: "open" }).append(message);
      document.body.append(toast);
      setTimeout(() => {
        toast.remove();
        message = null;
      }, 3000);
    }
    const noun = outlook ? "inbox ad" : "sponsored listing";
    if (message) message.textContent = "Hiding " + count + " " + noun + (count === 1 ? "" : "s");
  }

  function watchPlacements(placement, attributeFilter, removeSlot) {
    function removePlacements(root) {
      if (root.nodeType !== 1 || !root.isConnected) return;
      if (root.matches(placement)) return removeSlot(root);
      for (const slot of root.querySelectorAll(placement)) removeSlot(slot);
    }
    const displays = new MutationObserver((changes) => {
      for (const change of changes) {
        if (change.type === "attributes" && change.target.matches(placement)) removeSlot(change.target);
        for (const node of change.addedNodes) removePlacements(node);
      }
    });
    displays.observe(document.body, { childList: true, subtree: true, attributeFilter });
    removePlacements(document.body);
  }

  function removeOutlookSidebar(slot) {
    if (!slot.isConnected || !/^owaadbar\d+$/.test(slot.id)) return;
    // The ad, Ad Choices and tracking pixel share a panel inside a dedicated column.
    // Stop at any shared wrapper so a changed layout can't remove the reading pane.
    const holder = slot.parentElement;
    const panel = holder?.parentElement;
    if (!slot.matches("div:only-child") || !holder?.matches("div") || !panel?.matches("div")) {
      slot.remove();
      return;
    }
    const extras = [...panel.children].filter(child => child !== holder);
    const adExtras = 'img[src*="/ads/adbarmetrochoice.svg"], img[aria-label="Set your advertising preferences" i], img[src="https://c.live.com/c.gif"]';
    if (extras.some(child => !child.querySelector(adExtras))) {
      holder.remove();
      return;
    }
    const column = panel.parentElement;
    const block = panel.matches(":only-child") && column?.matches("div") ? column : panel;
    block.remove();
  }

  function start() {
    if (document.getElementById("ce-sponsored-style")) return;
    const style = document.createElement("style");
    style.id = "ce-sponsored-style";
    if (hideListings) style.textContent = marked + "{display:none!important}";
    document.head.append(style);

    if (outlook) {
      watchPlacements('div[id^="owaadbar"]', ["id"], removeOutlookSidebar);
    } else if (site === "bestbuy.com") {
      const placement = '[data-component-name="DisplayAdUniversalPlacement"]';
      // Only collapse dedicated ad slots while empty. Best Buy recycles virtual rows.
      style.textContent += `
        [data-ce-display-slot]:empty,
        .show-more-virtual-full-width:has(> [data-ce-display-slot]:only-child:empty) {
          display: none !important;
        }`;
      function removeSlot(slot) {
        if (!slot.isConnected) return;
        const parent = slot.parentElement;
        if (parent?.matches(".pencil-banner-slot, .product-list-item.full-width")) {
          parent.setAttribute("data-ce-display-slot", "");
        }
        slot.remove();
      }
      watchPlacements(placement, ["data-component-name"], removeSlot);
    }
    if (!hideListings) return;
    // Each virtual row is a separate grid. Let only its remaining cards create columns.
    if (site === "bestbuy.com") {
      style.textContent += `
        .show-more-virtual-grid-item > .product-grid-view-container:has(> [data-ce-sponsored]) {
          grid-template-columns: none !important;
          grid-auto-flow: column;
          grid-auto-columns: minmax(0, 1fr);
        }`;
    }
    const candidates = card + ", " + marked;
    const pending = new Set();
    const counted = new WeakSet();
    function collect(root) {
      if (root.nodeType !== 1) return;
      if (root.matches(candidates)) pending.add(root);
      for (const item of root.querySelectorAll(candidates)) pending.add(item);
    }

    let scheduled = false;
    function flush() {
      scheduled = false;
      for (const item of pending) {
        if (!item.isConnected) continue;
        const hide = !item.parentElement?.closest(marked) && sponsored(item);
        if (hide === item.hasAttribute(flag)) continue;
        const visible = hide && !counted.has(item) && getComputedStyle(item).display !== "none";
        item.toggleAttribute(flag, hide);
        // Re-evaluate children when a group becomes sponsored or is recycled.
        for (const child of item.querySelectorAll(candidates)) pending.add(child);
        if (visible && getComputedStyle(item).display === "none") {
          counted.add(item);
          count++;
          notify();
        }
      }
      pending.clear();
    }

    const observer = new MutationObserver((changes) => {
      for (const change of changes) {
        const target = change.type === "characterData" ? change.target.parentElement : change.target;
        const owner = target?.closest(candidates);
        if (owner) pending.add(owner);
        if (change.type === "attributes" && owner === change.target) {
          const parent = owner.parentElement?.closest(candidates);
          if (parent) pending.add(parent);
        }
        for (const node of change.addedNodes) collect(node);
      }
      if (pending.size && !scheduled) {
        scheduled = true;
        requestAnimationFrame(flush);
      }
    });
    observer.observe(document.body, {
      childList: true, subtree: true, attributes: true,
      characterData: outlook,
      attributeFilter: outlook ? ["id", "aria-haspopup"] : ["class", "data-testid", "aria-label"],
    });
    collect(document.body);
    flush();
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start, { once: true });
  else if (document.body) start();
})
