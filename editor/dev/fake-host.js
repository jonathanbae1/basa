// Dev only, not part of dist/. Plays the native host for the bundle: window.webkit.messageHandlers.basa
// records every message in window.__fake.sent, acknowledges writes, and after editor startup sends the mirror and the
// fixture page of bridge v1 (fixturePage(lines), ?lines=N, default 1200), as the shell does at didFinish.
(() => {
  const params = new URLSearchParams(location.search);
  const sent = [];
  const fake = {
    sent,
    // writes are acked after this many ms; set autoAck=false to hold them, failNext=n to refuse the next n
    autoAck: true,
    ackDelayMs: 15,
    failNext: 0,
    revision: 1,
    generation: 0,
    loadPage(doc, pageId = 'page-1', readOnly = false, readOnlyReason) {
      window.basa.receive({ type: 'loadPage', pageId, revision: `r${fake.revision}`, doc, readOnly, generation: ++fake.generation, ...(readOnlyReason === undefined ? {} : { readOnlyReason }) });
    },
    ack(requestId, ok = true, extra = {}) {
      window.basa.receive({ type: 'ack', requestId, ok, outcome: ok ? 'applied' : 'rejected', ...(ok ? { revision: `r${++fake.revision}` } : { code: 'io', error: 'refused by the fake host' }), ...extra });
    },
    fixturePage,
    // the editor's answer to a host message, resolved by type
    request(message, type, timeoutMs = 3000) {
      return new Promise((resolve, reject) => {
        const start = sent.length;
        window.basa.receive(message);
        const t0 = performance.now();
        const poll = () => {
          const hit = sent.slice(start).find((entry) => entry.msg.type === type);
          if (hit) resolve(hit.msg);
          else if (performance.now() - t0 > timeoutMs) reject(new Error(`no ${type} within ${timeoutMs} ms`));
          else setTimeout(poll, 5);
        };
        poll();
      });
    },
  };
  window.__fake = fake;

  // A repeatable block tree for development and performance probes.
  function fixturePage(lines) {
    const content = [];
    for (let count = 0; count < lines; count += 1) {
      content.push({ type: 'paragraph', content: [{ type: 'text', text: `Fixture line ${count + 1}` }] });
    }
    return { type: 'doc', content };
  }

  window.webkit = {
    messageHandlers: {
      basa: {
        postMessage(message) {
          sent.push({ at: performance.now(), msg: message });
          if (message.type === 'toast') return Promise.resolve({ action: false });
          if (message.type === 'write' && fake.autoAck) {
            setTimeout(() => {
              if (fake.failNext > 0) {
                fake.failNext -= 1;
                fake.ack(message.requestId, false);
              } else fake.ack(message.requestId, true);
            }, fake.ackDelayMs);
          }
          return Promise.resolve();
        },
      },
    },
  };

  window.addEventListener('basa-started', () => {
    if (!window.basa || params.get('autoload') === '0') return;
    window.basa.receive({
      type: 'mirror',
      pages: [
        { id: 'page-1', path: 'Fixture.md', title: 'Fixture', icon: null, parent: null },
        { id: 'page-link', path: 'Link.md', title: 'Link', icon: null, parent: null },
        { id: 'page-notes', path: 'Notes/Ideas.md', title: 'Ideas', icon: '💡', parent: null },
      ],
    });
    fake.loadPage(fixturePage(Number(params.get('lines') ?? 1200)));
  });
})();
