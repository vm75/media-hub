import type { Media, Section } from './media';

export interface CatalogSnapshot {
  movies: readonly Media[];
  series: readonly Media[];
  channels: readonly Media[];
  videos: readonly Media[];
  groups: Readonly<Record<Section, { all: string; total: string; favorites: string; values: [string, string][]; extra: [string, string][] }>>;
  excludedDefaults: Record<Section, string[]>;
  sections: readonly Section[];
  subscriptions: readonly string[];
  recentChannels: readonly string[];
  recorded: readonly string[];
  times: readonly string[];
  episodes: readonly string[];
}

export type PlaybackRequest = { itemId: string; mode: 'live' | 'video' | 'catch-player' | 'youtube-player' };

export interface MediaDescriptor {
  id: string;
  kind: 'hls' | 'mpeg-ts' | 'progressive';
  url: string;
  subtitles?: { url: string; language: string; label: string }[];
  resumeMs?: number;
  durationMs?: number;
  remuxSeek?: boolean;
  userAgent?: string;
  serverLease?: boolean;
  onDemand?: boolean;
  loop?: boolean;
}

export interface DataAdapter {
  catalog(): CatalogSnapshot;
  resolvePlayback(request: PlaybackRequest, signal: AbortSignal): Promise<MediaDescriptor | null>;
}

export type VideoBounds = {
  x: number; y: number; width: number; height: number;
  clipX: number; clipY: number; clipWidth: number; clipHeight: number;
  pixelRatio: number;
};

export type Aspect = 'fit' | 'fill' | 'zoom';

export type PlayerCommand =
  | { type: 'load'; media: MediaDescriptor }
  | { type: 'play' | 'pause' | 'stop' | 'dispose' | 'retry' }
  | { type: 'seekTo' | 'seekBy' | 'setRate' | 'setVolume'; value: number }
  | { type: 'setMute' | 'setFullscreen'; value: boolean }
  | { type: 'selectAudioTrack' | 'selectSubtitleTrack'; id: string | null }
  | { type: 'useAndroidCompatibility' }
  | { type: 'setAspect'; value: Aspect }
  | { type: 'setVideoBounds'; bounds: VideoBounds | null };

export interface Track {
  id: string;
  label: string;
  selected: boolean;
}

export interface PlayerState {
  localConversion?: boolean;
  androidCompatibility?: boolean;
  canUseAndroidCompatibility?: boolean;
  status: 'loading' | 'ready' | 'playing' | 'paused' | 'buffering' | 'ended' | 'error' | 'released';
  positionMs: number;
  durationMs: number;
  seekable: boolean;
  seekableRange?: { startMs: number; endMs: number };
  playWhenReady: boolean;
  bufferedMs: number;
  audio: Track[];
  subtitles: Track[];
  muted: boolean;
  rate: number;
  aspect: Aspect;
  error?: string;
}

export interface PlayerAdapter {
  send(generation: number, command: PlayerCommand): void;
  subscribe(listener: (generation: number, state: PlayerState) => void): () => void;
}
