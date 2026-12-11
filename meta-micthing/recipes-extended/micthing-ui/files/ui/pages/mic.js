// Mic page: direction display (half circle, -90 = down .. +90 = up), controls, meters.
//
// The half circle is a separate scan: 13 fixed superdirective beams (-90..+90 in
// 15 deg steps) on the same mic input, independent of the beam/null settings, so
// it shows where sound comes from rather than what is being sent.
//
// Knob: turn = move the highlight up/down the controls; click = edit the highlighted
// control (turn changes its value); click again = done, back to moving.
// (Back is taken by the app: it cycles pages.)
// Touch: sliders/buttons directly; tap or drag on the half circle sets the beam
// angle (or the focused null, if a null row is focused).

import { api, throttle } from '../api.js';
import { localPoint } from '../display.js';

const W = 230;
const H = 280;
const CX = 18; // the array sits on the left edge, sound arrives from the right
const CY = H / 2;
const R = Math.min(W - CX - 14, H / 2 - 18);
// Wedge length: dB below a reference that jumps up to the loudest beam and falls
// back slowly, so the wedges don't all rescale every time the loudest one changes.
const SPAN_DB = 18; // this far below the reference draws as an empty wedge
const REF_FLOOR_DB = -70; // quiet room: don't blow up the noise floor
const REF_RELEASE_DB = 0.4; // per levels update (~15/s), i.e. about 6 dB/s
const WEDGE = 15; // degrees per scan beam (scan angles are 15 deg apart)

const DESIGNS = [
  ['sd', 'Superdir.'],
  ['lcmv', '+ Nulls'],
  ['ds', 'Delay+sum'],
];

const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
const fmt = (v, unit) => (v == null ? '–' : `${v > 0 && unit === '°' ? '+' : ''}${Number(v).toFixed(Number.isInteger(v) ? 0 : 1)}${unit}`);

export class MicPage {
  constructor(store) {
    this.title = 'Mic';
    this.store = store;
    this.focus = 0;
    this.editing = false; // knob adjusts the focused control's value
    this.scan = null; // smoothed dB per scan angle
    this.dragging = null; // control id being dragged (ignore echoes for it)
    // accumulate changes; the throttled sender drains whatever has built up
    this.sendSettings = throttle(() => {
      const p = this.pending;
      this.pending = {};
      return api.settings(p);
    }, 100);
    this.sendGain = throttle((db) => api.micGain(db), 200);
    this.pending = {}; // settings patch accumulated between throttled sends

    this.el = document.createElement('section');
    this.el.className = 'mic';
    this.el.innerHTML = `
      <div class="top">
        <canvas width="${W}" height="${H}"></canvas>
        <div class="meters"></div>
      </div>
      <div class="controls"></div>`;
    this.canvas = this.el.querySelector('canvas');
    this.ctx = this.canvas.getContext('2d');
    this.controlsEl = this.el.querySelector('.controls');
    this.metersEl = this.el.querySelector('.meters');

    this.controls = this.defineControls();
    this.controls.forEach((c) => this.controlsEl.append(this.buildRow(c)));
    this.buildMeters();
    this.bindCanvas();
    this.setFocus(0);
    this.draw();
  }

  // ---- controls -------------------------------------------------------------

