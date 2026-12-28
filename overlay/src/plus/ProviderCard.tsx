import { useContext, type ComponentProps } from "react";
import { QueryClientContext } from "@tanstack/react-query";
import { ProviderCard as Original } from "@/components/providers/ProviderCard";
import { adviceReason, usePlusState } from "./api";

export * from "@/components/providers/ProviderCard";

type Props = ComponentProps<typeof Original>;

/** The original card, with "Use now" when its account is the one to work with next. */
export function ProviderCard(props: Props) {
  const client = useContext(QueryClientContext);
  return client ? <Extended {...props} /> : <Original {...props} />;
}

function Extended(props: Props) {
  const advice = usePlusState()?.advice.find(
    (item) =>
      item.backAt === null &&
      item.providers.some(
        (card) => card.app === props.appId && card.id === props.provider.id,
      ),
  );
  if (!advice) return <Original {...props} />;
  const { presentation } = props;
  return (
    <Original
      {...props}
      presentation={{
        ...presentation,
        chips: [
          ...presentation.chips,
          {
            key: "plus",
            label: "Use now",
            title: adviceReason(advice),
            tone: "success",
          },
        ],
      }}
    />
  );
}
