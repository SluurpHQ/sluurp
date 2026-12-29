// Who each request came from (`address:port`), noted where Bun answers it: what the page's own calls into the core
// say they come from, as the request itself would.
const peers = new WeakMap<Request, string>();

export const notePeer = (req: Request, peer: string) => void peers.set(req, peer);

/** The address a request came from, or this machine for one made here. */
export const peerOf = (req: Request) => peers.get(req) ?? "127.0.0.1:0";
