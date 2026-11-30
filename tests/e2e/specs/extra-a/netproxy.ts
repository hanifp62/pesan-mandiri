/**
 * A local HTTP proxy that plays "the network" between browser devices and the server under test
 * (group extra-a, BUILD_SPEC 13.2 reconnect). Pages open the proxy URL; the test switches it:
 *
 * - `open`: every request is forwarded (Host, Origin and Referer rewritten to the server's own
 *   origin, so the 2.10 host and origin guards see the server URL; cookies are host-only and
 *   therefore shared between ports).
 * - `drop`: packets are lost. Responses already streaming (SSE) stop delivering data, and new
 *   requests get no answer; nothing is refused, so the browser stays "online" and sees no error
 *   (a router that lost its uplink). `open` again delivers the held data and forwards the held
 *   requests whose clients are still waiting, like retransmitted packets.
 * - `refuse-events`: every `.../events` request (SSE) is reset at the TCP level and every open
 *   stream is cut; snapshots and pages still pass (only the stream path is broken).
 * - `fail-events`: the same, but the stream path answers HTTP 502 (a reverse proxy in front of a
 *   broken stream route) instead of resetting the connection.
 *
 * The proxy listens on port 0 (an ephemeral port), so it never takes a port of another agent.
 * Every request is logged with its time, path and outcome, and every SSE `event:` line that
 * reaches the browser is logged too (the moment of the last message a page received).
 */
import * as http from 'node:http';
import type { AddressInfo, Socket } from 'node:net';

export type ProxyMode = 'open' | 'drop' | 'refuse-events' | 'fail-events';

export interface ProxyLogEntry {
  /** Wall-clock ms when the request reached the proxy. */
  t: number;
  method: string;
  path: string;
  /** `forwarded`, `held` (drop), `reset` (refuse-events), `failed` (fail-events, 502) or `released` (held, then forwarded). */
  outcome: 'forwarded' | 'held' | 'reset' | 'failed' | 'released';
  /** Upstream status once known. */
  status?: number;
  /** Wall-clock ms when the upstream answer head was relayed to the browser. */
  answeredAt?: number;
  /** Mode at arrival. */
  mode: ProxyMode;
}

export interface SseMessage {
  t: number;
  path: string;
  event: string;
}

export interface NetProxy {
  readonly url: string;
  readonly origin: string;
  readonly port: number;
  mode(): ProxyMode;
  setMode(mode: ProxyMode): void;
  readonly log: ProxyLogEntry[];
  readonly sse: SseMessage[];
  /** SSE streams currently relayed (open responses whose path ends with /events). */
  openStreams(): number;
  stop(): Promise<void>;
}

interface Exchange {
  path: string;
  clientRes: http.ServerResponse;
  upstreamReq?: http.ClientRequest;
  held: Buffer[];
  isSse: boolean;
  done: boolean;
  /** Unfinished last line of the SSE text delivered so far. */
  tail: string;
}

const HOP_BY_HOP = new Set([
  'connection',
  'keep-alive',
  'proxy-connection',
  'transfer-encoding',
  'upgrade',
  'te',
  'trailer',
]);

const isEvents = (path: string) => /\/events(\?|$)/.test(path);

