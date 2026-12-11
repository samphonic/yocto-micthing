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
  - Device run 1: pages overlapped (fixed). Run 2 (602b43c): portrait, knob, Back all good.
  - Run 3 (pending device check): knob scroll/click-to-edit, wedge display, tabs at the bottom, Back cycles pages.

## Next

- [ ] Backlight: dim/off after idle, wake on touch or button
  - Confirm the sysfs name first: `ls /sys/class/backlight/` (device). `pwm-backlight`, max_brightness 160.
  - BSP `superbird-als` is disabled by default. If we own the backlight, `Conflicts=` it.
- [ ] A settings page for things like the backlight or any superbird-als options

## Later

- [ ] Scan display: replace the 13 superdirective scan beams with SRP-PHAT (current scan caps at about ±45..60°)
  - Deferred on 2026-12-10: known cause, display only. Beam audio verified working.
- [ ] Cleanup: remove template leftovers `micthing-daemon` (kioskd hello-world) and `micthing-default-webapp`

## Done

- [x] UAC2 kernel option + UAC2 gadget function (ADB + NCM + UAC2 fit the dwc2 budget)
- [x] Mic chain with softvol gain (`micthing-audio`, `micthing-mic-gain`)
- [x] Beamformer to USB (`micthing-beam`, bridgething-dsp)
- [x] micthing-beam baked into the image as a service (fb7aff1)
