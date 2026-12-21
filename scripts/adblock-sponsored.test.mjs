// Run with Run Dev Hidden ready. Use WebView2's real selectors, styles and
// mutation delivery inside a disposable iframe, without loading a store.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const script = readFileSync(new URL("../src-tauri/resources/adblock/sponsored.js", import.meta.url), "utf8");
const port = process.env.CE_PASSAGE_PORT || 1434;

async function fixture(site, html, scenario, hostname = "www." + site, hideListings = true) {
  const expression = `(async () => {
    const frame = document.createElement("iframe");
    frame.id = "ce-sponsored-test";
    frame.style.cssText = "position:fixed;left:-2000px;width:800px;height:400px";
    document.body.append(frame);
    try {
      return await (async (document, location) => {
        document.body.innerHTML = ${JSON.stringify(html)};
        const placements = [...document.querySelectorAll('[data-component-name="DisplayAdUniversalPlacement"]')];
        const getComputedStyle = document.defaultView.getComputedStyle.bind(document.defaultView);
        const requestAnimationFrame = queueMicrotask;
        const timers = [];
        const setTimeout = (fn, ms) => timers.push({fn, ms});
        const settle = () => new Promise(resolve => window.setTimeout(resolve, 20));
        const hidden = () => [...document.querySelectorAll("[data-ce-sponsored]")]
          .filter(e => getComputedStyle(e).display === "none").map(e => e.id);
        const toast = () => document.getElementById("ce-sponsored-toast")?.shadowRoot.textContent ?? null;
        const mount = () => {
          ${script}(${JSON.stringify(site)}, ${hideListings});
        };
        mount();
        mount();
        await settle();
        return await (${scenario})({document, hidden, toast, timers, settle, placements});
      })(frame.contentDocument, {hostname: ${JSON.stringify(hostname)}});
    } finally {
      frame.remove();
    }
  })()`;
  const response = await fetch(`http://127.0.0.1:${port}/call/eval`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ label: "ui", expression }),
  });
  const data = await response.json();
  assert.ok(data.ok, data.error);
  return data.result;
}

const amazon = `<div id="brand" class="s-result-item AdHolder"><a aria-label="Sponsored ad from Store"></a></div>
<div id="organic" class="s-result-item">Sponsored research book</div>
<div id="mixed" class="s-result-item"><div id="paid" class="s-result-item"><span class="puis-sponsored-label-text">Sponsored</span></div></div>`;
const bestBuy = `<div id="group" data-testid="sponsored-three-sku"><div class="product-list-item"><div class="sponsored">Sponsored</div></div></div>
<ul><li id="paid" data-testid="sponsored-listing"><div class="sponsored-content">Product</div></li>
<li id="organic" class="product-list-item">Sponsored research book</li></ul>`;

for (const [site, html, group] of [["amazon.com", amazon, "brand"], ["bestbuy.com", bestBuy, "group"]]) {
  test(site + " hides only sponsored cards and groups, counting each once", async () => {
    const result = await fixture(site, html, ({ hidden, toast, timers }) => [hidden(), toast(), timers.length]);
    assert.deepEqual(result, [[group, "paid"], "Hiding 2 sponsored listings", 1]);
  });
}

test("Outlook hides a late inbox ad and leaves real messages visible", async () => {
  const html = `<div id="MailList"><div role="listbox">
    <div id="slot"></div>
    <div data-testid="virtuoso-item-list"><div role="option" data-convid="mail">
      <div>Ad</div><button aria-haspopup="true"></button>
    </div></div>
  </div></div>`;
  const result = await fixture("outlook.live.com", html, async ({ document, hidden, toast, settle }) => {
    const slot = document.getElementById("slot");
    slot.innerHTML = '<div id="OwaContainer"><div><div> Ad </div><button aria-haspopup="true"></button></div></div>';
    await settle();
    const values = [hidden(), toast(), slot.offsetHeight, document.querySelector("[data-convid]").offsetHeight > 0];
    slot.querySelector("button").previousElementSibling.firstChild.data = "Address";
    await settle();
    return [...values, hidden()];
  }, "outlook.live.com");
  assert.deepEqual(result, [["OwaContainer"], "Hiding 1 inbox ad", 0, true, []]);
});

