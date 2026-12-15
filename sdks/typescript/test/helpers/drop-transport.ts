import { connect } from 'node:net';
import { TransportFailure } from '../../src/errors.js';
import type { Transport, TransportRequest, TransportResponse } from '../../src/transport.js';

/**
 * Sends the request (built by the SDK: URL, auth, headers, body) over a raw socket, half-closes it and
 * drops the connection WITHOUT reading the answer: a cancelled call whose request reached the daemon, or a lost response.
 */
export class DropTransport implements Transport {
  async send(req: TransportRequest): Promise<TransportResponse> {
    const url = new URL(req.url);
    const headers: Record<string, string> = { ...req.headers, host: url.host, connection: 'close' };
    const body = req.body ?? '';
    if (req.body !== undefined) headers['content-length'] = String(Buffer.byteLength(body));
    const head = `${req.method} ${url.pathname}${url.search} HTTP/1.1\r\n` + Object.entries(headers).map(([k, v]) => `${k}: ${v}\r\n`).join('') + '\r\n';
    await new Promise<void>((resolve, reject) => {
      const s = connect(Number(url.port), url.hostname, () => {
        s.write(head + body, (err) => {
          if (err) return reject(err);
          s.end();
          setTimeout(() => {
            s.destroy();
            resolve();
          }, 50);
        });
      });
      s.on('error', reject);
    });
    throw new TransportFailure('aborted', 'connection dropped without reading the response');
  }
}
