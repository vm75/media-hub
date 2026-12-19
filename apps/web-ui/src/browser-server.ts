import { ServerApi, type ServerEvent, type Transport } from './server-api';
import { adultSessionAccess, type SavedGrant, type ServerBridge } from './server-bridge';

type LegacyGrant = SavedGrant & { token: string };
type Grant = LegacyGrant | SavedGrant;
const legacyKey = 'media-hub-browser-grants';
const passwordKey = 'media-hub-browser-password-grants';

export class BrowserServer implements ServerBridge {
  readonly platform = 'browser';
  private socket?: WebSocket;
  private retry?: number;
  private listeners = new Set<(event: ServerEvent) => void>();

  private legacyGrants(): LegacyGrant[] {
    return JSON.parse(sessionStorage.getItem(legacyKey) ?? '[]') as LegacyGrant[];
  }

  private passwordGrants(): SavedGrant[] {
    return JSON.parse(localStorage.getItem(passwordKey) ?? '[]') as SavedGrant[];
  }

  private grants(): Grant[] {
    return [...this.legacyGrants(), ...this.passwordGrants()];
  }

  private emit(event: ServerEvent) {
    for (const listener of this.listeners) listener(event);
  }

  async openExternal(_grantId: string, url: string, onClose: () => void, signal: AbortSignal) {
    const target = new URL(url);
    const watch = target.origin === 'https://www.youtube.com' && target.pathname === '/watch' && /^[a-zA-Z0-9_-]{11}$/.test(target.searchParams.get('v') ?? '') && [...target.searchParams.keys()].length === 1;
    if (!watch || target.username || target.password || target.hash) throw new Error('Invalid external destination');
    const tab = window.open('about:blank', '_blank');
    if (!tab) throw new Error('Allow pop-ups to open YouTube.');
    tab.opener = null;
    tab.location.replace(target.href);
    // Background tabs can close without a visibility or focus event in the opener.
    const timer = window.setInterval(() => {
      if (!tab.closed) return;
      window.clearInterval(timer);
      onClose();
    }, 500);
    signal.addEventListener('abort', () => window.clearInterval(timer), { once: true });
  }
  async list(): Promise<SavedGrant[]> {
    return this.grants().map(({ id, label, url }) => ({ id, label, url }));
  }

  async save(label: string, _url: string, token: string) {
    if (!window.isSecureContext) throw new Error('Open this server over trusted HTTPS.');
    const grant = { id: crypto.randomUUID(), label: label.trim(), url: location.origin, token: token.trim() };
    await new ServerApi(this.authorized(grant)).portals();
    sessionStorage.setItem(legacyKey, JSON.stringify([...this.legacyGrants(), grant]));
    return this.list();
  }

  async login(label: string, _url: string, password: string, client?: string) {
    if (!window.isSecureContext) throw new Error('Open this server over trusted HTTPS.');
    const grant = { id: crypto.randomUUID(), label: label.trim(), url: location.origin };
    const transport = this.authorized(grant);
    const result = await transport.request('POST', '/api/v1/login', { client, password, browser_grant: grant.id });
    if (result.status === 429) throw new Error('Too many login attempts. Try again shortly.');
    if (result.status !== 200 || !(result.data as { connected?: boolean } | undefined)?.connected) throw new Error('Login failed. Check your password.');
    await new ServerApi(transport).portals();
    localStorage.setItem(passwordKey, JSON.stringify([...this.passwordGrants(), grant]));
    return this.list();
  }

  async remove(id: string) {
    const grant = this.grants().find(grant => grant.id === id);
    if (grant && 'token' in grant) {
      try { await this.authorized(grant).request('DELETE', '/api/v1/login'); } catch { /* Legacy grants can be forgotten offline. */ }
      sessionStorage.setItem(legacyKey, JSON.stringify(this.legacyGrants().filter(grant => grant.id !== id)));
    } else if (grant) {
      const { status } = await this.authorized(grant).request('DELETE', '/api/v1/login');
      if (status !== 200 && status !== 401) throw new Error('Unable to sign out. Try again.');
      localStorage.setItem(passwordKey, JSON.stringify(this.passwordGrants().filter(grant => grant.id !== id)));
    }
    return this.list();
  }

