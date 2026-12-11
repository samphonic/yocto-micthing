// Talks to the micthing-beam daemon (see its src/web.rs for the API).

async function post(url, body) {
  const r = await fetch(url, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  });
  if (!r.ok) throw new Error(`${url}: ${r.status} ${await r.text()}`);
  return r.status === 204 ? null : r.json();
}

export const api = {
  state: () => fetch('/api/state').then((r) => r.json()),
  settings: (patch) => post('/api/settings', patch),
  micGain: (db) => post('/api/mic-gain', { db }),
  time: (epochMs) => post('/api/time', { epochMs }),
};

/** Calls fn at most every `ms`, always delivering the latest arguments. */
export function throttle(fn, ms) {
  let timer = null;
  let pending = null;
  let last = 0;
  const fire = () => {
    timer = null;
    last = Date.now();
    const args = pending;
    pending = null;
    fn(...args).catch?.((e) => console.warn(e));
  };
  return (...args) => {
    pending = args;
    if (timer) return;
    timer = setTimeout(fire, Math.max(0, ms - (Date.now() - last)));
  };
}

/** Server-sent events; EventSource reconnects by itself. */
export function connect({ open, levels, event }) {
  const es = new EventSource('/api/events');
  es.addEventListener('open', open);
  es.addEventListener('levels', (e) => levels(JSON.parse(e.data)));
  es.addEventListener('event', (e) => event(JSON.parse(e.data)));
  return es;
}
