import {
  trayPanelApi as original,
  type PanelApp,
  type PanelRow,
  type TrayPanelState,
} from "@/tray-panel/api";
import { plusApi, when, type Advice, type PlusState } from "./api";

export * from "@/tray-panel/api";

/** Rows of cards end with ":" and the id of their provider. */
const cardsOf = (app: PanelApp, { cards }: Advice) =>
  app.rows.filter(({ kind, id }) =>
    cards.some(
      (card) =>
        kind === "provider" &&
        card.app === app.app &&
        id.endsWith(`:${card.id}`),
    ),
  );

/** The badge beside the name of an app has room for about this much. */
const short = (name: string) =>
  name.length > 20 ? `${name.slice(0, 19)}…` : name;

/**
 * Marks the card to use next, and says in the badge of the original what to do or what is on
 * its way. Quiet otherwise, and while the original needs its badge itself.
 */
export function withPlus(
  state: TrayPanelState,
  plus: Pick<PlusState, "advice" | "news">,
): TrayPanelState {
  const apps = state.apps.map((app) => {
    const advice = plus.advice.find((item) => item.service === app.app);
    const next = plus.news.find((item) => item.service === app.app)?.next;
    let { rows } = app;
    let note: string | null = null;
    if (advice?.kind === "use") {
      const cards = cardsOf(app, advice);
      note = `Use ${short(cards[0]?.provider?.name ?? advice.login)}`;
      rows = rows.map((row) => (cards.includes(row) ? marked(row) : row));
    } else if (advice?.kind === "wait") {
      note = `Back ${when(advice.backAt ?? 0)}`;
    } else if (next?.at && !next.overdue) {
      note = `Reset by ${when(next.at)}`;
    }
    return { ...app, rows, attention: app.attention ?? note };
  });
  return { ...state, apps };
}

/** What the row says about its account stays, the panel is also searched by it. */
function marked(row: PanelRow): PanelRow {
  if (!row.provider) return row;
  const hint = ["Use now", row.provider.hint].filter(Boolean).join(" · ");
  return { ...row, provider: { ...row.provider, hint } };
}

export const trayPanelApi: typeof original = {
  ...original,
  state: async () => {
    const [state, plus] = await Promise.all([
      original.state(),
      plusApi.state().catch(() => null),
    ]);
    return plus ? withPlus(state, plus) : state;
  },
};
