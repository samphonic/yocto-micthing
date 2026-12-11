SUMMARY = "MicThing on-device web UI (static files served by micthing-beam)"
DESCRIPTION = "Plain HTML/CSS/JS modules, no build step. Installed read-only in the rootfs; micthing-beam serves /var/lib/micthing/ui-dev first when present, for iterating without a rebuild."
LICENSE = "MIT"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/MIT;md5=0835ade698e0bcf8506ecda2f7b4f302"

SRC_URI = "file://ui"
S = "${UNPACKDIR}/ui"

inherit allarch

UI_DIR = "${datadir}/micthing/ui"

do_install() {
    install -d ${D}${UI_DIR}
    cp -R --no-dereference --preserve=mode ${S}/. ${D}${UI_DIR}/
}

FILES:${PN} = "${UI_DIR}"
