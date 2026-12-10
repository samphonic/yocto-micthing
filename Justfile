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