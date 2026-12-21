import { useRef } from "react";
import { Cookie } from "lucide-react";
import { IconButton } from "@/components/IconButton";
import { openPopup } from "@/lib/browser-client";
import type { TabInfo } from "@type/browser";
import { siteHost } from "../clear-cache/ClearCacheButton";
import { tabParams } from "../shared";

type ClearSiteDataButtonProps = {
  activeTab: TabInfo | undefined;
};

/** Opens a confirmation before removing cookies, storage and service workers for the site. */
export function ClearSiteDataButton({ activeTab }: ClearSiteDataButtonProps) {
  const buttonRef = useRef<HTMLButtonElement>(null);
  const host = siteHost(activeTab?.url);

  const open = () => {
    const anchor = buttonRef.current;
    if (!anchor || !activeTab || host === null) {
      return;
    }
    void openPopup("clear-site-data", anchor, { params: tabParams(activeTab) });
  };

  return (
    <IconButton
      id="address-clear-site-data"
      ref={buttonRef}
      label={host ? `Clear site data for ${host}` : "Clear site data"}
      disabled={host === null}
      onClick={open}
    >
      <Cookie id="address-clear-site-data-icon" aria-hidden />
    </IconButton>
  );
}
