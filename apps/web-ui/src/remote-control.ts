import type { PlayerCommand, PlayerState } from './contracts';
import type { Selection } from './server-api';

export type RemoteStatus = {
  enabled: boolean; connected?: boolean; backgroundLaunch?: boolean; name?: string;
  deviceId?: string; boot?: boolean; profileId?: number; error?: string; pendingRevocation?: string; pendingRevocations?: string[]; revoking?: boolean;
};
export type RemoteCommand = { requestId: string; action: string; payload: Record<string, unknown>; remainingMs: number; epoch?: string };
export type RemoteSnapshot = { epoch: string; state: string; muted: boolean; position_ms: number; duration_ms: number; media: Selection | null };
type Result = 'succeeded' | 'failed' | 'unknown';
export interface RemoteBridge {
  ready(grantId: string, profileId: number): Promise<RemoteStatus>;
  unready(grantId: string, profileId: number): Promise<unknown>;
  suspend(): Promise<unknown>;
  status(): Promise<RemoteStatus>;
  enable(grantId: string, profileId: number, name: string, boot: boolean): Promise<RemoteStatus>;
  disable(): Promise<RemoteStatus>;
  rename(name: string): Promise<RemoteStatus>;
  rotate(): Promise<RemoteStatus>;
  boot(boot: boolean): Promise<RemoteStatus>;
  permission(): Promise<unknown>;
  state(state: RemoteSnapshot): void;
  result(id: string, status: Result, reason: string): void;
  trace(stage: 'command_received' | 'play_route_requested' | 'playback_error' | 'playback_progress' | 'command_timeout'): void;
  cleanup(id: string): void;
  subscribe(listener: (event: { remoteCommand?: RemoteCommand; remoteCancel?: string; remoteStatus?: RemoteStatus }) => void): () => void;
}
export type RemoteApproval = { id: string; deadline: number };
type Video = { owner: object; selection: Selection; approval?: RemoteApproval; generation: number; state: PlayerState; send: (command: PlayerCommand) => void };
type Pending = { command: RemoteCommand; deadline: number; timer: number; selection?: Selection; generation?: number; owner?: object; baseline?: number; launched: boolean };
const eligible = (s: Selection) => s.kind === 'movie' || s.kind === 'series';
const same = (a: Selection, b: Selection) => a.kind === b.kind && a.id === b.id &&
  (a.kind !== 'series' || (b.kind === 'series' && a.season === b.season && a.episode === b.episode));
const idle = (state = 'idle'): RemoteSnapshot => ({ epoch: '', state, muted: false, position_ms: 0, duration_ms: 0, media: null });
const ms = (n: number) => Number.isFinite(n) ? Math.min(86_400_000, Math.max(0, Math.round(n))) : 0;
function selectionFrom(p: Record<string, unknown>): Selection | undefined {
  if (typeof p.id !== 'string' || !p.id) return;
  if (p.kind === 'movie') return { kind: 'movie', id: p.id };
  if (p.kind === 'series' && typeof p.season === 'string' && typeof p.episode === 'string')
    return { kind: 'series', id: p.id, season: p.season, episode: p.episode };
}

