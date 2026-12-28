import { useSubscriptionQuota } from "@/lib/query/subscription";
import { ExtraRow } from "./ExtraRow";

/**
 * The account Antigravity is signed in with, although it was not added to CC Switch.
 * Shares the query of the official card, so it starts nothing twice.
 */
export function CurrentAgy({ login }: { login: string }) {
  const { data, isFetching, refetch } = useSubscriptionQuota("agy", true, true);
  return (
    <ExtraRow
      login={login}
      badge="In use"
      details="Signed in to Antigravity · Not added here"
      quota={data}
      empty="Limits unavailable"
      loading={isFetching}
      onRefresh={() => void refetch()}
    />
  );
}
