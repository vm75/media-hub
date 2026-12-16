import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import type { PlaybackRequest, PlayerAdapter, PlayerState, VideoBounds } from './contracts';
import { data } from './data';
import type { PlaybackSource } from './server-playback';
import type { MediaDescriptor } from './contracts';

declare global {
  interface Window {
    mediaHubTv?: {
      postMessage(message: string): void;
      onmessage?: (event: MessageEvent<string>) => void;
    };
    mediaHubBack?: () => boolean;
  }
}

const bridge = window.mediaHubTv;
export const isTv = !!bridge;
if (isTv) document.querySelector('meta[name="viewport"]')?.setAttribute('content', 'width=1440');

export function checkForUpdates() {
  bridge?.postMessage(JSON.stringify({ type: 'checkForUpdates' }));
}

export function showTvKeyboard() {
  bridge?.postMessage(JSON.stringify({ type: 'showKeyboard' }));
}

export const nativePlayer: PlayerAdapter | undefined = bridge && {
  send(generation, command) {
    bridge.postMessage(JSON.stringify({ generation, ...command }));
  },
  subscribe(listener) {
    const receive = (event: MessageEvent<string>) => {
      const { generation, state } = JSON.parse(event.data) as { generation: number; state: PlayerState };
      listener(generation, state);
    };
    bridge.onmessage = receive;
    return () => { if (bridge.onmessage === receive) bridge.onmessage = undefined; };
  },
};

const initial: PlayerState = {
  status: 'loading', positionMs: 0, durationMs: 0, seekable: false, playWhenReady: true,
  bufferedMs: 0, muted: false, rate: 1, aspect: 'fit', audio: [], subtitles: [],
};
let nextGeneration = 0;

export function usePlayback(
  mode: PlaybackRequest['mode'], itemId: string, frame: RefObject<HTMLElement | null>,
  fullscreen: boolean, resumeMs = 0, onState?: (state: PlayerState) => void, source?: PlaybackSource,
  browserAdapter?: PlayerAdapter,
) {
  const adapter = mode === 'youtube-player' ? undefined : nativePlayer ?? browserAdapter;
  const [state, setState] = useState(initial);
  const [attempt, setAttempt] = useState(0);
  const session = useRef(0);
  const sync = useRef<() => void>(() => {});
  const callbacks = useRef({ onState, resumeMs, fullscreen });
  callbacks.current = { onState, resumeMs, fullscreen };

  useEffect(() => {
    if (!adapter) return;
    const generation = ++nextGeneration;
    const abort = new AbortController();
    setState(initial);
    let opened: MediaDescriptor | undefined;
    function closeFailedPlayback() {
      abort.abort();
      if (session.current === generation) {
        session.current = 0;
        adapter?.send(generation, { type: 'dispose' });
      }
      const failed = opened;
      opened = undefined;
      if (failed) void source?.close(failed).catch(() => {});
    }
    // A player can keep reporting buffering indefinitely without reporting an error.
    let deadline: number | undefined;
    function watchProgress(value: PlayerState) {
      if (!source || !adapter) return;
      if (value.status !== 'loading' && value.status !== 'buffering') {
        window.clearTimeout(deadline);
        deadline = undefined;
      } else if (deadline === undefined) {
        deadline = window.setTimeout(() => {
          closeFailedPlayback();
          setState({ ...value, playWhenReady: false, status: 'error',
            error: 'Playback stalled. Check your connection and retry.' });
        }, 30_000);
      }
    }
    watchProgress(initial);
    const unsubscribe = adapter.subscribe((id, value) => {
      if (id !== generation || abort.signal.aborted) return;
      watchProgress(value);
      setState(value);
      if (opened && source && value.status === 'error') {
        closeFailedPlayback();
      } else if (opened) source?.sample(opened, value);
      callbacks.current.onState?.(value);
    });
    let raf = 0;
    let last = '';
    function update() {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        // The native player discards bounds until it receives this generation's load.
        if (!adapter || adapter !== nativePlayer || !frame.current || session.current !== generation || abort.signal.aborted) return;
        const bounds = measure(frame.current);
        const signature = JSON.stringify(bounds);
        if (signature === last) return;
        last = signature;
        adapter.send(generation, { type: 'setVideoBounds', bounds });
      });
    }

    void (source ? source.open(abort.signal) : data.resolvePlayback({ mode, itemId }, abort.signal)).then(media => {
      if (!media) return;
      if (abort.signal.aborted) { void source?.close(media).catch(() => {}); return; }
      opened = media;
      session.current = generation;
      adapter.send(generation, { type: 'load', media: { ...media, resumeMs: media.resumeMs ?? callbacks.current.resumeMs } });
      if (callbacks.current.fullscreen) adapter.send(generation, { type: 'setFullscreen', value: true });
      update();
    }).catch(error => {
      window.clearTimeout(deadline);
      if (!abort.signal.aborted) setState({ ...initial, status: 'error', error: source && error instanceof Error
        ? error.message : 'Unable to open the stream. Check the connection and retry.' });
    });

    const observer = adapter === nativePlayer ? new ResizeObserver(update) : undefined;
    if (frame.current) observer?.observe(frame.current);
    document.addEventListener('scroll', update, { capture: true, passive: true });
    window.addEventListener('resize', update);
    window.visualViewport?.addEventListener('resize', update);
    window.visualViewport?.addEventListener('scroll', update);
    sync.current = () => { last = ''; update(); };
    return () => {
      window.clearTimeout(deadline);
      abort.abort();
      cancelAnimationFrame(raf);
      observer?.disconnect();
      document.removeEventListener('scroll', update, true);
      window.removeEventListener('resize', update);
      window.visualViewport?.removeEventListener('resize', update);
      window.visualViewport?.removeEventListener('scroll', update);
      unsubscribe();
      if (opened) void source?.close(opened).catch(() => {});
      if (session.current === generation) {
        adapter.send(generation, { type: 'dispose' });
        session.current = 0;
      }
    };
  }, [adapter, mode, itemId, frame, source, attempt]);

  useLayoutEffect(() => {
    if (!adapter || !session.current) return;
    adapter.send(session.current, { type: 'setFullscreen', value: fullscreen });
    sync.current();
  }, [adapter, fullscreen]);

  return adapter ? {
    state,
    generation: session.current,
    send(command: Parameters<PlayerAdapter['send']>[1]) {
      if (command.type === 'retry' && (source || !session.current)) setAttempt(value => value + 1);
      else if (session.current) adapter.send(session.current, command);
    },
  } : undefined;
}

