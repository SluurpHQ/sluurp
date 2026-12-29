import { expect, test } from "@playwright/test";
import { boot, reactPackage } from "../support/server.js";

/**
 * Encryption keys after a sign-in without a password (Google, a link): locked with a passkey (WebAuthn PRF) on the
 * device that has them, and opened with it on one that has not, with nothing typed. Chrome's virtual authenticator
 * stands in for the person's passkey; a device without the keys is the same browser with its storage cleared.
 */

let app;
test.beforeAll(async () => {
  app = await boot({
    install: true,
    files: {
      "routes/index.tsx": `export const schema = {
  users: { type: "auth", fields: {}, rules: { create: "", list: "@request.auth.id = id", view: "@request.auth.id = id", update: "@request.auth.id = id" } },
} as const;
export default () => <main>passkeys</main>;
`,
      "routes/keys.tsx": `"use client";
import { useEffect } from "react";
import { Sluurp } from "@sluurp/client";
import { e2e } from "@sluurp/client/e2e";
export default function Keys() {
  useEffect(() => {
    window.sluurp = new Sluurp();
    window.e2e = e2e;
    window.ready = true;
  }, []);
  return <main>keys</main>;
}
`,
      "package.json": reactPackage(),
    },
  });
});
test.afterAll(async () => app?.stop());

async function authenticator(page) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("WebAuthn.enable");
  await cdp.send("WebAuthn.addVirtualAuthenticator", {
    options: {
      protocol: "ctap2",
      transport: "internal",
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
      hasPrf: true,
    },
  });
}

/** A token for the account, as a sign-in without a password leaves one, and the record. */
async function signInWithoutPassword(page, request, email, password) {
  const res = await request.post(`${app.url}/api/collections/users/auth-with-password`, { data: { identity: email, password } });
  const { token, record } = await res.json();
  await page.evaluate(([t, r]) => window.sluurp.authStore.save(t, r), [token, record]);
  return record.id;
}

test("a passkey locks the keys on one device and opens them on another, nothing typed", async ({ page, request, browserName }) => {
  test.skip(browserName !== "chromium", "the virtual authenticator is Chrome's");
  const email = `p${Date.now()}@example.test`;
  const password = "a long password indeed";
  await request.post(`${app.url}/api/collections/users/records`, { data: { email, password } });
  // WebAuthn takes a name, not an address: localhost rather than 127.0.0.1.
  await page.goto(`${app.url.replace("127.0.0.1", "localhost")}/keys`);
  await authenticator(page);
  await page.waitForFunction(() => window.ready);

  // First sign-in without a password: keys made, locked with a new passkey.
  const id = await signInWithoutPassword(page, request, email, password);
  await page.evaluate((id) => window.e2e.signedInWithoutPassword(window.sluurp, id), id);
  expect(await page.evaluate(() => window.e2e.status())).toBe("ready");
  const me = await page.evaluate(() => window.sluurp.send("/e2e/me"));
  expect(me.passkeys).toHaveLength(1);
  expect(me.backup).toBe("");
  const sealed = await page.evaluate((id) => window.e2e.encryptText(`own:${id}`, "Opened with a passkey ✓"), id);

  // Another device: no keys here, the same passkey (as synced with the person's account).
  await page.evaluate(() => new Promise((r) => { const d = indexedDB.deleteDatabase("sluurp-e2e"); d.onsuccess = d.onerror = d.onblocked = r; }));
  await page.reload();
  await page.waitForFunction(() => window.ready);
  await signInWithoutPassword(page, request, email, password);
  expect(await page.evaluate((id) => (window.e2e.configure(window.sluurp, id), window.e2e.status()), id)).toBe("locked");
  await page.evaluate((id) => window.e2e.signedInWithoutPassword(window.sluurp, id), id);
  expect(await page.evaluate(() => window.e2e.status())).toBe("ready");
  const opened = await page.evaluate(([id, s]) => window.e2e.decryptText(`own:${id}`, s), [id, sealed]);
  expect(opened.text).toBe("Opened with a passkey ✓");
  expect(opened.verified).toBe(true);
});
