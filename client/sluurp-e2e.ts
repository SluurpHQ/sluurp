/**
 * End-to-end encryption in the browser: messages and files that the server
 * stores and passes on but cannot read.
 *
 *     import { e2e } from "sluurp/e2e";
 *     e2e.configure(sluurp, me.id);
 *     if (await e2e.status() === "none") await e2e.setup(passphrase);
 *     const body = await e2e.encryptText(`conversation:${id}`, "hello", members);
 *     const { text, verified } = await e2e.decryptText(`conversation:${id}`, body);
 *
 * # Keys
 *
 * Each person has two key pairs, made here with Web Crypto: ECDH P-256, to
 * have keys sealed to them, and ECDSA P-256, to sign what they write. The
 * public halves go to the server for others to use. The private halves stay
 * in this browser — kept in IndexedDB, unexportable — and go to the server,
 * on the person's account, only **locked with their password** (PBKDF2-SHA-256,
 * 600 000 rounds, into AES-GCM), which the server never sees: a superuser, or
 * anyone holding the database, has the lock and not what opens it.
 *
 * Nothing to set up. Signing in with a password (`authWithPassword`) makes the
 * keys the first time, opens them on a new device, and locks them again with
 * the password signed in with — after a reset, the device that still has them
 * puts them under the new one; a password changed here does the same. Somebody
 * who signs in without a password (a provider, a link) is let in by a device
 * that has the keys (`askToJoin`), and one who loses their password with no
 * such device left has lost what was encrypted to them: that is what "end to
 * end" costs. Keys made elsewhere reach a device the next time it is looked at.
 *
 * # Scopes, and groups
 *
 * What is encrypted together — a conversation, a file — has one random
 * AES-256-GCM key: its **scope key**. That key is **sealed** once for each
 * person who may read (ECIES: an ephemeral ECDH key agreed with theirs,
 * through HKDF, encrypting the scope key), and the server keeps each copy.
 * A group of any size is that — one key, many seals — not a signature
 * scheme. Who wrote a message is proved instead by the writer's ECDSA
 * signature over it, checked by each reader against the writer's public key.
 *
 * # Searching
 *
 * The server cannot search what it cannot read, so this browser keeps its
 * own index of what it has decrypted — in IndexedDB, itself encrypted under
 * a key that never leaves this device — and `search()` looks there.
 */

type Client = { send: (path: string, init?: { method?: string; body?: unknown; query?: Record<string, unknown> }) => Promise<any> };

const enc = new TextEncoder();
const dec = new TextDecoder();
const b64 = (bytes: ArrayBuffer | Uint8Array) => {
  const u = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  let s = "";
  for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode(...u.subarray(i, i + 0x8000));
  return btoa(s);
};
const unb64 = (text: string) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
const b64url = (bytes: ArrayBuffer | Uint8Array) => b64(bytes).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const unb64url = (text: string) => unb64(text.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((text.length + 3) % 4));
const PASSKEY = "sluurp-e2e passkey v1";
const subtle = () => crypto.subtle;

/* ----------------------------------------------------------- IndexedDB */

const DB = "sluurp-e2e";
function idb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open(DB, 1);
    open.onupgradeneeded = () => {
      open.result.createObjectStore("keys");
      open.result.createObjectStore("texts");
    };
    open.onsuccess = () => resolve(open.result);
    open.onerror = () => reject(open.error);
  });
}
async function idbGet<T>(store: string, key: string): Promise<T | undefined> {
  const db = await idb();
  return new Promise((resolve, reject) => {
    const r = db.transaction(store).objectStore(store).get(key);
    r.onsuccess = () => resolve(r.result as T | undefined);
    r.onerror = () => reject(r.error);
  });
}
async function idbDelete(store: string, key: string): Promise<void> {
  const db = await idb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(store, "readwrite");
    tx.objectStore(store).delete(key);
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
  });
}
async function idbPut(store: string, key: string, value: unknown): Promise<void> {
  const db = await idb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(store, "readwrite");
    tx.objectStore(store).put(value, key);
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
  });
}
async function idbAll<T>(store: string): Promise<T[]> {
  const db = await idb();
  return new Promise((resolve, reject) => {
    const r = db.transaction(store).objectStore(store).getAll();
    r.onsuccess = () => resolve(r.result as T[]);
    r.onerror = () => reject(r.error);
  });
}

/* --------------------------------------------------------------- keys */

interface Mine {
  /** Unexportable copies, for use. */
  ecdh: CryptoKey;
  ecdsa: CryptoKey;
  /** What others use: the public halves, as JWK. */
  public: { ecdh: JsonWebKey; ecdsa: JsonWebKey };
}
interface Theirs {
  ecdh: CryptoKey;
  ecdsa: CryptoKey;
}

/**
 * Why something would not open, for whoever shows it.
 *
 * The words are what a person reads; the `code` is what a program decides
 * on, so an app can say it in its own language without matching on prose.
 */
export type Trouble = Error & { code?: "share-again" | "sealed-to-old-keys" };

const trouble = (code: Trouble["code"], message: string): Trouble => Object.assign(new Error(message), { code });

const SHARE_AGAIN = () =>
  trouble("share-again", "This was encrypted before you were given its key: ask somebody in it to open it, which shares it with you.");
const SEALED_TO_OLD = () =>
  trouble("sealed-to-old-keys", "This was sealed to keys that have since been replaced, so nothing opens it now.");

const ECDH = { name: "ECDH", namedCurve: "P-256" } as const;
const ECDSA = { name: "ECDSA", namedCurve: "P-256" } as const;

