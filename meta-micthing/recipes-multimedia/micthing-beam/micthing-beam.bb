SUMMARY = "MicThing daemon: beamformer to the UAC2 gadget, plus the web UI backend"
DESCRIPTION = "Reads the softvol'd mic PCM, beamforms with bridgething-dsp, upsamples to 48 kHz, optionally runs RNNoise, and plays into the UAC2 gadget. Serves the micthing-ui web app and its API on :8080, reads the front-panel buttons, and persists settings."
LICENSE = "MIT"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/MIT;md5=0835ade698e0bcf8506ecda2f7b4f302"

SRC_URI = " \
    file://micthing-beam \
    file://micthing-beam.service \
    file://chromium-kiosk-micthing.conf \
"
S = "${UNPACKDIR}/micthing-beam"

inherit cargo pkgconfig systemd

SYSTEMD_SERVICE:${PN} = "micthing-beam.service"
SYSTEMD_AUTO_ENABLE = "enable"

DEPENDS = "alsa-lib"

# Same approach as the BSP's mic-debug recipe: let cargo fetch crates.io and
# the pinned bridgething git dep at compile time instead of bitbake vendoring.
# Versions are fixed by the committed Cargo.lock.
do_compile[network] = "1"
CARGO_DISABLE_BITBAKE_VENDORING = "1"
CARGO_BUILD_FLAGS:remove = "--frozen"
CARGO_BUILD_FLAGS:append = " --locked"

do_install() {
    install -d ${D}${bindir}
    install -m 0755 ${B}/target/${CARGO_TARGET_SUBDIR}/micthing-beam ${D}${bindir}/micthing-beam

    install -d ${D}${systemd_system_unitdir}
    install -m 0644 ${UNPACKDIR}/micthing-beam.service ${D}${systemd_system_unitdir}/

    install -d ${D}${systemd_system_unitdir}/chromium-kiosk.service.d
    install -m 0644 ${UNPACKDIR}/chromium-kiosk-micthing.conf \
        ${D}${systemd_system_unitdir}/chromium-kiosk.service.d/micthing.conf
}

FILES:${PN} = " \
    ${bindir}/micthing-beam \
    ${systemd_system_unitdir}/micthing-beam.service \
    ${systemd_system_unitdir}/chromium-kiosk.service.d/micthing.conf \
"

RDEPENDS:${PN} = "micthing-audio micthing-usb-audio micthing-ui"
