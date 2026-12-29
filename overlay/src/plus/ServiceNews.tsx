import { CalendarClock, CircleCheck, Zap, type LucideIcon } from "lucide-react";
import { settingsApi } from "@/lib/api";
import { cn } from "@/lib/utils";
import { SOURCES, when, type News, type Notice } from "./api";

/** Below the name of a service: more usage, the next reset and the last one. */
export function ServiceNews({ news }: { news: News }) {
  const { more, next, last, saved } = news;
  return (
    <>
      {more && (
        <Line icon={Zap} text={moreText(more)} notice={more} important />
      )}
      <Line
        icon={CalendarClock}
        text={nextText(news)}
        notice={next}
        important={next?.overdue === false}
      />
      {last && (
        <Line
          icon={last.state === "arrived" ? CircleCheck : CalendarClock}
          text={lastText(last)}
          notice={last}
        />
      )}
      {saved && (
        <Line icon={CalendarClock} text={savedText(saved)} notice={saved} />
      )}
    </>
  );
}

const time = ({ at }: Notice) => (at === null ? "" : when(at));

const moreText = (more: NonNullable<News["more"]>) =>
  `${more.amount} usage until ${time(more)}`;

function nextText({ next, checked }: News) {
  if (!next) {
    return checked
      ? "Next reset not announced yet"
      : "Next reset not known right now";
  }
  if (next.at === null) return "Next reset announced without a time";
  return next.overdue
    ? `Next reset was due ${time(next)}, not seen on your accounts yet`
    : `Next reset by ${time(next)}`;
}

function lastText(last: NonNullable<News["last"]>) {
  switch (last.state) {
    case "arrived":
      return `Last reset ${time(last)}, seen on your accounts`;
    case "around":
      return `Last reset around ${time(last)}`;
    case "expired":
      return `Last reset ${time(last)}, a saved one that has expired`;
  }
}

const savedText = (saved: Notice) =>
  saved.at === null
    ? "Saved reset announced"
    : `Saved reset announced, use it by ${time(saved)}`;

interface LineProps {
  icon: LucideIcon;
  text: string;
  notice: Notice | null;
  important?: boolean;
}

function Line({ icon: Icon, text, notice, important = false }: LineProps) {
  return (
    <span className="flex min-w-0 items-center gap-1.5">
      <Icon
        aria-hidden="true"
        strokeWidth={1.5}
        className={cn("h-3.5 w-3.5 shrink-0", important && "text-success-text")}
      />
      <span
        title={notice?.text || undefined}
        className={cn("min-w-0 truncate", important && "font-medium text-fg-1")}
      >
        {text}
      </span>
      {notice && (
        <>
          <span aria-hidden="true">·</span>
          <Link url={notice.url} label={`Post: ${text}`}>
            Post
          </Link>
          <span aria-hidden="true">·</span>
          <Link url={SOURCES[notice.source]}>{notice.source}</Link>
        </>
      )}
    </span>
  );
}

interface LinkProps {
  url: string;
  label?: string;
  children: string;
}

function Link({ url, label, children }: LinkProps) {
  return (
    <button
      type="button"
      aria-label={label}
      className="shrink-0 underline-offset-2 hover:text-fg-1 hover:underline"
      onClick={() => {
        void settingsApi.openExternal(url).catch(() => undefined);
      }}
    >
      {children}
    </button>
  );
}
