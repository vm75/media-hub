import type { Method, ServerEvent, Transport } from './server-api';

type Bridge = { postMessage(message: string): void; onmessage?: (event: MessageEvent<string>) => void };
declare global { interface Window { mediaHubServer?: Bridge } }
export type SavedGrant = { id: string; label: string; url: string };
export interface ServerBridge {
  readonly platform: 'android' | 'browser';
  openExternal(grantId: string, url: string): Promise<void>;
  list(): Promise<SavedGrant[]>;
  save(label: string, url: string, token: string): Promise<SavedGrant[]>;
  login?(label: string, url: string, password: string, client?: string): Promise<SavedGrant[]>;
  remove(grantId: string): Promise<SavedGrant[]>;
  transport(grantId: string, profileId?: number): Transport;
  connectEvents(grantId: string, profileId?: number): Promise<unknown>;
  disconnectEvents(): Promise<unknown>;
  subscribe(listener: (event: ServerEvent) => void): () => void;
}

// Unlock grants belong to this running app only, never saved with server credentials.
const adultSessions = new Map<string, string>();
export function adultSessionAccess(grantId: string, profileId?: number) {
  const key = JSON.stringify([grantId, profileId ?? null]);
  return {
    getAdultSession: () => adultSessions.get(key),
    setAdultSession: (value?: string) => { if (value) adultSessions.set(key, value); else adultSessions.delete(key); },
  };
}

type Reply = { requestId?: string; value?: unknown; error?: string; event?: ServerEvent };
type Pending = { resolve: (value: unknown) => void; reject: (reason: Error) => void; timer: number };

export class NativeServerBridge implements ServerBridge {
  readonly platform = 'android';
  private sequence = 0;
  private pending = new Map<string, Pending>();
  private listeners = new Set<(event: ServerEvent) => void>();
  constructor(private bridge: Bridge) {
    bridge.onmessage = event => {
      let reply: Reply;
      try { reply = JSON.parse(event.data); } catch { return; }
      if (reply.event) {
        for (const listener of this.listeners) listener(reply.event);
      } else if (reply.requestId) {
        const pending = this.pending.get(reply.requestId);
        if (!pending) return;
        this.pending.delete(reply.requestId);
        window.clearTimeout(pending.timer);
        if (reply.error) pending.reject(new Error(reply.error));
        else pending.resolve(reply.value);
      }
    };
  }

  private call<T>(message: object, signal?: AbortSignal): Promise<T> {
    const requestId = String(++this.sequence);
    const cancel = () => {
      const pending = this.pending.get(requestId);
      if (!pending) return;
      this.pending.delete(requestId);
      window.clearTimeout(pending.timer);
      pending.reject(new DOMException('Read cancelled', 'AbortError'));
      this.bridge.postMessage(JSON.stringify({ type: 'cancelRead', requestId }));
    };
    return new Promise<T>((resolve, reject) => {
      const timer = window.setTimeout(() => {
        this.pending.delete(requestId);
        reject(new Error('Server request timed out'));
      }, 120_000);
      this.pending.set(requestId, { resolve: value => resolve(value as T), reject, timer });
      try {
        this.bridge.postMessage(JSON.stringify({ ...message, requestId }));
        if (signal?.aborted) cancel();
        else signal?.addEventListener('abort', cancel, { once: true });
      }
      catch {
        this.pending.delete(requestId);
        window.clearTimeout(timer);
        reject(new Error('Server bridge unavailable'));
      }
    }).finally(() => signal?.removeEventListener('abort', cancel));
  }

  openExternal(grantId: string, url: string) { return this.call<void>({ type: 'openExternal', grantId, url }); }
  list() { return this.call<SavedGrant[]>({ type: 'list' }); }
  save(label: string, url: string, token: string) {
    return this.call<SavedGrant[]>({ type: 'save', label, url, token });
  }
  login(label: string, url: string, password: string, client?: string) {
    return this.call<SavedGrant[]>({ type: 'login', label, url, password, ...(client ? { client } : {}) });
  }
  remove(grantId: string) { return this.call<SavedGrant[]>({ type: 'remove', grantId }); }
  transport(grantId: string, profileId?: number): Transport {
    const session = adultSessionAccess(grantId, profileId);
    return {
      ...session,
      async artwork(path, signal) {
        const id = new URL(path, location.origin).searchParams.get('id') ?? '';
        const query = new URLSearchParams({ grant: grantId, channel: id });
        if (profileId !== undefined) query.set('profile', String(profileId));
        const response = await fetch('/artwork?' + query, { signal });
        if (!response.ok) throw new Error('Artwork unavailable');
        return response.blob();
      },
      request: (method: Method, path: string, body?: object, idempotencyKey?: string, signal?: AbortSignal) =>
        this.call({ type: 'request', grantId, profileId, method, path, body, idempotencyKey, adultSession: session.getAdultSession() }, signal),
    };
  }
  connectEvents(grantId: string, profileId?: number) { return this.call<object>({ type: 'events', grantId, profileId }); }
  disconnectEvents() { return this.call<object>({ type: 'disconnect' }); }
  subscribe(listener: (event: ServerEvent) => void) {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  }
}
export const nativeServer = window.mediaHubServer ? new NativeServerBridge(window.mediaHubServer) : undefined;
