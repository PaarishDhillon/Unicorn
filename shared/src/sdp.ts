import type { StreamCodec } from './types.js';

export interface SdpEnhanceOptions {
  maxBitrateKbps: number;
  minBitrateKbps?: number;
  startBitrateKbps?: number;
  preferredCodec?: StreamCodec;
  stereoAudio?: boolean;
  audioBitrateBps?: number;
}

/**
 * Splits SDP into normalized CRLF lines while keeping track of media sections.
 */
function splitLines(sdp: string): string[] {
  return sdp.replace(/\r\n/g, '\n').replace(/\r/g, '\n').split('\n');
}

function getPreferredCodecOrder(codec: StreamCodec): string[] {
  switch (codec) {
    case 'H264':
      return ['H264', 'AV1', 'VP9', 'VP8'];
    case 'AV1':
      return ['AV1', 'H264', 'VP9', 'VP8'];
    case 'VP9':
      return ['VP9', 'AV1', 'H264', 'VP8'];
    case 'auto':
    default:
      return ['H264', 'AV1', 'VP9', 'VP8'];
  }
}

/**
 * Enhances an SDP offer/answer for high-FPS, native-resolution WebRTC streaming
 * and stereo Opus audio without artificial bandwidth throttling.
 */
export function enhanceSdp(sdp: string, options: SdpEnhanceOptions): string {
  const lines = splitLines(sdp);
  const maxBitrateKbps = Math.max(500, Math.round(options.maxBitrateKbps));
  const minBitrateKbps = Math.max(
    400,
    Math.round(options.minBitrateKbps ?? Math.min(2000, maxBitrateKbps * 0.12))
  );
  // Start conservatively (~6-8 Mbps) so WebRTC ramps up smoothly without saturating home uplinks on frame 1
  const startBitrateKbps = Math.max(
    minBitrateKbps,
    Math.round(options.startBitrateKbps ?? Math.min(maxBitrateKbps, Math.max(4000, maxBitrateKbps * 0.28)))
  );
  const preferredOrder = getPreferredCodecOrder(options.preferredCodec ?? 'auto');

  // Parse codec payload types per media section
  const sections: string[][] = [];
  let current: string[] = [];
  for (const line of lines) {
    if (line.startsWith('m=')) {
      sections.push(current);
      current = [line];
    } else {
      current.push(line);
    }
  }
  sections.push(current);

  const enhancedSections = sections.map((section, idx) => {
    if (idx === 0 || section.length === 0) {
      return section;
    }

    const mLine = section[0];
    if (mLine.startsWith('m=video ')) {
      return enhanceVideoSection(section, {
        maxBitrateKbps,
        minBitrateKbps,
        startBitrateKbps,
        preferredOrder
      });
    }
    if (mLine.startsWith('m=audio ')) {
      return enhanceAudioSection(section, {
        stereoAudio: options.stereoAudio ?? false,
        audioBitrateBps: options.audioBitrateBps ?? (options.stereoAudio ? 320000 : 128000)
      });
    }
    return section;
  });

  const joined = enhancedSections.flat().filter((l, i, arr) => !(i === arr.length - 1 && l === ''));
  return joined.join('\r\n') + '\r\n';
}

