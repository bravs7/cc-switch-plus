import { useContext, type ComponentProps } from "react";
import { QueryClientContext } from "@tanstack/react-query";
import { ProviderCard as Original } from "@/components/providers/ProviderCard";
import type { AppId } from "@/lib/api/types";
import { adviceChip, usePlusState } from "./api";

export * from "@/components/providers/ProviderCard";

type Props = ComponentProps<typeof Original>;

const APPS: AppId[] = ["codex", "claude", "agy"];

/** The original card, with the advice when its account is the one to use next. */
export function ProviderCard(props: Props) {
  const client = useContext(QueryClientContext);
  return client && APPS.includes(props.appId) ? (
    <Extended {...props} />
  ) : (
    <Original {...props} />
  );
}

function Extended(props: Props) {
  const { appId, provider, presentation, isCurrent } = props;
  const advice = usePlusState((state) =>
    state.advice.find(({ cards }) =>
      cards.some((card) => card.app === appId && card.id === provider.id),
    ),
  );
  // The card in use says so itself.
  const quiet =
    !advice || advice.kind === "keep" || (advice.kind === "use" && isCurrent);
  if (quiet) return <Original {...props} />;
  const chips = [...presentation.chips, adviceChip(advice)];
  return <Original {...props} presentation={{ ...presentation, chips }} />;
}
