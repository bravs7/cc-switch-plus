import { QueryClientContext, useQuery } from "@tanstack/react-query";
import {
  ManagedAccountsGroup as Original,
  type GroupAccountRow,
} from "@/components/settings/auth/ManagedAccountsGroup";
import { CardChipBadge } from "@/components/providers/ProviderCard";
import { agyAuthStatusQuery } from "@/lib/query/subscription";
import { useContext, type ComponentProps } from "react";
import {
  adviceChip,
  earlyResetLabel,
  usePlusState,
  type PlusState,
  type Service,
} from "./api";
import { CurrentAgy } from "./CurrentAgy";
import { FreeProfiles } from "./FreeProfiles";
import { ResetLines } from "./ResetLine";

export * from "@/components/settings/auth/ManagedAccountsGroup";

type Props = ComponentProps<typeof Original>;

const SERVICES: Partial<Record<string, Service>> = {
  chatgpt: "codex",
  "claude-official": "claude",
  agy: "agy",
};

/** The account rows of the original, with the advice and early resets. */
function mark(
  rows: GroupAccountRow[],
  service: Service,
  state: PlusState | undefined,
) {
  const advice = state?.advice.find((item) => item.service === service);
  return rows.map((row) => {
    const mine = (item: { service: Service; accountId: string }) =>
      item.service === service && item.accountId === row.id;
    const reset = state?.earlyResets.find(mine);
    return {
      ...row,
      details: reset
        ? [...row.details, earlyResetLabel(reset.at)]
        : row.details,
      quota:
        advice?.accountId === row.id ? (
          <>
            <CardChipBadge chip={adviceChip(advice)} />
            {row.quota}
          </>
        ) : (
          row.quota
        ),
    };
  });
}

function Extended({ service, ...props }: Props & { service: Service }) {
  const state = usePlusState();
  const resets = state?.announced.filter((item) => item.service === service);
  return (
    <Original
      {...props}
      accounts={mark(props.accounts, service, state)}
      subtitle={
        resets?.length && props.accounts.length > 0 ? (
          <>
            {props.subtitle}
            <ResetLines resets={resets} />
          </>
        ) : (
          props.subtitle
        )
      }
    >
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
