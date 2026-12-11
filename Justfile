default := "micthing"

checkout target=default:
  kas-container checkout kas/{{target}}.yml

build target=default:
  kas-container build kas/{{target}}.yml

shell target=default:
  kas-container shell kas/{{target}}.yml

flash image="micthing-dev-image":
  flashthing-cli build/tmp/deploy/images/superbird/{{image}}-superbird-flashthing.zip

clean-build:
  rm -rf build

# ssh into the device over USB-CDC-NCM (dev image: root, empty password). MICTHING_HOST overrides.
ssh *args:
  ssh -o AddressFamily=inet -o UserKnownHostsFile=/dev/null -o StrictHostKeyChecking=no -o LogLevel=ERROR -o ConnectTimeout=5 "root@${MICTHING_HOST:-micthing.local}" {{args}}

# copy one file out of a built package onto the device, without reflashing
# (packages are zstd-compressed: needs `zstd` on the host)
# e.g. just push micthing-beam usr/bin/micthing-beam
push pkg file dest="/var/lib/micthing/":
  #!/usr/bin/env bash
  set -euo pipefail
  ipk="$PWD/$(ls build/tmp/deploy/ipk/*/{{pkg}}_*.ipk | tail -n1)"
  tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
  (cd "$tmp" && ar x "$ipk" && tar xf data.tar.*)
  ssh -o UserKnownHostsFile=/dev/null -o StrictHostKeyChecking=no -o LogLevel=ERROR "root@${MICTHING_HOST:-micthing.local}" mkdir -p "{{dest}}"
  scp -o UserKnownHostsFile=/dev/null -o StrictHostKeyChecking=no -o LogLevel=ERROR "$tmp/{{file}}" "root@${MICTHING_HOST:-micthing.local}:{{dest}}"
  echo "pushed $(basename "$ipk"):{{file}} -> {{dest}}"

# push the UI files to the device's override dir and reload every open page
# (no rebuild; served ahead of the image's copy until `just ui-reset`)
push-ui:
  #!/usr/bin/env bash
  set -euo pipefail
  host="${MICTHING_HOST:-micthing.local}"
  tar -C meta-micthing/recipes-extended/micthing-ui/files/ui -cf - . | \
    ssh -o UserKnownHostsFile=/dev/null -o StrictHostKeyChecking=no -o LogLevel=ERROR "root@$host" \
      'rm -rf /var/lib/micthing/ui-dev && mkdir -p /var/lib/micthing/ui-dev && tar -C /var/lib/micthing/ui-dev -xf -'
  curl -fsS -X POST "http://$host:8080/api/reload" && echo "pushed UI; pages reloaded"

# drop the UI override dir: back to the image's UI
ui-reset:
  ssh -o UserKnownHostsFile=/dev/null -o StrictHostKeyChecking=no -o LogLevel=ERROR "root@${MICTHING_HOST:-micthing.local}" rm -rf /var/lib/micthing/ui-dev
  curl -fsS -X POST "http://${MICTHING_HOST:-micthing.local}:8080/api/reload"

# set the device clock from this machine (no RTC, no network time on the device)
sync-time:
  curl -fsS -X POST -H 'content-type: application/json' -d "{\"epochMs\": $(date +%s%3N)}" "http://${MICTHING_HOST:-micthing.local}:8080/api/time" && echo "clock synced"