async function lockBackup(secret: { ecdh: JsonWebKey; ecdsa: JsonWebKey }, passphrase: string): Promise<string> {
  const salt = crypto.getRandomValues(new Uint8Array(16));
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const base = await subtle().importKey("raw", enc.encode(passphrase), "PBKDF2", false, ["deriveKey"]);
  const key = await subtle().deriveKey({ name: "PBKDF2", salt, iterations: 600_000, hash: "SHA-256" }, base, { name: "AES-GCM", length: 256 }, false, ["encrypt"]);
  const ct = await subtle().encrypt({ name: "AES-GCM", iv }, key, enc.encode(JSON.stringify(secret)));
  return JSON.stringify({ v: 1, kdf: "PBKDF2-SHA256-600000", salt: b64(salt), iv: b64(iv), ct: b64(ct) });
}

async function openBackup(backup: string, passphrase: string): Promise<{ ecdh: JsonWebKey; ecdsa: JsonWebKey }> {
  const b = JSON.parse(backup);
  const base = await subtle().importKey("raw", enc.encode(passphrase), "PBKDF2", false, ["deriveKey"]);
  const key = await subtle().deriveKey({ name: "PBKDF2", salt: unb64(b.salt), iterations: 600_000, hash: "SHA-256" }, base, { name: "AES-GCM", length: 256 }, false, ["decrypt"]);
  try {
    const plain = await subtle().decrypt({ name: "AES-GCM", iv: unb64(b.iv) }, key, unb64(b.ct));
    return JSON.parse(dec.decode(plain));
  } catch {
    throw new Error("That passphrase does not open these keys.");
  }
}

/**
 * Private JWKs as unexportable keys, kept in this browser — and the JWKs
 * themselves beside them, so a device that is in can hand them to one that
 * asks. That is the whole of letting a device in, and it takes nothing the
 * passphrase backup does not already give: these keys are recoverable by
 * whoever knows it. What using them costs is unchanged, since everything
 * else here uses the unexportable copies.
 */
async function keep(user: string, secret: { ecdh: JsonWebKey; ecdsa: JsonWebKey }, pub: Mine["public"]): Promise<Mine> {
  const ecdh = await subtle().importKey("jwk", secret.ecdh, ECDH, false, ["deriveBits"]);
  const ecdsa = await subtle().importKey("jwk", secret.ecdsa, ECDSA, false, ["sign"]);
  const mine = { ecdh, ecdsa, public: pub };
  await idbPut("keys", `me:${user}`, mine);
  await idbPut("keys", `secret:${user}`, secret);
  return mine;
}

/**
 * A few words from a key, for two screens to be compared on.
 *
 * Read out rather than looked at: a row of hex nobody checks is how this
 * goes wrong, and six short words from a list of two thousand are as hard
 * to forge as the digits they replace.
 */
async function sayable(text: string): Promise<string> {
  const digest = new Uint8Array(await subtle().digest("SHA-256", enc.encode(text)));
  const WORDS = "able acid aged also area army away baby back ball band bank base bath bear beat been beer bell belt bend best bike bird bite blue boat body bone book boot born both bowl cake call calm came camp card care case cash cast cell chat chip city clay club coal coat code cold come cook cool copy corn cost crew crop dark data date dawn days dear deep deer desk dial diet dirt dish disk does dogs done door dose down draw drop drum dry dual duck dust duty each earn ease east easy edge eggs else even ever exam exit eyes face fact fair fall farm fast fate fear feed feel feet fell felt file fill film find fine fire firm fish five flag flat flew flow fold folk food foot ford form fort four free frog from fuel full fund gain game gate gave gear gift girl give glad goal goat gold golf gone good gray grew grid grim grow gulf hair half hall hand hang hard harm hate have head heal heap hear heat held hell helm help herb here hero hers hide high hill hire hold hole holy home hood hook hope horn hose host hour huge hunt hurt idea inch iron item jazz join joke jump june jury keen keep kept kick kind king kiss kite knee knew know lace lack lady laid lake lamb lamp land lane last late lawn lazy lead leaf lean leap left lend lens less lift like lime line link lion list live load loan lock loft logo lone long look loop lord lose loss lost loud love luck lump lung made mail main make male mall many maps mark mask mass mast mate math meal mean meat meet melt memo mend menu mere mesh mile milk mill mind mine mint miss mode mood moon more moss most move much mule must nail name navy near neat neck need neon nest news next nice nine node none noon norm nose note noun oak oath obey odds okay once only onto open oral oven over pace pack page paid pain pair pale palm park part pass past path peak pear peel peer pick pile pine pink pipe plan play plot plug plus poem poet pole poll pond pool poor pore port post pour pray prep prey pull pure push quit race rack rage raid rail rain rank rare rate read real reed reef rely rent rest rice rich ride ring rise risk road rock role roll roof room root rope rose rude rule rush safe said sail salt same sand sang sank save seal seat seed seek seem seen self sell send sent shed ship shoe shop shot show shut side sign silk sing sink site size skin skip slab sled slip slow snap snow soap sock soft soil sold sole solo some song soon sort soul soup sour spin spot star stay stem step stir stop sung sunk sure surf swim tale talk tall tank tape task team tear tell tend tent term test text than that them then they thin this thus tide tidy tile till time tiny toad toll tone took tool torn tour town trap tray tree trim trip true tube tune turn twin type unit upon urge used user vain vary vast verb very vest view vine visa void vote wage wait wake walk wall want ward warm warn wash wave weak wear week well went were west what when whom wide wife wild will wind wine wing wipe wire wise wish with wolf wood wool word wore work worm worn wrap yard yarn year your zero zone zoom".split(" ");
  return Array.from({ length: 4 }, (_, i) => WORDS[((digest[i * 2] << 8) | digest[i * 2 + 1]) % WORDS.length]).join(" ");
}

const publicOf = (jwk: JsonWebKey): JsonWebKey => ({ kty: jwk.kty, crv: jwk.crv, x: jwk.x, y: jwk.y });

