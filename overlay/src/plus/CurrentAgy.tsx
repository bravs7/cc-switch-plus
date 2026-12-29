import { useEffect, useRef } from "react";
import { useQueryClient } from "@tanstack/react-query";
import {
  subscriptionKeys,
  useSubscriptionQuota,
} from "@/lib/query/subscription";
import { ExtraRow } from "./ExtraRow";

/**
 * The account Antigravity is signed in with, although it was not added to CC Switch.
 * Shares the query of the official card, so it starts nothing twice.
 */
export function CurrentAgy({ login }: { login: string }) {
  const client = useQueryClient();
  const { data, isFetching, refetch, manualIdle } = useSubscriptionQuota(
    "agy",
    true,
  );
  // The query does not know whose limits it holds.
  const known = useRef(login);
  useEffect(() => {
    if (known.current === login) return;
    known.current = login;
    void client.resetQueries({ queryKey: subscriptionKeys.quota("agy") });
  }, [client, login]);
  return (
    <ExtraRow
      login={login}
      badge="In use"
      details="Signed in to Antigravity · Not imported yet"
      quota={data}
      empty="Limits unavailable"
      idle={manualIdle}
      loading={isFetching}
      onRefresh={() => void refetch()}
    />
  );
}
