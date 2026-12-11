// App shell: tabs, page switching, device buttons/knob, mute, live data.
//
// A page is an object with:
//   title, el (its root element, built in the constructor)
//   onState(store)   settings / mic gain changed (optional)
//   onLevels(levels) ~15/s while connected (optional)
//   onKnob(delta), onKey(name)  device input while the page is shown (optional);
//                               keys: select (knob click), preset1..preset4
//   onShow(), onHide()          (optional)
// The Back button cycles through pages; the tab bar (bottom) selects them by touch.
// Preset buttons are passed to the page (no global meaning yet). Add a page by
// appending to PAGES.

import { api, connect } from './api.js';
import { MicPage } from './pages/mic.js';
import { ClockPage } from './pages/clock.js';
import { IN_KIOSK, applyRotation } from './display.js';

applyRotation();

const store = { settings: null, micGainDb: null, scanAngles: [] };
const PAGES = [new MicPage(store), new ClockPage(store)];

const tabs = document.getElementById('tabs');
const pagesEl = document.getElementById('pages');
const muteBtn = document.getElementById('mute');
const statusEl = document.getElementById('status');
let current = -1;

PAGES.forEach((page, i) => {
  const b = document.createElement('button');
  b.textContent = page.title;
  b.addEventListener('click', () => show(i));
  tabs.append(b);
  page.el.classList.add('page');
  pagesEl.append(page.el);
});

function show(i) {
  if (i === current || !PAGES[i]) return;
  PAGES[current]?.el.classList.remove('active');
  PAGES[current]?.onHide?.();
  tabs.children[current]?.classList.remove('active');
  current = i;
  PAGES[i].el.classList.add('active');
  tabs.children[i].classList.add('active');
  PAGES[i].onShow?.();
}

function stateChanged() {
  const muted = !!store.settings?.muted;
  muteBtn.textContent = muted ? 'MUTED' : 'LIVE';
  muteBtn.classList.toggle('muted', muted);
  PAGES.forEach((p) => p.onState?.(store));
}

muteBtn.addEventListener('click', () => {
  if (store.settings) api.settings({ muted: !store.settings.muted }).catch(console.warn);
});

// Briefly echo device input in the status bar (helps when a control seems dead).
let echoTimer = null;
function echo(text) {
  if (statusEl.dataset.error) return;
  statusEl.textContent = text;
  clearTimeout(echoTimer);
  echoTimer = setTimeout(() => { if (!statusEl.dataset.error) statusEl.textContent = ''; }, 1200);
}

function input(e) {
  if (e.type === 'knob') {
    echo(`knob ${e.delta > 0 ? '+' : ''}${e.delta}${e.via ? ` (${e.via})` : ''}`);
    return PAGES[current]?.onKnob?.(e.delta);
  }
  if (e.type !== 'key' || !e.pressed) return;
  echo(e.key);
  if (e.key === 'back') return show((current + 1) % PAGES.length);
  if (e.key !== 'mute') PAGES[current]?.onKey?.(e.key); // mute is handled by the daemon
}

function showAudioError(error) {
  statusEl.dataset.error = error ? '1' : '';
  statusEl.textContent = error ? `audio: ${error}` : '';
  statusEl.style.color = error ? 'var(--warn)' : '';
}

// Load state on its own, not only when the event stream opens: if the stream is
// down the page still works (just without live meters). Re-sync on every reconnect.
async function loadState() {
  try {
    const s = await api.state();
    Object.assign(store, { settings: s.settings, micGainDb: s.micGainDb, scanAngles: s.scanAngles });
    showAudioError(s.audioError);
    stateChanged();
  } catch (e) {
    statusEl.textContent = 'daemon unreachable';
    setTimeout(loadState, 2000);
  }
}
loadState();

connect({
  open: () => {
    loadState();
  },
  levels: (l) => PAGES[current]?.onLevels?.(l),
  event: (e) => {
    switch (e.type) {
      case 'settings':
        store.settings = e.settings;
        return stateChanged();
      case 'micGain':
        store.micGainDb = e.db;
        return stateChanged();
      case 'audio':
        return showAudioError(e.error);
      case 'reload':
        return location.reload();
      case 'knob':
        daemonKnob = true;
        return input(e);
      default:
        return input(e);
    }
  },
}).addEventListener('error', () => {
  statusEl.textContent = 'reconnecting…';
});

// The knob normally arrives from the daemon (evdev). Weston also hands it to
// Chromium as a horizontal wheel, so use that as a fallback until the daemon's
// first knob event shows its path works. The short delay lets a daemon event
// for the same detent arrive first, so a detent isn't counted twice.
let daemonKnob = false;
window.addEventListener('wheel', (ev) => {
  if (!IN_KIOSK) return;
  ev.preventDefault();
  const delta = Math.sign(ev.deltaX || ev.deltaY);
  if (!delta || daemonKnob) return;
  setTimeout(() => { if (!daemonKnob) input({ type: 'knob', delta, via: 'browser' }); }, 60);
}, { passive: false });

if (IN_KIOSK) {
  // The buttons also reach Chromium as keys (they are handled via the daemon).
  // Swallow them so Enter doesn't re-click whatever button was last tapped.
  const swallow = (ev) => {
    if (['Enter', 'Escape', ' ', '1', '2', '3', '4', 'm'].includes(ev.key)) ev.preventDefault();
  };
  window.addEventListener('keydown', swallow);
  window.addEventListener('keyup', swallow);
}

// Desktop browser on the host: keyboard stands in for the device controls, and our
// (correct) clock is pushed to the device, which has no RTC and no network time.
if (!IN_KIOSK) {
  api.time(Date.now()).catch(console.warn);
  window.addEventListener('keydown', (ev) => {
    const keys = { 1: 'preset1', 2: 'preset2', 3: 'preset3', 4: 'preset4', Enter: 'select', Escape: 'back', m: 'mute' };
    if (ev.key === 'ArrowRight' || ev.key === 'ArrowUp') return input({ type: 'knob', delta: 1 });
    if (ev.key === 'ArrowLeft' || ev.key === 'ArrowDown') return input({ type: 'knob', delta: -1 });
    if (ev.key === 'm') return muteBtn.click();
    if (keys[ev.key]) input({ type: 'key', key: keys[ev.key], pressed: true });
  });
}

show(0);
