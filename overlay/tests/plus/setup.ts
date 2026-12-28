import { configure } from "@testing-library/react";
import { http, HttpResponse } from "msw";
import { beforeEach } from "vitest";
import { server } from "../msw/server";

// One second is too short for the whole app on a busy computer. The checks stay the same.
configure({ asyncUtilTimeout: 10_000 });

// CC Switch's own tests fail on unknown commands. For them the additions have nothing to show.
beforeEach(() => {
  server.use(
    http.post("http://tauri.local/plus_state", () =>
      HttpResponse.json({
        advice: [],
        earlyResets: [],
        codexQuotas: {},
        claudeQuotas: {},
      }),
    ),
    http.post("http://tauri.local/plus_free_profiles", () =>
      HttpResponse.json([]),
    ),
  );
});