/* ------------------------------------------------------------ sealing */

/** A scope key, sealed so only the holder of `to`'s private ECDH key opens it. */
async function sealKey(raw: ArrayBuffer, to: JsonWebKey): Promise<string> {
  const them = await subtle().importKey("jwk", to, ECDH, false, []);
  const eph = (await subtle().generateKey(ECDH, true, ["deriveBits"])) as CryptoKeyPair;
  const bits = await subtle().deriveBits({ name: "ECDH", public: them }, eph.privateKey, 256);
  const kek = await hkdf(bits, "sluurp-e2e seal v1", ["encrypt"]);
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ct = await subtle().encrypt({ name: "AES-GCM", iv }, kek, raw);
  return JSON.stringify({ v: 1, epk: publicOf(await subtle().exportKey("jwk", eph.publicKey)), iv: b64(iv), ct: b64(ct) });
}

async function openSealed(sealed: string, mine: Mine): Promise<{ key: CryptoKey; raw: ArrayBuffer }> {
  const s = JSON.parse(sealed);
  const epk = await subtle().importKey("jwk", s.epk, ECDH, false, []);
  const bits = await subtle().deriveBits({ name: "ECDH", public: epk }, mine.ecdh, 256);
  const kek = await hkdf(bits, "sluurp-e2e seal v1", ["decrypt"]);
  const raw = await subtle().decrypt({ name: "AES-GCM", iv: unb64(s.iv) }, kek, unb64(s.ct));
  // Kept as bytes too, in memory only: a holder seals it on to a newcomer.
  return { key: await subtle().importKey("raw", raw, "AES-GCM", false, ["encrypt", "decrypt"]), raw };
}

async function hkdf(bits: ArrayBuffer, info: string, usages: KeyUsage[]): Promise<CryptoKey> {
  const base = await subtle().importKey("raw", bits, "HKDF", false, ["deriveKey"]);
  return subtle().deriveKey({ name: "HKDF", hash: "SHA-256", salt: new Uint8Array(32), info: enc.encode(info) }, base, { name: "AES-GCM", length: 256 }, false, usages);
}

/* ----------------------------------------------------------- the module */

class E2E {
  #client: Client | null = null;
  #user = "";
  #mine: Mine | null = null;
  #scopes = new Map<string, CryptoKey>();
  /** Raw scope keys this browser made, for sealing to others later. */
  #raw = new Map<string, ArrayBuffer>();
  #theirs = new Map<string, Theirs | null>();

  /** The Sluurp client, and who is signed in. */
  configure(client: Client, user: string) {
    if (user !== this.#user) {
      this.#mine = null;
      this.#scopes.clear();
      this.#raw.clear();
    }
    this.#client = client;
    this.#user = user;
    // Asks for a key this person holds, as the client's sockets hear them.
    (client as { onE2eAsk?: (scope: string, user: string) => void }).onE2eAsk = (scope, who) => void this.answerAsk(scope, who).catch(() => {});
  }

  /** The keys' work a sign-in started, done (a sign-in does not wait for it; see the client's `keysSettled`). */
  #settled(): Promise<unknown> {
    return (this.#client as { keysSettled?: Promise<unknown> } | null)?.keysSettled ?? Promise.resolve();
  }

  #send(path: string, init?: Parameters<Client["send"]>[1]) {
    if (!this.#client) throw new Error("e2e.configure(client, user) first");
    return this.#client.send(path, init);
  }

  /**
   * Signed in with a password, as `authWithPassword` calls it: this person's keys made the first time, opened
   * on a device without them, and kept locked with this password (after a reset, the device that still has
   * them locks them with the new one). A device that cannot open them stays `locked`, to be let in.
   */
  async signedIn(client: Client, user: string, password: string): Promise<void> {
    this.configure(client, user);
    const server = await this.#send("/e2e/me");
    if (!server.public) {
      await this.#make(password);
      return;
    }
    const here = await this.#me();
    const secret = await idbGet<{ ecdh: JsonWebKey; ecdsa: JsonWebKey }>("keys", `secret:${user}`);
    if (here && secret && JSON.stringify(here.public) === server.public) {
      const opens = await openBackup(server.backup ?? "", password).then(() => true, () => false);
      if (!opens) await this.#send("/e2e/me", { method: "PUT", body: { public: server.public, backup: await lockBackup(secret, password) } });
      return;
    }
    try {
      this.#mine = await keep(user, await openBackup(server.backup, password), JSON.parse(server.public));
    } catch {
      // Locked with another password, or an old passphrase: a device that has them lets this one in.
    }
  }

  /**
   * New keys, the old thrown away — what was sealed to them stops opening — locked with the account's
   * password: for somebody whose keys nothing here or elsewhere can open any more.
   */
  /**
   * After signing in without a password (Google, a sign-in link): the keys made and locked with a new passkey, or
   * opened with one of the person's passkeys (a fingerprint or face prompt). Nothing to type, and the server still
   * cannot open them: a passkey's secret never leaves the person's devices.
   */
  async signedInWithoutPassword(client: Client, user: string): Promise<void> {
    this.configure(client, user);
    const server = await this.#send("/e2e/me");
    if (!server.public) {
      await this.#make(null);
      await this.addPasskey();
      return;
    }
    const here = await this.#me();
    if (here && JSON.stringify(here.public) === server.public) return;
    await this.unlockWithPasskey();
  }

