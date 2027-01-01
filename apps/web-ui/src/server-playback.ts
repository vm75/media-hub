import { ServerApi, ServerError, type Lease, type Selection, type Checkpoint } from './server-api';
import type { MediaDescriptor, PlayerState } from './contracts';

export interface PlaybackSource {
  open(signal: AbortSignal): Promise<MediaDescriptor>;
  sample(media: MediaDescriptor, state: PlayerState): void;
  close(media: MediaDescriptor): Promise<void>;
}

type Pending = { id: number; key: string; progress: Checkpoint };
type Active = { key: string; lease: Lease; selectionKind: Selection['kind']; progress: Checkpoint; playedMs: number; last: number; playing: boolean; timer?: number; sampled: boolean; onPageHide?: () => void; visibility?: () => void; saving?: boolean };

// Serialize lease transitions across rapid channel changes. An aborted POST may
// still create a lease, so wait for its response and explicitly close it.
export class ServerPlayback {
  private tail: Promise<unknown> = Promise.resolve();
  private active = new Map<string, Active>();

  private pending = new Map<string, Pending>();
  private prefix: string;
  constructor(private api: ServerApi, private allowHttpMedia = false, private browser = false,
    scope = 'default', private changed = () => {}) {
    this.prefix = 'media-hub-progress:' + JSON.stringify(scope) + ':';
  }

  // Only a session number, request ID and playback counters survive a restart.
  private remember(active: Active) {
    const entry = { id: active.lease.id, key: active.key, progress: active.progress };
    if (active.selectionKind !== 'live' && (entry.progress.played || entry.progress.finished)) {
      this.pending.set(entry.key, entry);
      try { localStorage.setItem(this.prefix + entry.key, JSON.stringify(entry)); } catch { /* memory fallback */ }
    }
    return entry;
  }

  private async deliver(entry: Pending) {
    try {
      await this.api.checkpoint(entry.id, entry.progress, entry.key);
    } catch (error) {
      // A newer session or an explicit watch action invalidates this receipt.
      if (!(error instanceof ServerError && [400,404].includes(error.status))) return;
    }
    if (this.pending.get(entry.key) !== entry) return;
    this.pending.delete(entry.key);
    try { localStorage.removeItem(this.prefix + entry.key); } catch { /* storage disabled */ }
    if (!this.active.has(String(entry.id))) this.changed();
  }

  recover() {
    try {
      for (const name of Object.keys(localStorage)) {
        if (!name.startsWith(this.prefix)) continue;
        const entry = JSON.parse(localStorage.getItem(name)!) as Pending;
        if (Number.isSafeInteger(entry?.id) && entry.progress && name === this.prefix + entry.key)
          this.pending.set(entry.key, entry);
      }
    } catch { /* storage disabled */ }
    let retrying = false;
    const retry = async () => {
      if (retrying) return;
      retrying = true;
      try {
        for (const entry of this.pending.values()) {
          if (!this.active.has(String(entry.id))) await this.deliver(entry);
        }
      } finally { retrying = false; }
    };
    void retry();
    const timer = window.setInterval(retry, 30_000);
    window.addEventListener('online', retry);
    return () => { window.clearInterval(timer); window.removeEventListener('online', retry); };
  }

  private save(active: Active) {
    const entry = this.remember(active);
    if (active.saving) return;
    active.saving = true;
    void this.queue(async () => {
      try { await this.deliver(this.pending.get(entry.key) ?? entry); }
      finally { active.saving = false; }
    });
  }

  /** Wait for queued cleanup before changing the selected profile. */
  async drain() { await this.tail; }

  private queue<T>(work: () => Promise<T>): Promise<T> {
    const task = this.tail.then(work, work);
    this.tail = task.catch(() => undefined);
    return task;
  }

