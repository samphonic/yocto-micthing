# CLAUDE.md

## What this repo is

A product layer on top of **yocto-superbird** (Yocto BSP for the Spotify Car Thing / "Superbird",
Amlogic S905D2). We do **not** fork the BSP. `kas` clones it into `sources/yocto-superbird/` at a
pinned commit, and our layer `meta-micthing/` sits on top of it.

## Environment (read first)

- Rust is available in the container (`cargo +1.94.1 check` matches oe-core's Rust 1.94.1), and so are crates.io and
  ALSA headers. **Always** build with `CARGO_TARGET_DIR` set to the scratchpad, never into a recipe's `files/`
  dir: bitbake copies the whole `file://` directory, `target/` included. Commit `Cargo.lock` changes.

- You are in a devcontainer. Only this repo is mounted, and outbound network is allowlisted
  (Anthropic, GitHub, npm, VS Code marketplace).
- **You cannot build here.** `just build`, `kas-container` and `just flash` need Docker and USB,
  which don't exist in this container. The human runs them on the host. Do not try to install
  Docker, loosen the firewall, or otherwise work around this. Ask the human to run a build and
  paste the error, or read the logs under `build/` yourself, e.g.
  `build/tmp/work/*/<recipe>/*/temp/log.do_*` and `build/tmp/deploy/images/superbird/`.
- There are no git credentials in the container. Commit locally; the human pushes.
- Don't edit `.devcontainer/` or `kas/*.yml` pins without asking.

## Layout

```
kas/micthing.yml        kas config: includes yocto-superbird's kas/superbird.yml, pins its commit
meta-micthing/          OUR layer: edit here
  conf/layer.conf, conf/distro/micthing.conf
  recipes-core/ recipes-extended/ recipes-graphics/ recipes-kernel/ recipes-multimedia/
sources/                 kas-managed clones (yocto-superbird, poky, meta-meson, ...). READ-ONLY reference
build/ ccache/ .kas/     generated, gitignored
Justfile                 thin wrappers over kas-container + `ssh` (host only)
```

Pins and release: kas pins yocto-superbird `6c72b0a`, and the BSP's `kas/base.yml` pins oe-core etc. on
the **wrynose** branch (oe-core `LAYERSERIES_COMPAT_core = "wrynose"`). So `UNPACKDIR` is available and
already used by our recipes. `base.yml` also inherits `rm_work`: `build/tmp/work/*/<recipe>/` keeps only
`temp/` logs (except linux-superbird and chromium). Built packages are in `build/tmp/deploy/ipk/`.

The BSP also ships `examples/meta-superbird-mic-debug/` (a 4-mic recording image). It's a useful
reference for the audio work.

## Rules

1. Make changes only in `meta-micthing/` and top-level files. **Never edit `sources/`**: it is
   a generated checkout and edits are lost or dirty the clone. If a change seems to require
   changing the BSP, stop and tell the human what and why instead of patching it.
2. Never copy a BSP recipe into our layer. Extend with a `.bbappend` using a wildcard version,
   e.g. `linux-superbird_%.bbappend`. Use `FILESEXTRAPATHS:prepend := "${THISDIR}/files:"`.
3. Use current override syntax (`:append`, `:prepend`, `:${PN}`), matching the style in
   `sources/yocto-superbird`. Check the layer's `LAYERSERIES_COMPAT` before using newer variables
   like `UNPACKDIR`.
4. BSP knobs are set with `?=` in the BSP, so override them in `conf/distro/micthing.conf`.
5. Keep diffs small. For each Yocto change, say which task it affects and what to rebuild.
6. If unsure how something behaves in this BSP, read the source in `sources/` and say what
   you verified vs. assumed. Don't guess at recipe names, unit names or paths.

## Things to know about the images

- Prod rootfs is ext4 read-only; dev rootfs is squashfs. Neither is writable on device, so
  rootfs changes need a rebuild plus reflash or OTA (A/B slots).
- OTA (verified on device): copy the **full** `micthing-update-dev-superbird.swu` (about 280 MB) to `/var/`
  (not `/tmp`, which is RAM), then run `superbird-ota /var/<file>.swu` on the device. It writes the inactive slot and
  switches the boot slot but **does not reboot**, so run `reboot` yourself. The BSP's `just ota` is
  bridgething-specific. Delta `.swu`s need an HTTP chunk source that isn't set up here.
- Writable on device (from the BSP fstab and opt-overlay): `/var` (`data` partition, ext4,
  persistent), `/opt/micthing` (bind of `/var/lib/bandaid/micthing`, persistent, survives slot
  flips), and `/tmp` and `/run` (tmpfs). **Runtime iteration happens here**: prototype scripts,
  binaries, configs and web UIs under `/opt/micthing/...`, then move them into recipes once they're stable.
  To test a replacement for a rootfs file, `mount --bind` it over the original (not persistent).
- **Bandaid seeding gotcha** (verified in `opt-overlay-bind`): `/var/lib/bandaid/micthing` is copied
  from `/usr/lib/micthing` **only if it doesn't exist yet**. A new image or OTA does **not** refresh
  `/opt/micthing` on a device that has already booted. So don't put config that must track the image there.
- alsa-lib 1.2.15's `alsa.conf` loads `/var/lib/alsa/conf.d/*.conf` **first**, then `/etc/alsa/conf.d`,
  then `/etc/asound.conf`. Dropping a snippet into `/var/lib/alsa/conf.d/` tests ALSA config on a
  running device. Remove it once the same file ships in the image.
- Chromium kiosk reads `/opt/micthing/kiosk-env` (`KIOSK_URL=...` etc.) at start, so you can retarget the
  kiosk without a rebuild (see `recipes-graphics/chromium-kiosk/chromium-kiosk_%.bbappend`).
- The "bandaid" partition is hot-updatable: only the daemon and webapp (`BANDAID_PACKAGES`)
  live there. **Kernel modules, systemd units and scripts live in the rootfs** and are NOT
  hot-updatable.
- Device is reachable over USB-CDC-NCM as `micthing.local` (dev image: root, empty password);
  `just ssh` is run by the human.
- Audio (BSP, verified in DTS/kernel cfg): AXG sound card, 4 PDM mics (`SND_SOC_DMIC`, two PDM data lines),
  no speaker. `superbird-audio` ships `/etc/asound.state` (PDM capture routing) and restores it with an
  `alsa-restore.service` drop-in. Our mic chain is `recipes-multimedia/micthing-audio`. It defines the PCMs `mic_raw` (dsnoop, shared),
  `mic` (softvol, control "Mic Capture Volume") and `mic_mono` in `/etc/alsa/conf.d/50-micthing-mic.conf`.
  Gain is read and set **only** through `micthing-mic-gain get|set <dB>`, persisted at
  `/var/lib/micthing/mic-gain.state`. The UI should use that entry point.
- Beamformer (`recipes-multimedia/micthing-beam`, Rust): `mic` -> bridgething-dsp (git dep pinned in Cargo.toml,
  linear array, mic order verified on device) -> x3 upsample -> RNNoise -> `hw:UAC2Gadget` 48 kHz mono.
  Angle convention: degrees from broadside, **+ = up (knob end)**. Verified on device: voice at 0°, keyboard
  peaks at about -45 to -60°. `micthing-beam.service` takes its args from `MICTHING_BEAM_ARGS`, which can be
  overridden in `/var/lib/micthing/beam.env`. Settings will move to the UI daemon later. The mic-debug
  README describes the raw capture as 4ch S32_LE @ 16 kHz (verified on device).

## Verified BSP facts for the USB gadget

From `sources/yocto-superbird/meta-superbird/recipes-core/superbird-usb-gadget/`:
- `superbird-usb-gadget.service` (oneshot, RemainAfterExit) runs `/usr/libexec/superbird-usb-gadget`.
  It creates gadget `/sys/kernel/config/usb_gadget/micthing` (from `SUPERBIRD_USB_GADGET_NAME`, which the recipe
  substitutes for `@@USB_GADGET_NAME@@` with sed at do_install), config **`c.1`**, functions **`ncm.usb0`** and
  **`ffs.adb`**. VID:PID is 1d6b:0104. It does **not** bind the UDC.
- **The UDC bind is done by `android-tools-adbd.service`**, via the BSP drop-in
  `android-tools-adbd.service.d/superbird.conf` (`ExecStartPost` retries writing the UDC for about 10s, after
  adbd has written its FFS descriptors). That unit has `After=/Requires=superbird-usb-gadget.service`
  and `ConditionPathExists=/etc/usb-debugging-enabled`. If that file is missing, adbd doesn't run and
  **nothing binds the gadget**.
- On (re)start the gadget script tears down **every** function and link under the gadget before it
  rebuilds. So our UAC2 unit must be `After=superbird-usb-gadget.service`,
  `Before=android-tools-adbd.service`, and `PartOf=`/`BindsTo=superbird-usb-gadget.service` so that it
  re-runs whenever the gadget is rebuilt.
- Kernel: recipe `linux-superbird_7.0.2.bb`, config fragments `superbird.cfg`, `superbird-disable.cfg` and
  `superbird-usb-host.cfg`. The gadget stack is built in (`=y`: LIBCOMPOSITE, CONFIGFS, F_NCM, F_FS, ...),
  and the BSP prefers `=y` to avoid module packaging. **No UAC/U_AUDIO options are set.** The image's
  `BAD_RECOMMENDATIONS` includes `kernel-modules`, so anything built `=m` must be installed explicitly.

## Current task: UAC2 USB audio gadget

Goal: add a UAC2 function to the USB gadget alongside the existing functions (ADB via FunctionFS,
NCM networking).

Approach constraints:
- Do not modify the BSP's gadget script. Add our own recipe in
  `meta-micthing/recipes-core/` with a script plus a systemd unit that creates the UAC2
  function in configfs and links it into the existing configuration.
- A function can only be added **before** the gadget is bound to the UDC. See "Verified BSP facts"
  above: order our unit between `superbird-usb-gadget.service` and `android-tools-adbd.service`, and
  use gadget `micthing` and config `c.1` (substitute `${SUPERBIRD_USB_GADGET_NAME}` in our recipe, like the BSP does).
- Kernel: UAC2 needs `CONFIG_USB_CONFIGFS_F_UAC2` (plus its ALSA/gadget dependencies). Add it via a
  `linux-superbird_%.bbappend` + `.cfg` fragment in `meta-micthing/recipes-kernel/linux/`. Prefer `=y`
  to match the BSP. If built `=m`, install the `kernel-module-*` packages explicitly.

Later steps (iterate at runtime under `/opt/micthing` first, then integrate into the image):
3. `asound.conf` with softvol on the mic capture source.
4. Kiosk UI that shows mic levels.
5. ODAS for beamforming.
- Risk to check early: the dwc2 controller has a limited endpoint and TX FIFO budget. ADB + NCM +
  UAC2 (isochronous endpoints) may not all fit. If enumeration fails, look at `dmesg` and the
  controller's FIFO settings in the device tree before blaming the script.
- Ask the human to run these on the device and paste the output when debugging:
  `ls /sys/kernel/config/usb_gadget/*/functions`, `cat /sys/kernel/config/usb_gadget/*/UDC`,
  `systemctl list-dependencies --before <gadget unit>`, `dmesg | grep -iE 'dwc2|udc|uac|gadget'`,
  `aplay -l` / `arecord -l`.
