/**
 * A port of this machine's that nothing listens on and that browsers and `fetch` will open. The system's pick can be
 * one they refuse (the Fetch standard's "bad ports": 6000, 10080…), wherever its range of ports reaches below 49152,
 * as it does on a Windows machine with Docker or WSL; such a pick is let go and another taken.
 */
export const BAD_PORTS = new Set([
  1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110,
  111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465, 512, 513, 514, 515, 526, 530, 531, 532,
  540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061,
  6000, 6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697, 10080,
]);

export function freePort(hostname = "127.0.0.1"): number {
  // A refused pick is held until a good one comes, so the system cannot hand it back.
  const held: ReturnType<typeof Bun.serve>[] = [];
  try {
    for (;;) {
      const s = Bun.serve({ hostname, port: 0, fetch: () => new Response() });
      if (!BAD_PORTS.has(s.port!)) {
        const port = s.port!;
        s.stop(true);
        return port;
      }
      held.push(s);
    }
  } finally {
    for (const s of held) s.stop(true);
  }
}