  source(selection: Selection, remote?: { id: string; deadline: number }): PlaybackSource {
    // The remote approval is single-use. Explicit local Retry uses the ordinary lease path.
    let used = false;
    return {
      open: signal => this.queue(async () => {
        if (signal.aborted) throw new DOMException('Playback cancelled', 'AbortError');
        // Same key permits recovery if the first response was lost.
        const approval = !used ? remote : undefined;
        used = true;
        if (approval && performance.now() >= approval.deadline) throw new Error('Remote command expired');
        const key = approval ? 'remote:' + approval.id : crypto.randomUUID();
        let lease: Lease;
        try { lease = await this.api.start(selection, key, this.browser); }
        catch (error) {
          if (error instanceof ServerError) throw error;
          // A transport failure can hide a successful server-side POST. Recover with the same key even if cancelled.
          lease = await this.api.start(selection, key, this.browser);
        }
        const id = String(lease.id);
        if (signal.aborted || (approval && performance.now() >= approval.deadline)) {
          await this.api.stop(lease.id);
          throw new DOMException('Playback cancelled', 'AbortError');
        }
        let pathname: string;
        try {
          const url = this.browser ? new URL(lease.url, location.origin) : new URL(lease.url);
          const allowHttp = lease.allow_http_media ?? this.allowHttpMedia;
          if (!this.browser && url.protocol === 'http:' && !allowHttp) throw new Error('This stream uses HTTP. Enable "Allow unencrypted provider media and artwork" in Settings → Portal Management → Edit portal.');
          if (url.protocol !== 'http:' && url.protocol !== 'https:') throw new Error('The portal returned an unsupported stream URL.');
          pathname = url.pathname.toLowerCase();
        } catch (error) {
          await this.api.stop(lease.id);
          throw error;
        }
        const active: Active = { key, lease, selectionKind: selection.kind, progress: { position: lease.resume, duration: 0, played: 0, finished: false },
          playedMs: 0, last: performance.now(), playing: false, sampled: false };
        this.active.set(id, active);
        active.visibility = () => {
          if (document.hidden && active.sampled && selection.kind !== 'live') this.save(active);
        };
        document.addEventListener('visibilitychange', active.visibility);
        if (this.browser) {
          active.onPageHide = () => {
            if (active.sampled && selection.kind !== 'live') void this.deliver(this.remember(active));
            void this.api.stop(lease.id).catch(() => {});
          };
          window.addEventListener('pagehide', active.onPageHide);
        }
        active.timer = window.setInterval(() => this.save(active), selection.kind === 'live' ? 20_000 : 10_000);
        return { id, url: lease.url, userAgent: lease.user_agent, serverLease: true, onDemand: selection.kind !== 'live',
          kind: lease.hls || pathname.endsWith('.m3u8') ? 'hls' : pathname.endsWith('.ts') ? 'mpeg-ts' : 'progressive',
          resumeMs: selection.kind === 'live' ? 0 : lease.resume * 1000,
          ...(lease.duration_ms && lease.duration_ms > 0 ? { durationMs: lease.duration_ms } : {}),
          ...(lease.remux_seek ? { remuxSeek: true } : {}) };
      }),
      sample: (media, state) => {
        const active = this.active.get(media.id);
        if (!active) return;
        const now = performance.now();
        const paused = active.playing && state.status === 'paused';
        const qualified = active.playedMs >= 30_000;
        if (active.playing) active.playedMs += Math.min(now - active.last, 10_000);
        active.playing = state.status === 'playing';
        active.last = now;
        const newlyEnded = state.status === 'ended' && !active.progress.finished;
        if (!['loading', 'released', 'error'].includes(state.status)) {
          active.sampled = true;
          active.progress = { position: Math.floor(state.positionMs / 1000), duration: Math.floor(state.durationMs / 1000),
            played: Math.floor(active.playedMs / 1000), finished: state.status === 'ended' };
        }
        if (newlyEnded || paused || (!qualified && active.playedMs >= 30_000)) this.save(active);
      },
      close: async media => {
        const active = this.active.get(media.id);
        if (!active) return;
        this.active.delete(media.id);
        if (active.visibility) document.removeEventListener('visibilitychange', active.visibility);
        if (active.onPageHide) window.removeEventListener('pagehide', active.onPageHide);
        if (active.timer !== undefined) window.clearInterval(active.timer);
        const final = active.sampled && (active.selectionKind !== 'live' || active.progress.played > 0) ? this.remember(active) : undefined;
        await this.queue(async () => {
          try { if (final) await this.deliver(final); }
          finally { await this.api.stop(active.lease.id); }
        });
      },
    };
  }
}
