// @ts-nocheck: Bun's file and text imports, which TypeScript reads as modules; each export below is what Bun gives.
// Sluurp's own browser files, held by the executable: each a path to read it from (`type: "file"`), or its text.
import hotClient from "./hot-client.js" with { type: "file" };
import client from "../../client/sluurp.js" with { type: "file" };
import live from "../../client/sluurp-live.js" with { type: "file" };
import reactive from "../../client/sluurp-reactive.js" with { type: "file" };
import nav from "../../client/sluurp-nav.js" with { type: "file" };
import measure from "../../client/sluurp-measure.js" with { type: "file" };
import serial from "../../client/sluurp-serial.js" with { type: "file" };
import testLibrary from "../../client/sluurp-test.ts" with { type: "text" };
import testRunner from "../../client/sluurp-test-runner.ts" with { type: "text" };
import aliasesPlugin from "./aliases-plugin.js" with { type: "text" };

export const files: { hotClient: string; client: string; live: string; reactive: string; nav: string; measure: string; serial: string } = { hotClient, client, live, reactive, nav, measure, serial };
export const texts: { testLibrary: string; testRunner: string; aliasesPlugin: string } = { testLibrary, testRunner, aliasesPlugin };