  defineControls() {
    const s = () => this.store.settings ?? {};
    const isLcmv = () => s().design === 'lcmv';
    const nullCtl = (i) => ({
      id: `null${i}`, cls: 'null', label: `Null ${i + 1}`, unit: '°', min: -90, max: 90, step: 1,
      visible: isLcmv,
      enabled: () => (s().nulls ?? []).length > i,
      get: () => (s().nulls ?? [])[i],
      set: (v) => {
        const nulls = [...(s().nulls ?? [])];
        if (nulls.length <= i) return;
        nulls[i] = v;
        this.patch({ nulls });
      },
      toggle: () => {
        const nulls = [...(s().nulls ?? [])];
        if (nulls.length > i) nulls.splice(i, 1);
        else {
          // default angle, but never on top of the other null (a duplicate constraint)
          let v = i === 0 ? -55 : -80;
          if (nulls.some((n) => Math.abs(n - v) < 10)) v = clamp(nulls[0] > -45 ? nulls[0] - 30 : nulls[0] + 30, -90, 90);
          nulls.push(v);
        }
        this.patch({ nulls });
      },
    });
    return [
      {
        id: 'gain', label: 'Mic gain', unit: ' dB', min: -10, max: 40, step: 0.5,
        get: () => this.store.micGainDb,
        set: (v) => { this.store.micGainDb = v; this.sendGain(v); },
      },
      {
        id: 'steer', cls: 'steer', label: 'Beam angle', unit: '°', min: -90, max: 90, step: 1,
        get: () => s().steer, set: (v) => this.patch({ steer: v }),
      },
      {
        id: 'design', type: 'choice', label: 'Design', options: DESIGNS,
        get: () => s().design, set: (v) => this.patch({ design: v }),
      },
      nullCtl(0),
      nullCtl(1),
      {
        id: 'wng', label: 'WNG floor', unit: ' dB', min: -30, max: 10, step: 0.5,
        visible: () => s().design !== 'ds',
        get: () => s().wngDb, set: (v) => this.patch({ wngDb: v }),
      },
      {
        id: 'out', label: 'Out gain', unit: ' dB', min: -20, max: 30, step: 0.5,
        get: () => s().outGainDb, set: (v) => this.patch({ outGainDb: v }),
      },
      {
        id: 'denoise', type: 'bool', label: 'RNNoise',
        get: () => !!s().denoise, set: (v) => this.patch({ denoise: v }),
      },
    ];
  }

  /** Optimistic local update + throttled send of the merged patch. */
  patch(p) {
    if (!this.store.settings) return; // not loaded yet
    Object.assign(this.store.settings, p);
    Object.assign(this.pending, p);
    this.sendSettings();
    this.refresh();
  }

  buildRow(c) {
    const row = document.createElement('div');
    row.className = `row ${c.cls ?? ''}`;
    row.innerHTML = `<span class="label">${c.label}</span><span class="input"></span><span class="value"></span>`;
    const slot = row.querySelector('.input');
    const value = row.querySelector('.value');
    row.addEventListener('pointerdown', () => {
      this.editing = false;
      this.setFocus(this.controls.indexOf(c));
    });

    if (c.type === 'choice' || c.type === 'bool') {
      const seg = document.createElement('div');
      seg.className = 'seg';
      const opts = c.type === 'bool' ? [[true, 'On'], [false, 'Off']] : c.options;
      for (const [v, label] of opts) {
        const b = document.createElement('button');
        b.type = 'button';
        b.textContent = label;
        b.addEventListener('click', () => c.set(v));
        seg.append(b);
      }
      slot.append(seg);
      c.render = () => {
        const cur = c.get();
        [...seg.children].forEach((b, i) => b.classList.toggle('on', opts[i][0] === cur));
        value.textContent = '';
      };
    } else {
      const range = document.createElement('input');
      Object.assign(range, { type: 'range', min: c.min, max: c.max, step: c.step });
      range.addEventListener('pointerdown', () => { this.dragging = c.id; });
      range.addEventListener('pointerup', () => { this.dragging = null; });
      range.addEventListener('input', () => c.set(Number(range.value)));
      slot.append(range);
      let toggle = null;
      if (c.toggle) {
        toggle = document.createElement('button');
        toggle.type = 'button';
        toggle.className = 'toggle';
        toggle.style.flex = '0 0 44px';
        toggle.addEventListener('click', () => c.toggle());
        slot.style.display = 'flex';
        slot.style.gap = '6px';
        slot.append(toggle);
      }
      c.render = () => {
        const on = c.enabled ? c.enabled() : true;
        const v = c.get();
        if (this.dragging !== c.id && v != null) range.value = v;
        range.disabled = !on || v == null;
        if (toggle) {
          toggle.textContent = on ? 'On' : 'Off';
          toggle.classList.toggle('on', on);
        }
        value.textContent = on ? fmt(v, c.unit) : '–';
      };
    }
    c.row = row;
    return row;
  }

