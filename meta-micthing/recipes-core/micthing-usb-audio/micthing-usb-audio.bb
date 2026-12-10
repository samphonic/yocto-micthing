SUMMARY = "UAC2 audio function for the composite USB gadget"
DESCRIPTION = "Adds uac2.usb0 to the BSP's configfs gadget between superbird-usb-gadget (compose) and android-tools-adbd (UDC bind)."
LICENSE = "MIT"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/MIT;md5=0835ade698e0bcf8506ecda2f7b4f302"

SRC_URI = " \
    file://micthing-usb-audio.sh \
    file://micthing-usb-audio.service \
"
S = "${UNPACKDIR}"

inherit systemd allarch

SYSTEMD_SERVICE:${PN} = "micthing-usb-audio.service"
SYSTEMD_AUTO_ENABLE = "enable"

do_install() {
    install -d ${D}${libexecdir}
    install -m 0755 ${S}/micthing-usb-audio.sh ${D}${libexecdir}/micthing-usb-audio
    sed -i -e 's|@@USB_GADGET_NAME@@|${SUPERBIRD_USB_GADGET_NAME}|g' \
        ${D}${libexecdir}/micthing-usb-audio

    install -d ${D}${systemd_system_unitdir}
    install -m 0644 ${S}/micthing-usb-audio.service ${D}${systemd_system_unitdir}/
}

FILES:${PN} = " \
    ${libexecdir}/micthing-usb-audio \
    ${systemd_system_unitdir}/micthing-usb-audio.service \
"

RDEPENDS:${PN} = "superbird-usb-gadget"
