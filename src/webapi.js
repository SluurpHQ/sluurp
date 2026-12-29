// The web platform's standard globals, for scripts running in QuickJS.
// See `webapi.rs` for what is here, what crosses to the host, and what differs.
(() => {
  const G = globalThis;
  const host = (payload) => {
    const reply = JSON.parse(__sluurp_host(JSON.stringify(payload)));
    if (!reply.ok) throw new TypeError(reply.error);
    return reply.value;
  };
  // Work the host started on the event loop: a ticket now, settled later.
  const waiting = new Map();
  G.__sluurp_settle = (id, text) => {
    const w = waiting.get(id);
    if (!w) return;
    waiting.delete(id);
    const reply = JSON.parse(text);
    if (reply.ok) w.resolve(reply.value);
    else w.reject(new TypeError(reply.error));
  };
  const later = (value) =>
    value && typeof value === "object" && "ticket" in value
      ? new Promise((resolve, reject) => waiting.set(value.ticket, { resolve, reject }))
      : Promise.resolve(value);
  const define = (name, value) => {
    if (!(name in G)) Object.defineProperty(G, name, { value, writable: true, configurable: true, enumerable: false });
  };

  /* ------------------------------------------------------------ bytes */

  const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const B64_INDEX = new Map([...B64].map((c, i) => [c, i]));
  const toBase64 = (bytes) => {
    let out = "";
    let i = 0;
    for (; i + 2 < bytes.length; i += 3) {
      const n = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
      out += B64[n >> 18] + B64[(n >> 12) & 63] + B64[(n >> 6) & 63] + B64[n & 63];
    }
    if (i < bytes.length) {
      const n = (bytes[i] << 16) | ((bytes[i + 1] ?? 0) << 8);
      out += B64[n >> 18] + B64[(n >> 12) & 63] + (i + 1 < bytes.length ? B64[(n >> 6) & 63] : "=") + "=";
    }
    return out;
  };
  const fromBase64 = (text) => {
    const clean = String(text).replace(/[\t\n\f\r ]/g, "").replace(/=+$/, "");
    if (/[^A-Za-z0-9+/]/.test(clean) || clean.length % 4 === 1) {
      throw new DOMException("The string to be decoded is not correctly encoded.", "InvalidCharacterError");
    }
    const out = new Uint8Array(Math.floor((clean.length * 3) / 4));
    let bits = 0;
    let value = 0;
    let at = 0;
    for (const c of clean) {
      value = (value << 6) | B64_INDEX.get(c);
      bits += 6;
      if (bits >= 8) {
        bits -= 8;
        out[at++] = (value >> bits) & 255;
      }
    }
    return out;
  };

  const utf8Encode = (text) => {
    const s = String(text);
    const out = [];
    for (let i = 0; i < s.length; i++) {
      let c = s.charCodeAt(i);
      if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
        const d = s.charCodeAt(i + 1);
        if (d >= 0xdc00 && d <= 0xdfff) {
          c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00);
          i++;
        } else c = 0xfffd;
      } else if (c >= 0xd800 && c <= 0xdfff) c = 0xfffd;
      if (c < 0x80) out.push(c);
      else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
      else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
      else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    }
    return new Uint8Array(out);
  };
  const utf8Decode = (bytes, fatal) => {
    let out = "";
    for (let i = 0; i < bytes.length; ) {
      const a = bytes[i];
      let c = 0xfffd;
      let n = 1;
      if (a < 0x80) c = a;
      else if (a >= 0xc2 && a < 0xe0 && (bytes[i + 1] & 0xc0) === 0x80) {
        c = ((a & 31) << 6) | (bytes[i + 1] & 63);
        n = 2;
      } else if (a >= 0xe0 && a < 0xf0 && (bytes[i + 1] & 0xc0) === 0x80 && (bytes[i + 2] & 0xc0) === 0x80) {
        c = ((a & 15) << 12) | ((bytes[i + 1] & 63) << 6) | (bytes[i + 2] & 63);
        n = 3;
        if (c < 0x800 || (c >= 0xd800 && c <= 0xdfff)) c = 0xfffd;
      } else if (a >= 0xf0 && a < 0xf5 && (bytes[i + 1] & 0xc0) === 0x80 && (bytes[i + 2] & 0xc0) === 0x80 && (bytes[i + 3] & 0xc0) === 0x80) {
        c = ((a & 7) << 18) | ((bytes[i + 1] & 63) << 12) | ((bytes[i + 2] & 63) << 6) | (bytes[i + 3] & 63);
        n = 4;
        if (c < 0x10000 || c > 0x10ffff) c = 0xfffd;
      }
      if (c === 0xfffd && fatal && a !== 0xef) throw new TypeError("The encoded data was not valid for encoding utf-8");
      out += String.fromCodePoint(c);
      i += n;
    }
    return out;
  };
  /** Anything a body or a digest may be given, as bytes. */
  const asBytes = (data) => {
    if (data == null) return new Uint8Array(0);
    if (data instanceof Uint8Array) return data;
    if (data instanceof ArrayBuffer) return new Uint8Array(data);
    if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    if (data instanceof Blob) return data._bytes;
    return utf8Encode(String(data));
  };
  const buffer = (bytes) => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);

  class DOMException extends Error {
    constructor(message = "", name = "Error") {
      super(message);
      this.name = name;
    }
  }
  define("DOMException", DOMException);

  define("btoa", (text) => {
    const s = String(text);
    const bytes = new Uint8Array(s.length);
    for (let i = 0; i < s.length; i++) {
      const c = s.charCodeAt(i);
      if (c > 255) throw new DOMException("The string to be encoded contains characters outside of the Latin1 range.", "InvalidCharacterError");
      bytes[i] = c;
    }
    return toBase64(bytes);
  });
  define("atob", (text) => String.fromCharCode(...fromBase64(text)));

  class TextEncoder {
    get encoding() {
      return "utf-8";
    }
    encode(input = "") {
      return utf8Encode(input);
    }
    encodeInto(input, dest) {
      const bytes = utf8Encode(input);
      const n = Math.min(bytes.length, dest.length);
      dest.set(bytes.subarray(0, n));
      return { read: String(input).length, written: n };
    }
  }
  class TextDecoder {
    constructor(label = "utf-8", options = {}) {
      const l = String(label).toLowerCase();
      if (l !== "utf-8" && l !== "utf8" && l !== "unicode-1-1-utf-8") throw new RangeError(`The encoding label provided ('${label}') is invalid.`);
      this.fatal = !!options.fatal;
      this.ignoreBOM = !!options.ignoreBOM;
    }
    get encoding() {
      return "utf-8";
    }
    decode(input) {
      let bytes = asBytes(input);
      if (!this.ignoreBOM && bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) bytes = bytes.subarray(3);
      return utf8Decode(bytes, this.fatal);
    }
  }
  define("TextEncoder", TextEncoder);
  define("TextDecoder", TextDecoder);

  class Blob {
    constructor(parts = [], options = {}) {
      const chunks = parts.map((p) => asBytes(p));
      const size = chunks.reduce((n, c) => n + c.length, 0);
      const bytes = new Uint8Array(size);
      let at = 0;
      for (const c of chunks) {
        bytes.set(c, at);
        at += c.length;
      }
      this._bytes = bytes;
      this.type = String(options.type ?? "").toLowerCase();
    }
    get size() {
      return this._bytes.length;
    }
    async text() {
      return utf8Decode(this._bytes);
    }
    async arrayBuffer() {
      return buffer(this._bytes);
    }
    async bytes() {
      return this._bytes.slice();
    }
    slice(start = 0, end = this.size, type = "") {
      return new Blob([this._bytes.slice(start, end)], { type });
    }
  }
  define("Blob", Blob);

  /* ------------------------------------------------------------ URL */

  const DEFAULT_PORTS = { "http:": "80", "https:": "443", "ws:": "80", "wss:": "443", "ftp:": "21" };
  const SPECIAL = new Set(Object.keys(DEFAULT_PORTS).concat("file:"));
  const encodePart = (s, keep) => s.replace(/[^A-Za-z0-9\-._~!$&'()*+,;=:@\/%]/g, (c) => (keep && keep.includes(c) ? c : [...utf8Encode(c)].map((b) => "%" + b.toString(16).toUpperCase().padStart(2, "0")).join("")));
  const normalizePath = (path) => {
    const out = [];
    const parts = path.split("/");
    for (let i = 0; i < parts.length; i++) {
      const p = parts[i];
      if (p === "..") {
        if (out.length > 1) out.pop();
        if (i === parts.length - 1) out.push("");
      } else if (p === ".") {
        if (i === parts.length - 1) out.push("");
      } else out.push(p);
    }
    const joined = out.join("/");
    return joined.startsWith("/") ? joined : "/" + joined;
  };

  class URLSearchParams {
    constructor(init = "") {
      this._list = [];
      this._url = null;
      if (typeof init === "string") this._parse(init);
      else if (init instanceof URLSearchParams) this._list = init._list.map((p) => [...p]);
      else if (init && typeof init[Symbol.iterator] === "function") for (const [k, v] of init) this._list.push([String(k), String(v)]);
      else if (init && typeof init === "object") for (const k of Object.keys(init)) this._list.push([k, String(init[k])]);
    }
    _parse(text) {
      this._list = [];
      const s = text.startsWith("?") ? text.slice(1) : text;
      if (!s) return;
      const dec = (x) => {
        try {
          return decodeURIComponent(x.replace(/\+/g, " "));
        } catch {
          return x;
        }
      };
      for (const pair of s.split("&")) {
        if (!pair) continue;
        const at = pair.indexOf("=");
        this._list.push(at < 0 ? [dec(pair), ""] : [dec(pair.slice(0, at)), dec(pair.slice(at + 1))]);
      }
    }
    _update() {
      if (this._url) {
        const s = this.toString();
        this._url._search = s ? "?" + s : "";
      }
    }
    get size() {
      return this._list.length;
    }
    append(k, v) {
      this._list.push([String(k), String(v)]);
      this._update();
    }
    delete(k, v) {
      this._list = this._list.filter(([a, b]) => !(a === String(k) && (v === undefined || b === String(v))));
      this._update();
    }
    get(k) {
      const hit = this._list.find(([a]) => a === String(k));
      return hit ? hit[1] : null;
    }
    getAll(k) {
      return this._list.filter(([a]) => a === String(k)).map(([, b]) => b);
    }
    has(k, v) {
      return this._list.some(([a, b]) => a === String(k) && (v === undefined || b === String(v)));
    }
    set(k, v) {
      const key = String(k);
      const at = this._list.findIndex(([a]) => a === key);
      if (at < 0) this._list.push([key, String(v)]);
      else {
        this._list[at][1] = String(v);
        this._list = this._list.filter(([a], i) => a !== key || i === at);
      }
      this._update();
    }
    sort() {
      this._list.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
      this._update();
    }
    forEach(fn, self) {
      for (const [k, v] of this._list) fn.call(self, v, k, this);
    }
    *entries() {
      yield* this._list.map((p) => [...p]);
    }
    *keys() {
      for (const [k] of this._list) yield k;
    }
    *values() {
      for (const [, v] of this._list) yield v;
    }
    [Symbol.iterator]() {
      return this.entries();
    }
    toString() {
      const enc = (x) => encodeURIComponent(x).replace(/%20/g, "+").replace(/[!'()~]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase());
      return this._list.map(([k, v]) => `${enc(k)}=${enc(v)}`).join("&");
    }
  }

  const URL_RE = /^([a-zA-Z][a-zA-Z0-9+.\-]*:)(?:\/\/(?:([^:@\/?#]*)(?::([^@\/?#]*))?@)?(\[[^\]]*\]|[^:\/?#]*)(?::(\d*))?)?([^?#]*)(\?[^#]*)?(#.*)?$/;

  class URL {
    constructor(input, base) {
      const text = String(input).trim();
      let m = URL_RE.exec(text);
      if (!m || (SPECIAL.has(m[1].toLowerCase()) && m[4] === undefined && m[1].toLowerCase() !== "file:" && !text.slice(m[1].length).startsWith("//"))) {
        if (base === undefined) throw new TypeError(`Invalid URL: ${text}`);
        const b = base instanceof URL ? base : new URL(base);
        const r = /^([^?#]*)(\?[^#]*)?(#.*)?$/.exec(text);
        this._copy(b);
        const [, path, search, hash] = r;
        if (text.startsWith("//")) {
          const again = new URL(b.protocol + text);
          this._copy(again);
          return;
        }
        if (path) {
          this._pathname = normalizePath(path.startsWith("/") ? path : b._pathname.replace(/[^/]*$/, "") + path);
          this._search = search ?? "";
          this._hash = hash ?? "";
        } else if (search !== undefined) {
          this._search = search;
          this._hash = hash ?? "";
        } else this._hash = hash ?? "";
        this._search = this._search === "?" ? "" : this._search;
        this._params();
        return;
      }
      this._protocol = m[1].toLowerCase();
      this._username = m[2] ?? "";
      this._password = m[3] ?? "";
      this._hostname = (m[4] ?? "").toLowerCase();
      this._port = m[5] && m[5] !== DEFAULT_PORTS[this._protocol] ? String(Number(m[5])) : "";
      const path = encodePart(m[6] ?? "", "");
      this._pathname = SPECIAL.has(this._protocol) ? normalizePath(path || "/") : path;
      this._search = m[7] && m[7] !== "?" ? encodePart(m[7], "?") : "";
      this._hash = m[8] && m[8] !== "#" ? encodePart(m[8], "#") : "";
      if (SPECIAL.has(this._protocol) && this._protocol !== "file:" && !this._hostname) throw new TypeError(`Invalid URL: ${text}`);
      this._params();
    }
    _copy(b) {
      for (const k of ["_protocol", "_username", "_password", "_hostname", "_port", "_pathname", "_search", "_hash"]) this[k] = b[k];
    }
    _params() {
      this._sp = new URLSearchParams(this._search);
      this._sp._url = this;
    }
    static canParse(input, base) {
      try {
        new URL(input, base);
        return true;
      } catch {
        return false;
      }
    }
    static parse(input, base) {
      try {
        return new URL(input, base);
      } catch {
        return null;
      }
    }
    get protocol() { return this._protocol; }
    set protocol(v) { this._protocol = String(v).replace(/:?$/, ":").toLowerCase(); }
    get username() { return this._username; }
    set username(v) { this._username = String(v); }
    get password() { return this._password; }
    set password(v) { this._password = String(v); }
    get hostname() { return this._hostname; }
    set hostname(v) { this._hostname = String(v).toLowerCase(); }
    get port() { return this._port; }
    set port(v) { const p = String(v); this._port = p === DEFAULT_PORTS[this._protocol] ? "" : p; }
    get host() { return this._hostname + (this._port ? ":" + this._port : ""); }
    set host(v) { const [h, p = ""] = String(v).split(":"); this.hostname = h; this.port = p; }
    get origin() { return SPECIAL.has(this._protocol) && this._protocol !== "file:" ? `${this._protocol}//${this.host}` : "null"; }
    get pathname() { return this._pathname; }
    set pathname(v) { const p = encodePart(String(v), ""); this._pathname = SPECIAL.has(this._protocol) ? normalizePath(p) : p; }
    get search() { return this._search; }
    set search(v) { const s = String(v); this._search = s && s !== "?" ? (s.startsWith("?") ? s : "?" + s) : ""; this._params(); }
    get searchParams() { return this._sp; }
    get hash() { return this._hash; }
    set hash(v) { const h = String(v); this._hash = h && h !== "#" ? (h.startsWith("#") ? h : "#" + h) : ""; }
    get href() {
      const auth = this._username || this._password ? `${this._username}${this._password ? ":" + this._password : ""}@` : "";
      const authority = SPECIAL.has(this._protocol) || this._hostname ? `//${auth}${this.host}` : "";
      return `${this._protocol}${authority}${this._pathname}${this._search}${this._hash}`;
    }
    set href(v) { this._copy(new URL(v)); this._params(); }
    toString() { return this.href; }
    toJSON() { return this.href; }
  }
  define("URL", URL);
  define("URLSearchParams", URLSearchParams);

  /* ------------------------------------------------------------ events, abort */

  class Event {
    constructor(type, init = {}) {
      this.type = String(type);
      this.bubbles = !!init.bubbles;
      this.cancelable = !!init.cancelable;
      this.defaultPrevented = false;
      this.timeStamp = Date.now();
    }
    preventDefault() {
      if (this.cancelable) this.defaultPrevented = true;
    }
    stopPropagation() {}
    stopImmediatePropagation() {}
  }
  class EventTarget {
    constructor() {
      this._listeners = new Map();
    }
    addEventListener(type, fn, options = {}) {
      if (!fn) return;
      const list = this._listeners.get(type) ?? [];
      if (!list.some((l) => l.fn === fn)) list.push({ fn, once: !!(typeof options === "object" && options.once) });
      this._listeners.set(type, list);
      if (typeof options === "object" && options.signal) options.signal.addEventListener("abort", () => this.removeEventListener(type, fn), { once: true });
    }
    removeEventListener(type, fn) {
      this._listeners.set(type, (this._listeners.get(type) ?? []).filter((l) => l.fn !== fn));
    }
    dispatchEvent(event) {
      if (!event.target) event.target = this;
      event.currentTarget = this;
      for (const l of [...(this._listeners.get(event.type) ?? [])]) {
        if (l.once) this.removeEventListener(event.type, l.fn);
        typeof l.fn === "function" ? l.fn.call(this, event) : l.fn.handleEvent(event);
      }
      const on = this["on" + event.type];
      if (typeof on === "function") on.call(this, event);
      return !event.defaultPrevented;
    }
  }
  define("Event", Event);
  define("EventTarget", EventTarget);

  class AbortSignal extends EventTarget {
    constructor() {
      super();
      this.aborted = false;
      this.reason = undefined;
      this.onabort = null;
    }
    throwIfAborted() {
      if (this.aborted) throw this.reason;
    }
    _abort(reason) {
      if (this.aborted) return;
      this.aborted = true;
      this.reason = reason === undefined ? new DOMException("This operation was aborted", "AbortError") : reason;
      this.dispatchEvent(new Event("abort"));
    }
    static abort(reason) {
      const s = new AbortSignal();
      s._abort(reason);
      return s;
    }
    static timeout(ms) {
      const s = new AbortSignal();
      setTimeout(() => s._abort(new DOMException("The operation was aborted due to timeout", "TimeoutError")), ms);
      return s;
    }
    static any(signals) {
      const s = new AbortSignal();
      for (const one of signals) {
        if (one.aborted) {
          s._abort(one.reason);
          break;
        }
        one.addEventListener("abort", () => s._abort(one.reason), { once: true });
      }
      return s;
    }
  }
  class AbortController {
    constructor() {
      this.signal = new AbortSignal();
    }
    abort(reason) {
      this.signal._abort(reason);
    }
  }
  define("AbortSignal", AbortSignal);
  define("AbortController", AbortController);

  /* ------------------------------------------------------------ timers */

  const timers = new Map();
  let nextTimer = 1;
  const schedule = (fn, ms, args, repeat) => {
    if (typeof fn !== "function") throw new TypeError("The callback must be a function");
    const id = nextTimer++;
    const delay = Math.max(0, Number(ms) || 0);
    timers.set(id, { fn, args, due: Date.now() + delay, every: repeat ? Math.max(1, delay) : 0 });
    return id;
  };
  define("setTimeout", (fn, ms, ...args) => schedule(fn, ms, args, false));
  define("setInterval", (fn, ms, ...args) => schedule(fn, ms, args, true));
  define("clearTimeout", (id) => void timers.delete(Number(id)));
  define("clearInterval", (id) => void timers.delete(Number(id)));
  define("setImmediate", (fn, ...args) => schedule(fn, 0, args, false));
  define("clearImmediate", (id) => void timers.delete(Number(id)));
  define("queueMicrotask", (fn) => void Promise.resolve().then(fn));
  // Fires what is due; answers how long until the next, or -1 for none.
  G.__sluurp_timers = () => {
    const now = Date.now();
    const due = [...timers.entries()].filter(([, t]) => t.due <= now).sort((a, b) => a[1].due - b[1].due || a[0] - b[0]);
    for (const [id, t] of due) {
      if (!timers.has(id)) continue;
      if (t.every) t.due = now + t.every;
      else timers.delete(id);
      t.fn(...t.args);
    }
    if (!timers.size) return -1;
    return Math.max(0, Math.min(...[...timers.values()].map((t) => t.due)) - Date.now());
  };

  const started = Date.now();
  define("performance", { now: () => Date.now() - started, timeOrigin: started, mark() {}, measure() {} });

  /* ------------------------------------------------------------ console */

  const show = (value, depth = 0) => {
    if (typeof value === "string") return depth ? JSON.stringify(value) : value;
    if (value instanceof Error) return value.stack ? `${value.name}: ${value.message}\n${value.stack}` : `${value.name}: ${value.message}`;
    if (typeof value === "function") return `[Function: ${value.name || "anonymous"}]`;
    if (typeof value === "bigint") return `${value}n`;
    if (typeof value === "symbol") return value.toString();
    if (value === undefined) return "undefined";
    if (value instanceof URL) return `URL ${JSON.stringify(value.href)}`;
    if (value && typeof value === "object") {
      if (depth > 2) return Array.isArray(value) ? "[Array]" : "[Object]";
      try {
        if (value instanceof Map) return `Map(${value.size}) {${[...value].map(([k, v]) => ` ${show(k, depth + 1)} => ${show(v, depth + 1)}`).join(",")} }`;
        if (value instanceof Set) return `Set(${value.size}) {${[...value].map((v) => " " + show(v, depth + 1)).join(",")} }`;
        return JSON.stringify(value, (_, v) => (typeof v === "bigint" ? `${v}n` : v));
      } catch {
        return String(value);
      }
    }
    return String(value);
  };
  const format = (args) => {
    if (typeof args[0] === "string" && /%[sdifoOjc%]/.test(args[0])) {
      let i = 1;
      const head = args[0].replace(/%([sdifoOjc%])/g, (m, c) => {
        if (c === "%") return "%";
        if (i >= args.length) return m;
        const v = args[i++];
        if (c === "s") return typeof v === "string" ? v : show(v, 1);
        if (c === "d" || c === "i") return String(parseInt(v, 10));
        if (c === "f") return String(parseFloat(v));
        if (c === "c") return "";
        return show(v, 1);
      });
      return [head, ...args.slice(i).map((a) => show(a))].join(" ");
    }
    return args.map((a) => show(a)).join(" ");
  };
  const log = (level) => (...args) => {
    try {
      host({ op: "log", level, text: format(args) });
    } catch {
      /* a log that cannot be written is not a reason to fail */
    }
  };
  const counts = new Map();
  const clocks = new Map();
  define("console", {
    log: log("info"),
    info: log("info"),
    debug: log("debug"),
    trace: log("debug"),
    warn: log("warn"),
    error: log("error"),
    dir: (v) => log("info")(v),
    table: (v) => log("info")(v),
    assert: (ok, ...rest) => { if (!ok) log("error")("Assertion failed", ...rest); },
    count: (label = "default") => { counts.set(label, (counts.get(label) ?? 0) + 1); log("info")(`${label}: ${counts.get(label)}`); },
    countReset: (label = "default") => counts.delete(label),
    time: (label = "default") => clocks.set(label, Date.now()),
    timeLog: (label = "default", ...rest) => log("info")(`${label}: ${Date.now() - (clocks.get(label) ?? Date.now())}ms`, ...rest),
    timeEnd: (label = "default") => { log("info")(`${label}: ${Date.now() - (clocks.get(label) ?? Date.now())}ms`); clocks.delete(label); },
    group: log("info"),
    groupCollapsed: log("info"),
    groupEnd: () => {},
  });

  /* ------------------------------------------------------------ structuredClone */

  define("structuredClone", (value) => {
    const seen = new Map();
    const clone = (v) => {
      if (v === null || typeof v !== "object") {
        if (typeof v === "function" || typeof v === "symbol") throw new DOMException(`${String(v)} could not be cloned.`, "DataCloneError");
        return v;
      }
      if (seen.has(v)) return seen.get(v);
      let out;
      if (v instanceof Date) out = new Date(v.getTime());
      else if (v instanceof RegExp) out = new RegExp(v.source, v.flags);
      else if (v instanceof ArrayBuffer) out = v.slice(0);
      else if (ArrayBuffer.isView(v)) out = new v.constructor(v);
      else if (v instanceof Map) {
        out = new Map();
        seen.set(v, out);
        for (const [k, x] of v) out.set(clone(k), clone(x));
        return out;
      } else if (v instanceof Set) {
        out = new Set();
        seen.set(v, out);
        for (const x of v) out.add(clone(x));
        return out;
      } else if (v instanceof Error) {
        out = new v.constructor(v.message);
        out.stack = v.stack;
      } else if (Array.isArray(v)) {
        out = [];
        seen.set(v, out);
        v.forEach((x, i) => (out[i] = clone(x)));
        return out;
      } else {
        out = {};
        seen.set(v, out);
        for (const k of Object.keys(v)) out[k] = clone(v[k]);
        return out;
      }
      seen.set(v, out);
      return out;
    };
    return clone(value);
  });

  /* ------------------------------------------------------------ crypto */

  const random = (n) => fromBase64(host({ op: "random", n }));
  const HASHES = new Set(["SHA-1", "SHA-256", "SHA-384", "SHA-512"]);
  const hashName = (alg) => {
    const name = String(typeof alg === "string" ? alg : alg?.name ?? "").toUpperCase().replace(/^SHA-?/, "SHA-");
    if (!HASHES.has(name)) throw new DOMException(`Unrecognized name: ${String(alg?.name ?? alg)}`, "NotSupportedError");
    return name;
  };
  class CryptoKey {
    constructor(algorithm, extractable, usages, raw, type = "secret", pair = {}) {
      this.type = type;
      this.algorithm = algorithm;
      this.extractable = extractable;
      this.usages = usages;
      Object.defineProperty(this, "_raw", { value: raw });
      Object.defineProperty(this, "_pkcs8", { value: pair.pkcs8 });
      Object.defineProperty(this, "_public", { value: pair.public });
    }
  }
  const NAMES = { ED25519: "Ed25519", "RSASSA-PKCS1-V1_5": "RSASSA-PKCS1-v1_5" };
  const algName = (a) => {
    const n = String(a?.name ?? a).toUpperCase();
    return NAMES[n] ?? n;
  };
  const SECRET = new Set(["HMAC", "AES-GCM", "AES-CBC", "AES-CTR", "PBKDF2", "HKDF"]);
  const PAIRED = new Set(["ECDSA", "ECDH", "Ed25519", "X25519", "RSASSA-PKCS1-v1_5", "RSA-PSS", "RSA-OAEP"]);
  const AES = new Set(["AES-GCM", "AES-CBC", "AES-CTR"]);
  const b64 = (x) => toBase64(asBytes(x));
  // The host's refusals, as the DOMException the standard names.
  const sub = (payload) => {
    try {
      return host(payload);
    } catch (e) {
      const m = /^(\w+Error): (.*)$/s.exec(e.message);
      throw m ? new DOMException(m[2], m[1]) : e;
    }
  };
  const kindOf = (name, algorithm) =>
    name === "ECDSA" || name === "ECDH"
      ? { kind: "ec", curve: algorithm.namedCurve }
      : name === "Ed25519"
        ? { kind: "ed25519" }
        : name === "X25519"
          ? { kind: "x25519" }
          : { kind: "rsa" };
  const pairAlgorithm = (name, algorithm, info) =>
    name === "ECDSA" || name === "ECDH"
      ? { name, namedCurve: info.curve ?? algorithm.namedCurve }
      : name === "Ed25519" || name === "X25519"
        ? { name }
        : { name, hash: { name: hashName(algorithm.hash) } };
  const secretAlgorithm = (name, algorithm, raw) =>
    name === "HMAC"
      ? { name, hash: { name: hashName(algorithm.hash) }, length: raw.length * 8 }
      : AES.has(name)
        ? { name, length: raw.length * 8 }
        : { name };
  const pairKey = (name, algorithm, info, extractable, usages) => {
    const alg = pairAlgorithm(name, algorithm, info);
    if ((name === "ECDSA" || name === "ECDH") && algorithm.namedCurve && info.curve && algorithm.namedCurve !== info.curve) throw new DOMException("The key's curve is not the one named", "DataError");
    const pair = { public: fromBase64(info.public), pkcs8: info.pkcs8 ? fromBase64(info.pkcs8) : undefined };
    const type = pair.pkcs8 ? "private" : "public";
    const allowed = type === "private" ? ["sign", "decrypt", "unwrapKey", "deriveBits", "deriveKey"] : ["verify", "encrypt", "wrapKey"];
    return new CryptoKey(alg, !!extractable, [...usages].filter((u) => allowed.includes(u)), null, type, pair);
  };
  /** Encrypt or decrypt with AES-GCM, AES-CBC, AES-CTR or RSA-OAEP. */
  const cipher = (algorithm, key, data, encrypt) => {
    const name = algName(algorithm);
    let out;
    if (name === "AES-GCM") out = sub({ op: "subtle.aes", encrypt, key: b64(key._raw), iv: b64(algorithm.iv), aad: algorithm.additionalData ? b64(algorithm.additionalData) : null, data: b64(data) });
    else if (name === "AES-CBC") out = sub({ op: "subtle.cbc", encrypt, key: b64(key._raw), iv: b64(algorithm.iv), data: b64(data) });
    else if (name === "AES-CTR") out = sub({ op: "subtle.ctr", key: b64(key._raw), counter: b64(algorithm.counter), length: algorithm.length ?? 64, data: b64(data) });
    else if (name === "RSA-OAEP")
      out = sub({ op: "subtle.oaep", encrypt, hash: key.algorithm.hash.name, label: algorithm.label ? b64(algorithm.label) : null, public: encrypt ? b64(key._public) : null, pkcs8: encrypt ? null : b64(key._pkcs8), data: b64(data) });
    else throw new DOMException(`${name} doesn't encrypt`, "NotSupportedError");
    return buffer(fromBase64(out));
  };
  const subtle = {
    async digest(alg, data) {
      return buffer(fromBase64(host({ op: "digest", alg: hashName(alg), data: toBase64(asBytes(data)) })));
    },
    async importKey(format, keyData, algorithm, extractable, usages) {
      const name = algName(algorithm);
      if (SECRET.has(name)) {
        let raw;
        if (format === "raw") raw = asBytes(keyData).slice();
        else if (format === "jwk" && keyData?.k) raw = Sluurp.encoding.base64url.decode(keyData.k);
        else throw new DOMException(`Unsupported key format for ${name}: ${format}`, "NotSupportedError");
        return new CryptoKey(secretAlgorithm(name, algorithm, raw), !!extractable, [...usages], raw);
      }
      if (!PAIRED.has(name)) throw new DOMException(`Unrecognized algorithm: ${name}`, "NotSupportedError");
      let info;
      if (format === "raw") {
        if (name.startsWith("RSA")) throw new DOMException("RSA keys are not imported raw", "NotSupportedError");
        info = { ...kindOf(name, algorithm), public: b64(keyData) };
      } else if (format === "spki") info = sub({ op: "subtle.spki.read", der: b64(keyData) });
      else if (format === "pkcs8") info = sub({ op: "subtle.pkcs8.read", der: b64(keyData) });
      else if (format === "jwk") info = sub({ op: "subtle.jwk.read", jwk: keyData });
      else throw new DOMException(`Unsupported key format: ${format}`, "NotSupportedError");
      return pairKey(name, algorithm, info, extractable, usages);
    },
    async generateKey(algorithm, extractable, usages) {
      const name = algName(algorithm);
      if (name === "HMAC") {
        const hash = hashName(algorithm.hash);
        const bits = algorithm.length ?? (hash === "SHA-384" || hash === "SHA-512" ? 1024 : 512);
        return new CryptoKey({ name: "HMAC", hash: { name: hash }, length: bits }, !!extractable, [...usages], random(Math.ceil(bits / 8)));
      }
      if (AES.has(name)) {
        const sizes = name === "AES-GCM" ? [128, 256] : [128, 192, 256];
        if (!sizes.includes(algorithm.length)) throw new DOMException(`${name} keys are ${sizes.join(", ")} bits here`, "OperationError");
        return new CryptoKey({ name, length: algorithm.length }, !!extractable, [...usages], random(algorithm.length / 8));
      }
      if (PAIRED.has(name)) {
        const rsa = name.startsWith("RSA");
        const made = sub({ op: "subtle.generate", ...kindOf(name, algorithm), ...(rsa ? { bits: algorithm.modulusLength ?? 2048, exponent: algorithm.publicExponent ? b64(algorithm.publicExponent) : null } : {}) });
        const info = { ...kindOf(name, algorithm), ...made };
        return {
          privateKey: pairKey(name, algorithm, info, extractable, usages),
          publicKey: pairKey(name, algorithm, { ...info, pkcs8: undefined }, true, usages),
        };
      }
      throw new DOMException(`${name} keys can't be generated`, "NotSupportedError");
    },
    async exportKey(format, key) {
      if (!key.extractable) throw new DOMException("key is not extractable", "InvalidAccessError");
      const name = key.algorithm.name;
      if (key.type === "secret") {
        if (format === "raw") return buffer(key._raw);
        if (format === "jwk") {
          const alg = name === "HMAC" ? "HS" + key.algorithm.hash.name.slice(4) : AES.has(name) ? `A${key._raw.length * 8}${name.slice(4)}` : undefined;
          return { kty: "oct", k: Sluurp.encoding.base64url.encode(key._raw), alg, ext: true, key_ops: key.usages };
        }
        throw new DOMException(`Unsupported key format: ${format}`, "NotSupportedError");
      }
      const kind = kindOf(name, key.algorithm);
      if (format === "raw" && key.type === "public" && !name.startsWith("RSA")) return buffer(key._public);
      if (format === "spki" && key.type === "public") return buffer(fromBase64(sub({ op: "subtle.spki.write", ...kind, public: b64(key._public) })));
      if (format === "pkcs8" && key.type === "private") return buffer(key._pkcs8);
      if (format === "jwk") {
        const jwk = sub({ op: "subtle.jwk.write", ...kind, public: b64(key._public), pkcs8: key._pkcs8 ? b64(key._pkcs8) : null });
        return { ...jwk, ext: true, key_ops: key.usages };
      }
      throw new DOMException(`A ${key.type} key can't be exported as ${format}`, "InvalidAccessError");
    },
    async sign(algorithm, key, data) {
      const name = algName(algorithm);
      if (name === "HMAC") return buffer(fromBase64(host({ op: "hmac", alg: key.algorithm.hash.name, key: toBase64(key._raw), data: toBase64(asBytes(data)) })));
      if (key.type !== "private") throw new DOMException("Signing needs a private key", "InvalidAccessError");
      const hash = name === "ECDSA" ? hashName(algorithm.hash) : key.algorithm.hash?.name;
      if (name === "ECDSA" && hash !== (key.algorithm.namedCurve === "P-384" ? "SHA-384" : "SHA-256")) throw new DOMException("ECDSA here signs P-256 with SHA-256 and P-384 with SHA-384", "NotSupportedError");
      const scheme = name === "RSA-PSS" ? "pss" : "pkcs1";
      return buffer(fromBase64(sub({ op: "subtle.sign", ...kindOf(name, key.algorithm), hash, scheme, pkcs8: b64(key._pkcs8), data: b64(data) })));
    },
    async verify(algorithm, key, signature, data) {
      const name = algName(algorithm);
      if (name === "HMAC") {
        const want = new Uint8Array(await subtle.sign(algorithm, key, data));
        const got = asBytes(signature);
        if (want.length !== got.length) return false;
        let diff = 0;
        for (let i = 0; i < want.length; i++) diff |= want[i] ^ got[i];
        return diff === 0;
      }
      const hash = name === "ECDSA" ? hashName(algorithm.hash) : key.algorithm.hash?.name;
      const scheme = name === "RSA-PSS" ? "pss" : "pkcs1";
      return sub({ op: "subtle.verify", ...kindOf(name, key.algorithm), hash, scheme, public: b64(key._public), signature: b64(signature), data: b64(data) });
    },
    async encrypt(algorithm, key, data) {
      return cipher(algorithm, key, data, true);
    },
    async decrypt(algorithm, key, data) {
      return cipher(algorithm, key, data, false);
    },
    async deriveBits(algorithm, key, length) {
      const name = algName(algorithm);
      if (name === "ECDH" || name === "X25519") {
        const other = algorithm.public;
        if (!(other instanceof CryptoKey) || other.type !== "public") throw new DOMException("deriveBits needs the other side's public key as `public`", "InvalidAccessError");
        return buffer(fromBase64(sub({ op: "subtle.ecdh", ...kindOf(name, key.algorithm), pkcs8: b64(key._pkcs8), public: b64(other._public), bits: length ?? null })));
      }
      const hash = hashName(algorithm.hash);
      if (name === "PBKDF2") return buffer(fromBase64(sub({ op: "subtle.pbkdf2", hash, key: b64(key._raw), salt: b64(algorithm.salt), iterations: algorithm.iterations, bits: length })));
      if (name === "HKDF") return buffer(fromBase64(sub({ op: "subtle.hkdf", hash, key: b64(key._raw), salt: b64(algorithm.salt), info: b64(algorithm.info ?? new Uint8Array(0)), bits: length })));
      throw new DOMException(`${name} can't derive bits here`, "NotSupportedError");
    },
    async deriveKey(algorithm, key, derived, extractable, usages) {
      const name = algName(derived);
      const bits = derived.length ?? (name === "HMAC" ? (["SHA-384", "SHA-512"].includes(hashName(derived.hash)) ? 1024 : 512) : 256);
      return subtle.importKey("raw", await subtle.deriveBits(algorithm, key, bits), derived, extractable, usages);
    },
  };
  define("CryptoKey", CryptoKey);
  define("crypto", {
    subtle,
    getRandomValues(array) {
      if (!ArrayBuffer.isView(array) || array instanceof Float32Array || array instanceof Float64Array) {
        throw new DOMException("The data argument must be an integer-type TypedArray", "TypeMismatchError");
      }
      if (array.byteLength > 65536) throw new DOMException("The ArrayBufferView's byte length exceeds 65536", "QuotaExceededError");
      new Uint8Array(array.buffer, array.byteOffset, array.byteLength).set(random(array.byteLength));
      return array;
    },
    randomUUID() {
      const b = random(16);
      b[6] = (b[6] & 0x0f) | 0x40;
      b[8] = (b[8] & 0x3f) | 0x80;
      const h = [...b].map((x) => x.toString(16).padStart(2, "0")).join("");
      return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
    },
  });

  // UUID v7 (RFC 9562): the time in milliseconds first, so ids sort as they were made; a counter in
  // rand_a keeps those made in the same millisecond in order.
  let v7last = 0, v7seq = 0;
  const uuidv7 = () => {
    const b = random(16);
    let ms = Date.now();
    if (ms <= v7last) {
      v7seq = (v7seq + 1) & 0xfff;
      if (v7seq === 0) v7last++;
      ms = v7last;
    } else {
      v7last = ms;
      v7seq = ((b[6] & 0x0f) << 8) | b[7];
      v7seq &= 0x7ff;
    }
    for (let i = 5; i >= 0; i--, ms = Math.floor(ms / 256)) b[i] = ms & 0xff;
    b[6] = 0x70 | (v7seq >> 8);
    b[7] = v7seq & 0xff;
    b[8] = (b[8] & 0x3f) | 0x80;
    const h = [...b].map((x) => x.toString(16).padStart(2, "0")).join("");
    return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
  };

  /* ------------------------------------------------------------ streams */

  class ReadableStream {
    constructor(source = {}) {
      this._queue = [];
      this._readers = [];
      this._done = false;
      this._error = null;
      this._source = source;
      this._pulling = null;
      this.locked = false;
      const controller = {
        enqueue: (chunk) => {
          const r = this._readers.shift();
          if (r) r.resolve({ value: chunk, done: false });
          else this._queue.push(chunk);
        },
        close: () => {
          this._done = true;
          for (const r of this._readers.splice(0)) r.resolve({ value: undefined, done: true });
        },
        error: (e) => {
          this._error = e;
          for (const r of this._readers.splice(0)) r.reject(e);
        },
      };
      this._controller = controller;
      source.start?.(controller);
    }
    _read() {
      if (this._queue.length) return Promise.resolve({ value: this._queue.shift(), done: false });
      if (this._error) return Promise.reject(this._error);
      if (this._done) return Promise.resolve({ value: undefined, done: true });
      const p = new Promise((resolve, reject) => this._readers.push({ resolve, reject }));
      if (this._source.pull && !this._pulling) {
        this._pulling = Promise.resolve(this._source.pull(this._controller))
          .catch((e) => this._controller.error(e))
          .finally(() => (this._pulling = null));
      }
      return p;
    }
    getReader() {
      if (this.locked) throw new TypeError("ReadableStream is locked");
      this.locked = true;
      return {
        read: () => this._read(),
        releaseLock: () => (this.locked = false),
        cancel: (reason) => this.cancel(reason),
        closed: Promise.resolve(),
      };
    }
    async cancel(reason) {
      this._done = true;
      this._queue = [];
      await this._source.cancel?.(reason);
    }
    async *[Symbol.asyncIterator]() {
      const reader = this.getReader();
      try {
        for (;;) {
          const { value, done } = await reader.read();
          if (done) return;
          yield value;
        }
      } finally {
        reader.releaseLock();
      }
    }
    values() {
      return this[Symbol.asyncIterator]();
    }
    pipeThrough(transform) {
      this.pipeTo(transform.writable).catch(() => {});
      return transform.readable;
    }
    async pipeTo(writable) {
      const writer = writable.getWriter();
      try {
        for await (const chunk of this) await writer.write(chunk);
        await writer.close();
      } catch (e) {
        await writer.abort?.(e);
        throw e;
      }
    }
    tee() {
      const parts = [];
      let done = false;
      const pump = this._read.bind(this);
      const branch = () => {
        let at = 0;
        return new ReadableStream({
          async pull(c) {
            while (at >= parts.length && !done) {
              const r = await pump();
              if (r.done) done = true;
              else parts.push(r.value);
            }
            if (at < parts.length) c.enqueue(parts[at++]);
            else c.close();
          },
        });
      };
      this.locked = true;
      return [branch(), branch()];
    }
    static from(iterable) {
      const it = iterable[Symbol.asyncIterator]?.() ?? iterable[Symbol.iterator]();
      return new ReadableStream({
        async pull(c) {
          const { value, done } = await it.next();
          if (done) c.close();
          else c.enqueue(value);
        },
      });
    }
  }
  define("ReadableStream", ReadableStream);

  class WritableStream {
    constructor(sink = {}) {
      this._sink = sink;
      this.locked = false;
      sink.start?.({ error() {} });
    }
    getWriter() {
      if (this.locked) throw new TypeError("WritableStream is locked");
      this.locked = true;
      const sink = this._sink;
      return {
        write: async (chunk) => sink.write?.(chunk, {}),
        close: async () => sink.close?.(),
        abort: async (reason) => sink.abort?.(reason),
        releaseLock: () => (this.locked = false),
        ready: Promise.resolve(),
        closed: Promise.resolve(),
        desiredSize: 1,
      };
    }
  }
  define("WritableStream", WritableStream);

  class TransformStream {
    constructor(transformer = {}) {
      let out;
      this.readable = new ReadableStream({ start: (c) => (out = c) });
      const controller = {
        enqueue: (chunk) => out.enqueue(chunk),
        error: (e) => out.error(e),
        terminate: () => out.close(),
      };
      transformer.start?.(controller);
      this.writable = new WritableStream({
        write: async (chunk) => (transformer.transform ? transformer.transform(chunk, controller) : controller.enqueue(chunk)),
        close: async () => {
          await transformer.flush?.(controller);
          out.close();
        },
        abort: (e) => out.error(e),
      });
    }
  }
  define("TransformStream", TransformStream);

  const compression = (op, format) => {
    if (!["gzip", "deflate", "deflate-raw", "br"].includes(format)) throw new TypeError(`Unsupported compression format: '${format}'`);
    const parts = [];
    return {
      transform: (chunk) => void parts.push(asBytes(chunk)),
      flush: (c) => {
        const all = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
        let at = 0;
        for (const p of parts) all.set(p, (at += p.length) - p.length);
        c.enqueue(fromBase64(host({ op, format, data: toBase64(all) })));
      },
    };
  };
  class CompressionStream extends TransformStream {
    constructor(format) {
      super(compression("compress", format));
    }
  }
  class DecompressionStream extends TransformStream {
    constructor(format) {
      super(compression("decompress", format));
    }
  }
  define("CompressionStream", CompressionStream);
  define("DecompressionStream", DecompressionStream);

  /** A response body the host is still receiving, as a stream of bytes. */
  const hostStream = (id) =>
    new ReadableStream({
      async pull(c) {
        const r = await later(host({ op: "body.read", id }));
        if (r.done) c.close();
        else c.enqueue(fromBase64(r.chunk));
      },
      cancel() {
        host({ op: "body.cancel", id });
      },
    });

  /* ------------------------------------------------------------ fetch */

  class Headers {
    constructor(init) {
      this._map = new Map();
      if (init instanceof Headers) for (const [k, v] of init) this.append(k, v);
      else if (Array.isArray(init) || (init && typeof init[Symbol.iterator] === "function")) for (const [k, v] of init) this.append(k, v);
      else if (init && typeof init === "object") for (const k of Object.keys(init)) this.append(k, init[k]);
    }
    _key(name) {
      const k = String(name).toLowerCase();
      if (!/^[!#$%&'*+\-.^_`|~0-9a-z]+$/.test(k)) throw new TypeError(`Invalid header name: "${name}"`);
      return k;
    }
    append(name, value) {
      const k = this._key(name);
      const v = String(value).trim();
      this._map.set(k, [...(this._map.get(k) ?? []), v]);
    }
    set(name, value) {
      this._map.set(this._key(name), [String(value).trim()]);
    }
    get(name) {
      const v = this._map.get(this._key(name));
      return v ? v.join(", ") : null;
    }
    getSetCookie() {
      return [...(this._map.get("set-cookie") ?? [])];
    }
    has(name) {
      return this._map.has(this._key(name));
    }
    delete(name) {
      this._map.delete(this._key(name));
    }
    forEach(fn, self) {
      for (const [k, v] of this) fn.call(self, v, k, this);
    }
    *entries() {
      for (const k of [...this._map.keys()].sort()) {
        if (k === "set-cookie") for (const v of this._map.get(k)) yield [k, v];
        else yield [k, this.get(k)];
      }
    }
    *keys() {
      for (const [k] of this.entries()) yield k;
    }
    *values() {
      for (const [, v] of this.entries()) yield v;
    }
    [Symbol.iterator]() {
      return this.entries();
    }
  }

  /** What a body was given, as bytes, and the type it implies. */
  const extract = (body) => {
    if (body == null) return [null, null];
    if (typeof body === "string") return [utf8Encode(body), "text/plain;charset=UTF-8"];
    if (body instanceof URLSearchParams) return [utf8Encode(body.toString()), "application/x-www-form-urlencoded;charset=UTF-8"];
    if (body instanceof Blob) return [body._bytes, body.type || null];
    if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) return [asBytes(body).slice(), null];
    return [utf8Encode(String(body)), "text/plain;charset=UTF-8"];
  };

  class Body {
    _init(body, headers) {
      if (body instanceof ReadableStream) this._stream = body;
      const [bytes, type] = body instanceof ReadableStream ? [null, null] : extract(body);
      this._bytes = bytes;
      this._used = false;
      if (type && !headers.has("content-type")) headers.set("content-type", type);
    }
    get bodyUsed() {
      return this._used;
    }
    get body() {
      if (this._stream === undefined) {
        const bytes = this._bytes;
        this._stream = bytes
          ? new ReadableStream({ start: (c) => (c.enqueue(bytes), c.close()) })
          : null;
      }
      return this._stream;
    }
    async _take() {
      if (this._used) throw new TypeError("Body is unusable: Body has already been read");
      this._used = true;
      if (this._stream === undefined || this._stream === null) return this._bytes ?? new Uint8Array(0);
      const parts = [];
      let size = 0;
      for await (const part of this._stream) {
        parts.push(part);
        size += part.length;
      }
      const all = new Uint8Array(size);
      let at = 0;
      for (const part of parts) all.set(part, (at += part.length) - part.length);
      return all;
    }
    async arrayBuffer() {
      return buffer(await this._take());
    }
    async bytes() {
      return (await this._take()).slice();
    }
    async text() {
      return utf8Decode(await this._take());
    }
    async json() {
      return JSON.parse(utf8Decode(await this._take()));
    }
    async blob() {
      return new Blob([await this._take()], { type: this.headers.get("content-type") ?? "" });
    }
  }

  class Request extends Body {
    constructor(input, init = {}) {
      super();
      const from = input instanceof Request ? input : null;
      this.url = from ? from.url : new URL(String(input)).href;
      this.method = String(init.method ?? from?.method ?? "GET").toUpperCase();
      this.headers = new Headers(init.headers ?? from?.headers);
      this.redirect = init.redirect ?? from?.redirect ?? "follow";
      this.signal = init.signal ?? from?.signal ?? new AbortSignal();
      this.credentials = init.credentials ?? "same-origin";
      this.mode = init.mode ?? "cors";
      this.cache = init.cache ?? "default";
      const body = init.body !== undefined ? init.body : from?._bytes ?? null;
      if (body != null && (this.method === "GET" || this.method === "HEAD")) throw new TypeError("Request with GET/HEAD method cannot have body.");
      this._init(body, this.headers);
    }
    clone() {
      if (this._used) throw new TypeError("Request body is already used");
      return new Request(this);
    }
  }

  class Response extends Body {
    constructor(body = null, init = {}) {
      super();
      this.status = init.status ?? 200;
      if (this.status < 200 || this.status > 599) throw new RangeError(`The status provided (${this.status}) is outside the range [200, 599].`);
      this.statusText = String(init.statusText ?? "");
      this.headers = new Headers(init.headers);
      this.type = "default";
      this.url = "";
      this.redirected = false;
      this._init(body, this.headers);
    }
    get ok() {
      return this.status >= 200 && this.status < 300;
    }
    clone() {
      if (this._used) throw new TypeError("Response body is already used");
      const copy = new Response(this._bytes, { status: this.status, statusText: this.statusText, headers: this.headers });
      copy.url = this.url;
      copy.redirected = this.redirected;
      copy.type = this.type;
      return copy;
    }
    static json(data, init = {}) {
      const headers = new Headers(init.headers);
      if (!headers.has("content-type")) headers.set("content-type", "application/json");
      return new Response(JSON.stringify(data), { ...init, headers });
    }
    static redirect(url, status = 302) {
      if (![301, 302, 303, 307, 308].includes(status)) throw new RangeError("Invalid status code");
      return new Response(null, { status, headers: { location: new URL(url).href } });
    }
    static error() {
      const r = new Response(null, { status: 200 });
      r.type = "error";
      Object.defineProperty(r, "status", { value: 0 });
      return r;
    }
  }

  define("Headers", Headers);
  define("Request", Request);
  define("Response", Response);

  define("fetch", async (input, init = {}) => {
    const request = new Request(input, init);
    request.signal.throwIfAborted();
    const body = request._bytes ?? (request._stream ? await request._take() : null);
    let reply;
    try {
      const started = host({
        op: "fetch",
        url: request.url,
        method: request.method,
        headers: [...request.headers],
        body: body ? toBase64(body) : null,
        redirect: request.redirect,
        publicOnly: init?.publicOnly === true,
      });
      const ticket = started?.ticket;
      const stop = () => ticket !== undefined && host({ op: "abort", id: ticket });
      request.signal.addEventListener("abort", stop, { once: true });
      try {
        reply = await Promise.race([
          later(started),
          new Promise((_, reject) => request.signal.addEventListener("abort", () => reject(request.signal.reason), { once: true })),
        ]);
      } finally {
        request.signal.removeEventListener("abort", stop);
      }
    } catch (error) {
      if (request.signal.aborted) throw request.signal.reason;
      // As undici and Deno say it: a TypeError, with why underneath.
      throw new TypeError("fetch failed", { cause: error });
    }
    request.signal.throwIfAborted();
    const response = new Response(null, {
      status: reply.status === 0 || reply.status < 200 ? 200 : reply.status,
      statusText: reply.statusText,
      headers: reply.headers,
    });
    // A 1xx or a manual redirect is still the status the server sent.
    Object.defineProperty(response, "status", { value: reply.status });
    if (reply.stream !== undefined) {
      response._bytes = null;
      response._stream = hostStream(reply.stream);
      request.signal.addEventListener("abort", () => host({ op: "body.cancel", id: reply.stream }), { once: true });
    } else response._bytes = fromBase64(reply.body);
    response.url = reply.url;
    response.redirected = reply.redirected;
    response.type = "basic";
    return response;
  });

  /* ------------------------------------------------------------ Sluurp.* */

  // What Bun keeps on `Bun`, for the same jobs, under our own name.

  const YAML = {
    parse: (text) => host({ op: "yaml.parse", text: String(text) }),
    stringify: (value) => host({ op: "yaml.stringify", value: JSON.parse(JSON.stringify(value ?? null)) }),
  };
  const TOML = {
    parse: (text) => host({ op: "toml.parse", text: String(text) }),
    stringify: (value) => host({ op: "toml.stringify", value: JSON.parse(JSON.stringify(value)) }),
  };
  const JSON5 = {
    parse: (text) => host({ op: "json5.parse", text: String(text) }),
    stringify: (value) => host({ op: "json5.stringify", value: JSON.parse(JSON.stringify(value ?? null)) }),
  };
  /**
   * XML. parse(text) gives a plain object, as the other formats do: attributes as "@name", text beside
   * elements as "#text", an element repeated as an array. stringify(value) is the way back. document(text)
   * gives the root element to walk instead: find("Invoice > ID"), findAll("item[type=book]"), attr, text,
   * children, elements. A document with a DTD is refused, so no entity tricks; nothing outside it is read.
   */
  class XmlNode {
    constructor(j, parent = null) {
      this.name = j.n;
      this.attrs = j.a ?? {};
      this.parent = parent;
      this.children = (j.c ?? []).map((c) => (typeof c === "string" ? c : new XmlNode(c, this)));
    }
    get elements() { return this.children.filter((c) => typeof c !== "string"); }
    get text() { return this.children.map((c) => (typeof c === "string" ? c : c.text)).join(""); }
    attr(name) { return this.attrs[name] ?? null; }
    findAll(selector) {
      // Names, * and [attr] or [attr=value], joined by spaces (anywhere under) or > (a child).
      const steps = [];
      let via = " ";
      for (const tok of String(selector).trim().split(/\s*(>)\s*|\s+/).filter(Boolean)) {
        if (tok === ">") { via = ">"; continue; }
        const m = /^([\w.\-:*]*)(?:\[([\w.\-:]+)(?:=["']?([^"'\]]*)["']?)?\])?$/.exec(tok);
        if (!m) throw new Error(`XML: ${tok} is not a selector this understands`);
        steps.push({ via, name: m[1] || "*", attr: m[2], value: m[3] });
        via = " ";
      }
      const below = (n) => n.elements.flatMap((e) => [e, ...below(e)]);
      const fits = (e, s) => (s.name === "*" || e.name === s.name.split(":").pop()) && (!s.attr || (s.value === undefined ? s.attr in e.attrs : e.attrs[s.attr] === s.value));
      // From the root, a selector starts above it, as from a document: find("Invoice > ID") finds the root's ID.
      let found = [this.parent ? this : { elements: [this] }];
      for (const s of steps) {
        const seen = new Set();
        found = found.flatMap((n) => (s.via === ">" ? n.elements : below(n))).filter((e) => fits(e, s) && !seen.has(e) && seen.add(e));
      }
      return found;
    }
    find(selector) { return this.findAll(selector)[0] ?? null; }
    toObject() {
      const els = this.elements;
      const own = Object.entries(this.attrs);
      const words = this.children.filter((c) => typeof c === "string").join("").trim();
      if (!els.length && !own.length) return words;
      const out = {};
      for (const [k, v] of own) out["@" + k] = v;
      if (words) out["#text"] = words;
      for (const e of els) {
        const v = e.toObject();
        out[e.name] = e.name in out ? [].concat(out[e.name], [v]) : v;
      }
      return out;
    }
  }
  const xmlEscape = (s, attr) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(attr ? /"/g : /(?!)/g, "&quot;");
  const xmlTag = (name, value) => {
    if (!/^[A-Za-z_][\w.\-:]*$/.test(name)) throw new Error(`XML: ${name} is not an element's name`);
    if (Array.isArray(value)) return value.map((v) => xmlTag(name, v)).join("");
    if (value === null || value === undefined) return `<${name}/>`;
    if (typeof value !== "object") return `<${name}>${xmlEscape(value)}</${name}>`;
    const attrs = Object.entries(value).filter(([k]) => k.startsWith("@")).map(([k, v]) => ` ${k.slice(1)}="${xmlEscape(v, true)}"`).join("");
    const inner = Object.entries(value).filter(([k]) => !k.startsWith("@")).map(([k, v]) => (k === "#text" ? xmlEscape(v) : xmlTag(k, v))).join("");
    return inner ? `<${name}${attrs}>${inner}</${name}>` : `<${name}${attrs}/>`;
  };
  const XML = {
    document: (text) => new XmlNode(host({ op: "xml.parse", text: String(text) })),
    parse: (text) => { const root = XML.document(text); return { [root.name]: root.toObject() }; },
    stringify(value, { declaration = true } = {}) {
      const entries = Object.entries(value ?? {});
      if (entries.length !== 1) throw new Error("XML.stringify: one root element, as { Invoice: { … } }");
      return (declaration ? '<?xml version="1.0" encoding="UTF-8"?>' : "") + xmlTag(entries[0][0], entries[0][1]);
    },
    /** A function's answer as XML: return Sluurp.XML.respond(xml). */
    respond: (text, status = 200) => ({ status, body: { $xml: String(text) } }),
  };
  const JSONL = {
    /** Every line a value; blank lines skipped; a bad line named by number. */
    parse(input) {
      const text = typeof input === "string" ? input : utf8Decode(asBytes(input));
      const out = [];
      text.split(/\r?\n/).forEach((line, i) => {
        if (!line.trim()) return;
        try {
          out.push(JSON.parse(line));
        } catch (error) {
          throw new SyntaxError(`JSONL line ${i + 1}: ${error.message}`);
        }
      });
      return out;
    },
    stringify: (values) => [...values].map((v) => JSON.stringify(v)).join("\n") + "\n",
  };

  // Tokens against cross-site request forgery: a nonce, when it was made and
  // for how long, signed with HMAC-SHA256 over the session it belongs to — so
  // a token taken from one session is worth nothing in another.
  const b64url = (bytes) => toBase64(bytes).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  const fromB64url = (text) => fromBase64(String(text).replace(/-/g, "+").replace(/_/g, "/"));
  const csrfSign = (secret, payload, sessionId) =>
    b64url(fromBase64(host({ op: "hmac", alg: "SHA-256", key: toBase64(utf8Encode(secret)), data: toBase64(utf8Encode(`${payload}|${sessionId ?? ""}`)) })));
  const CSRF = {
    generate(secret, options = {}) {
      if (typeof secret === "object" && secret !== null) [secret, options] = [options.secret, secret];
      if (!secret) throw new TypeError("CSRF.generate needs a secret");
      const expiresIn = Number(options.expiresIn ?? 24 * 60 * 60 * 1000);
      const payload = `${b64url(random(16))}.${Date.now()}.${expiresIn}`;
      return `${b64url(utf8Encode(payload))}.${csrfSign(String(secret), payload, options.sessionId)}`;
    },
    verify(token, options = {}) {
      try {
        const secret = options.secret;
        if (!secret || typeof token !== "string") return false;
        const [encoded, signature] = token.split(".");
        const payload = utf8Decode(fromB64url(encoded));
        const [, issued, expiresIn] = payload.split(".");
        const want = csrfSign(String(secret), payload, options.sessionId);
        if (want.length !== (signature ?? "").length) return false;
        let diff = 0;
        for (let i = 0; i < want.length; i++) diff |= want.charCodeAt(i) ^ signature.charCodeAt(i);
        if (diff !== 0) return false;
        const age = Date.now() - Number(issued);
        return age >= 0 && age <= Number(options.maxAge ?? expiresIn);
      } catch {
        return false;
      }
    },
  };

  /** A file inside an archive: a Blob with a name. */
  class File extends Blob {
    constructor(parts, name, options = {}) {
      super(parts, options);
      this.name = String(name);
      this.lastModified = options.lastModified ?? Date.now();
    }
  }
  define("File", File);

  // Tar archives, gzipped or not: made from `{ name: contents }`, or read
  // from the bytes of one.
  class Archive {
    constructor(input, options = {}) {
      this._gzip = options.compress === "gzip" || options.gzip === true;
      this._files = new Map();
      if (input instanceof ArrayBuffer || ArrayBuffer.isView(input) || input instanceof Blob) {
        for (const [name, data] of host({ op: "tar.read", data: toBase64(asBytes(input)) })) this._files.set(name, fromBase64(data));
      } else if (input && typeof input === "object") {
        for (const [name, value] of input instanceof Map ? input : Object.entries(input)) this._files.set(String(name), asBytes(value));
      }
    }
    /** The files, as `File`s by name; a glob such as `*.json` narrows them. */
    async files(glob) {
      const match = glob
        ? new RegExp("^" + String(glob).replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*\*/g, "⁣DS⁣").replace(/\*/g, "[^/]*").replace(/⁣DS⁣/g, ".*").replace(/\?/g, ".") + "$")
        : null;
      const out = new Map();
      for (const [name, bytes] of this._files) if (!match || match.test(name)) out.set(name, new File([bytes], name));
      return out;
    }
    async bytes() {
      return fromBase64(host({ op: "tar.create", gzip: this._gzip, files: [...this._files].map(([n, b]) => [n, toBase64(b)]) }));
    }
    async blob() {
      return new Blob([await this.bytes()], { type: this._gzip ? "application/gzip" : "application/x-tar" });
    }
  }

  /** Files server code keeps: in the app's database, by path. */
  const bytesOf = async (data) =>
    typeof data === "string" ? utf8Encode(data) : data instanceof Blob ? data._bytes : data instanceof Response || data instanceof Request ? new Uint8Array(await data.arrayBuffer()) : asBytes(data);
  const store = (kind) => {
    const self = Object.freeze({
    async write(path, data) {
      return host({ op: `${kind}.write`, path: String(path), data: toBase64(await bytesOf(data)) });
    },
    async read(path) {
      const data = host({ op: `${kind}.read`, path: String(path) });
      return data === null ? null : fromBase64(data);
    },
    async text(path) {
      const data = await self.read(path);
      return data === null ? null : utf8Decode(data);
    },
    async json(path) {
      const text = await self.text(path);
      return text === null ? null : JSON.parse(text);
    },
    async exists(path) {
      return host({ op: `${kind}.stat`, path: String(path) }) !== null;
    },
    async stat(path) {
      return host({ op: `${kind}.stat`, path: String(path) });
    },
    async list(folder = "") {
      return host({ op: `${kind}.list`, path: String(folder) });
    },
    async remove(path) {
      return host({ op: `${kind}.remove`, path: String(path) });
    },
    async rename(from, to) {
      return host({ op: `${kind}.rename`, path: String(from), to: String(to) });
    },
    });
    return self;
  };
  const files = store("fs");
  const disk = store("disk");

  /** Whole buffers in, whole buffers out: gzip, deflate, deflate-raw, br. */
  const compress = async (data, format = "gzip") => fromBase64(host({ op: "compress", format, data: toBase64(await bytesOf(data)) }));
  const decompress = async (data, format = "gzip") => fromBase64(host({ op: "decompress", format, data: toBase64(await bytesOf(data)) }));

  /** Pictures made over: `resize(data, { width, height, fit, format, quality })` gives a Blob of the new picture,
   * fitted inside the box (`contain`), filling it (`cover`) or stretched, as `jpeg` (the default), `png` or `webp`. */
  const image = Object.freeze({
    resize: async (data, options = {}) => {
      const made = host({ op: "image.resize", data: toBase64(await bytesOf(data)), options });
      return new Blob([fromBase64(made.data)], { type: made.type });
    },
  });

  /** Passwords hashed with Argon2id, as Sluurp's own sign-in keeps them. */
  const password = Object.freeze({
    hash: async (text) => host({ op: "password.hash", text: String(text) }),
    verify: async (text, hash) => host({ op: "password.verify", text: String(text), hash: String(hash) }),
  });

  const HEX = "0123456789abcdef";
  const B32 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  const encoding = Object.freeze({
    hex: {
      encode: (data) => [...(typeof data === "string" ? utf8Encode(data) : asBytes(data))].map((b) => HEX[b >> 4] + HEX[b & 15]).join(""),
      decode: (text) => {
        if (text.length % 2 || /[^0-9a-f]/i.test(text)) throw new TypeError("Invalid hex");
        return Uint8Array.from({ length: text.length / 2 }, (_, i) => parseInt(text.substr(i * 2, 2), 16));
      },
    },
    base64: {
      encode: (data) => toBase64(typeof data === "string" ? utf8Encode(data) : asBytes(data)),
      decode: (text) => fromBase64(text),
    },
    base64url: {
      encode: (data) => toBase64(typeof data === "string" ? utf8Encode(data) : asBytes(data)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, ""),
      decode: (text) => fromBase64(text.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((text.length + 3) % 4)),
    },
    base32: {
      encode: (data) => {
        const bytes = typeof data === "string" ? utf8Encode(data) : asBytes(data);
        let out = "";
        let bits = 0;
        let value = 0;
        for (const b of bytes) {
          value = (value << 8) | b;
          bits += 8;
          while (bits >= 5) out += B32[(value >>> (bits -= 5)) & 31];
        }
        if (bits) out += B32[(value << (5 - bits)) & 31];
        return out + "=".repeat((8 - (out.length % 8)) % 8);
      },
      decode: (text) => {
        const clean = text.replace(/=+$/, "").toUpperCase();
        const out = [];
        let bits = 0;
        let value = 0;
        for (const ch of clean) {
          const i = B32.indexOf(ch);
          if (i < 0) throw new TypeError("Invalid base32");
          value = (value << 5) | i;
          bits += 5;
          if (bits >= 8) out.push((value >>> (bits -= 8)) & 255);
        }
        return new Uint8Array(out);
      },
    },
  });

  /** CSV as RFC 4180 has it: quoted fields, doubled quotes, newlines inside quotes. */
  const CSV = Object.freeze({
    parse(text, { header = false, separator = "," } = {}) {
      const rows = [];
      let row = [];
      let field = "";
      let quoted = false;
      const s = String(text).replace(/^\uFEFF/, "");
      for (let i = 0; i < s.length; i++) {
        const c = s[i];
        if (quoted) {
          if (c === '"' && s[i + 1] === '"') (field += '"'), i++;
          else if (c === '"') quoted = false;
          else field += c;
        } else if (c === '"' && field === "") quoted = true;
        else if (c === separator) row.push(field), (field = "");
        else if (c === "\n" || c === "\r") {
          if (c === "\r" && s[i + 1] === "\n") i++;
          row.push(field);
          rows.push(row);
          row = [];
          field = "";
        } else field += c;
      }
      if (field !== "" || row.length) row.push(field), rows.push(row);
      if (!header) return rows;
      const [names = [], ...rest] = rows;
      return rest.map((r) => Object.fromEntries(names.map((n, i) => [n, r[i] ?? ""])));
    },
    stringify(rows, { header, separator = "," } = {}) {
      const cell = (v) => {
        const t = v == null ? "" : typeof v === "object" ? JSON.stringify(v) : String(v);
        return /[",\r\n]/.test(t) || t.includes(separator) ? `"${t.replace(/"/g, '""')}"` : t;
      };
      const list = [...rows];
      const objects = list.length && !Array.isArray(list[0]);
      const names = header ?? (objects ? [...new Set(list.flatMap((r) => Object.keys(r)))] : null);
      const lines = names ? [names.map(cell).join(separator)] : [];
      for (const r of list) lines.push((objects ? names.map((n) => r[n]) : r).map(cell).join(separator));
      return lines.join("\r\n") + "\r\n";
    },
  });

  /** WebAssembly, compiled to machine code: for the work JavaScript is slow at. */
  const idOf = (m) => (typeof m === "string" ? m : m?.id);
  const wasm = Object.freeze({
    async compile(source) {
      const bytes = typeof source === "string" ? utf8Encode(source) : await bytesOf(source);
      const made = host({ op: "wasm.compile", data: toBase64(bytes) });
      return Object.freeze({
        ...made,
        call: (name, ...args) => wasm.call(made.id, name, ...args),
        run: (options) => wasm.run(made.id, options),
        keep: (options) => wasm.keep(made.id, options),
      });
    },
    /** A plugin's own module, by its path in the plugin's folder: `own("wasm/embed.wasm")`. */
    async own(path) {
      const made = host({ op: "wasm.own", path: String(path) });
      return Object.freeze({
        ...made,
        call: (name, ...args) => wasm.call(made.id, name, ...args),
        run: (options) => wasm.run(made.id, options),
        keep: (options) => wasm.keep(made.id, options),
      });
    },
    /** An instance kept for the calls after, made with a model file read once: `ask(bytes)` answers bytes. */
    async keep(module, { file = "" } = {}) {
      const kept = host({ op: "wasm.keep", id: idOf(module), file: String(file) });
      return Object.freeze({
        ...kept,
        ask: async (input) => fromBase64(host({ op: "wasm.ask", key: kept.key, data: toBase64(typeof input === "string" ? utf8Encode(input) : await bytesOf(input)) }).data),
        /** Several inputs side by side, on as many instances as there are cores (up to 8): their answers in order. */
        askAll: async (inputs) => {
          const encoded = [];
          for (const input of inputs) encoded.push(toBase64(typeof input === "string" ? utf8Encode(input) : await bytesOf(input)));
          return host({ op: "wasm.askAll", key: kept.key, inputs: encoded }).outputs.map(fromBase64);
        },
      });
    },
    async call(module, name, ...args) {
      return host({ op: "wasm.call", id: idOf(module), name: String(name), args: args.map(Number) });
    },
    async run(module, { args = [], stdin = "", env = {} } = {}) {
      const out = host({ op: "wasm.run", id: idOf(module), args: args.map(String), env, stdin: toBase64(await bytesOf(stdin)) });
      const stdout = fromBase64(out.stdout);
      const stderr = fromBase64(out.stderr);
      return { code: out.code, stdout: utf8Decode(stdout), stderr: utf8Decode(stderr), bytes: stdout };
    },
  });

  /** A plugin's functions, from server code: `import pg from "plugin:postgres"` means `Sluurp.plugin("postgres")`. */
  const wire = (v) => {
    if (typeof v === "bigint") return { $bigint: String(v) };
    if (v instanceof Date) return { $date: v.toISOString() };
    if (v instanceof Uint8Array) return { $bytes: toBase64(v) };
    if (Array.isArray(v)) return v.map(wire);
    if (v && typeof v === "object") return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, wire(x)]));
    return v;
  };
  const unwire = (v) => {
    if (Array.isArray(v)) return v.map(unwire);
    if (v && typeof v === "object") {
      const keys = Object.keys(v);
      if (keys.length === 1) {
        if ("$bigint" in v) return BigInt(v.$bigint);
        if ("$decimal" in v) return v.$decimal;
        if ("$date" in v) return new Date(v.$date);
        if ("$bytes" in v) return fromBase64(v.$bytes);
      }
      return Object.fromEntries(keys.map((k) => [k, unwire(v[k])]));
    }
    return v;
  };
  const plugins = new Map();
  const plugin = (spec) => {
    const make = (tx) => {
      const call = async (method, params) =>
        unwire(await later(host({ op: "plugin.call", plugin: String(spec), method, params: wire(params), tx })));
      const own = {
        then: undefined,
        async begin() {
          return make(await call("begin", []));
        },
        async transaction(work) {
          const t = await own.begin();
          try {
            const out = await work(t);
            await t.commit();
            return out;
          } catch (e) {
            await t.rollback().catch(() => {});
            throw e;
          }
        },
      };
      if (tx !== undefined) {
        own.commit = () => call("commit", []);
        own.rollback = () => call("rollback", []);
      }
      return new Proxy(own, { get: (o, k) => (k in o ? o[k] : typeof k === "string" ? (...args) => call(k, args) : undefined) });
    };
    if (!plugins.has(spec)) plugins.set(spec, make(undefined));
    return plugins.get(spec);
  };

  // NDJSON is JSONL under its other name (the `application/x-ndjson` of HTTP): one object, either way.
  define("Sluurp", Object.freeze({ YAML, TOML, JSON5, JSONL, NDJSON: JSONL, XML, CSV, CSRF, Archive, files, disk, wasm, compress, decompress, image, password, encoding, plugin, uuidv7 }));

  define("navigator", { userAgent: "Sluurp", language: "en", languages: ["en"], hardwareConcurrency: 1 });
  define("self", G);
  define("global", G);
})();
