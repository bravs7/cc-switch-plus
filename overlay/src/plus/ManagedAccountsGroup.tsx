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
  usePlusState,
  when,
  type PlusState,
  type Service,
} from "./api";
import { CurrentAgy } from "./CurrentAgy";
import { FreeProfiles } from "./FreeProfiles";
import { ServiceNews } from "./ServiceNews";

export * from "@/components/settings/auth/ManagedAccountsGroup";

type Props = ComponentProps<typeof Original>;

const SERVICES: Partial<Record<string, Service>> = {
  chatgpt: "codex",
  "claude-official": "claude",
  agy: "agy",
};

/** The account rows of the original, with the advice and unannounced early resets. */
function mark(
  rows: GroupAccountRow[],
  service: Service,
  state: PlusState | undefined,
) {
  const advice = state?.advice.find((item) => item.service === service);
  return rows.map((row) => {
    // Antigravity's own label already names the account in use.
    const named = service === "agy" && row.isDefault && advice?.kind !== "wait";
    const mine = (item: { service: Service; accountId: string }) =>
      item.service === service && item.accountId === row.id;
    const reset = state?.earlyResets.find(mine);
    return {
      ...row,
      details: reset
        ? [...row.details, `Reset early ${when(reset.at)}`]
        : row.details,
      // The same shape with and without a badge, so the limits are not built anew.
      quota: (
        <>
          {advice?.accountId === row.id && !named && (
            <CardChipBadge chip={adviceChip(advice)} />
          )}
          {row.quota}
        </>
      ),
    };
  });
}

function Extended({ service, ...props }: Props & { service: Service }) {
  const state = usePlusState();
  const news = state?.news.find((item) => item.service === service);
  return (
    <Original
      {...props}
      accounts={mark(props.accounts, service, state)}
      subtitle={
        news && props.accounts.length > 0 ? (
          <>
            {props.subtitle}
            <ServiceNews news={news} />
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
