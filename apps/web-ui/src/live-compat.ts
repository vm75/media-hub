import { XhrLoader, type LoaderCallbacks, type LoaderConfiguration, type LoaderContext } from 'hls.js';

// Only support ordinary unencrypted live MPEG-TS with muxed audio. Keep hls.js
// responsible for playlist refresh, segment selection, timestamps and playback.
export function liveCompatibility(failed: () => void) {
  const worker = new Worker(new URL('./live-compat.worker.ts', import.meta.url), { type: 'module' });
  let pending = false;
  let timer: number | undefined;
  let closed = false;
  function close() {
    closed = true;
    window.clearTimeout(timer);
    worker.terminate();
  }
  function stop() {
    if (closed) return;
    close();
    failed();
  }
  worker.onerror = stop;

  class CompatibilityLoader extends XhrLoader {
    private cancelled = false;
    override abort() { this.cancelled = true; super.abort(); }
    override destroy() { this.cancelled = true; super.destroy(); }
    override load(context: LoaderContext, config: LoaderConfiguration, callbacks: LoaderCallbacks<LoaderContext>) {
      super.load(context, config, {
        ...callbacks,
        // Never pass the original bytes to the demuxer through onProgress.
        onProgress: undefined,
        onSuccess: (response, stats, ctx, network) => {
          if (closed || this.cancelled) return;
          const data = response.data;
          if (typeof data === 'string') {
            if (/^#EXT-X-(?:KEY|MAP|BYTERANGE|PART|MEDIA):/m.test(data)) return stop();
            // Let the demuxer detect the converted codecs and dimensions.
            response.data = data.replace(/^#EXT-X-STREAM-INF:.*$/gm, line =>
              '#EXT-X-STREAM-INF:BANDWIDTH=' + (line.match(/\bBANDWIDTH=(\d+)/)?.[1] ?? '2000000'));
            callbacks.onSuccess(response, stats, ctx, network);
            return;
          }
          if (pending || !(data instanceof ArrayBuffer) || data.byteLength > 16 * 1024 * 1024 ||
              new Uint8Array(data)[0] !== 0x47) return stop();
          pending = true;
          timer = window.setTimeout(stop, 20_000);
          worker.onmessage = ({ data: output }: MessageEvent<ArrayBuffer | null>) => {
            window.clearTimeout(timer);
            pending = false;
            if (closed || this.cancelled) return;
            if (!output) return stop();
            callbacks.onProgress?.(stats, ctx, output, network);
            callbacks.onSuccess({ ...response, data: output }, stats, ctx, network);
          };
          worker.postMessage(data, [data]);
        },
      });
    }
  }
  return { loader: CompatibilityLoader, close };
}
