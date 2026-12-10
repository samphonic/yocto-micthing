SUMMARY = "Mic capture chain: shared dsnoop + softvol gain + gain helper"
DESCRIPTION = "Installs an alsa conf.d snippet defining mic_raw/mic/mic_mono PCMs, the micthing-mic-gain helper, and a boot unit that restores the persisted gain."
LICENSE = "MIT"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/MIT;md5=0835ade698e0bcf8506ecda2f7b4f302"

SRC_URI = " \
    file://50-micthing-mic.conf \
    file://micthing-mic-gain \
    file://micthing-mic-gain.service \
"
S = "${UNPACKDIR}"

inherit systemd allarch

SYSTEMD_SERVICE:${PN} = "micthing-mic-gain.service"
SYSTEMD_AUTO_ENABLE = "enable"

do_install() {
    install -d ${D}${sysconfdir}/alsa/conf.d
    install -m 0644 ${S}/50-micthing-mic.conf ${D}${sysconfdir}/alsa/conf.d/

    install -d ${D}${bindir}
    install -m 0755 ${S}/micthing-mic-gain ${D}${bindir}/

    install -d ${D}${systemd_system_unitdir}
    install -m 0644 ${S}/micthing-mic-gain.service ${D}${systemd_system_unitdir}/
}

FILES:${PN} = " \
    ${sysconfdir}/alsa/conf.d/50-micthing-mic.conf \
    ${bindir}/micthing-mic-gain \
    ${systemd_system_unitdir}/micthing-mic-gain.service \
"

RDEPENDS:${PN} = "superbird-audio alsa-utils-amixer alsa-utils-alsactl alsa-utils-aplay"