  /**
   * A copy of the keys locked with a new passkey (WebAuthn PRF), so a device signed in without the password can open
   * them. `false` where the passkey cannot give a secret (an authenticator without PRF).
   */
  async addPasskey(name = this.#user): Promise<boolean> {
    const secret = await idbGet<{ ecdh: JsonWebKey; ecdsa: JsonWebKey }>("keys", `secret:${this.#user}`);
    if (!secret) throw new Error("This device has no keys to lock with a passkey.");
    const salt = crypto.getRandomValues(new Uint8Array(32));
    const made = (await navigator.credentials.create({
      publicKey: {
        rp: { name: document.title || location.host },
        user: { id: enc.encode(this.#user), name, displayName: name },
        challenge: crypto.getRandomValues(new Uint8Array(32)),
        pubKeyCredParams: [{ type: "public-key", alg: -7 }, { type: "public-key", alg: -257 }],
        authenticatorSelection: { residentKey: "preferred", userVerification: "required" },
        extensions: { prf: { eval: { first: salt } } } as AuthenticationExtensionsClientInputs,
      },
    })) as PublicKeyCredential | null;
    if (!made) return false;
    const results = made.getClientExtensionResults() as { prf?: { enabled?: boolean; results?: { first?: ArrayBuffer } } };
    let secretOut = results.prf?.results?.first;
    // Some authenticators give the secret only when the passkey is used, not when it is made.
    if (!secretOut) {
      if (!results.prf?.enabled) return false;
      const used = (await navigator.credentials.get({
        publicKey: {
          challenge: crypto.getRandomValues(new Uint8Array(32)),
          allowCredentials: [{ type: "public-key", id: made.rawId }],
          userVerification: "required",
          extensions: { prf: { eval: { first: salt } } } as AuthenticationExtensionsClientInputs,
        },
      })) as PublicKeyCredential;
      secretOut = (used.getClientExtensionResults() as typeof results).prf?.results?.first;
      if (!secretOut) return false;
    }
    const key = await hkdf(secretOut, PASSKEY, ["encrypt"]);
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const ct = await subtle().encrypt({ name: "AES-GCM", iv }, key, enc.encode(JSON.stringify(secret)));
    const backup = JSON.stringify({ v: 1, kdf: "PRF-HKDF-SHA256", iv: b64(iv), ct: b64(ct) });
    await this.#send("/e2e/passkeys", { method: "POST", body: { credential: b64url(made.rawId), salt: b64url(salt), backup } });
    return true;
  }

  /** Opens the keys with one of the person's passkeys; `false` when none of theirs locked a copy. */
  async unlockWithPasskey(): Promise<boolean> {
    const server = await this.#send("/e2e/me");
    const passkeys = (server.passkeys ?? []) as { credential: string; salt: string; backup: string }[];
    if (!passkeys.length) return false;
    const used = (await navigator.credentials.get({
      publicKey: {
        challenge: crypto.getRandomValues(new Uint8Array(32)),
        allowCredentials: passkeys.map((p) => ({ type: "public-key" as const, id: unb64url(p.credential) })),
        userVerification: "required",
        extensions: {
          prf: { evalByCredential: Object.fromEntries(passkeys.map((p) => [p.credential, { first: unb64url(p.salt) }])) },
        } as AuthenticationExtensionsClientInputs,
      },
    })) as PublicKeyCredential;
    const row = passkeys.find((p) => p.credential === b64url(used.rawId));
    const out = (used.getClientExtensionResults() as { prf?: { results?: { first?: ArrayBuffer } } }).prf?.results?.first;
    if (!row || !out) return false;
    const b = JSON.parse(row.backup);
    const key = await hkdf(out, PASSKEY, ["decrypt"]);
    const plain = await subtle().decrypt({ name: "AES-GCM", iv: unb64(b.iv) }, key, unb64(b.ct));
    this.#mine = await keep(this.#user, JSON.parse(dec.decode(plain)), JSON.parse(server.public));
    return true;
  }

  async startAgain(password: string): Promise<void> {
    await this.#make(password, { replace: true });
  }

  /** The password changed here: the keys locked with the new one, from this device's copy. */
  async passwordChanged(password: string): Promise<void> {
    const secret = await idbGet<{ ecdh: JsonWebKey; ecdsa: JsonWebKey }>("keys", `secret:${this.#user}`);
    const mine = await this.#me();
    if (!secret || !mine) return;
    await this.#send("/e2e/me", { method: "PUT", body: { public: JSON.stringify(mine.public), backup: await lockBackup(secret, password) } });
  }

  /** New keys, locked with `lock` (a password or passphrase), kept here and on the account. */
  /** New keys; their backup locked with `lock`, or none when there is no password (a passkey locks a copy). */
  async #make(lock: string | null, options: { replace?: boolean } = {}): Promise<void> {
    const ecdh = (await subtle().generateKey(ECDH, true, ["deriveBits"])) as CryptoKeyPair;
    const ecdsa = (await subtle().generateKey(ECDSA, true, ["sign", "verify"])) as CryptoKeyPair;
    const secret = { ecdh: await subtle().exportKey("jwk", ecdh.privateKey), ecdsa: await subtle().exportKey("jwk", ecdsa.privateKey) };
    const pub = { ecdh: publicOf(await subtle().exportKey("jwk", ecdh.publicKey)), ecdsa: publicOf(await subtle().exportKey("jwk", ecdsa.publicKey)) };
    await this.#send("/e2e/me", { method: "PUT", body: { public: JSON.stringify(pub), backup: lock === null ? "" : await lockBackup(secret, lock), replace: !!options.replace } });
    this.#mine = await keep(this.#user, secret, pub);
  }

  async #me(): Promise<Mine | null> {
    if (this.#mine) return this.#mine;
    this.#mine = (await idbGet<Mine>("keys", `me:${this.#user}`)) ?? null;
    return this.#mine;
  }

  /**
   * Where this person stands: `none` — no keys yet, `setup()`; `locked` —
   * keys on the server, not in this browser, `unlock()`; `ready`.
   */
  async status(): Promise<"none" | "locked" | "ready"> {
    await this.#settled();
    const server = await this.#send("/e2e/me");
    if (!server.public) return "none";
    const here = await this.#me();
    // This browser's keys are the server's: or a new key was made elsewhere.
    if (here && JSON.stringify(here.public) === server.public) return "ready";
    return "locked";
  }

  /**
   * Make this person's keys, lock their backup with `passphrase`, and keep
   * them here.
   *
   * Only for somebody who has none. Keys already set open everything they
   * ever sealed and nothing else opens it, so replacing them throws away
   * every message and file: `replace` says that outright, and a browser
   * that simply lacks them should `unlock` or ask to be let in instead.
   */
  async setup(passphrase: string, options: { replace?: boolean } = {}): Promise<void> {
    if (passphrase.length < 10) throw new Error("A passphrase of at least 10 characters.");
    await this.#make(passphrase, options);
  }

  /**
   * When this person's copy of a scope's key was made.
   *
   * What it is for: a message older than the key it would be opened with
   * was sealed to a key since replaced, and saying so is the difference
   * between "not yet" and "never".
   */
  async keyMade(scope: string): Promise<string | null> {
    const got = await this.#send("/e2e/sealed", { query: { scope } });
    return (got.created_at as string) || null;
  }

  /** Whether a passphrase-locked backup exists at all: without one, no browser unlocks. */
  async hasBackup(): Promise<boolean> {
    return !!(await this.#send("/e2e/me")).backup;
  }

  /**
   * Whether this browser can hand its keys on — to a backup, or to another
   * device. Keys made before a browser kept the JWKs beside them cannot:
   * they are held as unexportable copies and go no further than here.
   */
  async canPassOn(): Promise<boolean> {
    return !!(await idbGet("keys", `secret:${this.#user}`));
  }

  /**
   * Lock this person's keys under a new passphrase, keeping the keys
   * themselves: what changes the passphrase, and what makes a backup for
   * somebody who has none.
   */
  async newBackup(passphrase: string): Promise<void> {
    if (passphrase.length < 10) throw new Error("A passphrase of at least 10 characters.");
    const secret = await idbGet<{ ecdh: JsonWebKey; ecdsa: JsonWebKey }>("keys", `secret:${this.#user}`);
    const mine = await this.#me();
    if (!secret || !mine) throw new Error("This browser cannot make a backup of these keys.");
    await this.#send("/e2e/me", { method: "PUT", body: { public: JSON.stringify(mine.public), backup: await lockBackup(secret, passphrase) } });
  }

  /** This person's keys from their backup, into this browser. */
  async unlock(passphrase: string): Promise<void> {
    const server = await this.#send("/e2e/me");
    if (!server.backup) {
      throw new Error(
        "There is no backup to unlock: ask a device you already use to let this one in.",
      );
    }
    const secret = await openBackup(server.backup, passphrase);
    this.#mine = await keep(this.#user, secret, JSON.parse(server.public));
  }

  /* ------------------------------------------------ letting a device in */

  /**
   * Ask a device already in to let this one in.
   *
   * This browser makes a key pair of its own and keeps the private half
   * here; the server is told only the public half and a few words. Those
   * words are what the two screens are compared on: a stranger who learnt
   * the passphrase still has to be approved by somebody looking at a device
   * that is already in, which is what the passphrase alone cannot ask for.
   */
  async askToJoin(name = navigator.userAgent.slice(0, 80)): Promise<{ id: string; words: string }> {
    const pair = (await subtle().generateKey(ECDH, true, ["deriveBits"])) as CryptoKeyPair;
    const secret = await subtle().exportKey("jwk", pair.privateKey);
    const pub = publicOf(await subtle().exportKey("jwk", pair.publicKey));
    const words = await sayable(JSON.stringify(pub));
    const asked = await this.#send("/e2e/devices", { method: "POST", body: { public: JSON.stringify(pub), name, words } });
    await idbPut("keys", `asking:${this.#user}`, { id: asked.id, secret, words });
    return { id: asked.id, words };
  }

  /** The words this browser is waiting on, if it has asked. */
  async asking(): Promise<{ id: string; words: string } | null> {
    const kept = await idbGet<{ id: string; words: string }>("keys", `asking:${this.#user}`);
    return kept ? { id: kept.id, words: kept.words } : null;
  }

  /**
   * Whether the asking has been answered: the keys, sealed to this browser,
   * opened and kept here. `false` while nobody has answered yet.
   */
  async joined(): Promise<boolean> {
    const kept = await idbGet<{ id: string; secret: JsonWebKey }>("keys", `asking:${this.#user}`);
    if (!kept) return false;
    const mine = ((await this.#send("/e2e/devices")).items ?? []) as { id: string; sealed: string }[];
    const row = mine.find((d) => d.id === kept.id);
    if (!row?.sealed) return false;
    const parcel = JSON.parse(row.sealed);
    const epk = await subtle().importKey("jwk", parcel.epk, ECDH, false, []);
    const ours = await subtle().importKey("jwk", kept.secret, ECDH, false, ["deriveBits"]);
    const bits = await subtle().deriveBits({ name: "ECDH", public: epk }, ours, 256);
    const kek = await hkdf(bits, "sluurp-e2e device v1", ["decrypt"]);
    const plain = await subtle().decrypt({ name: "AES-GCM", iv: unb64(parcel.iv) }, kek, unb64(parcel.ct));
    const secret = JSON.parse(dec.decode(plain)) as { ecdh: JsonWebKey; ecdsa: JsonWebKey };
    const server = await this.#send("/e2e/me");
    this.#mine = await keep(this.#user, secret, JSON.parse(server.public));
    await this.#send(`/e2e/devices/${kept.id}`, { method: "DELETE" });
    await idbDelete("keys", `asking:${this.#user}`);
    return true;
  }

  /** Devices of this person's waiting to be let in, for one that is in. */
  async waiting(): Promise<{ id: string; name: string; words: string; asked: string }[]> {
    const mine = ((await this.#send("/e2e/devices")).items ?? []) as { id: string; name: string; words: string; asked: string; sealed: string }[];
    return mine.filter((d) => !d.sealed).map(({ id, name, words, asked }) => ({ id, name, words, asked }));
  }

  /** Let one in: this person's keys, sealed to it alone. */
  async letIn(id: string): Promise<void> {
    const secret = await idbGet<{ ecdh: JsonWebKey; ecdsa: JsonWebKey }>("keys", `secret:${this.#user}`);
    if (!secret) {
      throw new Error(
        "These keys were made before this browser could pass them on. Unlock this browser again with the passphrase, or start again with new keys on the device that is asking — old messages will not open after that.",
      );
    }
    const rows = ((await this.#send("/e2e/devices")).items ?? []) as { id: string; public: string }[];
    const row = rows.find((d) => d.id === id);
    if (!row) throw new Error("That device is no longer asking.");
    const them = await subtle().importKey("jwk", JSON.parse(row.public), ECDH, false, []);
    const eph = (await subtle().generateKey(ECDH, true, ["deriveBits"])) as CryptoKeyPair;
    const bits = await subtle().deriveBits({ name: "ECDH", public: them }, eph.privateKey, 256);
    const kek = await hkdf(bits, "sluurp-e2e device v1", ["encrypt"]);
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const ct = await subtle().encrypt({ name: "AES-GCM", iv }, kek, enc.encode(JSON.stringify(secret)));
    const sealed = JSON.stringify({ v: 1, epk: publicOf(await subtle().exportKey("jwk", eph.publicKey)), iv: b64(iv), ct: b64(ct) });
    await this.#send(`/e2e/devices/${id}`, { method: "POST", body: { sealed } });
  }

  /** Refuse one, or forget a request this browser made. */
  async refuse(id: string): Promise<void> {
    await this.#send(`/e2e/devices/${id}`, { method: "DELETE" });
  }

  async #theirKeys(users: string[]): Promise<Map<string, Theirs | null>> {
    // Only keys found are remembered: somebody without keys yet may set them up at any moment.
    const wanted = users.filter((u) => !this.#theirs.get(u));
    if (wanted.length) {
      const got: Record<string, string> = await this.#send("/e2e/keys", { query: { users: wanted.join(",") } });
      for (const u of wanted) {
        const pub = got[u] ? JSON.parse(got[u]) : null;
        if (pub) {
          this.#theirs.set(u, {
            ecdh: await subtle().importKey("jwk", pub.ecdh, ECDH, true, []),
            ecdsa: await subtle().importKey("jwk", pub.ecdsa, ECDSA, false, ["verify"]),
          });
        }
      }
    }
    return new Map(users.map((u) => [u, this.#theirs.get(u) ?? null]));
  }

  /**
   * A scope's key: this person's sealed copy, opened; or — for a scope with
   * none sealed to anybody yet — a new one, sealed to everyone in `members`
   * who has keys. Says who could not be given it: people without keys yet.
   *
   * `mint` is what separates writing from reading. Writing to a scope whose
   * key is gone may make a new one: what is said after it works, and what
   * was said before was already lost. Reading may not — a new key opens
   * none of the bytes that are already there, it only turns "this cannot be
   * opened" into a decryption that fails with nothing to say, and it writes
   * itself over the sealed copy, which is the only record of what the file
   * was sealed to. So every decrypt asks with `mint: false`.
   */
  async key(scope: string, members: string[] = [], { mint = true }: { mint?: boolean } = {}): Promise<{ key: CryptoKey; missing: string[] }> {
    await this.#settled();
    const mine = await this.#me();
    if (!mine) throw new Error("Encryption is locked in this browser.");
    const cached = this.#scopes.get(scope);
    if (cached) return { key: cached, missing: await this.#passOn(scope, members) };
    const got = await this.#send("/e2e/sealed", { query: { scope } });
    if (got.sealed) {
      // A copy there is but this person's keys do not open: it was sealed to
      // keys they no longer have. Nobody else can open it for them either,
      // unless somebody else in it still holds theirs.
      const opened = await openSealed(got.sealed, mine).catch(() => null);
      if (!opened) {
        // A copy there is, but this person's keys do not open it: it was
        // sealed to keys they have since replaced. Somebody else in it can
        // hand theirs over; if nobody can, what was said before is lost —
        // and a new key is made here, so what is said after this works.
        const others = (got.holders ?? []).filter((who: string) => who !== this.#user);
        if (others.length) return this.#askAgain(scope, members, mint);
        if (!mint) throw SEALED_TO_OLD();
        const fresh = crypto.getRandomValues(new Uint8Array(32)).buffer;
        const made = await subtle().importKey("raw", fresh, "AES-GCM", false, ["encrypt", "decrypt"]);
        this.#scopes.set(scope, made);
        this.#raw.set(scope, fresh);
        return { key: made, missing: await this.#sealTo(scope, fresh, [...new Set([this.#user, ...members])], []) };
      }
      const { key, raw } = opened;
      this.#scopes.set(scope, key);
      this.#raw.set(scope, raw);
      return { key, missing: await this.#sealTo(scope, raw, [...members, ...(got.asking ?? [])], got.holders ?? [], got.asking ?? []) };
    }
    if ((got.holders ?? []).length) return this.#askAgain(scope, members, mint);
    // Nobody has it at all: whoever is writing makes it. A reader asking for
    // a key that was never kept is reading bytes nothing opens.
    if (!mint) throw SEALED_TO_OLD();
    const raw = crypto.getRandomValues(new Uint8Array(32)).buffer;
    const key = await subtle().importKey("raw", raw, "AES-GCM", false, ["encrypt", "decrypt"]);
    this.#scopes.set(scope, key);
    this.#raw.set(scope, raw);
    const missing = await this.#sealTo(scope, raw, [...new Set([this.#user, ...members])], []);
    return { key, missing };
  }

  /**
   * Somebody else holds a scope's key and this person has no copy that opens: their keys came after it was made, or
   * it was sealed to keys they have since replaced. They ask for it again (each holder is told at once, and any of
   * them whose page is open seals it to them: `answerAsk`); writing, they wait for it a little, reading they do not.
   */
  async #askAgain(scope: string, members: string[], mint: boolean): Promise<{ key: CryptoKey; missing: string[] }> {
    await this.#send("/e2e/sealed/ask", { method: "POST", body: { scope } }).catch(() => null);
    if (!mint) throw SHARE_AGAIN();
    const mine = (await this.#me())!;
    const until = Date.now() + 10_000;
    while (Date.now() < until) {
      await new Promise((resolve) => setTimeout(resolve, 400));
      const got = await this.#send("/e2e/sealed", { query: { scope } });
      const opened = got.sealed ? await openSealed(got.sealed, mine).catch(() => null) : null;
      if (!opened) continue;
      this.#scopes.set(scope, opened.key);
      this.#raw.set(scope, opened.raw);
      return { key: opened.key, missing: await this.#sealTo(scope, opened.raw, [...members, ...(got.asking ?? [])], got.holders ?? [], got.asking ?? []) };
    }
    throw SHARE_AGAIN();
  }

  /**
   * Somebody asked for a scope's key (`e2e-ask`, said to its holders): sealed to them again, when this person holds
   * it. The client's sockets call it; an app need not.
   */
  async answerAsk(scope: string, user: string): Promise<void> {
    if (!this.#client || !user || user === this.#user || !(await this.#me())) return;
    if (!this.#raw.get(scope)) await this.key(scope, [], { mint: false }).catch(() => null);
    const raw = this.#raw.get(scope);
    if (!raw) return;
    const got = await this.#send("/e2e/sealed", { query: { scope } });
    if ((got.asking ?? []).includes(user)) await this.#sealTo(scope, raw, [user], got.holders ?? [], [user]);
  }

  /** `asking`: those who asked for it again, whose copy (if any) is replaced. */
  async #sealTo(scope: string, raw: ArrayBuffer, users: string[], holders: string[], asking: string[] = []): Promise<string[]> {
    // Somebody asking has keys newer than any remembered here: theirs are read again.
    for (const u of asking) this.#theirs.delete(u);
    const mine = await this.#me();
    const theirs = await this.#theirKeys([...new Set(users)].filter((u) => u !== this.#user && (!holders.includes(u) || asking.includes(u))));
    const keys: Record<string, string> = {};
    const missing: string[] = [];
    if (!holders.includes(this.#user) && users.includes(this.#user)) keys[this.#user] = await sealKey(raw, mine!.public.ecdh);
    for (const [u, k] of theirs) {
      if (!k) missing.push(u);
      else keys[u] = await sealKey(raw, await subtle().exportKey("jwk", k.ecdh));
    }
    if (Object.keys(keys).length) await this.#send("/e2e/sealed", { method: "POST", body: { scope, keys } });
    return missing;
  }

  /**
   * Give a scope's key to those of `members` who have keys and not yet the
   * scope's — a newcomer to a conversation, say. Any holder whose browser
   * has opened it this visit can: its own copy is sealed to it alone, so it
   * seals the key afresh for each newcomer.
   */
  async share(scope: string, members: string[]): Promise<string[]> {
    return (await this.key(scope, members)).missing;
  }

  async #passOn(scope: string, members: string[]): Promise<string[]> {
    const raw = this.#raw.get(scope);
    if (!raw || !members.length) return [];
    const got = await this.#send("/e2e/sealed", { query: { scope } });
    return this.#sealTo(scope, raw, [...members, ...(got.asking ?? [])], got.holders ?? [], got.asking ?? []);
  }

  /** Text, encrypted to a scope and signed by this person: the string to store as a message's body. */
  async encryptText(scope: string, text: string, members: string[] = []): Promise<string> {
    const { key } = await this.key(scope, members);
    const mine = (await this.#me())!;
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const ct = new Uint8Array(await subtle().encrypt({ name: "AES-GCM", iv, additionalData: enc.encode(scope) }, key, enc.encode(text)));
    const signed = new Uint8Array([...iv, ...ct]);
    const sig = await subtle().sign({ name: "ECDSA", hash: "SHA-256" }, mine.ecdsa, signed);
    return `e2e:v1:${btoa(JSON.stringify({ by: this.#user, iv: b64(iv), ct: b64(ct), sig: b64(sig) }))}`;
  }

  /** This person's signature over `text`, or null without keys: for what is said, not kept (a call's fingerprint). */
  async sign(text: string): Promise<string | null> {
    const mine = await this.#me();
    if (!mine) return null;
    return b64(await subtle().sign({ name: "ECDSA", hash: "SHA-256" }, mine.ecdsa, enc.encode(text)));
  }

  /** Whether `sig` is `user`'s signature over `text`, made with `sign`. */
  async verify(user: string, text: string, sig: string): Promise<boolean> {
    const mine = await this.#me();
    const key = user === this.#user && mine
      ? await subtle().importKey("jwk", mine.public.ecdsa, ECDSA, false, ["verify"])
      : (await this.#theirKeys([user])).get(user)?.ecdsa;
    if (!key || !sig) return false;
    try {
      return await subtle().verify({ name: "ECDSA", hash: "SHA-256" }, key, unb64(sig), enc.encode(text));
    } catch {
      return false;
    }
  }

  /** Whether a stored body is ciphertext. */
  isEncrypted(body: string | null | undefined) {
    return !!body && body.startsWith("e2e:");
  }

  /**
   * A body back to its words — and whether its signature is its writer's.
   * `verified` false means somebody other than the named writer made it, or
   * it was changed after: show it as such.
   */
  async decryptText(scope: string, body: string, id?: string): Promise<{ text: string; by: string; verified: boolean }> {
    const reader = this.#user;
    const m = JSON.parse(atob(body.slice("e2e:v1:".length)));
    const { key } = await this.key(scope, [], { mint: false });
    const iv = unb64(m.iv);
    const ct = unb64(m.ct);
    const text = dec.decode(await subtle().decrypt({ name: "AES-GCM", iv, additionalData: enc.encode(scope) }, key, ct));
    const writer = (await this.#theirKeys([m.by])).get(m.by);
    const mine = await this.#me();
    const verifier = m.by === this.#user && mine ? await subtle().importKey("jwk", mine.public.ecdsa, ECDSA, false, ["verify"]) : writer?.ecdsa;
    const verified = !!verifier && (await subtle().verify({ name: "ECDSA", hash: "SHA-256" }, verifier, unb64(m.sig), new Uint8Array([...iv, ...ct])));
    if (id) this.#keepFor(reader, scope, id, text).catch(() => {});
    return { text, by: m.by, verified };
  }

  /** A file's bytes, encrypted to a scope: upload the result, keep nothing else. */
  async encryptFile(scope: string, file: Blob, members: string[] = []): Promise<Blob> {
    const { key } = await this.key(scope, members);
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const ct = await subtle().encrypt({ name: "AES-GCM", iv }, key, await file.arrayBuffer());
    // A marker, the nonce, then the ciphertext: recognisable, and self-contained.
    return new Blob([enc.encode("SLE2E1"), iv, ct], { type: "application/octet-stream" });
  }

  /**
   * A file encrypted with a key of its own — to be kept by `keep` once it has
   * a scope, and given in a link as `linkKey` — as Mega does: the file's key
   * is the file's alone, not a conversation's.
   */
  async encryptFileAlone(file: Blob): Promise<{ blob: Blob; raw: ArrayBuffer }> {
    const raw = crypto.getRandomValues(new Uint8Array(32)).buffer;
    const key = await subtle().importKey("raw", raw, "AES-GCM", false, ["encrypt"]);
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const ct = await subtle().encrypt({ name: "AES-GCM", iv }, key, await file.arrayBuffer());
    return { blob: new Blob([enc.encode("SLE2E1"), iv, ct], { type: "application/octet-stream" }), raw };
  }

  /** A key made elsewhere — a file's own — kept as a scope's, sealed to this person. */
  async keep(scope: string, raw: ArrayBuffer, members: string[] = []): Promise<void> {
    this.#scopes.set(scope, await subtle().importKey("raw", raw, "AES-GCM", false, ["encrypt", "decrypt"]));
    this.#raw.set(scope, raw);
    await this.#sealTo(scope, raw, [...new Set([this.#user, ...members])], []);
  }

  /** A scope's key as text for a link's `#`: base64url, the key and nothing else. */
  async linkKey(scope: string): Promise<string> {
    await this.key(scope);
    const raw = this.#raw.get(scope);
    if (!raw) throw new Error("This file's key is not open here.");
    return b64(raw).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  /** Whether some bytes are a file encrypted here. */
  async isEncryptedFile(blob: Blob) {
    return dec.decode(await blob.slice(0, 6).arrayBuffer()) === "SLE2E1";
  }

  /** A file's bytes back, as `type`. */
  async decryptFile(scope: string, blob: Blob, type = "application/octet-stream"): Promise<Blob> {
    const bytes = new Uint8Array(await blob.arrayBuffer());
    const { key } = await this.key(scope, [], { mint: false });
    const plain = await subtle().decrypt({ name: "AES-GCM", iv: bytes.slice(6, 18) }, key, bytes.slice(18));
    return new Blob([plain], { type });
  }

  /* ------------------------------------------------ search, on this device */

  async #indexKey(user = this.#user): Promise<CryptoKey> {
    let key = await idbGet<CryptoKey>("keys", `index:${user}`);
    if (!key) {
      key = await subtle().generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
      await idbPut("keys", `index:${user}`, key);
    }
    return key;
  }

  /** Keep a decrypted text for searching, encrypted at rest under this device's own key. */
  async remember(scope: string, id: string, text: string): Promise<void> {
    return this.#keepFor(this.#user, scope, id, text);
  }

  /** Kept for whoever read it — named when it was read, not when this runs. */
  async #keepFor(user: string, scope: string, id: string, text: string): Promise<void> {
    const key = await this.#indexKey(user);
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const ct = await subtle().encrypt({ name: "AES-GCM", iv }, key, enc.encode(text));
    await idbPut("texts", `${user}|${scope}|${id}`, { user, scope, id, iv, ct });
  }

  /** What this device has decrypted that says `words`: each scope and id, and the text. */
  async search(words: string): Promise<{ scope: string; id: string; text: string }[]> {
    const q = words.trim().toLowerCase();
    if (!q) return [];
    const key = await this.#indexKey();
    const out: { scope: string; id: string; text: string }[] = [];
    for (const row of await idbAll<{ user: string; scope: string; id: string; iv: Uint8Array; ct: ArrayBuffer }>("texts")) {
      if (row.user !== this.#user) continue;
      const text = dec.decode(await subtle().decrypt({ name: "AES-GCM", iv: row.iv as Uint8Array<ArrayBuffer> }, key, row.ct));
      if (text.toLowerCase().includes(q)) out.push({ scope: row.scope, id: row.id, text });
    }
    return out;
  }
}

/** The one instance: its keys and cache are this browser's, for whoever is signed in. */
export const e2e = new E2E();
