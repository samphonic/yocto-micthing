// Clock page. The device has no RTC and no network time: opening the UI from a
// desktop browser on the host (http://<device>.local:8080) pushes the host's clock.

export class ClockPage {
  constructor() {
    this.title = 'Clock';
    this.el = document.createElement('section');
    this.el.className = 'clock';
    this.el.innerHTML = `
      <div class="time"></div>
      <div class="date"></div>
      <div class="hint">Time wrong? Open http://micthing.local:8080 on your computer once to sync it.</div>`;
    this.timeEl = this.el.querySelector('.time');
    this.dateEl = this.el.querySelector('.date');
    this.timer = null;
  }

  tick() {
    const now = new Date();
    this.timeEl.textContent = now.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    this.dateEl.textContent = now.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric' });
  }

  onShow() {
    this.tick();
    // align to the next whole second, then tick every second
    this.timer = setTimeout(() => {
      this.tick();
      this.timer = setInterval(() => this.tick(), 1000);
    }, 1000 - (Date.now() % 1000));
  }

  onHide() {
    clearTimeout(this.timer);
    clearInterval(this.timer);
    this.timer = null;
  }
}
