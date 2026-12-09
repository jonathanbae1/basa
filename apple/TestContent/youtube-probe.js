// YouTube IFrame API probe over postMessage: the player only reports to a page that announces itself as
// listening. Shared by the in-editor iframe test (hosting-test.js) and the https-base player page
// (Swift inlines this file into youtube-https.html).
//
// Variant flags joined by '+': origin (origin parameter = this page's origin), origin-https
// (origin=https://basa.example), widget (widget_referrer parameter), referrer-origin /
// referrer-unsafe (iframe referrerpolicy attribute). Anything else adds no parameter.
function runYouTubeProbe({ variant, container }) {
  return new Promise((resolve) => {
    const videoId = 'jNQXAC9IVRw';
    const query = new URLSearchParams({ enablejsapi: '1', mute: '1', autoplay: '1', playsinline: '1', rel: '0' });
    const flags = variant.split('+');
    if (flags.includes('origin')) query.set('origin', location.origin);
    if (flags.includes('origin-https')) query.set('origin', 'https://basa.example');
    if (flags.includes('widget')) query.set('widget_referrer', 'https://basa.example/');
    const frame = document.createElement('iframe');
    frame.id = 'yt';
    frame.setAttribute('allow', 'autoplay; encrypted-media');
    frame.setAttribute('referrerpolicy', flags.includes('referrer-origin') ? 'origin'
      : flags.includes('referrer-unsafe') ? 'unsafe-url' : 'strict-origin-when-cross-origin');
    const states = [];
    const errors = [];
    const events = [];
    let done = false;
    const finish = (extra) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      clearInterval(listening);
      resolve({ ok: states.includes(1) && errors.length === 0, detail: { variant, pageOrigin: location.origin, states, errors, events: events.slice(0, 40), ...extra } });
    };
    const timer = setTimeout(() => finish({ timeout: true }), 45000);
    const send = (payload) => frame.contentWindow && frame.contentWindow.postMessage(JSON.stringify(payload), 'https://www.youtube-nocookie.com');
    const handshake = () => {
      send({ event: 'listening', id: 'yt1', channel: 'widget' });
      send({ event: 'command', func: 'addEventListener', args: ['onStateChange'], id: 'yt1', channel: 'widget' });
      send({ event: 'command', func: 'addEventListener', args: ['onError'], id: 'yt1', channel: 'widget' });
    };
    const listening = setInterval(handshake, 500);
    window.addEventListener('message', (event) => {
      if (event.source !== frame.contentWindow) return;
      let data = event.data;
      if (typeof data === 'string') { try { data = JSON.parse(data); } catch (_) { return; } }
      if (!data || typeof data !== 'object') return;
      events.push(data.event === 'infoDelivery' || data.event === 'initialDelivery'
        ? { event: data.event, playerState: data.info && data.info.playerState }
        : { event: data.event, info: data.info });
      if (data.event === 'onStateChange') states.push(data.info);
      if ((data.event === 'infoDelivery' || data.event === 'initialDelivery') && data.info && data.info.playerState !== undefined) states.push(data.info.playerState);
      if (data.event === 'onError') errors.push(data.info);
      if (states.includes(1) || errors.length > 0) setTimeout(() => finish({}), 300);
    });
    frame.src = `https://www.youtube-nocookie.com/embed/${videoId}?${query}`;
    container.append(frame);
  });
}
