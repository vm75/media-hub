declare module '@ffmpeg/core' {
  export default function createCore(options: { mainScriptUrlOrBlob: string }): Promise<{
    FS: {
      writeFile(name: string, bytes: Uint8Array): void;
      readFile(name: string): Uint8Array<ArrayBuffer>;
      unlink(name: string): void;
    };
    exec(...args: string[]): number;
    setTimeout(milliseconds: number): void;
    reset(): void;
  }>;
}
