import test from 'node:test';
import assert from 'node:assert/strict';
import { enhanceSdp } from './sdp.js';

const SAMPLE_SDP = [
  'v=0',
  'o=- 123 2 IN IP4 127.0.0.1',
  's=-',
  't=0 0',
  'm=audio 9 UDP/TLS/RTP/SAVPF 111',
  'c=IN IP4 0.0.0.0',
  'a=rtpmap:111 opus/48000/2',
  'a=fmtp:111 minptime=10;useinbandfec=1',
  'm=video 9 UDP/TLS/RTP/SAVPF 96 97 98 99 100 101',
  'c=IN IP4 0.0.0.0',
  'b=AS:2000',
  'a=rtpmap:96 VP8/90000',
  'a=rtpmap:97 rtx/90000',
  'a=fmtp:97 apt=96',
  'a=rtpmap:98 VP9/90000',
  'a=rtpmap:99 rtx/90000',
  'a=fmtp:99 apt=98',
  'a=rtpmap:100 H264/90000',
  'a=fmtp:100 level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f',
  'a=rtpmap:101 AV1/90000',
  ''
].join('\r\n');

test('enhanceSdp raises video bitrate and sets stereo opus', () => {
  const result = enhanceSdp(SAMPLE_SDP, {
    maxBitrateKbps: 35000,
    preferredCodec: 'H264',
    stereoAudio: true
  });

  assert.match(result, /b=AS:35000\r\n/);
  assert.match(result, /b=TIAS:35000000\r\n/);
  assert.match(result, /x-google-max-bitrate=35000/);
  assert.match(result, /a=fmtp:111 .*stereo=1;sprop-stereo=1/);
  assert.match(result, /a=fmtp:111 .*maxaveragebitrate=320000/);
  assert.match(result, /^m=video 9 UDP\/TLS\/RTP\/SAVPF 100 101 98 99 96 97/m);
});

test('enhanceSdp prioritizes AV1 when requested', () => {
  const result = enhanceSdp(SAMPLE_SDP, {
    maxBitrateKbps: 50000,
    preferredCodec: 'AV1',
    stereoAudio: false
  });

  assert.match(result, /^m=video 9 UDP\/TLS\/RTP\/SAVPF 101 100 98 99 96 97/m);
  assert.match(result, /a=fmtp:101 x-google-min-bitrate=.*x-google-max-bitrate=50000/);
});
