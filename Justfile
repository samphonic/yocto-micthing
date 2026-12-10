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