  visibleControls() {
    return this.controls.filter((c) => !c.visible || c.visible());
  }

  setFocus(i) {
    this.focus = clamp(i, 0, this.controls.length - 1);
    this.refresh();
  }

  moveFocus(dir) {
    const vis = this.visibleControls();
    const at = vis.indexOf(this.controls[this.focus]);
    const next = vis[clamp(at + dir, 0, vis.length - 1)];
    this.setFocus(this.controls.indexOf(next));
  }

  refresh() {
    if (!this.store.settings) return;
    const focused = this.controls[this.focus];
    for (const c of this.controls) {
      c.row.classList.toggle('hidden', !!c.visible && !c.visible());
      c.row.classList.toggle('focus', c === focused && !this.editing);
      c.row.classList.toggle('editing', c === focused && this.editing);
      c.render();
    }
    // focused row hidden (e.g. design changed away from lcmv)? move on
    if (focused.visible && !focused.visible()) {
      this.editing = false;
      this.moveFocus(1);
    }
    this.draw();
  }

  // ---- device input ---------------------------------------------------------

  onKnob(delta) {
    if (!this.store.settings) return;
    if (!this.editing) return this.moveFocus(Math.sign(delta));
    const c = this.controls[this.focus];
    if (c.type === 'choice') {
      const i = c.options.findIndex(([v]) => v === c.get());
      const n = c.options.length;
      return c.set(c.options[(i + Math.sign(delta) + n) % n][0]);
    }
    if (c.type === 'bool') return c.set(!c.get());
    if (c.enabled && !c.enabled()) return;
    const v = c.get() ?? 0;
    c.set(clamp(Math.round((v + delta * c.step) / c.step) * c.step, c.min, c.max));
  }

  onKey(key) {
    if (key !== 'select' || !this.store.settings) return;
    const c = this.controls[this.focus];
    // editing a switched-off null switches it on (touch the Off button to remove it)
    if (!this.editing && c.toggle && !c.enabled()) c.toggle();
    this.editing = !this.editing;
    this.refresh();
  }

  onHide() {
    this.editing = false;
    this.refresh();
  }

  onState() {
    this.refresh();
  }

  // ---- direction display ----------------------------------------------------

  bindCanvas() {
    const aim = (ev) => {
      const [lx, ly] = localPoint(ev, this.canvas);
      const x = lx - CX;
      const y = CY - ly;
      const deg = Math.round(clamp((Math.atan2(y, Math.max(x, 0.001)) * 180) / Math.PI, -90, 90));
      const focused = this.controls[this.focus];
      const target = focused.id.startsWith('null') && focused.enabled() ? focused : this.controls[1];
      target.set(deg);
    };
    this.canvas.addEventListener('pointerdown', (ev) => {
      this.canvas.setPointerCapture(ev.pointerId);
      aim(ev);
    });
    this.canvas.addEventListener('pointermove', (ev) => {
      if (this.canvas.hasPointerCapture(ev.pointerId)) aim(ev);
    });
  }

  point(deg, r) {
    const a = (deg * Math.PI) / 180;
    return [CX + r * Math.cos(a), CY - r * Math.sin(a)];
  }

  ray(deg, color, dash, width = 2) {
    const g = this.ctx;
    g.save();
    g.strokeStyle = color;
    g.lineWidth = width;
    g.setLineDash(dash);
    g.beginPath();
    g.moveTo(CX, CY);
    g.lineTo(...this.point(deg, R + 6));
    g.stroke();
    g.restore();
  }