export async function startNetProxy(target: { url: string; origin: string }): Promise<NetProxy> {
  const upstream = new URL(target.url);
  let mode: ProxyMode = 'open';
  let selfOrigin = '';
  const log: ProxyLogEntry[] = [];
  const sse: SseMessage[] = [];
  const sockets = new Set<Socket>();
  const exchanges = new Set<Exchange>();
  const heldRequests: Array<{ req: http.IncomingMessage; res: http.ServerResponse; body: Buffer; entry: ProxyLogEntry }> = [];

  /** Writes a chunk to the browser; SSE `event:` lines are logged at the moment they are delivered. */
  const deliver = (ex: Exchange, chunk: Buffer) => {
    if (ex.clientRes.destroyed) return;
    ex.clientRes.write(chunk);
    if (!ex.isSse) return;
    ex.tail += chunk.toString('utf8');
    const lines = ex.tail.split('\n');
    ex.tail = lines.pop() ?? '';
    for (const line of lines) {
      if (line.startsWith('event:')) sse.push({ t: Date.now(), path: ex.path, event: line.slice(6).trim() });
    }
  };

  const rewrite = (value: string | undefined): string | undefined => {
    if (!value || !selfOrigin) return value;
    return value.startsWith(selfOrigin) ? target.origin + value.slice(selfOrigin.length) : value;
  };

  const forward = (req: http.IncomingMessage, res: http.ServerResponse, body: Buffer, entry: ProxyLogEntry) => {
    const path = req.url || '/';
    const headers: http.OutgoingHttpHeaders = {};
    for (const [k, v] of Object.entries(req.headers)) {
      if (v === undefined || HOP_BY_HOP.has(k)) continue;
      headers[k] = v;
    }
    headers.host = upstream.host;
    if (typeof req.headers.origin === 'string') headers.origin = rewrite(req.headers.origin);
    if (typeof req.headers.referer === 'string') headers.referer = rewrite(req.headers.referer);
    const ex: Exchange = { path, clientRes: res, held: [], isSse: isEvents(path), done: false, tail: '' };
    exchanges.add(ex);
    const finish = () => {
      ex.done = true;
      exchanges.delete(ex);
    };
    const upReq = http.request(
      { host: upstream.hostname, port: upstream.port, method: req.method, path, headers },
      (upRes) => {
        entry.status = upRes.statusCode;
        entry.answeredAt = Date.now();
        const outHeaders: http.OutgoingHttpHeaders = {};
        for (const [k, v] of Object.entries(upRes.headers)) {
          if (v === undefined || HOP_BY_HOP.has(k)) continue;
          outHeaders[k] = v;
        }
        if (res.destroyed) {
          upRes.destroy();
          finish();
          return;
        }
        res.writeHead(upRes.statusCode || 502, outHeaders);
        if (ex.isSse) res.flushHeaders();
        upRes.on('data', (chunk: Buffer) => {
          if (mode === 'drop') {
            ex.held.push(chunk);
            return;
          }
          deliver(ex, chunk);
        });
        upRes.on('end', () => {
          if (mode === 'drop') {
            ex.held.push(Buffer.alloc(0));
            return;
          }
          if (!res.destroyed) res.end();
          finish();
        });
        upRes.on('error', () => {
          if (!res.destroyed) res.destroy();
          finish();
        });
      },
    );
    ex.upstreamReq = upReq;
    upReq.on('error', () => {
      if (!res.headersSent && !res.destroyed) {
        res.writeHead(502);
        res.end();
      } else if (!res.destroyed) res.destroy();
      finish();
    });
    res.on('close', () => {
      // the browser gave up on this exchange: drop the upstream side as well
      if (!ex.done) upReq.destroy();
      finish();
    });
    upReq.end(body);
  };

  const server = http.createServer((req, res) => {
    const path = req.url || '/';
    const entry: ProxyLogEntry = { t: Date.now(), method: req.method || 'GET', path, outcome: 'forwarded', mode };
    log.push(entry);
    const chunks: Buffer[] = [];
    req.on('data', (c: Buffer) => chunks.push(c));
    req.on('end', () => {
      const body = Buffer.concat(chunks);
      if (mode === 'refuse-events' && isEvents(path)) {
        entry.outcome = 'reset';
        req.socket.destroy();
        return;
      }
      if (mode === 'fail-events' && isEvents(path)) {
        entry.outcome = 'failed';
        entry.status = 502;
        res.writeHead(502, { 'content-type': 'text/plain', 'content-length': '0', connection: 'close' });
        res.end();
        return;
      }
      if (mode === 'drop') {
        entry.outcome = 'held';
        heldRequests.push({ req, res, body, entry });
        return;
      }
      forward(req, res, body, entry);
    });
  });
  server.keepAliveTimeout = 5000;
  server.on('connection', (socket: Socket) => {
    sockets.add(socket);
    socket.on('close', () => sockets.delete(socket));
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = (server.address() as AddressInfo).port;
  selfOrigin = `http://127.0.0.1:${port}`;

  const release = () => {
    // data held on open exchanges first, then the requests that waited
    for (const ex of [...exchanges]) {
      if (!ex.held.length) continue;
      const held = ex.held.splice(0);
      for (const chunk of held) {
        if (ex.clientRes.destroyed) break;
        if (chunk.length === 0) {
          ex.clientRes.end();
          ex.done = true;
          exchanges.delete(ex);
        } else deliver(ex, chunk);
      }
    }
    for (const h of heldRequests.splice(0)) {
      if (h.res.destroyed || h.req.socket.destroyed) continue;
      h.entry.outcome = 'released';
      forward(h.req, h.res, h.body, h.entry);
    }
  };

  return {
    url: selfOrigin,
    origin: selfOrigin,
    port,
    mode: () => mode,
    setMode(next: ProxyMode) {
      const before = mode;
      mode = next;
      if (next === 'refuse-events' || next === 'fail-events') {
        for (const ex of [...exchanges]) {
          if (!ex.isSse) continue;
          ex.upstreamReq?.destroy();
          ex.clientRes.socket?.destroy();
        }
      }
      if (before === 'drop' && next !== 'drop') release();
    },
    log,
    sse,
    openStreams: () => [...exchanges].filter((ex) => ex.isSse && !ex.done).length,
    async stop() {
      mode = 'open';
      for (const h of heldRequests.splice(0)) h.req.socket.destroy();
      for (const ex of [...exchanges]) ex.upstreamReq?.destroy();
      for (const s of sockets) s.destroy();
      await new Promise<void>((resolve) => server.close(() => resolve()));
    },
  };
}
