#!/bin/bash
# Default-deny egress firewall for the Claude Code devcontainer.
# Adapted from Anthropic's reference devcontainer.
set -euo pipefail
IFS=$'\n\t'

# Domains Claude Code / VS Code / git need. Add more here (e.g. docs.yoctoproject.org).
ALLOWED_DOMAINS=(
  api.anthropic.com
  statsig.anthropic.com
  statsig.com
  sentry.io
  registry.npmjs.org
  raw.githubusercontent.com
  objects.githubusercontent.com
  marketplace.visualstudio.com
  vscode.blob.core.windows.net
  update.code.visualstudio.com
  # Rust: crates (cargo) and toolchain (rustup)
  index.crates.io
  static.crates.io
  crates.io
  static.rust-lang.org
  # Debian packages (apt), e.g. libasound2-dev for the alsa crate
  deb.debian.org
)

# Preserve Docker's embedded-DNS NAT rules before flushing
DOCKER_DNS_RULES=$(iptables-save -t nat | grep "127\.0\.0\.11" || true)

iptables -F
iptables -X
iptables -t nat -F
iptables -t nat -X
iptables -t mangle -F
iptables -t mangle -X
ipset destroy allowed-domains 2>/dev/null || true

if [ -n "$DOCKER_DNS_RULES" ]; then
  iptables -t nat -N DOCKER_OUTPUT 2>/dev/null || true
  iptables -t nat -N DOCKER_POSTROUTING 2>/dev/null || true
  echo "$DOCKER_DNS_RULES" | xargs -L 1 iptables -t nat
fi

# DNS + loopback
iptables -A OUTPUT -p udp --dport 53 -j ACCEPT
iptables -A INPUT  -p udp --sport 53 -j ACCEPT
iptables -A OUTPUT -p tcp --dport 53 -j ACCEPT
iptables -A INPUT  -p tcp --sport 53 -j ACCEPT
iptables -A INPUT  -i lo -j ACCEPT
iptables -A OUTPUT -o lo -j ACCEPT

ipset create allowed-domains hash:net

# GitHub (web/api/git), IPv4 only
echo "Fetching GitHub IP ranges..."
gh_ranges=$(curl -fsS https://api.github.com/meta)
echo "$gh_ranges" | jq -e '.web and .api and .git' >/dev/null
while read -r cidr; do
  ipset add -exist allowed-domains "$cidr"
done < <(echo "$gh_ranges" | jq -r '(.web + .api + .git)[]' \
          | grep -E '^[0-9]{1,3}(\.[0-9]{1,3}){3}/[0-9]{1,2}$' \
          | aggregate -q)

# Everything else, resolved to IPs
for domain in "${ALLOWED_DOMAINS[@]}"; do
  ips=$(dig +short A "$domain" | grep -E '^[0-9]{1,3}(\.[0-9]{1,3}){3}$' || true)
  if [ -z "$ips" ]; then
    echo "WARN: could not resolve $domain, skipping"
    continue
  fi
  while read -r ip; do
    ipset add -exist allowed-domains "$ip"
  done <<< "$ips"
done

# Default deny; allow replies and the allowlist only
iptables -P INPUT DROP
iptables -P FORWARD DROP
iptables -P OUTPUT DROP
iptables -A INPUT  -m state --state ESTABLISHED,RELATED -j ACCEPT
iptables -A OUTPUT -m state --state ESTABLISHED,RELATED -j ACCEPT
iptables -A OUTPUT -m set --match-set allowed-domains dst -j ACCEPT
iptables -A OUTPUT -j REJECT --reject-with icmp-admin-prohibited

# Sanity checks
if curl --connect-timeout 5 -fsS https://example.com >/dev/null 2>&1; then
  echo "ERROR: firewall check failed (example.com reachable)"; exit 1
fi
if ! curl --connect-timeout 5 -fsS https://api.github.com/zen >/dev/null 2>&1; then
  echo "ERROR: firewall check failed (api.github.com unreachable)"; exit 1
fi
echo "Firewall configured."
