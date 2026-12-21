import { PinPlacement } from "@/components/PinPlacement";
import { PopupFrame } from "@/components/PopupFrame";
import { builtinTool } from "@/built_in_extensions/builtin";
import { closePopup } from "@/lib/browser-client";
import { saveToolbarPlacement, toolbarPlacement } from "@/lib/toolbar-pin";
import { useSettingsState } from "@/lib/use-browser";
import type { ToolbarPlacement } from "@type/browser";

type ExtensionPinContextMenuProps = {
  extensionId: string;
};


export function AddressBarExtensionPinContextMenu({ extensionId }: ExtensionPinContextMenuProps) {
  const { settings, loaded: settingsLoaded } = useSettingsState();
  const name = builtinTool(extensionId)?.name ?? "Tool";
  const place = toolbarPlacement(settings, extensionId);

  const setPlace = (next: ToolbarPlacement) => {
    if (!settings) {
      return;
    }
    void saveToolbarPlacement(settings, extensionId, next).finally(() => void closePopup());
  };

  return (
    <PopupFrame id="extension-pin-menu" width="menu" ready={settingsLoaded}>
      <div id="extension-pin-menu-row" className="flex items-center gap-3 px-3 py-2">
        <span id="extension-pin-menu-name" className="min-w-0 flex-1 truncate text-sm text-zinc-100">
          {name}
        </span>
        <PinPlacement
          id="extension-pin-menu-pin"
          placement={place}
          disabled={!settings || !extensionId}
          onChange={setPlace}
        />
      </div>
    </PopupFrame>
  );
}
