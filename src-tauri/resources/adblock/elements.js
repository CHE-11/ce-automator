// Build a separate sheet so sites with restrictive inline-style policies work too.
((host, selectors, preview = false) => {
  if (!/^https?:$/.test(location.protocol) || location.hostname.toLowerCase().replace(/\.+$/, "") !== host) {
    if (preview) throw new Error("This tab changed sites. Reopen the ad blocker.");
    return {};
  }
  // A CSS marker works across the page and the isolated picker world.
  const marker = preview ? "#ce-adblock-preview-marker" : "#ce-adblock-rules-marker";
  const sheets = document.adoptedStyleSheets.filter(sheet => sheet.cssRules[0]?.selectorText !== marker);
  if (!selectors.length) {
    if (sheets.length !== document.adoptedStyleSheets.length) document.adoptedStyleSheets = sheets;
    return {};
  }
  const sheet = new document.defaultView.CSSStyleSheet();
  sheet.insertRule(marker + "{}");
  let matches = 0;
  for (const selector of selectors) {
    try {
      // A trailing selector also catches unfinished brackets that querySelector
      // would silently close at end of input.
      if (!selector.trim() || selector.length > 1024 || /[{}]/.test(selector) ||
          !document.documentElement.matches(selector + ", :root")) throw new Error();
      // Only the selector is editable. Never parse user input as a declaration or script.
      const index = sheet.insertRule(":not(*){}", sheet.cssRules.length);
      const rule = sheet.cssRules[index];
      rule.selectorText = selector;
      if (rule.selectorText === ":not(*)") throw new Error();
      if (document.documentElement.matches(selector) || document.body?.matches(selector)) {
        if (preview) throw new Error("Choose a smaller element than the whole page.");
        continue;
      }
      // Body may not exist at ContentLoading. Protect both roots on later DOM changes too.
      rule.selectorText = ":is(" + rule.selectorText + "):not(html, body)";
      if (preview) {
        matches += document.querySelectorAll(selector).length;
        rule.style.setProperty("outline", "3px solid #38bdf8", "important");
        rule.style.setProperty("outline-offset", "-3px", "important");
      } else {
        rule.style.setProperty("display", "none", "important");
      }
    } catch (error) {
      if (preview) {
        document.adoptedStyleSheets = sheets;
        throw new Error(error.message.startsWith("Choose") ? error.message : "Enter a valid CSS selector.");
      }
      // One obsolete selector must not prevent other rules from loading.
    }
  }
  document.adoptedStyleSheets = [...sheets, sheet];
  if (preview) {
    setTimeout(() => {
      document.adoptedStyleSheets = document.adoptedStyleSheets.filter(item => item !== sheet);
    }, 60000);
  }
  return { matches };
})
