import { useContext, type ComponentProps } from "react";
import { QueryClientContext } from "@tanstack/react-query";
import { ProviderCard as Original } from "@/components/providers/ProviderCard";
import { adviceChip, usePlusState } from "./api";

export * from "@/components/providers/ProviderCard";

type Props = ComponentProps<typeof Original>;

/** The original card, with the advice when its account is the one to go on with. */
export function ProviderCard(props: Props) {
  const client = useContext(QueryClientContext);
  return client ? <Extended {...props} /> : <Original {...props} />;
}

function Extended(props: Props) {
  const { appId, provider, presentation } = props;
  // The card in use says so itself.
  const advice = usePlusState()?.advice.find(
    ({ kind, cards }) =>
      kind !== "keep" &&
      cards.some((card) => card.app === appId && card.id === provider.id),
  );
  if (!advice) return <Original {...props} />;
  const chips = [...presentation.chips, adviceChip(advice)];
  return <Original {...props} presentation={{ ...presentation, chips }} />;
}