function enhanceVideoSection(
  section: string[],
  opts: {
    maxBitrateKbps: number;
    minBitrateKbps: number;
    startBitrateKbps: number;
    preferredOrder: string[];
  }
): string[] {
  // 1. Collect rtpmap payload types -> codec names
  const ptToCodec = new Map<string, string>();
  const rtxAptToPt = new Map<string, string>(); // associated pt -> rtx pt

  for (const line of section) {
    const rtpmapMatch = /^a=rtpmap:(\d+)\s+([A-Za-z0-9_-]+)\//.exec(line);
    if (rtpmapMatch) {
      ptToCodec.set(rtpmapMatch[1], rtpmapMatch[2].toUpperCase());
    }
    const fmtpAptMatch = /^a=fmtp:(\d+)\s+.*apt=(\d+)/.exec(line);
    if (fmtpAptMatch) {
      rtxAptToPt.set(fmtpAptMatch[2], fmtpAptMatch[1]);
    }
  }

  // 2. Reorder m=video payload types by codec preference
  const mParts = section[0].split(' ');
  const header = mParts.slice(0, 3);
  const payloadTypes = mParts.slice(3);

  const prioritized: string[] = [];
  const used = new Set<string>();

  for (const targetCodec of opts.preferredOrder) {
    for (const pt of payloadTypes) {
      if (used.has(pt)) continue;
      if (ptToCodec.get(pt) === targetCodec) {
        prioritized.push(pt);
        used.add(pt);
        const rtxPt = rtxAptToPt.get(pt);
        if (rtxPt && payloadTypes.includes(rtxPt) && !used.has(rtxPt)) {
          prioritized.push(rtxPt);
          used.add(rtxPt);
        }
      }
    }
  }
  for (const pt of payloadTypes) {
    if (!used.has(pt)) {
      prioritized.push(pt);
      used.add(pt);
    }
  }

  const videoCodecPts = new Set<string>();
  for (const [pt, codec] of ptToCodec.entries()) {
    if (codec !== 'RTX' && codec !== 'RED' && codec !== 'ULPFEC' && codec !== 'FLEXFEC-03') {
      videoCodecPts.add(pt);
    }
  }

  // 3. Remove existing b=AS / b=TIAS and rewrite bandwidth + fmtp bitrate params
  const out: string[] = [`${header.join(' ')} ${prioritized.join(' ')}`];
  let insertedBw = false;
  const seenFmtpPts = new Set<string>();

  for (let i = 1; i < section.length; i++) {
    const line = section[i];
    if (line.startsWith('b=AS:') || line.startsWith('b=TIAS:')) {
      continue;
    }

    if (!insertedBw && (line.startsWith('a=') || line.startsWith('c='))) {
      if (line.startsWith('c=')) {
        out.push(line);
        out.push(`b=AS:${opts.maxBitrateKbps}`);
        out.push(`b=TIAS:${opts.maxBitrateKbps * 1000}`);
        insertedBw = true;
        continue;
      }
      out.push(`b=AS:${opts.maxBitrateKbps}`);
      out.push(`b=TIAS:${opts.maxBitrateKbps * 1000}`);
      insertedBw = true;
    }

    const fmtpMatch = /^a=fmtp:(\d+)\s+(.*)$/.exec(line);
    if (fmtpMatch && videoCodecPts.has(fmtpMatch[1])) {
      const pt = fmtpMatch[1];
      seenFmtpPts.add(pt);
      const cleaned = stripGoogleBitrateParams(fmtpMatch[2]);
      const extra = `x-google-min-bitrate=${opts.minBitrateKbps};x-google-start-bitrate=${opts.startBitrateKbps};x-google-max-bitrate=${opts.maxBitrateKbps}`;
      out.push(`a=fmtp:${pt} ${cleaned ? `${cleaned};${extra}` : extra}`);
      continue;
    }

    out.push(line);
  }

  if (!insertedBw) {
    out.splice(1, 0, `b=AS:${opts.maxBitrateKbps}`, `b=TIAS:${opts.maxBitrateKbps * 1000}`);
  }

  // Ensure codecs without an existing fmtp line also get bitrate hints
  for (const pt of videoCodecPts) {
    if (!seenFmtpPts.has(pt)) {
      const rtpmapIdx = out.findIndex((l) => l.startsWith(`a=rtpmap:${pt} `));
      const fmtpLine = `a=fmtp:${pt} x-google-min-bitrate=${opts.minBitrateKbps};x-google-start-bitrate=${opts.startBitrateKbps};x-google-max-bitrate=${opts.maxBitrateKbps}`;
      if (rtpmapIdx >= 0) {
        out.splice(rtpmapIdx + 1, 0, fmtpLine);
      } else {
        out.push(fmtpLine);
      }
    }
  }

  return out;
}

function stripGoogleBitrateParams(params: string): string {
  return params
    .split(';')
    .map((p) => p.trim())
    .filter(
      (p) =>
        p.length > 0 &&
        !p.startsWith('x-google-max-bitrate=') &&
        !p.startsWith('x-google-min-bitrate=') &&
        !p.startsWith('x-google-start-bitrate=')
    )
    .join(';');
}

function enhanceAudioSection(
  section: string[],
  opts: { stereoAudio: boolean; audioBitrateBps: number }
): string[] {
  let opusPt: string | null = null;
  for (const line of section) {
    const match = /^a=rtpmap:(\d+)\s+opus\//i.exec(line);
    if (match) {
      opusPt = match[1];
      break;
    }
  }
  if (!opusPt) return section;

  const out: string[] = [];
  let updatedFmtp = false;

  for (const line of section) {
    const fmtpMatch = new RegExp(`^a=fmtp:${opusPt}\\s+(.*)$`).exec(line);
    if (fmtpMatch) {
      const params = fmtpMatch[1]
        .split(';')
        .map((p) => p.trim())
        .filter(
          (p) =>
            p.length > 0 &&
            !p.startsWith('maxaveragebitrate=') &&
            !p.startsWith('stereo=') &&
            !p.startsWith('sprop-stereo=') &&
            !p.startsWith('useinbandfec=')
        );
      params.push('useinbandfec=1');
      params.push(`maxaveragebitrate=${opts.audioBitrateBps}`);
      if (opts.stereoAudio) {
        params.push('stereo=1');
        params.push('sprop-stereo=1');
      }
      out.push(`a=fmtp:${opusPt} ${params.join(';')}`);
      updatedFmtp = true;
      continue;
    }
    out.push(line);
  }

  if (!updatedFmtp) {
    const extra = opts.stereoAudio
      ? `useinbandfec=1;maxaveragebitrate=${opts.audioBitrateBps};stereo=1;sprop-stereo=1`
      : `useinbandfec=1;maxaveragebitrate=${opts.audioBitrateBps}`;
    out.push(`a=fmtp:${opusPt} ${extra}`);
  }

  return out;
}
