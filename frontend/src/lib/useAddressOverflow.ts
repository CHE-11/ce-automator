import { useLayoutEffect, useState } from "react";
import { openPopup } from "./browser-client";

const minimumInputWidth = 120;
const preferredEditingWidth = 400;
const maxSpacingSavings = 200;

export function useAddressOverflow() {
  const [compact, setCompact] = useState(false);
  useLayoutEffect(() => {
    const bar = document.getElementById("address-bar")!;
    const input = document.getElementById("address-input-wrap")!;
    const field = document.getElementById("address-field-actions")!;
    const tools = document.getElementById("address-actions")!;
    const measure = () => {
      const width = bar.getBoundingClientRect().width;
      // Measure the expanded controls independently of the current dropdown state.
      bar.dataset.measuring = "";
      bar.style.setProperty("--address-tightness", "0");
      const full = bar.getBoundingClientRect().width;
      const inputWidth = width - full;
      const needed = minimumInputWidth - inputWidth;
      let savings = 0;
      if (needed > 0 && needed <= maxSpacingSavings) {
        bar.style.setProperty("--address-tightness", "1");
        savings = full - bar.getBoundingClientRect().width;
      }
      delete bar.dataset.measuring;
      bar.toggleAttribute("data-narrow", inputWidth < preferredEditingWidth);
      const collapse = needed > savings;
      if (!collapse && needed > 0) {
        bar.style.setProperty("--address-tightness", String(needed / savings));
      } else {
        bar.style.removeProperty("--address-tightness");
      }
      setCompact(collapse);
    };
    // Applying tighter spacing resizes the observed buttons. Do it outside observer delivery.
    let frame = 0;
    const observer = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(measure);
    });
    for (const element of [bar, input, field, tools]) observer.observe(element);
    measure();
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      bar.removeAttribute("data-narrow");
      bar.style.removeProperty("--address-tightness");
    };
  }, []);
  return compact;
}

function toolbarButtons() {
  return Array.from(document.querySelectorAll<HTMLButtonElement>(
    "#address-field-actions button, #address-actions button",
  ));
}

// Built-in tools can share a button id, so include their toolbar entry.
function actionKey(button: HTMLButtonElement) {
  return (button.closest("[data-toolbar-index]")?.id ?? "") + "/" + button.id;
}

export function openAddressOverflow(anchor: HTMLElement) {
  const params = new URLSearchParams();
  for (const button of toolbarButtons()) {
    const label = button.getAttribute("aria-label") || button.title;
    if (!label || !button.offsetWidth) continue;
    params.append("key", actionKey(button));
    params.append("label", label);
    params.append("disabled", button.disabled ? "1" : "0");
  }
  return openPopup("address-overflow", anchor, { params: params.toString() });
}

export function activateAddressAction(key: string) {
  toolbarButtons().find((button) => actionKey(button) === key)?.click();
}
