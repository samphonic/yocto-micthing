#!/bin/sh
# Add a UAC2 (USB audio) function to the BSP's composite gadget.
#
# Runs after superbird-usb-gadget (which builds the gadget, unbound) and
# before android-tools-adbd (whose ExecStartPost binds the UDC), so the
# gadget enumerates once with NCM + ADB + UAC2. Does not touch the UDC.
#
# Defaults below can be overridden at runtime, without a rebuild, in
# /opt/micthing/usb-audio.env (KEY=value lines), then:
#   systemctl restart superbird-usb-gadget android-tools-adbd
set -eu

G=/sys/kernel/config/usb_gadget/@@USB_GADGET_NAME@@
C=$G/configs/c.1
F=$G/functions/uac2.usb0

# device -> host (capture on the host side): mono, 48 kHz, 16-bit
UAC2_P_CHMASK=${UAC2_P_CHMASK:-1}
UAC2_P_SRATE=${UAC2_P_SRATE:-48000}
UAC2_P_SSIZE=${UAC2_P_SSIZE:-2}
UAC2_P_VOLUME_PRESENT=${UAC2_P_VOLUME_PRESENT:-0}
UAC2_P_MUTE_PRESENT=${UAC2_P_MUTE_PRESENT:-0}
UAC2_P_HS_BINT=${UAC2_P_HS_BINT:-1}
# host -> device (playback on the host side): disabled
UAC2_C_CHMASK=${UAC2_C_CHMASK:-0}
UAC2_REQ_NUMBER=${UAC2_REQ_NUMBER:-4}

if [ ! -d "$C" ]; then
    echo "gadget config $C missing; did superbird-usb-gadget run?" >&2
    exit 1
fi

# attributes are read-only while the gadget is bound
if [ -n "$(cat "$G/UDC" 2>/dev/null)" ]; then
    echo "gadget already bound to $(cat "$G/UDC"); restart superbird-usb-gadget instead" >&2
    exit 1
fi

[ -L "$C/uac2.usb0" ] && rm -f "$C/uac2.usb0"
mkdir -p "$F"

echo "$UAC2_P_CHMASK"         > "$F/p_chmask"
echo "$UAC2_P_SRATE"          > "$F/p_srate"
echo "$UAC2_P_SSIZE"          > "$F/p_ssize"
echo "$UAC2_P_VOLUME_PRESENT" > "$F/p_volume_present"
echo "$UAC2_P_MUTE_PRESENT"   > "$F/p_mute_present"
echo "$UAC2_P_HS_BINT"        > "$F/p_hs_bint"
echo "$UAC2_C_CHMASK"         > "$F/c_chmask"
echo "$UAC2_REQ_NUMBER"       > "$F/req_number"

ln -s "$F" "$C/"

echo "uac2.usb0 linked into c.1: p_chmask=$UAC2_P_CHMASK p_srate=$UAC2_P_SRATE p_ssize=$UAC2_P_SSIZE c_chmask=$UAC2_C_CHMASK (UDC bind left to adbd)"
