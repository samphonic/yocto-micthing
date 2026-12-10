FILESEXTRAPATHS:prepend := "${THISDIR}/files:"

# the BSP's do_configure merges every extra *.cfg in UNPACKDIR after its own
# fragments, so adding it to SRC_URI is enough.
SRC_URI += "file://uac2.cfg"

# merge_config.sh + olddefconfig silently drop options whose dependencies
# aren't met; fail the build instead of shipping a kernel without UAC2.
do_configure:append() {
    grep -qx 'CONFIG_USB_CONFIGFS_F_UAC2=y' ${B}/.config || \
        bbfatal "CONFIG_USB_CONFIGFS_F_UAC2=y did not survive olddefconfig; check its dependencies"
}
