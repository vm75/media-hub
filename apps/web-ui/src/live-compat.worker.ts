import createCore from '@ffmpeg/core';
import wasmUrl from '@ffmpeg/core/wasm?url';

// Only bytes from the existing HLS loader enter the worker. FFmpeg never opens URLs.
// The core reads its asset map from the script URL fragment.
const wasmURL = new URL(wasmUrl, self.location.href).href;
const ready = createCore({ mainScriptUrlOrBlob: self.location.href + '#' + btoa(JSON.stringify({ wasmURL })) });
self.onmessage = async ({ data }: MessageEvent<ArrayBuffer>) => {
  try {
    const core = await ready;
    core.FS.writeFile('input.ts', new Uint8Array(data));
    core.setTimeout(12_000);
    const status = core.exec(
      '-loglevel', 'error', '-protocol_whitelist', 'file', '-threads', '1', '-copyts',
      '-f', 'mpegts', '-i', 'input.ts', '-map', '0:v:0', '-map', '0:a:0?',
      '-vf', 'yadif=deint=interlaced,scale=-2:min(480\\,ih):flags=fast_bilinear',
      '-c:v', 'libx264', '-threads', '1', '-preset', 'ultrafast', '-tune', 'zerolatency',
      '-crf', '24', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-ac', '2',
      '-mpegts_copyts', '1', '-fs', '16777216', '-f', 'mpegts', 'output.ts',
    );
    if (status !== 0) throw new Error();
    const output = core.FS.readFile('output.ts');
    core.FS.unlink('input.ts');
    core.FS.unlink('output.ts');
    core.reset();
    if (!output.length || output.length >= 16 * 1024 * 1024) throw new Error();
    self.postMessage(output.buffer, { transfer: [output.buffer] });
  } catch {
    self.postMessage(null);
  }
};