  draw() {
    if (this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = null;
      this.paint();
    });
  }

  paint() {
    const g = this.ctx;
    const s = this.store.settings;
    const angles = this.store.scanAngles ?? [];
    g.clearRect(0, 0, W, H);

    // grid: half rings + 45 deg spokes
    g.strokeStyle = '#2a2f37';
    g.lineWidth = 1;
    for (const f of [1 / 3, 2 / 3, 1]) {
      g.beginPath();
      g.arc(CX, CY, R * f, -Math.PI / 2, Math.PI / 2);
      g.stroke();
    }
    for (let d = -90; d <= 90; d += 45) {
      g.beginPath();
      g.moveTo(CX, CY);
      g.lineTo(...this.point(d, R));
      g.stroke();
    }
    g.fillStyle = '#8b929c';
    g.font = '12px system-ui';
    g.fillText('up', CX + 4, CY - R - 4);
    g.fillText('down', CX + 4, CY + R + 14);
    g.fillText('0°', CX + R + 2, CY - 4);

    // scan: one wedge per fixed beam, length = level relative to this.ref
    if (this.scan && this.scan.length === angles.length) {
      const peak = this.scan.indexOf(Math.max(...this.scan));
      angles.forEach((deg, i) => {
        const f = clamp(1 - (this.ref - this.scan[i]) / SPAN_DB, 0, 1);
        if (f <= 0) return;
        const r = 6 + (R - 6) * f;
        const a0 = (-clamp(deg + WEDGE / 2 - 1, -90, 90) * Math.PI) / 180; // canvas y points down
        const a1 = (-clamp(deg - WEDGE / 2 + 1, -90, 90) * Math.PI) / 180;
        g.beginPath();
        g.moveTo(CX, CY);
        g.arc(CX, CY, r, a0, a1);
        g.closePath();
        g.fillStyle = i === peak ? 'rgba(79,195,247,0.75)' : `rgba(79,195,247,${0.2 + 0.35 * f})`;
        g.fill();
      });
    }

    if (!s) return;
    if (s.design === 'lcmv') (s.nulls ?? []).forEach((n) => this.ray(n, '#ef5350', [6, 5]));
    this.ray(s.steer, '#66bb6a', [], 3);
    g.fillStyle = '#66bb6a';
    g.beginPath();
    g.arc(...this.point(s.steer, R + 6), 6, 0, Math.PI * 2);
    g.fill();
  }

  // ---- meters ---------------------------------------------------------------

  buildMeters() {
    // mics: raw capture after mic gain, before the beam; output: what goes to USB
    const meter = (n) => `<div class="meter"><span>${n}</span><div class="bar"><div></div></div><span class="db"></span></div>`;
    this.metersEl.innerHTML =
      '<div class="head">Mics · before beam</div>' +
      ['Top', 'Mid', 'Mid', 'Bottom'].map(meter).join('') +
      '<div class="gap"></div><div class="head">USB out · after beam</div>' +
      meter('Output') +
      '<div class="stats"></div>';
    const meters = [...this.metersEl.querySelectorAll('.meter')];
    this.bars = meters.map((m) => m.querySelector('.bar div'));
    this.dbs = meters.map((m) => m.querySelector('.db'));
    this.statsEl = this.metersEl.querySelector('.stats');
  }

  onLevels(l) {
    // top mic first (levels come bottom -> top)
    const peaks = [...l.micsDb].reverse().concat([l.outPeakDb]);
    peaks.forEach((db, i) => {
      const pct = clamp((db + 72) / 72, 0, 1) * 100; // -72 .. 0 dBFS
      this.bars[i].style.width = `${pct}%`;
      this.bars[i].classList.toggle('hot', db > -12);
      this.bars[i].classList.toggle('clip', db > -1);
      this.dbs[i].textContent = db <= -119 ? '–' : db.toFixed(0);
    });
    this.statsEl.textContent = `xrun in ${l.xrunIn} · out ${l.xrunOut} · clipped ${l.clipped}`;

    if (l.scanDb.length) {
      if (!this.scan || this.scan.length !== l.scanDb.length) this.scan = [...l.scanDb];
      else this.scan = this.scan.map((v, i) => v * 0.6 + l.scanDb[i] * 0.4);
      this.ref = Math.max(...this.scan, (this.ref ?? REF_FLOOR_DB) - REF_RELEASE_DB, REF_FLOOR_DB);
      this.draw();
    }
  }
}
