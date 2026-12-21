import { PopupFrame } from "@/components/PopupFrame";
import { builtinTool } from "@/built_in_extensions/builtin";
import { builtinToolEnabled, saveBuiltinEnabled } from "@/lib/toolbar-pin";
import { useSettingsState } from "@/lib/use-browser";
import { Toggle } from "@/components/Toggle";

type ExtensionPinContextMenuProps = {
  extensionId: string;
};

export function AddressBarExtensionPinContextMenu({ extensionId }: ExtensionPinContextMenuProps) {
  const { settings, loaded: settingsLoaded } = useSettingsState();
  const tool = builtinTool(extensionId);
  const name = tool?.name ?? "Tool";
  const enabled = builtinToolEnabled(settings, extensionId);

  return (
    <PopupFrame id="extension-pin-menu" width="menu" ready={settingsLoaded}>
      <div id="extension-pin-menu-row" className="flex items-center gap-3 px-3 py-2">
        <span id="extension-pin-menu-name" className="min-w-0 flex-1 truncate text-sm text-zinc-100">
          {name}
        </span>
        <Toggle
          id="extension-pin-menu-enabled"
          size="sm"
          checked={enabled}
          disabled={!settings || !tool}
          title={enabled ? `Disable ${name}` : `Enable ${name}`}
          onChange={(checked) => {
            if (!settings || !tool) return;
            void saveBuiltinEnabled(settings, extensionId, checked).catch((error: unknown) => {
              console.error("Failed to update built-in tool", extensionId, error);
            });
          }}
        />
      </div>
    </PopupFrame>
  );
}
