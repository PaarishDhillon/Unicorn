import { describe, expect, it } from 'vitest';
import { resolveAssetUrl } from './client';
import { DEFAULT_STREAM_QUALITY, enhanceSdp } from '@unicorn/shared';

describe('client utilities', () => {
  it('resolves relative and absolute asset URLs cleanly', () => {
    expect(resolveAssetUrl('http://192.168.1.5:3001/', '/uploads/clip.mp4')).toBe(
      'http://192.168.1.5:3001/uploads/clip.mp4'
    );
    expect(resolveAssetUrl('', '/uploads/pic.png')).toBe('/uploads/pic.png');
    expect(resolveAssetUrl('http://localhost:3001', 'https://example.com/a.png')).toBe(
      'https://example.com/a.png'
    );
  });

  it('defaults to 60 FPS native source quality', () => {
    expect(DEFAULT_STREAM_QUALITY.fps).toBe(60);
    expect(DEFAULT_STREAM_QUALITY.resolution).toBe('source');
    expect(DEFAULT_STREAM_QUALITY.maxBitrateKbps).toBeGreaterThanOrEqual(25000);
  });

  it('produces valid high-bitrate SDP', () => {
    const sample =
      'v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\nc=IN IP4 0.0.0.0\r\na=rtpmap:96 H264/90000\r\n';
    const out = enhanceSdp(sample, { maxBitrateKbps: 50000, preferredCodec: 'H264' });
    expect(out).toContain('b=AS:50000');
    expect(out).toContain('x-google-max-bitrate=50000');
  });
});