/** Only the authenticated, mounted profile owns commands. Native IPC owns the deadline and approval. */
export class RemotePlaybackController {
  private video?: Video;
  private pending?: Pending;
  private enabled = false;
  private active = false;
  private otherPlayback = false;
  private unsubscribe?: () => void;
  private callbacks?: {
    launch(selection: Selection, title: string, approval: RemoteApproval): void;
    close(id?: string): Promise<void>;
    drain(): Promise<void>;
  };
  constructor(private bridge: RemoteBridge) {}
  configure(callbacks: NonNullable<RemotePlaybackController['callbacks']>) { this.callbacks = callbacks; }
  connect(grant: string, profile: number) {
    this.active = true;
    this.unsubscribe = this.bridge.subscribe(event => {
      if (event.remoteStatus) { this.enabled = event.remoteStatus.enabled; this.publish(); }
      if (event.remoteCancel) void this.cancel(event.remoteCancel);
      if (event.remoteCommand) { this.bridge.trace('command_received'); this.execute(event.remoteCommand); }
    });
    void this.bridge.ready(grant, profile).then(status => {
      if (!this.active) return;
      this.enabled = status.enabled; this.publish();
    }).catch(() => {});
    return () => {
      this.active = false; this.enabled = false; this.unsubscribe?.(); this.unsubscribe = undefined;
      if (this.pending) window.clearTimeout(this.pending.timer);
      this.pending = undefined; this.video = undefined;
      void this.bridge.unready(grant, profile).catch(() => {});
    };
  }
  suspend() {
    const p = this.pending;
    if (p) this.finish(p, 'unknown', 'profile_changed');
    this.enabled = false;
    return this.bridge.suspend().catch(() => {});
  }
  route(otherPlayback: boolean) { this.otherPlayback = otherPlayback; if (!this.video) this.publish(); }
  observe(video: Video) {
    this.video = video;
    this.publish();
    const p = this.pending;
    if (!p || performance.now() >= p.deadline) return;
    if (p.command.action === 'play') {
      if (!p.selection || !same(p.selection, video.selection)) return;
      if (p.launched && video.approval?.id !== p.command.requestId) return;
      if (!p.launched && (p.owner !== video.owner || p.generation !== video.generation)) {
        this.finish(p, 'unknown', 'playback_changed'); return;
      }
      if (video.state.status === 'error') { this.bridge.trace('playback_error'); this.finish(p, 'failed', 'playback_error'); return; }
      if (!video.generation || video.state.status !== 'playing') return;
      if (p.baseline === undefined) p.baseline = video.state.positionMs;
      else if (video.state.positionMs >= p.baseline + 500) { this.bridge.trace('playback_progress'); this.finish(p, 'succeeded', 'observed'); }
      return;
    }
    if (p.command.action === 'stop') return;
    if (p.owner !== video.owner || p.generation !== video.generation) { this.finish(p, 'unknown', 'playback_changed'); return; }
    const s = video.state;
    if (s.status === 'error' || s.status === 'released') { this.finish(p, 'failed', 'playback_error'); return; }
    const action = p.command.action;
    if ((action === 'pause' && s.status === 'paused') || (action === 'resume' && s.status === 'playing') ||
        (action === 'mute' && s.muted) || (action === 'unmute' && !s.muted) ||
        (action === 'seek' && Math.abs(s.positionMs - Number(p.command.payload.position_ms)) <= 1000))
      this.finish(p, 'succeeded', 'observed');
  }
  detach(owner: object) {
    if (this.video?.owner !== owner) return;
    this.video = undefined;
    this.publish();
    const p = this.pending;
    if (p && p.command.action !== 'stop' && p.owner === owner) this.finish(p, 'unknown', 'playback_changed');
  }
  private publish() {
    if (!this.active || !this.enabled) return;
    const v = this.video;
    if (!v || !eligible(v.selection) || v.state.status === 'released') {
      this.bridge.state(idle(this.otherPlayback ? 'unavailable' : 'idle')); return;
    }
    this.bridge.state({ epoch: String(v.generation), state: v.state.status === 'ready' ? 'loading' : v.state.status,
      muted: v.state.muted, position_ms: ms(v.state.positionMs), duration_ms: ms(v.state.durationMs), media: v.selection });
  }
  private finish(p: Pending, status: Result, reason: string) {
    if (this.pending !== p) return;
    window.clearTimeout(p.timer); this.pending = undefined;
    this.publish();
    this.bridge.result(p.command.requestId, status, reason);
  }
  private async cancel(id: string) {
    const p = this.pending;
    if (p?.command.requestId === id) {
      window.clearTimeout(p.timer); this.pending = undefined;
    }
    // Close only a route created by this approval, never unrelated manual playback.
    try { await this.callbacks?.close(id); await this.callbacks?.drain(); }
    finally { this.publish(); this.bridge.cleanup(id); }
  }
  private execute(command: RemoteCommand) {
    const { requestId, action, payload, remainingMs } = command;
    const fail = (reason: string) => this.bridge.result(requestId, 'failed', reason);
    if (!this.active || !this.enabled || !this.callbacks || this.pending) return fail('no_active_player');
    if (!/^[a-f0-9]{64}$/.test(requestId) || !Number.isFinite(remainingMs) || remainingMs <= 0) return fail('expired');
    const deadline = performance.now() + Math.min(remainingMs, 45_000);
    const p: Pending = { command, deadline, launched: false, timer: window.setTimeout(() => {
      this.bridge.trace('command_timeout');
      this.finish(p, 'unknown', 'expired');
      void this.cancel(requestId);
    }, Math.max(1, deadline - performance.now())) };
    this.pending = p;
    const v = this.video;
    if (action === 'play') {
      const selection = selectionFrom(payload);
      if (!selection) { this.finish(p, 'failed', 'invalid_selection'); return; }
      p.selection = selection;
      if (v && v.generation && same(selection, v.selection) && !['error', 'released', 'ended', 'loading'].includes(v.state.status)) {
        p.owner = v.owner; p.generation = v.generation;
        if (payload.start === 'beginning') {
          if (!v.state.seekable) { this.finish(p, 'failed', 'playback_error'); return; }
          v.send({ type: 'seekTo', value: 0 });
        }
        v.send({ type: 'play' });
      } else {
        p.launched = true;
        this.callbacks.launch(selection, typeof payload.title === 'string' ? payload.title : 'Remote playback', { id: requestId, deadline });
        this.bridge.trace('play_route_requested');
      }
      return;
    }
    if (!v || command.epoch !== String(v.generation) || !v.generation || !eligible(v.selection) || ['error', 'released', 'ended', 'loading'].includes(v.state.status)) {
      this.finish(p, 'failed', 'no_active_player'); return;
    }
    p.owner = v.owner; p.generation = v.generation;
    if (action === 'stop') {
      void this.callbacks.close().then(() => this.callbacks?.drain()).then(() => {
        if (!this.video) this.finish(p, 'succeeded', 'observed');
        else this.finish(p, 'unknown', 'playback_changed');
      }).catch(() => this.finish(p, 'unknown', 'playback_error'));
      return;
    }
    if (action === 'pause') v.send({ type: 'pause' });
    else if (action === 'resume') v.send({ type: 'play' });
    else if (action === 'mute' || action === 'unmute') v.send({ type: 'setMute', value: action === 'mute' });
    else if (action === 'seek' && v.state.seekable && typeof payload.position_ms === 'number') v.send({ type: 'seekTo', value: payload.position_ms });
    else { this.finish(p, 'failed', 'playback_error'); return; }
    // Idempotent controls can already be in the requested state.
    this.observe(v);
  }
}
