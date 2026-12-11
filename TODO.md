# TODO

Shared task list for humans and Claude. Add items anywhere in **Inbox**. Claude triages them into the
sections below when it next picks up work.

- `- [ ]` open, `- [~]` in progress, `- [x]` done (move to **Done** with the date and commit if there is one)
- Tag items that need the device or a host build with `(device)` / `(build)`. Claude can't run those.
- Keep notes short: put details in an indented sub-bullet, not a new section.

## Inbox

<!-- Drop new ideas here, rough is fine. -->

## Now

- [~] On-device UI: verify on device (build + flash/OTA, kiosk loads, SSE levels, buttons/knob, settings persist) (device)
  - First device run: meters, mute, time sync, tabs and presets 1-2 work. Pages overlapped (CSS cascade): fixed.
  - Portrait via CSS rotation (`display.js`): check direction, touch on sliders + half circle (device)
  - Knob turn did nothing: browser-wheel fallback added. Find out whether the daemon sees it (device):
    `journalctl -u micthing-beam -b | grep -E 'Knob|Buttons'`, and the status-bar echo `knob +1` vs `(browser)`
  - Back button "does nothing": the status bar should now echo `back` (device)

## Next

- [ ] Backlight: dim/off after idle, wake on touch or button
  - Confirm the sysfs name first: `ls /sys/class/backlight/` (device). `pwm-backlight`, max_brightness 160.
  - BSP `superbird-als` is disabled by default. If we own the backlight, `Conflicts=` it.
- [ ] A settings page for things like the backlight or any superbird-als options

## Later

- [ ] Cleanup: remove template leftovers `micthing-daemon` (kioskd hello-world) and `micthing-default-webapp`

## Done

- [x] UAC2 kernel option + UAC2 gadget function (ADB + NCM + UAC2 fit the dwc2 budget)
- [x] Mic chain with softvol gain (`micthing-audio`, `micthing-mic-gain`)
- [x] Beamformer to USB (`micthing-beam`, bridgething-dsp)
- [x] micthing-beam baked into the image as a service (fb7aff1)
