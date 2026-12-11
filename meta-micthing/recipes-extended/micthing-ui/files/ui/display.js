// Screen orientation. The UI is laid out portrait (480x800). The panel is
// presented landscape (800x480) by weston (BSP weston.ini: transform=rotate-270),
// so on the device we rotate the whole UI with CSS instead of touching the BSP.
//
// ROTATE is clockwise degrees: 90 or 270 (whichever way the device is mounted),
// or 0 to show the portrait UI unrotated (desktop browser). Override without editing this file
// with ?rotate=<deg> on the URL (e.g. KIOSK_URL in /opt/micthing/kiosk-env).

export const IN_KIOSK = ['127.0.0.1', 'localhost'].includes(location.hostname);

const DEFAULT_ROTATE = IN_KIOSK ? 90 : 0;
const param = new URLSearchParams(location.search).get('rotate');
export const ROTATE = param !== null && [0, 90, 270].includes(Number(param)) ? Number(param) : DEFAULT_ROTATE;

export function applyRotation() {
  document.documentElement.dataset.rotate = String(ROTATE);
}

/**
 * Pointer position in an element's own (unrotated) CSS pixels. Needed for
 * anything that does its own hit math (the canvas); ordinary buttons and
 * sliders are hit-tested by the browser and need nothing.
 */
export function localPoint(ev, el) {
  const r = el.getBoundingClientRect(); // bounding box of the rotated element
  const vx = ev.clientX;
  const vy = ev.clientY;
  switch (ROTATE) {
    case 90:
      return [vy - r.top, r.right - vx];
    case 270:
      return [r.bottom - vy, vx - r.left];
    default:
      return [vx - r.left, vy - r.top];
  }
}
