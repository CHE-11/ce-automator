import { PopupFrame, PopupMenu, PopupMenuItem } from "@/components/PopupFrame";
import { closePopup, sendUiCommand } from "@/lib/browser-client";

export function AddressOverflowMenu({ params }: { params: URLSearchParams }) {
  const labels = params.getAll("label");
  const disabled = params.getAll("disabled");
  return (
    <PopupFrame id="address-overflow-panel" width={300} maxHeight={2000}>
      <PopupMenu id="address-overflow-menu" label="Extensions and tools">
        {params.getAll("key").map((key, index) => (
          <PopupMenuItem
            id={`address-overflow-item-${index}`}
            key={key}
            label={labels[index]}
            title={labels[index]}
            disabled={disabled[index] === "1"}
            onClick={() => void closePopup().then(() => sendUiCommand(`address-action:${key}`))}
          />
        ))}
      </PopupMenu>
    </PopupFrame>
  );
}
