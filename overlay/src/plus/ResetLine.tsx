import { CalendarClock, CircleCheck } from "lucide-react";
import { settingsApi } from "@/lib/api";
import { cn } from "@/lib/utils";
import { resetLabel, SOURCES, type AnnouncedReset } from "./api";

function Link({ url, children }: { url: string; children: string }) {
  return (
    <button
      type="button"
      className="underline-offset-2 hover:text-fg-1 hover:underline"
      onClick={() => void settingsApi.openExternal(url)}
    >
      {children}
    </button>
  );
}

/** Below the name of a service: its next reset, always, and the last one. */
export function ResetLines({ resets }: { resets: AnnouncedReset[] }) {
  return (
    <>
      {!resets.some(({ kind }) => kind === "expected") && (
        <span className="flex items-center gap-1.5">
          <CalendarClock
            aria-hidden="true"
            strokeWidth={1.5}
            className="h-3.5 w-3.5 shrink-0"
          />
          Next reset not announced yet
        </span>
      )}
      {resets.map((reset) => (
        <ResetLine key={reset.kind} reset={reset} />
      ))}
    </>
  );
}

function ResetLine({ reset }: { reset: AnnouncedReset }) {
  const important = reset.kind === "expected";
  const Icon = reset.kind === "arrived" ? CircleCheck : CalendarClock;
  return (
    <span className="flex items-center gap-1.5">
      <Icon
        aria-hidden="true"
        strokeWidth={1.5}
        className={cn("h-3.5 w-3.5 shrink-0", important && "text-success-text")}
      />
      <span
        title={reset.text || undefined}
        className={cn("truncate", important && "font-medium text-fg-1")}
      >
        {resetLabel(reset)}
      </span>
      <span aria-hidden="true">·</span>
      <Link url={reset.url}>Post</Link>
      <span aria-hidden="true">·</span>
      <Link url={SOURCES[reset.source]}>{reset.source}</Link>
    </span>
  );
}