test("Outlook removes the whole sidebar and recovers its width with inbox filtering off", async () => {
  const html = `<main style="display:flex;width:700px">
    <section id="MailList" style="flex:1"><div id="OwaContainer"><div>Ad</div><button aria-haspopup="true"></button></div></section>
    <div class="random" style="width:305px"><div class="other">
      <div><div aria-label="advertisement" id="owaadbar0"><div id="div_utif_owaadbar0"><iframe></iframe></div></div></div>
      <div><div>Ad</div><div><img aria-label="Set your advertising preferences"></div><span>Ad Choices</span></div>
      <div><img srcset="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw== 1x" src="https://c.live.com/c.gif"></div>
    </div></div>
  </main>`;
  const result = await fixture("outlook.live.com", html, ({ document, hidden, toast }) => {
    const main = document.querySelector("main");
    return [main.childElementCount, document.getElementById("MailList").offsetWidth,
      main.querySelector("#OwaContainer").offsetHeight > 0, hidden(), toast()];
  }, "outlook.live.com", false);
  assert.deepEqual(result, [1, 700, true, [], null]);
});

test("Outlook removes recreated ad columns and preserves shared content and lookalike IDs", async () => {
  const result = await fixture("outlook.com", '<div id="reader">Mail</div><div id="owaadbarPreview">Preview</div>',
    async ({ document, settle, toast }) => {
      const column = document.createElement("div");
      column.innerHTML = '<div><div><div id="owaadbar2"></div></div></div>';
      document.body.append(column);
      await settle();
      const removed = !column.isConnected;
      column.className = "changed";
      document.body.append(column);
      await settle();
      const reader = document.getElementById("reader");
      reader.insertAdjacentHTML("beforeend", '<span>Message</span><div><div id="pending"></div></div>');
      document.getElementById("pending").id = "owaadbar3";
      await settle();
      return [removed, column.isConnected, reader.isConnected, reader.childElementCount,
        reader.textContent, document.getElementById("owaadbarPreview").textContent, toast()];
    });
  assert.deepEqual(result, [true, false, true, 1, "MailMessage", "Preview", null]);
});

test("late insertions, recycling and dismissal do not repeat the toast", async () => {
  const result = await fixture("amazon.com", "<main>Sponsored</main>", async ({ document, hidden, toast, timers, settle }) => {
    const values = [hidden(), toast()];
    const card = document.createElement("div");
    card.id = "late";
    card.className = "s-result-item";
    card.innerHTML = '<span aria-label="View Sponsored information"></span>';
    document.body.append(card);
    await settle();
    values.push(hidden(), toast(), timers[0].ms);
    timers[0].fn();
    card.textContent = "Organic";
    await settle();
    values.push(hidden(), toast());
    const next = card.cloneNode();
    next.id = "second";
    next.classList.add("AdHolder");
    document.body.append(next);
    await settle();
    values.push(hidden(), toast(), timers.length);
    return values;
  });
  assert.deepEqual(result, [[], null, ["late"], "Hiding 1 sponsored listing", 3000, [], null, ["second"], null, 1]);
});

const billboard = `<div data-component-name="DisplayAdUniversalPlacement" data-component-version="">
  <div class="display-ad-wrapper gridview"><div class="atwb-display-ad" data-version="0.144.0">
    <div class="superBillboardLV display-ad-border" data-testid="sponsored-superBillboardLV">
      <div class="app-container"><div id="gpt-superbillboardlv-position1-1"></div>
      <span class="horizontal-text ad-text">Sponsored</span></div>
    </div>
  </div></div>
</div>`;

