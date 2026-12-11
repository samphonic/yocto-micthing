SUMMARY = "Fixed-angle beamformer for the 4-mic array, output to the UAC2 gadget"
DESCRIPTION = "Reads the softvol'd mic PCM, beamforms with bridgething-dsp, upsamples to 48 kHz, optionally runs RNNoise, and plays into the UAC2 gadget."
LICENSE = "MIT"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/MIT;md5=0835ade698e0bcf8506ecda2f7b4f302"

SRC_URI = " \
    file://micthing-beam \
    file://micthing-beam.service \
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
}

FILES:${PN} = " \
    ${bindir}/micthing-beam \
    ${systemd_system_unitdir}/micthing-beam.service \
"

RDEPENDS:${PN} = "micthing-audio micthing-usb-audio"
