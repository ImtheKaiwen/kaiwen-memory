import { UnsupportedEnvironmentError } from './errors.js';

/**
 * Returns a reason when the runtime looks like a browser, web view, worker or React Native, else undefined.
 * Takes the global object as a parameter so that it can be tested.
 */
export function detectUnsupportedEnvironment(g: Record<string, any> = globalThis as any): string | undefined {
  if (typeof g.window !== 'undefined' && typeof g.document !== 'undefined') return 'a browser window';
  if (typeof g.WorkerGlobalScope !== 'undefined' && typeof g.importScripts === 'function') return 'a web worker';
  if (g.navigator?.product === 'ReactNative') return 'React Native';
  if (g.process?.type === 'renderer') return 'an Electron renderer (web view)';
  return undefined;
}

export function assertSupportedEnvironment(g?: Record<string, any>): void {
  const why = detectUnsupportedEnvironment(g);
  if (why !== undefined) {
    throw new UnsupportedEnvironmentError(
      `@kaiwen-technologies/memory is Node.js only and refuses to run in ${why}: the daemon rejects every request that ` +
        'carries an Origin header and a bearer token must never live in page-reachable code or browser storage. ' +
        'See "Browsers and web views" in the README.',
    );
  }
}
