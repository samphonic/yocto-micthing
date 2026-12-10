FROM node:22-bookworm

ARG TZ
ENV TZ="${TZ}"

RUN apt-get update && apt-get install -y --no-install-recommends \
      git curl ca-certificates sudo less procps jq ripgrep fd-find nano unzip \
      shellcheck \
      iptables ipset iproute2 dnsutils aggregate \
      build-essential pkg-config libasound2-dev \
    && apt-get clean && rm -rf /var/lib/apt/lists/*

# `just` so Claude can read/run the non-docker recipes and understand the Justfile
RUN curl --proto '=https' --tlsv1.2 -sSf https://just.systems/install.sh \
      | bash -s -- --to /usr/local/bin

# Writable dirs for the non-root user (named volumes inherit this ownership)
RUN mkdir -p /workspace /home/node/.claude /commandhistory \
    && touch /commandhistory/.bash_history \
    && chown -R node:node /workspace /home/node/.claude /commandhistory

# Claude Code, installed as the node user so it can self-update
RUN mkdir -p /usr/local/share/npm-global && chown -R node:node /usr/local/share
ENV NPM_CONFIG_PREFIX=/usr/local/share/npm-global
ENV PATH="${PATH}:/usr/local/share/npm-global/bin"
USER node
RUN npm install -g @anthropic-ai/claude-code

# Rust toolchain for cargo check/clippy/rust-analyzer in the editor (image builds still
# build Rust via bitbake on the host). Installed as node, so rustup/cargo work without root.
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
      | sh -s -- -y --profile minimal --component clippy,rustfmt,rust-src
ENV PATH="/home/node/.cargo/bin:${PATH}"

# Firewall script; node may run this one script as root and nothing else
USER root
COPY init-firewall.sh /usr/local/bin/init-firewall.sh
RUN chmod 755 /usr/local/bin/init-firewall.sh \
    && echo "node ALL=(root) NOPASSWD: /usr/local/bin/init-firewall.sh" > /etc/sudoers.d/node-firewall \
    && chmod 0440 /etc/sudoers.d/node-firewall

USER node
WORKDIR /workspace
