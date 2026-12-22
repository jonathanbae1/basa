// The audio player of a page, as the block views create it: the element that holds it and the sound. The controls and
// the waveform (audioControls.ts) load with the first player, so a page without audio does not pay for them.

export type AudioPlayer = { dom: HTMLDivElement; audio: HTMLAudioElement; destroy(): void };

export function audioPlayer(): AudioPlayer {
  const dom = document.createElement('div');
  dom.className = 'audio-player';
  const audio = document.createElement('audio');
  audio.preload = 'metadata';
  dom.append(audio);
  let dead = false;
  let unmount: (() => void) | undefined;
  void import('./audioControls').then(({ mountAudioControls }) => {
    if (!dead) unmount = mountAudioControls(dom, audio);
  });
  return { dom, audio, destroy() { dead = true; unmount?.(); } };
}