test("Best Buy removes complete billboards and empty slots without counting them", async () => {
  const html = `<main>${billboard}<div data-component-name="DisplayAdUniversalPlacement" style="height:250px"></div>
    <button data-component-name="DisplayAdUniversalPlacementPreview">Organic</button></main>`;
  const result = await fixture("bestbuy.com", html, ({ document, placements, toast, timers }) => {
    const main = document.querySelector("main");
    const button = main.querySelector("button");
    button.onclick = () => { button.textContent = "Clicked"; };
    button.click();
    return [placements.length, placements.some(e => e.isConnected), main.childElementCount,
      main.offsetHeight === button.offsetHeight, main.textContent.trim(), toast(), timers.length];
  });
  assert.deepEqual(result, [2, false, 1, true, "Clicked", null, 0]);
});

test("Best Buy removes new, recreated and renamed placements during result updates", async () => {
  const result = await fixture("bestbuy.com", bestBuy, async ({ document, settle, hidden, toast }) => {
    const root = document.createElement("section");
    root.innerHTML = '<div data-component-name="DisplayAdUniversalPlacement" data-component-version="2" class="different" id="other"></div>';
    const slot = root.firstChild;
    document.body.append(root);
    await settle();
    const states = [slot.isConnected];
    root.append(slot);
    await settle();
    states.push(slot.isConnected);
    root.dataset.componentName = "DisplayAdUniversalPlacement";
    await settle();
    return [...states, root.isConnected, hidden(), toast()];
  });
  assert.deepEqual(result, [false, false, false, ["group", "paid"], "Hiding 2 sponsored listings"]);
});

test("display-only mode collapses empty Best Buy rows and preserves sponsored products", async () => {
  const html = `<div class="show-more-virtual-full-width"><div class="product-list-item full-width">${billboard}</div></div>${bestBuy}`;
  const result = await fixture("bestbuy.com", html, ({ document, hidden, toast }) => {
    const row = document.body.firstElementChild;
    const collapsed = row.getClientRects().length === 0;
    row.firstElementChild.textContent = "Reused";
    return [collapsed, row.offsetHeight > 0, !!document.querySelector("#paid"), hidden(), toast()];
  }, "www.bestbuy.com", false);
  assert.deepEqual(result, [true, true, true, [], null]);
});

test("lookalike hosts stay untouched", async () => {
  assert.deepEqual(await fixture("amazon.com", amazon, ({ hidden, toast }) => [hidden(), toast()], "notamazon.com"), [[], null]);
});

test("Best Buy virtual rows reflow after scrolling, sorting and filtering", async () => {
  const html = `<div class="show-more-virtual-grid-item" style="height:40px;overflow:auto">
    <ul class="product-grid-view-container" style="display:grid;grid-template-columns:repeat(3,1fr);width:600px;padding:0;height:100px">
      <li class="product-list-item"><button>Product</button></li>
      <li id="paid" data-testid="sponsored-listing">Ad</li>
      <li class="product-list-item">Organic</li>
    </ul></div>`;
  const result = await fixture("bestbuy.com", html, async ({ document, hidden, settle, timers }) => {
    const grid = document.querySelector("ul");
    const button = grid.querySelector("button");
    let clicked = false;
    button.onclick = () => { clicked = true; };
    button.click();
    const widths = [grid.firstElementChild.offsetWidth, grid.lastElementChild.offsetWidth];
    const scroller = grid.parentElement;
    scroller.scrollTop = 20;
    await settle();
    if (scroller.scrollTop !== 20) throw new Error("Fixture did not scroll");
    const next = document.createElement("li");
    next.id = "new";
    next.dataset.testid = "sponsored-listing";
    const billboard = document.createElement("li");
    billboard.dataset.componentName = "DisplayAdUniversalPlacement";
    grid.prepend(next, billboard);
    grid.append(grid.querySelector("#paid"));
    await settle();
    const sorted = hidden();
    if (billboard.isConnected) throw new Error("Billboard survived sorting");
    grid.replaceChildren(button.parentElement, billboard, next);
    await settle();
    if (billboard.isConnected) throw new Error("Billboard survived filtering");
    return [clicked, widths, sorted, hidden(), button.parentElement.offsetWidth, timers.length];
  });
  assert.deepEqual(result, [true, [300, 300], ["new", "paid"], ["new"], 600, 1]);
});
