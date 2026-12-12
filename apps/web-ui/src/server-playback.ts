import { ServerApi, ServerError, type Lease, type Selection, type Checkpoint } from './server-api';
import type { MediaDescriptor, PlayerState } from './contracts';

export interface PlaybackSource {
  open(signal: AbortSignal): Promise<MediaDescriptor>;
  sample(media: MediaDescriptor, state: PlayerState): void;
  close(media: MediaDescriptor): Promise<void>;
}

type Active = { lease: Lease; selectionKind: Selection['kind']; progress: Checkpoint; playedMs: number; last: number; playing: boolean; timer?: number; sampled: boolean; onPageHide?: () => void };

// Serialize lease transitions across rapid channel changes. An aborted POST may
// still create a lease, so wait for its response and explicitly close it.
export class ServerPlayback {
  private tail: Promise<unknown> = Promise.resolve();
  private active = new Map<string, Active>();

  constructor(private api: ServerApi, private allowHttpMedia = false, private browser = false) {}

  /** Wait for queued cleanup before changing the selected profile. */
  async drain() { await this.tail; }

  private queue<T>(work: () => Promise<T>): Promise<T> {
    const task = this.tail.then(work, work);
    this.tail = task.catch(() => undefined);
    return task;
  }

  source(selection: Selection): PlaybackSource {
    return {
      open: signal => this.queue(async () => {
        if (signal.aborted) throw new DOMException('Playback cancelled', 'AbortError');
        // Same key permits recovery if the first response was lost.
        const key = crypto.randomUUID();
        let lease: Lease;
        try { lease = await this.api.start(selection, key, this.browser); }
        catch (error) {
          if (error instanceof ServerError) throw error;
          // A transport failure can hide a successful server-side POST. Recover with the same key even if cancelled.
          lease = await this.api.start(selection, key, this.browser);
        }
        const id = String(lease.id);
        if (signal.aborted) {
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
        const active: Active = { lease, selectionKind: selection.kind, progress: { position: lease.resume, duration: 0, played: 0, finished: false },
          playedMs: 0, last: performance.now(), playing: false, sampled: false };
        this.active.set(id, active);
        if (this.browser) {
          active.onPageHide = () => { void this.api.stop(lease.id).catch(() => {}); };
          window.addEventListener('pagehide', active.onPageHide);
        }
        // Player state is deduplicated by the native host. Heartbeat even while paused.
        active.timer = window.setInterval(() => {
          const progress = { ...active.progress };
          void this.queue(() => this.api.checkpoint(active.lease.id, progress)).catch(() => undefined);
        }, 20_000);
        return { id, url: lease.url, userAgent: lease.user_agent, serverLease: true, onDemand: selection.kind !== 'live',
          kind: lease.hls || pathname.endsWith('.m3u8') ? 'hls' : pathname.endsWith('.ts') ? 'mpeg-ts' : 'progressive',
          resumeMs: selection.kind === 'live' ? 0 : lease.resume * 1000 };
      }),
      sample: (media, state) => {
        const active = this.active.get(media.id);
        if (!active) return;
        const now = performance.now();
        if (active.playing) active.playedMs += Math.min(now - active.last, 1000);
        active.playing = state.status === 'playing';
        active.last = now;
        const newlyEnded = state.status === 'ended' && !active.progress.finished;
        if (!['loading', 'released', 'error'].includes(state.status)) {
          active.sampled = true;
          active.progress = { position: Math.floor(state.positionMs / 1000), duration: Math.floor(state.durationMs / 1000),
            played: Math.floor(active.playedMs / 1000), finished: state.status === 'ended' };
        }
        if (newlyEnded) {
          const progress = { ...active.progress };
          void this.queue(() => this.api.checkpoint(active.lease.id, progress)).catch(() => undefined);
        }
      },
      close: media => this.queue(async () => {
        const active = this.active.get(media.id);
        if (!active) return;
        this.active.delete(media.id);
        if (active.onPageHide) window.removeEventListener('pagehide', active.onPageHide);
        if (active.timer !== undefined) window.clearInterval(active.timer);
        try {
          if (active.sampled && active.selectionKind !== 'live') await this.api.checkpoint(active.lease.id, active.progress);
        } finally { await this.api.stop(active.lease.id); }
      }),
    };
  }
}