function measure(element: HTMLElement): VideoBounds | null {
  const rect = element.getBoundingClientRect();
  const viewport = window.visualViewport;
  const offsetX = viewport?.offsetLeft ?? 0;
  const offsetY = viewport?.offsetTop ?? 0;
  let left = Math.max(rect.left, offsetX);
  let top = Math.max(rect.top, offsetY);
  let right = Math.min(rect.right, offsetX + (viewport?.width ?? window.innerWidth));
  let bottom = Math.min(rect.bottom, offsetY + (viewport?.height ?? window.innerHeight));
  for (let parent = element.parentElement; parent; parent = parent.parentElement) {
    if (element.classList.contains('tv-fullscreen')) break;
    const style = getComputedStyle(parent);
    const clipsX = style.overflowX !== 'visible';
    const clipsY = style.overflowY !== 'visible';
    if (!clipsX && !clipsY) continue;
    const clip = parent.getBoundingClientRect();
    if (clipsX) {
      left = Math.max(left, clip.left + parent.clientLeft);
      right = Math.min(right, clip.left + parent.clientLeft + parent.clientWidth);
    }
    if (clipsY) {
      top = Math.max(top, clip.top + parent.clientTop);
      bottom = Math.min(bottom, clip.top + parent.clientTop + parent.clientHeight);
    }
    if (parent.classList.contains('tv-fullscreen')) break;
  }
  if (right <= left || bottom <= top) return null;
  return {
    x: rect.left - offsetX, y: rect.top - offsetY, width: rect.width, height: rect.height,
    clipX: left - offsetX, clipY: top - offsetY, clipWidth: right - left, clipHeight: bottom - top,
    pixelRatio: window.devicePixelRatio * (viewport?.scale ?? 1),
  };
}
