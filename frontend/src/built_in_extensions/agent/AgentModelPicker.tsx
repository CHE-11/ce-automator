import { ModelPicker } from "@/components/ModelPicker";
import { useModelCatalog, useModelPrice } from "@/lib/use-model-prices";
import type { ModelPickerProps } from "@/types/ModelPicker";

type Props = Omit<ModelPickerProps, "catalog" | "fallbackPrice"> & { fallback: string };

export function AgentModelPicker(props: Props) {
  const catalog = useModelCatalog();
  const fallbackPrice = useModelPrice(props.fallback);
  return <ModelPicker {...props} catalog={catalog} fallbackPrice={fallbackPrice} />;
}
