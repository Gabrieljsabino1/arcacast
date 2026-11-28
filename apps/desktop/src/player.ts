// Decodifica vídeo com WebCodecs (aceleração por hardware quando disponível) e desenha em <canvas>.
// Enfileira pacotes recebidos enquanto `VideoDecoder.configure()` aguarda a GPU, evitando perder o 1º keyframe!
import type { StreamInfo } from './api';

function codecString(v: NonNullable<StreamInfo['video']>): string {
  const big = v.width * v.height > 1920 * 1088;
  switch (v.codec) {
    case 'Av1': return big ? 'av01.0.12M.08' : 'av01.0.08M.08';
    case 'Hevc': return 'hvc1.1.6.L153.B0';
    default: return big ? 'avc1.640033' : 'avc1.64002A';
  }
}

export async function probeSupportedCodecs(): Promise<string[]> {
  if (typeof VideoDecoder === 'undefined') return ['h264'];
  const out = ['h264'];
  const checks: [string, string][] = [
    ['hevc', 'hvc1.1.6.L153.B0'],
    ['av1', 'av01.0.08M.08'],
  ];
  for (const [name, codec] of checks) {
    try {
      const r = await VideoDecoder.isConfigSupported({ codec, codedWidth: 1920, codedHeight: 1080, optimizeForLatency: true });
      if (r?.supported) out.push(name);
    } catch {
      // Codec não suportado
    }
  }
  return out;
}

export interface PlayerStats { decoded: number; dropped: number; decodeMs: number; hardware: boolean }

export class VideoPlayer {
  private decoder: VideoDecoder | null = null;
  private ctx: CanvasRenderingContext2D;
  private waitingKey = true;
  private configuring = false;
  private pendingChunks: ArrayBuffer[] = [];
  private info: NonNullable<StreamInfo['video']> | null = null;
  private submitted = new Map<number, number>();
  private configSeq = 0;
  stats: PlayerStats = { decoded: 0, dropped: 0, decodeMs: 0, hardware: false };
  onNeedKeyframe: () => void = () => {};

  constructor(private canvas: HTMLCanvasElement) {
    this.ctx = canvas.getContext('2d', { alpha: false })!;
  }

  async configure(v: NonNullable<StreamInfo['video']>) {
    if (this.info && this.info.codec === v.codec && this.info.width === v.width && this.info.height === v.height) {
      this.waitingKey = true;
      return;
    }
    const token = ++this.configSeq;
    this.info = v;
    this.canvas.width = v.width;
    this.canvas.height = v.height;
    this.reset();
    if (typeof VideoDecoder === 'undefined') return;

    this.configuring = true;
    const base: VideoDecoderConfig = { codec: codecString(v), codedWidth: v.width, codedHeight: v.height, optimizeForLatency: true };
    const hw = await VideoDecoder.isConfigSupported({ ...base, hardwareAcceleration: 'prefer-hardware' }).catch(() => null);
    if (token !== this.configSeq) return;
    this.stats.hardware = !!hw?.supported;
    const config = hw?.supported ? { ...base, hardwareAcceleration: 'prefer-hardware' as const } : base;

    this.decoder = new VideoDecoder({
      output: (frame) => {
        const t = this.submitted.get(frame.timestamp);
        if (t !== undefined) {
          this.stats.decodeMs = this.stats.decodeMs * 0.9 + (performance.now() - t) * 0.1;
          this.submitted.delete(frame.timestamp);
        }
        this.ctx.drawImage(frame, 0, 0, this.canvas.width, this.canvas.height);
        frame.close();
        this.stats.decoded++;
      },
      error: (e) => {
        console.warn('decoder', e);
        this.recover();
      },
    });
    this.decoder.configure(config);
    this.waitingKey = true;
    this.configuring = false;

    // Decodifica imediatamente os quadros (incluindo o keyframe inicial!) que chegaram durante o await!
    const queued = this.pendingChunks.splice(0, this.pendingChunks.length);
    for (const chunk of queued) {
      this.push(chunk);
    }
    if (this.waitingKey) {
      this.onNeedKeyframe();
    }
  }

  /// Mensagem binária do backend: [key u8][layer u8][pts i64][seq u64] + access unit.
  push(buf: ArrayBuffer) {
    if (this.configuring || !this.decoder) {
      // Guarda na fila curta enquanto `configure()` está abrindo o decoder de hardware.
      const dv = new DataView(buf);
      if (dv.getUint8(0) === 1) {
        this.pendingChunks = [buf]; // Novo keyframe substitui pendentes antigos
      } else if (this.pendingChunks.length < 30) {
        this.pendingChunks.push(buf);
      }
      return;
    }
    if (this.decoder.state !== 'configured') return;
    const dv = new DataView(buf);
    const key = dv.getUint8(0) === 1;
    const pts = Number(dv.getBigInt64(2, true));
    if (this.waitingKey && !key) { this.stats.dropped++; return; }
    this.waitingKey = false;
    if (this.decoder.decodeQueueSize > 6 && !key) {
      this.stats.dropped++;
      this.waitingKey = true;
      this.onNeedKeyframe();
      return;
    }
    this.submitted.set(pts, performance.now());
    if (this.submitted.size > 120) this.submitted.clear();
    try {
      this.decoder.decode(new EncodedVideoChunk({ type: key ? 'key' : 'delta', timestamp: pts, data: new Uint8Array(buf, 18) }));
    } catch (e) {
      console.warn('decode', e);
      this.recover();
    }
  }

  private recover() {
    const v = this.info;
    this.info = null;
    if (v) void this.configure(v);
  }

  private reset() {
    this.configuring = false;
    if (this.decoder && this.decoder.state !== 'closed') this.decoder.close();
    this.decoder = null;
    this.submitted.clear();
  }

  close() {
    this.configSeq++;
    this.pendingChunks = [];
    this.reset();
    this.info = null;
  }
}
