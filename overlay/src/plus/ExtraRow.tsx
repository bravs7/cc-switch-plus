import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import {
  AccountQuotaColumn,
  subscriptionQuotaState,
} from "@/components/settings/auth/AccountQuota";
import { CardChipBadge } from "@/components/providers/ProviderCard";
import { useQuotaDisplay } from "@/components/quota/useQuotaDisplay";
import type { SubscriptionQuota } from "@/types/subscription";

interface ExtraRowProps {
  login: string;
  badge: string;
  details: string;
  quota: SubscriptionQuota | null | undefined;
  /** Shown in place of the limits when there are none */
  empty: string;
  /** Limits are only read by hand, and that has not happened yet */
  idle?: boolean;
  loading: boolean;
  onRefresh: () => void;
  action?: ReactNode;
}

/** A row that looks like the account rows of the original, without their menu. */
export function ExtraRow({
  login,
  badge,
  details,
  quota,
  empty,
  idle = false,
  loading,
  onRefresh,
  action,
}: ExtraRowProps) {
  const { t, i18n } = useTranslation();
  const display = useQuotaDisplay();
  const state = subscriptionQuotaState(
    t,
    quota ?? undefined,
    loading,
    i18n.language,
    display,
  );
  return (
    <div className="auth-account-row flex min-h-[56px] items-center gap-3 border-t border-border py-2 pe-2.5 ps-4">
      <span
        aria-hidden="true"
        className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full border border-border bg-subtle text-caption font-semibold text-fg-2"
      >
        {login.charAt(0).toUpperCase()}
      </span>
      <div className="flex min-w-0 flex-1 flex-col">
        <div className="flex min-w-0 items-center gap-1.5">
          <span
            title={login}
            className="min-w-0 truncate text-body font-medium text-fg-1"
          >
            {login}
          </span>
          <CardChipBadge
            chip={{ key: "badge", label: badge, tone: "outline" }}
          />
        </div>
        <div className="min-w-0 truncate text-caption text-fg-2">{details}</div>
      </div>
      {action}
      <div className="auth-account-quota flex shrink-0 items-center gap-3">
        <AccountQuotaColumn
          login={login}
          state={state ?? (idle ? null : { kind: "note", text: empty })}
          idle={idle}
          queriedAt={quota?.queriedAt ?? null}
          loading={loading}
          onRefresh={onRefresh}
        />
      </div>
      {/* Where the other rows have their menu, so the limits line up */}
      <span aria-hidden="true" className="w-7 shrink-0" />
    </div>
  );
}
