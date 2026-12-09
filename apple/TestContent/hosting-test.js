// Hosting test page. Loaded as basa://editor/hosting-test.html, so it runs under the main-frame CSP.
// It reports what only the web view can observe; the host records the rest (served requests,
// navigation decisions, rejected bridge messages).
(() => {
  const params = new URLSearchParams(location.search);
  const variant = params.get('yt') || 'origin';
  const logEl = document.getElementById('log');
  const log = (text) => { logEl.textContent += text + '\n'; };
  const post = (message) => window.webkit.messageHandlers.basa.postMessage(message);
  const probe = (name, ok, detail) => {
    log(`${name}: ${ok}`);
    return post({ type: 'hostingProbe', name, ok, detail });
  };
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

  // Host -> JS helper target (window.basa.receive), echoed back so the host can see it arrived.
  const received = [];
  window.basa = {
    receive(message) {
      received.push(message.type);
      probe('hostMessage', true, { received });
      return true;
    },
  };

  const image = () => new Promise((resolve) => {
    const img = document.createElement('img');
    img.addEventListener('load', () => resolve({ ok: img.naturalWidth === 64, detail: { width: img.naturalWidth } }));
    img.addEventListener('error', () => resolve({ ok: false, detail: { error: 'error event' } }));
    img.src = 'basa://files/test-image.png';
    document.getElementById('media').append(img);
  });

  const audio = () => new Promise((resolve) => {
    const el = document.createElement('audio');
    el.controls = true;
    el.preload = 'auto';
    const timer = setTimeout(() => resolve({ ok: false, detail: { error: 'timeout', readyState: el.readyState } }), 15000);
    el.addEventListener('loadedmetadata', () => {
      clearTimeout(timer);
      resolve({ ok: el.duration > 1, detail: { duration: el.duration, readyState: el.readyState } });
    });
    el.addEventListener('error', () => {
      clearTimeout(timer);
      resolve({ ok: false, detail: { error: el.error && el.error.message, code: el.error && el.error.code } });
    });
    el.src = 'basa://files/test-audio.m4a';
    document.getElementById('media').append(el);
  });

  const embed = () => new Promise((resolve) => {
    const frame = document.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-scripts');
    const timer = setTimeout(() => resolve({ ok: false, detail: { error: 'timeout' } }), 20000);
    window.addEventListener('message', (event) => {
      if (event.source !== frame.contentWindow || !event.data || event.data.kind !== 'embed') return;
      clearTimeout(timer);
      resolve({ ok: true, detail: { ...event.data, frameOriginSeenByParent: event.origin } });
    });
    frame.src = 'basa://embed/hosting-test';
    document.getElementById('frames').append(frame);
  });

  const externalLink = async () => {
    const link = document.createElement('a');
    link.href = 'https://example.org/basa-external-link';
    link.textContent = 'external';
    document.body.append(link);
    link.click();
    await sleep(1000);
    return { ok: true, detail: { clicked: true, locationAfter: location.href } };
  };

  (async () => {
    await post({ type: 'hostingReady' });
    const [img, aud, emb, yt] = await Promise.all([image(), audio(), embed(), runYouTubeProbe({ variant, container: document.getElementById('frames') })]);
    await probe('image', img.ok, img.detail);
    await probe('audio', aud.ok, aud.detail);
    await probe('embed', emb.ok, emb.detail);
    await probe('youtube', yt.ok, yt.detail);
    // Let a possible top-navigation by the embed settle before checking the main frame is still here.
    await sleep(1500);
    const ext = await externalLink();
    await probe('externalLink', ext.ok, ext.detail);
    await post({ type: 'hostingDone' });
  })().catch((error) => { log('fatal ' + error); post({ type: 'log', level: 'error', text: String(error) }); });
})();
