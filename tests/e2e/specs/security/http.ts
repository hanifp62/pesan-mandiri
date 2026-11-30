/**
 * Raw HTTP and header helpers for the security specs (WP-QA, BUILD_SPEC 8.F, 8.G, 13.4).
 * node:http is used instead of fetch so a test can send any Host header (production Host
 * allowlist) and read every Set-Cookie line exactly as the server wrote it.
 */
import http from 'node:http';

export interface RawResponse {
  status: number;
  headers: http.IncomingHttpHeaders;
  body: Buffer;
  text: string;
}

export interface RawOptions {
  method?: string;
  headers?: Record<string, string>;
  body?: string | Buffer;
  /** Resolve as soon as the response head arrives, then drop the connection (SSE). */
  headersOnly?: boolean;
  timeoutMs?: number;
}

export function rawRequest(base: string, path: string, options: RawOptions = {}): Promise<RawResponse> {
  const u = new URL(base);
  return new Promise((resolve, reject) => {
    let settled = false;
    const finish = (value: RawResponse) => {
      if (!settled) {
        settled = true;
        resolve(value);
      }
    };
    const req = http.request(
      {
        host: u.hostname,
        port: u.port,
        path,
        method: options.method ?? 'GET',
        headers: options.headers,
        timeout: options.timeoutMs ?? 15_000,
      },
      (res) => {
        const chunks: Buffer[] = [];
        const done = () => {
          const body = Buffer.concat(chunks);
          finish({ status: res.statusCode ?? 0, headers: res.headers, body, text: body.toString('utf8') });
        };
        if (options.headersOnly) {
          done();
          res.destroy();
          req.destroy();
          return;
        }
        res.on('data', (c: Buffer) => chunks.push(c));
        res.on('end', done);
        res.on('error', (e) => {
          if (!settled) reject(e);
        });
      },
    );
    req.on('timeout', () => req.destroy(new Error(`timeout ${path}`)));
    req.on('error', (e) => {
      if (!settled) reject(e);
    });
    if (options.body !== undefined) req.write(options.body);
    req.end();
  });
}

/** One header as a string ('' when absent; repeated values joined with ', '). */
export function header(res: RawResponse, name: string): string {
  const v = res.headers[name.toLowerCase()];
  if (v === undefined) return '';
  return Array.isArray(v) ? v.join(', ') : String(v);
}

export interface SetCookie {
  name: string;
  value: string;
  /** Lower-case attribute name to its value ('' for flags such as HttpOnly). */
  attrs: Record<string, string>;
  raw: string;
}

export function setCookies(res: RawResponse): SetCookie[] {
  const lines = res.headers['set-cookie'] ?? [];
  return lines.map((raw) => {
    const [pair, ...rest] = raw.split(';');
    const eq = pair.indexOf('=');
    const attrs: Record<string, string> = {};
    for (const part of rest) {
      const p = part.trim();
      if (!p) continue;
      const i = p.indexOf('=');
      attrs[(i < 0 ? p : p.slice(0, i)).toLowerCase()] = i < 0 ? '' : p.slice(i + 1);
    }
    return { name: pair.slice(0, eq).trim(), value: pair.slice(eq + 1).trim(), attrs, raw };
  });
}

/** The directives of a Permissions-Policy value as a sorted list (order is not semantic). */
export function policySet(value: string): string[] {
  return value
    .split(',')
    .map((d) => d.trim())
    .filter(Boolean)
    .sort();
}

/** Only the security-relevant response headers, for the evidence JSON. */
export function securityHeaders(res: RawResponse): Record<string, string> {
  const keep = [
    'content-type',
    'content-security-policy',
    'x-frame-options',
    'x-content-type-options',
    'referrer-policy',
    'permissions-policy',
    'cross-origin-opener-policy',
    'cross-origin-resource-policy',
    'strict-transport-security',
    'cache-control',
    'x-robots-tag',
    'server',
    'x-powered-by',
  ];
  const out: Record<string, string> = {};
  for (const k of keep) if (res.headers[k] !== undefined) out[k] = header(res, k);
  for (const k of Object.keys(res.headers)) if (k.startsWith('access-control-')) out[k] = header(res, k);
  const cookies = res.headers['set-cookie'];
  if (cookies) out['set-cookie'] = cookies.map((c) => c.replace(/^([^=;]+)=([^;]{6})[^;]*/, '$1=$2...')).join(' | ');
  return out;
}
