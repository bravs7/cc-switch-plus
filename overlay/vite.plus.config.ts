import { defineConfig, mergeConfig } from "vite";
import base from "./vite.config";
import { plusWrap } from "./plus-wrap";

export default defineConfig(async (env) =>
  mergeConfig(await base(env), { plugins: [plusWrap()] }),
);
