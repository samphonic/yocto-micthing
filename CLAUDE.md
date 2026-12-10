# CLAUDE.md

## What this repo is

A product layer on top of **yocto-superbird** (Yocto BSP for the Spotify Car Thing / "Superbird",
Amlogic S905D2). We do **not** fork the BSP. `kas` clones it into `sources/yocto-superbird/` at a
pinned commit, and our layer `meta-micthing/` sits on top of it.

## Environment (read first)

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
  recipes-core/ recipes-extended/ recipes-graphics/ recipes-kernel/
sources/                 kas-managed clones (yocto-superbird, poky, meta-meson, ...). READ-ONLY reference
build/ ccache/ .kas/     generated, gitignored
Justfile                 thin wrappers over kas-container (host only)
```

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
  changes need a rebuild plus reflash or OTA (A/B slots).
- The "bandaid" partition is hot-updatable: only the daemon and webapp (`BANDAID_PACKAGES`)
  live there. **Kernel modules, systemd units and scripts live in the rootfs** and are NOT
  hot-updatable.
- Device is reachable over USB-CDC-NCM as `<hostname>.local`; `just ssh` is run by the human.

## Current task: UAC2 USB audio gadget

Goal: add a UAC2 function to the USB gadget alongside the existing functions (ADB via FunctionFS,
NCM networking).

Approach constraints:
- Do not modify the BSP's gadget script. Add our own recipe in
  `meta-micthing/recipes-core/` with a script plus a systemd unit that creates the UAC2
  function in configfs and links it into the existing configuration.
- A function can only be added **before** the gadget is bound to the UDC (the write to
  `.../UDC`). First find out which unit/script does that bind in
  `sources/yocto-superbird/meta-superbird/recipes-core/superbird-usb-gadget/` and the adbd
  service, then order our unit `Before=` it. Use the gadget name and config directory name
  that the BSP script actually uses.
- Kernel: UAC2 needs `CONFIG_USB_CONFIGFS_F_UAC2` (plus its ALSA/gadget dependencies).
  Check the BSP's kernel config fragments first; add anything missing via a
  `linux-superbird_%.bbappend` fragment in `meta-micthing/recipes-kernel/linux/` (use the real
  recipe name from `sources/`) and install the needed `kernel-module-*` packages if built as modules.
- Risk to check early: the dwc2 controller has a limited endpoint and TX FIFO budget. ADB + NCM +
  UAC2 (isochronous endpoints) may not all fit. If enumeration fails, look at `dmesg` and the
  controller's FIFO settings in the device tree before blaming the script.
- Ask the human to run these on the device and paste the output when debugging:
  `ls /sys/kernel/config/usb_gadget/*/functions`, `cat /sys/kernel/config/usb_gadget/*/UDC`,
  `systemctl list-dependencies --before <gadget unit>`, `dmesg | grep -iE 'dwc2|udc|uac|gadget'`,
  `aplay -l` / `arecord -l`.