  transport(id: string, profileId?: number): Transport {
    return this.authorized(this.grants().find(grant => grant.id === id), profileId);
  }

  private authorized(grant?: Grant, profileId?: number): Transport {
    const session = grant ? adultSessionAccess(grant.id, profileId) : undefined;
    const credentials = grant && !('token' in grant) ? 'same-origin' : 'omit';
    const authorizedHeaders = () => {
      const headers = new Headers();
      if (grant) {
        if ('token' in grant) headers.set('Authorization', 'Bearer ' + grant.token);
        else headers.set('X-Browser-Grant', grant.id);
      }
      if (profileId !== undefined) headers.set('X-Profile-ID', String(profileId));
      const adult = session?.getAdultSession();
      if (adult) headers.set('X-Adult-Session', adult);
      return headers;
    };
    return {
      ...session,
      async artwork(path, signal) {
        const response = await fetch(path, { headers: authorizedHeaders(), signal,
          mode: 'same-origin', credentials, redirect: 'error',cache:'no-store' });
        if (!response.ok) throw new Error('Artwork unavailable');
        return response.blob();
      },
      async request(method, path, body, idempotencyKey, signal) {
        const headers = authorizedHeaders();
        if (idempotencyKey) headers.set('Idempotency-Key', idempotencyKey);
        if (body) headers.set('Content-Type', 'application/json');
        let response: Response;
        try {
          response = await fetch(path, {
            method, headers, keepalive: method === 'DELETE' || (method === 'PUT' && path.startsWith('/api/v1/playback/')), body: body ? JSON.stringify(body) : undefined,
            mode: 'same-origin', credentials, redirect: 'error', cache: 'no-store',
            // Firefox follows the document's no-referrer policy by sending
            // Origin: null on same-origin writes. Auth endpoints reject that.
            // Override only these same-origin requests; never forward referrers
            // to external sites or relax the server's origin validation.
            referrerPolicy: 'same-origin',
            signal: signal ? AbortSignal.any([signal, AbortSignal.timeout(120_000)]) : AbortSignal.timeout(120_000),
          });
        } catch (error) {
          if (error instanceof DOMException && error.name === 'TimeoutError') throw new Error('Media Hub server did not respond in time. Retry shortly.');
          throw new Error('Cannot reach the Media Hub server. Check the connection and retry.');
        }
        return { status: response.status, data: await response.json().catch(() => undefined) };
      },
    };
  }

  async connectEvents(id: string, profileId?: number) {
    void this.disconnectEvents();
    const grant = this.grants().find(grant => grant.id === id);
    if (!grant) { this.emit({ topic: 'unauthorized' }); return; }
    const credential = 'token' in grant ? { token: grant.token } : { browser_grant: grant.id };

    const url = new URL('/api/v1/browser/events', location.href);
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
    let delay = 1000;
    const connect = () => {
      const socket = new WebSocket(url);
      this.socket = socket;
      socket.addEventListener('open', () => {
        if (this.socket === socket) socket.send(JSON.stringify({ ...credential, profile_id: profileId }));
      });
      socket.addEventListener('message', ({ data }) => {
        if (this.socket !== socket) return;
        try {
          const event: ServerEvent = JSON.parse(data);
          if (event.topic === 'resync') delay = 1000;
          this.emit(event);
        } catch { /* Ignore malformed notifications. */ }
      });
      socket.addEventListener('close', event => {
        if (this.socket !== socket) return;
        this.socket = undefined;
        if (event.code === 1008) this.emit({ topic: 'unauthorized' });
        else {
          this.emit({ topic: 'offline' });
          this.retry = window.setTimeout(connect, delay);
          delay = Math.min(delay * 2, 30_000);
        }
      });
    };
    connect();
  }

  async disconnectEvents() {
    window.clearTimeout(this.retry);
    const prior = this.socket;
    this.socket = undefined;
    prior?.close();
  }

  subscribe(listener: (event: ServerEvent) => void) {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  }
}
