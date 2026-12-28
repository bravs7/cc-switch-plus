import { QueryClientContext, useQuery } from "@tanstack/react-query";
import {
  ManagedAccountsGroup as Original,
  type GroupAccountRow,
} from "@/components/settings/auth/ManagedAccountsGroup";
import { CardChipBadge } from "@/components/providers/ProviderCard";
import { agyAuthStatusQuery } from "@/lib/query/subscription";
import type { CardChip } from "@/components/providers/presentation";
import { useContext, type ComponentProps } from "react";
import {
  adviceLabel,
  adviceReason,
  earlyResetLabel,
  usePlusState,
  type PlusState,
  type Service,
} from "./api";
import { CurrentAgy } from "./CurrentAgy";
import { FreeProfiles } from "./FreeProfiles";

export * from "@/components/settings/auth/ManagedAccountsGroup";

type Props = ComponentProps<typeof Original>;

const SERVICES: Partial<Record<string, Service>> = {
  chatgpt: "codex",
  "claude-official": "claude",
  agy: "agy",
};

/** The account rows of the original, with "Use now" on the one to work with next. */
function mark(
  rows: GroupAccountRow[],
  service: Service,
  state: PlusState | undefined,
) {
  const advice = state?.advice.find((item) => item.service === service);
  const resets = state?.earlyResets.filter((item) => item.service === service);
  return rows.map((row) => {
    const reset = resets?.find((item) => item.accountId === row.id);
    const details = reset
      ? [...row.details, earlyResetLabel(reset.at)]
      : row.details;
    if (advice?.accountId !== row.id) return { ...row, details };
    const chip: CardChip = {
      key: "plus",
      label: adviceLabel(advice),
      title: adviceReason(advice),
      tone: advice.backAt === null ? "success" : "outline",
    };
    const quota = (
      <>
        <CardChipBadge chip={chip} />
        {row.quota}
      </>
    );
    return { ...row, details, quota };
  });
}

function Extended({ service, ...props }: Props & { service: Service }) {
  const state = usePlusState();
  return (
    <Original {...props} accounts={mark(props.accounts, service, state)}>
      {service === "claude" && <FreeProfiles />}
      {props.children}
    </Original>
  );
}

function Agy(props: Props) {
  const { data } = useQuery(agyAuthStatusQuery);
  const login = data?.uncollected_login;
  return (
    <Extended
      {...props}
      service="agy"
      chooser={login ? <CurrentAgy login={login} /> : props.chooser}
    />
  );
}

export function ManagedAccountsGroup(props: Props) {
  const client = useContext(QueryClientContext);
  const service = SERVICES[props.slug];
  if (!service || !client) return <Original {...props} />;
  if (service === "agy") return <Agy {...props} />;
  return <Extended {...props} service={service} />;
}
